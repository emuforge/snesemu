//! Tests of the whole chip through its public interface. What each one expects is in the
//! crate's documentation, with its sources.

use snes_dsp::{Dsp, RAM_SIZE, STEPS};

const KON: u8 = 0x4C;
const KOFF: u8 = 0x5C;
const FLG: u8 = 0x6C;
const ENDX: u8 = 0x7C;
const NO_ECHO_WRITE: u8 = 0x20;

/// Where the sample table is.
const DIRECTORY: u8 = 0x20;
/// A block that repeats itself and has $3800 in every sample: filter 0, shift 12.
const HIGH: u16 = 0x1000;
/// The same with -$3800.
const LOW: u16 = 0x1100;
/// Two blocks of $800. The second has the end and loop bits, and loops to the first.
const TWO_BLOCKS: u16 = 0x1200;
/// One block with the end bit and no loop bit.
const ENDS: u16 = 0x1300;
/// What the first two give with the envelope of $7F0. **These depend on the table:** at the
/// start of a sample, its four entries add up to $7FF. So $3800 becomes
/// $3800 * $7FF / $800 = $37F9, and $37F9 * $7F0 / $800 is $3789, all rounded down.
const HIGH_OUTPUT: i32 = 0x3789;
const LOW_OUTPUT: i32 = -0x378A;
/// The echo buffer.
const ECHO: u16 = 0x8000;

/// The chip, its RAM, and how many steps were done.
#[derive(Clone, PartialEq)]
struct Machine {
    dsp: Dsp,
    ram: Box<[u8; RAM_SIZE]>,
}

impl Machine {
    /// Has the four samples above as sources 0 to 3. No echo, and full master volume.
    fn new() -> Self {
        let mut ram: Box<[u8; RAM_SIZE]> = vec![0; RAM_SIZE].try_into().unwrap();
        let sources = [HIGH, LOW, TWO_BLOCKS, ENDS];
        for (source, address) in sources.into_iter().enumerate() {
            let entry = usize::from(DIRECTORY) << 8 | source << 2;
            ram[entry..entry + 2].copy_from_slice(&address.to_le_bytes());
            ram[entry + 2..entry + 4].copy_from_slice(&address.to_le_bytes());
        }
        let mut block = |at: u16, header, byte| {
            let at = usize::from(at);
            ram[at] = header;
            ram[at + 1..at + 9].fill(byte);
        };
        block(HIGH, 0xC3, 0x77);
        block(LOW, 0xC3, 0x99);
        block(TWO_BLOCKS, 0xC0, 0x11);
        block(TWO_BLOCKS + 9, 0xC3, 0x11);
        block(ENDS, 0xC1, 0x77);
        let mut machine = Self { dsp: Dsp::new(), ram };
        machine.writes(&[(FLG, NO_ECHO_WRITE), (0x5D, DIRECTORY), (0x0C, 0x7F), (0x1C, 0x7F)]);
        machine
    }

    fn writes(&mut self, writes: &[(u8, u8)]) {
        for &(register, value) in writes {
            self.dsp.write(register, value);
        }
    }

    /// Sets up a voice with direct gain $7F and the normal pitch.
    fn voice(&mut self, voice: u8, source: u8, volume: u8) {
        let base = voice << 4;
        self.writes(&[
            (base, volume),
            (base | 1, volume),
            (base | 2, 0),
            (base | 3, 0x10),
            (base | 4, source),
            (base | 5, 0),
            (base | 7, 0x7F),
        ]);
    }

    fn step(&mut self) -> Option<(i16, i16)> {
        self.dsp.step(&mut self.ram)
    }

    /// Does the steps before `step`, so that it is next. Does nothing when it already is.
    fn run_to(&mut self, step: u8) {
        while self.dsp.next_step() != step {
            self.step();
        }
    }

    fn steps(&mut self, count: usize) {
        for _ in 0..count {
            self.step();
        }
    }

    fn sample(&mut self) -> (i16, i16) {
        loop {
            if let Some(sample) = self.step() {
                return sample;
            }
        }
    }

    fn samples(&mut self, count: usize) -> Vec<(i16, i16)> {
        (0..count).map(|_| self.sample()).collect()
    }

    /// Keys a voice on and runs until it plays. Ends before step 0.
    fn play(&mut self, voices: u8) {
        self.dsp.write(KON, voices);
        self.samples(12);
        self.run_to(0);
    }

    /// Does steps until a register has the value, and says which step was the last.
    fn step_that_sets(&mut self, register: u8, value: u8) -> u8 {
        for _ in 0..10_000 {
            let step = self.dsp.next_step();
            self.step();
            if self.dsp.read(register) == value {
                return step;
            }
        }
        panic!("register {register:02X} is never {value:02X}");
    }
}

fn bits(register: u8, voice: u8) -> u8 {
    voice << 4 | register
}

/// All eight voices play, with echo, noise and pitch modulation in some of them.
fn busy() -> Machine {
    let mut machine = Machine::new();
    for voice in 0..8 {
        machine.voice(voice, voice % 3, 0x23 + voice * 9);
        machine.writes(&[
            (bits(2, voice), 0x35u8.wrapping_mul(voice)),
            (bits(3, voice), voice * 5),
            (bits(5, voice), if voice % 2 == 0 { 0xCD + voice } else { 0 }),
            (bits(6, voice), 0x6A + voice),
            (bits(7, voice), 0xBB + voice * 8),
            (bits(15, voice), 0x41u8.wrapping_sub(voice * 23)),
        ]);
    }
    machine.writes(&[(0x2C, 0x41), (0x3C, 0xC3), (0x0D, 0x55), (0x2D, 0x2C), (0x3D, 0x90)]);
    machine.writes(&[(0x4D, 0xF5), (0x6D, (ECHO >> 8) as u8), (0x7D, 1), (FLG, 0x1D)]);
    machine.play(0xFF);
    machine
}

#[test]
fn a_sample_takes_32_steps_and_step_27_gives_it() {
    let mut machine = Machine::new();
    for step in (0..STEPS).cycle().take(320) {
        assert_eq!(machine.dsp.next_step(), step);
        assert_eq!(machine.step().is_some(), step == 27);
    }
}

#[test]
fn registers_above_7f_are_read_only_mirrors() {
    let mut dsp = Dsp::new();
    for register in 0..0x80 {
        let special = register == ENDX;
        dsp.write(register, register ^ 0x5A);
        assert_eq!(dsp.read(register), if special { 0 } else { register ^ 0x5A });
        dsp.write(register | 0x80, 0xFF);
        assert_eq!(dsp.read(register), if special { 0 } else { register ^ 0x5A });
        assert_eq!(dsp.read(register | 0x80), dsp.read(register));
    }
    // Nor does a mirror have the effects of a write.
    let mut machine = Machine::new();
    machine.voice(0, 0, 0x7F);
    let mut other = machine.clone();
    other.dsp.write(KON | 0x80, 1);
    other.dsp.write(FLG | 0x80, 0xE0);
    assert!(machine == other);
}

#[test]
fn a_write_reaches_the_chip_in_the_documented_step_only() {
    // Where each register is used for voices 0 to 7, as anomie's document lists it.
    let voice_steps: [(u8, [u8; 8]); 8] = [
        (0, [31, 2, 5, 8, 11, 14, 17, 20]),
        (1, [0, 3, 6, 9, 12, 15, 18, 21]),
        (2, [21, 0, 3, 6, 9, 12, 15, 18]),
        (3, [22, 1, 4, 7, 10, 13, 16, 19]),
        (4, [17, 20, 31, 2, 5, 8, 11, 14]),
        (5, [21, 0, 3, 6, 9, 12, 15, 18]),
        (6, [30, 1, 4, 7, 10, 13, 16, 19]),
        (7, [30, 1, 4, 7, 10, 13, 16, 19]),
    ];
    let mut documented = vec![Vec::new(); 0x80];
    for (register, steps) in voice_steps {
        for (voice, step) in (0..).zip(steps) {
            documented[usize::from(bits(register, voice))].push(step);
        }
    }
    let others: [(usize, &[u8]); 20] = [
        (0x0C, &[26]),
        (0x1C, &[27]),
        (0x2C, &[26]),
        (0x3C, &[27]),
        (0x5C, &[30]),
        (0x0D, &[26]),
        (0x2D, &[27]),
        (0x3D, &[28]),
        (0x4D, &[28]),
        (0x5D, &[28]),
        (0x6D, &[29]),
        (0x7D, &[29]),
        (0x0F, &[22]),
        (0x1F, &[23]),
        (0x2F, &[23]),
        (0x3F, &[24]),
        (0x4F, &[24]),
        (0x5F, &[24]),
        (0x6F, &[25]),
        (0x7F, &[25]),
    ];
    for (register, steps) in others {
        documented[register] = steps.to_vec();
    }

    for (register, expected) in documented.iter().enumerate() {
        let register = register as u8;
        // These have effects of their own when they are written, or are written by the chip.
        if [KON, FLG, ENDX].contains(&register) || [8, 9].contains(&(register & 15)) {
            continue;
        }
        // Some values only matter at times, so several samples are looked at. Both kinds
        // of envelope are, too.
        let mut found = [false; 32];
        for adsr in [0, 0x80] {
            let mut machine = busy();
            // The echo buffer has one entry, so that EDL is used in every sample.
            machine.writes(&[(0x7D, 0)]);
            // With ADSR, the attack is short, and the sustain is at its second fastest rate.
            for voice in 0..8 {
                machine.writes(&[(bits(5, voice), adsr | 0x7F), (bits(6, voice), 0xFE)]);
            }
            machine.dsp.write(0x2D, 0xFE);
            machine.samples(600);
            machine.dsp.write(KON, 0xFF);
            machine.samples(12);
            for _ in 0..32 * 8 {
                let step = usize::from(machine.dsp.next_step());
                let old = machine.dsp.read(register);
                for flip in [0x01, 0x04, 0x20, 0x40, 0x80, 0xFF] {
                    let mut changed = machine.clone();
                    changed.dsp.write(register, old ^ flip);
                    changed.step();
                    changed.dsp.write(register, old);
                    // What step 27 returned is also kept in the state as it is made, except
                    // for the right side. So that is compared as well.
                    let mut plain = machine.clone();
                    let sample = plain.step();
                    let mut again = machine.clone();
                    again.dsp.write(register, old ^ flip);
                    found[step] |= plain != changed || sample != again.step();
                }
                machine.step();
            }
        }
        let found: Vec<u8> = (0..32).filter(|&step| found[usize::from(step)]).collect();
        assert_eq!(&found, expected, "register {register:02X}");
    }
}

#[test]
fn each_bit_of_flg_is_used_in_its_documented_steps() {
    let mut reset: Vec<u8> = (0..7).map(|voice| 1 + voice * 3).collect();
    reset.push(30);
    let noise = vec![30];
    let expected = [(0x80, reset), (0x40, vec![26, 27]), (0x20, vec![28, 29]), (0x1F, noise)];
    for (bit, expected) in expected {
        let mut machine = busy();
        let mut found = [false; 32];
        for _ in 0..32 * 4 {
            let step = usize::from(machine.dsp.next_step());
            let old = machine.dsp.read(FLG);
            let mut changed = machine.clone();
            changed.dsp.write(FLG, if bit == 0x1F { old | 0x1F } else { old ^ bit });
            let changed_sample = changed.step();
            changed.dsp.write(FLG, old);
            let sample = machine.step();
            found[step] |= machine != changed || sample != changed_sample;
        }
        let found: Vec<u8> = (0..32).filter(|&step| found[usize::from(step)]).collect();
        assert_eq!(found, expected, "bit {bit:02X}");
    }
}

#[test]
fn a_copy_taken_at_any_step_goes_on_as_the_original() {
    let machine = busy();
    let mut reference = machine.clone();
    let expected: Vec<_> = (0..32 * 300).map(|_| reference.step()).collect();
    for stop in 0..64 {
        let mut first = machine.clone();
        let mut output: Vec<_> = (0..stop).map(|_| first.step()).collect();
        let mut copy = first.clone();
        assert!(copy == first);
        // What the original does after that does not reach the copy.
        first.dsp.write(FLG, 0xE0);
        first.samples(10);
        output.extend((stop..32 * 300).map(|_| copy.step()));
        assert!(output == expected, "stopped after {stop} steps");
        assert!(copy == reference);
    }
    assert!(expected.iter().flatten().any(|&sample| sample != (0, 0)));
}

#[test]
fn flg_works_as_e0_at_power_on_and_reset_whatever_it_reads_as() {
    let mut machine = Machine { dsp: Dsp::new(), ram: Machine::new().ram };
    assert_eq!(machine.dsp.read(FLG), 0);
    machine.writes(&[(0x5D, DIRECTORY), (0x0C, 0x7F), (0x2C, 0x7F), (0x7F, 0x7F), (0x6D, 0x80)]);
    machine.ram[usize::from(ECHO)..][..4].fill(0x40);
    machine.voice(0, 0, 0x7F);
    machine.dsp.write(KON, 1);
    let ram = machine.ram.clone();
    assert!(machine.samples(100).iter().all(|&sample| sample == (0, 0)));
    assert_eq!(machine.dsp.read(8), 0);
    assert!(machine.ram == ram);

    let mut machine = busy();
    machine.dsp.reset();
    assert_eq!(machine.dsp.read(FLG), 0x1D);
    assert_eq!(machine.dsp.read(ENDX), 0);
    assert_eq!(machine.dsp.read(bits(3, 4)), 20);
    let ram = machine.ram.clone();
    assert!(machine.samples(100).iter().all(|&sample| sample == (0, 0)));
    assert!((0..8).all(|voice| machine.dsp.read(bits(8, voice)) == 0));
    assert!(machine.ram == ram);
}

#[test]
fn a_voice_is_silent_for_five_samples_after_the_one_that_keys_it_on() {
    for voice in 0..8 {
        // Key on is loaded in step 30 of every second sample, and the first is the second.
        for loads in [2, 4] {
            let mut machine = Machine::new();
            machine.voice(voice, 0, 0x7F);
            machine.samples(loads);
            machine.run_to(30);
            machine.dsp.write(KON, 1 << voice);
            // OUTX is made in S3c, and can be read after S8. That is 5 steps later.
            let update = if voice == 0 { 3 } else { 6 + (voice - 1) * 3 };
            let mut outx = Vec::new();
            for _ in 0..8 {
                machine.step();
                machine.run_to(update);
                machine.step();
                outx.push(machine.dsp.read(bits(9, voice)));
            }
            // The sample that keys it on, five silent ones, and the first with a sound:
            // $3800 with an envelope of $7F0.
            assert_eq!(outx, [0, 0, 0, 0, 0, 0, 0x6F, 0x6F], "voice {voice}");
        }
    }
}

#[test]
fn the_envelope_starts_in_the_fifth_sample_after_key_on() {
    let mut machine = Machine::new();
    machine.voice(1, 0, 0x7F);
    // The attack adds $400 in the first sample, and then goes to $7FF.
    machine.writes(&[(0x15, 0x8F), (0x16, 0xE0)]);
    machine.samples(2);
    machine.run_to(30);
    machine.dsp.write(KON, 2);
    let mut envx = Vec::new();
    for _ in 0..8 {
        machine.step();
        machine.run_to(7);
        machine.step();
        envx.push(machine.dsp.read(0x18));
    }
    assert_eq!(envx, [0, 0, 0, 0, 0, 0x40, 0x7F, 0x7F]);
}

#[test]
fn key_on_is_loaded_every_second_sample_and_only_its_last_value_counts() {
    // Says which voices play after two writes, where the second one is `gap` steps later.
    let playing = |start: usize, gap: usize| {
        let mut machine = Machine::new();
        machine.voice(0, 0, 0x7F);
        machine.voice(1, 0, 0x7F);
        machine.steps(start);
        machine.dsp.write(KON, 1);
        machine.steps(gap);
        machine.dsp.write(KON, 2);
        machine.samples(20);
        u8::from(machine.dsp.read(8) != 0) | u8::from(machine.dsp.read(0x18) != 0) << 1
    };
    // Step 62 loads it, and then every 64th step after that.
    for start in 0..192 {
        for gap in [1, 10, 63] {
            let loaded_between = (start..start + gap).any(|step| step % 64 == 62);
            let expected = if loaded_between { 3 } else { 2 };
            assert_eq!(playing(start, gap), expected, "written at {start}, then {gap} later");
        }
    }
}

#[test]
fn a_key_on_bit_that_is_written_again_within_63_cycles_of_its_use_is_lost() {
    // Says if a second write after that many steps makes a difference, where the first was
    // used in step 62.
    let restarts = |step: usize| {
        let mut machine = Machine::new();
        machine.voice(1, 0, 0x7F);
        machine.dsp.write(KON, 2);
        machine.steps(step);
        machine.dsp.write(KON, 2);
        let start = machine.clone();
        let mut never = start.clone();
        never.dsp.write(KON, 0);
        // The same as without the second write, once KON was cleared.
        machine.samples(8);
        never.samples(8);
        never.dsp.write(KON, 2);
        machine.dsp.write(KON, 2);
        machine != never
    };
    // Loaded in step 62, and cleared in step 125.
    assert!(!restarts(63) && !restarts(100) && !restarts(125));
    assert!(restarts(126));
}

#[test]
fn a_voice_that_is_keyed_on_while_koff_is_set_is_turned_off_again() {
    let mut machine = Machine::new();
    machine.voice(0, 0, 0x7F);
    machine.writes(&[(KOFF, 1), (KON, 1)]);
    assert!(machine.samples(40).iter().all(|&sample| sample == (0, 0)));

    // When KOFF is cleared before it is loaded again, the voice plays.
    let mut machine = Machine::new();
    machine.voice(0, 0, 0x7F);
    machine.writes(&[(KOFF, 1), (KON, 1)]);
    machine.steps(63);
    machine.dsp.write(KOFF, 0);
    assert!(machine.samples(40).iter().any(|&sample| sample != (0, 0)));
}

#[test]
fn key_off_takes_8_from_the_envelope_in_each_sample() {
    let mut machine = Machine::new();
    machine.voice(2, 0, 0x7F);
    machine.play(4);
    assert_eq!(machine.dsp.read(0x28), 0x7F);
    machine.dsp.write(KOFF, 4);
    while machine.dsp.read(0x28) == 0x7F {
        machine.sample();
    }
    // Two samples take 16, which is 1 in ENVX.
    for expected in (0..0x7E).rev() {
        machine.samples(2);
        assert_eq!(machine.dsp.read(0x28), expected);
    }
    // A flag that resets all voices silences them at once.
    let mut machine = Machine::new();
    machine.voice(2, 0, 0x7F);
    machine.play(4);
    machine.run_to(0);
    machine.dsp.write(FLG, 0x80 | NO_ECHO_WRITE);
    machine.run_to(10);
    machine.step();
    assert_eq!(machine.dsp.read(0x28), 0);
}

#[test]
fn endx_is_set_after_the_last_group_and_cleared_by_key_on_or_any_write() {
    for voice in 0..8 {
        let ready = 2 + voice * 3;
        let bit = 1 << voice;
        let mut machine = Machine::new();
        machine.voice(voice, 2, 0x7F);
        machine.dsp.write(KON, bit);
        assert_eq!(machine.step_that_sets(ENDX, bit), ready, "voice {voice}");
        // 32 samples are in the two blocks.
        for value in [0, 0xFF, 0x55] {
            machine.dsp.write(ENDX, value);
            assert_eq!(machine.dsp.read(ENDX), 0);
            let mut samples = 0;
            while machine.dsp.read(ENDX) == 0 {
                machine.step();
                samples += u8::from(machine.dsp.next_step() == 0);
            }
            assert_eq!(samples, 32);
        }
        machine.dsp.write(KON, bit);
        assert_eq!(machine.step_that_sets(ENDX, 0), ready, "voice {voice}");
        // A write after the value was prepared, two steps before, replaces it.
        let mut before = machine.clone();
        while machine.dsp.read(ENDX) == 0 {
            before = machine.clone();
            machine.steps(32);
        }
        // It is set within the next 32 steps, which end with `ready`.
        for (steps, expected) in [(29, bit), (30, 0), (31, 0), (32, 0)] {
            let mut machine = before.clone();
            machine.steps(steps);
            machine.dsp.write(ENDX, 0);
            machine.steps(33 - steps);
            assert_eq!(machine.dsp.read(ENDX), expected, "voice {voice}, after {steps}");
        }
    }
}

#[test]
fn envx_and_outx_can_be_read_in_their_steps_and_a_write_before_that_replaces_them() {
    for voice in 0..8 {
        for (register, ready, playing) in [(8, 4 + voice * 3, 0x7F), (9, 3 + voice * 3, 0x6F)] {
            let register = bits(register, voice);
            let mut machine = Machine::new();
            machine.voice(voice, 0, 0x7F);
            machine.dsp.write(KON, 1 << voice);
            assert_eq!(machine.step_that_sets(register, playing), ready);
            machine.dsp.write(register, 0x12);
            assert_eq!(machine.dsp.read(register), 0x12);
            assert_eq!(machine.step_that_sets(register, playing), ready);
            for (early, expected) in [(0, 0x12), (1, 0x12), (2, playing)] {
                let mut machine = machine.clone();
                machine.run_to((ready + 32 - early) % 32);
                machine.dsp.write(register, 0x12);
                machine.run_to(ready + 1);
                assert_eq!(machine.dsp.read(register), expected, "{register:02X} {early}");
            }
        }
    }
}

#[test]
fn a_block_that_ends_without_a_loop_silences_the_voice_and_noise_too() {
    for noise in [0, 1] {
        let mut machine = Machine::new();
        machine.voice(0, 3, 0x7F);
        machine.writes(&[(0x3D, noise), (FLG, NO_ECHO_WRITE | 0x1F), (KON, 1)]);
        // The only block's samples are never heard.
        assert!(machine.samples(100).iter().all(|&sample| sample == (0, 0)));
        assert_eq!(machine.dsp.read(ENDX), 1);
    }
}

#[test]
fn a_loop_uses_the_source_and_directory_of_that_time() {
    let mut machine = Machine::new();
    machine.voice(0, 2, 0x7F);
    machine.play(1);
    let low = machine.dsp.read(9);
    machine.dsp.write(4, 0);
    machine.samples(10);
    assert_eq!(machine.dsp.read(9), low);
    machine.samples(40);
    assert_eq!((low, machine.dsp.read(9)), (0x0F, 0x6F));
}

#[test]
fn the_pitch_sets_how_fast_blocks_are_used() {
    for (pitch, samples) in [(0x1000u16, 320), (0x2000, 160), (0x0800, 640), (0x3FFF, 80)] {
        let mut machine = Machine::new();
        machine.voice(0, 2, 0x7F);
        let [high, low] = pitch.to_be_bytes();
        machine.writes(&[(2, low), (3, high | 0xC0)]);
        machine.play(1);
        let mut ends = 0;
        for _ in 0..samples {
            machine.dsp.write(ENDX, 0);
            machine.run_to(31);
            machine.run_to(5);
            ends += machine.dsp.read(ENDX);
        }
        // 10 times 32 samples, and at $3FFF the last can come one sample later.
        assert!(ends == 10 || (pitch == 0x3FFF && ends == 9), "{pitch:04X} has {ends}");
    }
}

#[test]
fn the_voice_before_modulates_the_pitch() {
    // How many times voice 1's two blocks are used in 3,200 samples.
    let ends = |source, modulation, noise| {
        let mut machine = Machine::new();
        machine.voice(0, source, 0);
        machine.voice(1, 2, 0x7F);
        machine.writes(&[(0x2D, modulation), (0x3D, noise)]);
        machine.play(3);
        let mut ends = 0;
        for _ in 0..3200 {
            machine.dsp.write(ENDX, 0);
            machine.run_to(31);
            machine.run_to(8);
            ends += u32::from(machine.dsp.read(ENDX) >> 1 & 1);
        }
        ends
    };
    assert_eq!(ends(0, 0, 0), 100);
    // A sixteenth of $3789 is $378, so the pitch is $1000 + $378 * 4 = $1DE0. That is 7648
    // of 4096, and 100 becomes 186.7.
    assert_eq!(ends(0, 2, 0), (100.0 * 7648.0 / 4096.0_f64).round() as u32);
    // The same for a voice that plays noise.
    assert_eq!(ends(0, 2, 2), ends(0, 2, 0));
    // A sixteenth of -$378A is -$379, so the pitch is $1000 - $379 * 4 = $21C, or 540.
    assert_eq!((HIGH_OUTPUT >> 4, LOW_OUTPUT >> 4), (0x378, -0x379));
    assert_eq!(ends(1, 2, 0), (100.0 * 540.0 / 4096.0_f64).round() as u32);
    // Voice 0 has no voice before it.
    assert_eq!(ends(0, 1, 0), 100);
}

#[test]
fn noise_is_a_15_bit_register_that_steps_at_its_rate() {
    let mut machine = Machine::new();
    machine.voice(1, 0, 0x7F);
    machine.writes(&[(0x3D, 2), (KON, 2)]);
    let (mut noise, mut counter) = (0x4000u16, 0u32);
    // The rate, its period and its offset. Rate 0 has no steps.
    let rates =
        [(0, 0, 0), (31, 1, 0), (30, 2, 0), (29, 3, 1040), (27, 5, 536), (20, 24, 1040), (0, 0, 0)];
    for (rate, period, offset) in rates {
        machine.dsp.write(FLG, NO_ECHO_WRITE | rate);
        for sample in 0..700 {
            // Step 29 counts, and step 30 has the noise. Voice 1 uses it in step 1, and its
            // OUTX can be read after step 6.
            machine.run_to(31);
            counter = if counter == 0 { 0x77FF } else { counter - 1 };
            if period != 0 && (counter + offset) % period == 0 {
                noise = noise >> 1 | ((noise << 14 ^ noise << 13) & 0x4000);
            }
            machine.run_to(7);
            let signed = i32::from(noise) - if noise & 0x4000 != 0 { 0x8000 } else { 0 };
            let expected = ((signed * 0x7F0) >> 11 >> 7) as u8;
            if rate != 0 || sample > 10 {
                assert_eq!(machine.dsp.read(0x19), expected, "rate {rate}, sample {sample}");
            }
        }
    }
    assert_ne!(noise, 0x4000);
}

#[test]
fn volumes_have_a_sign_and_the_mix_is_clamped_after_each_voice() {
    let high = HIGH_OUTPUT;
    let run = |voices: &[(u8, u8)], master: u8| {
        let mut machine = Machine::new();
        for (voice, &(source, volume)) in (0..).zip(voices) {
            machine.voice(voice, source, volume);
        }
        machine.writes(&[(0x0C, master), (0x1C, master.wrapping_neg())]);
        machine.play(0xFF);
        machine.sample()
    };
    let voice = |sample: i32, volume: i32| (sample * volume) >> 6;
    let one = voice(high, 0x40);
    assert_eq!(run(&[(0, 0x40)], 0x40), ((one >> 1) as i16, (-one >> 1) as i16));
    let negative = voice(high, -0x40);
    assert_eq!(run(&[(0, 0xC0)], 0x40).0, (negative >> 1) as i16);
    // Two loud voices are clamped, and a third one is taken from that.
    let loud = voice(high, 127);
    assert!(loud * 2 > 0x7FFF);
    let rest = 0x7FFF + voice(high, -128);
    assert_eq!(run(&[(0, 127), (0, 127), (0, 0x80)], 0x40).0, (rest >> 1) as i16);
    let rest = -0x8000 + voice(high, 127);
    assert_eq!(run(&[(0, 0x80), (0, 0x80), (0, 127)], 0x40).0, (rest >> 1) as i16);
    // -32,768 by -128 does not fit, and stays negative. By 127, it does.
    let lowest = run(&[(0, 0x80), (0, 0x80), (0, 0x80)], 0x80);
    assert_eq!(lowest, (-0x8000, -0x8000));
    let lowest = run(&[(0, 0x80), (0, 0x80), (0, 0x80)], 0x7F);
    assert_eq!(lowest, (-32512, 32512));
}

#[test]
fn mute_silences_the_output_and_nothing_else() {
    let mut machine = busy();
    let mut muted = machine.clone();
    muted.dsp.write(FLG, muted.dsp.read(FLG) | 0x40);
    for _ in 0..1000 {
        machine.sample();
        assert_eq!(muted.sample(), (0, 0));
    }
    assert!(machine.ram == muted.ram);
    assert_eq!(machine.dsp.read(9), muted.dsp.read(9));
}

/// Has an echo buffer of 512 entries, with nothing written to it, and no voices. The
/// volumes are such that the filter's output is halved.
fn echo() -> Machine {
    let mut machine = Machine::new();
    machine.writes(&[(0x6D, (ECHO >> 8) as u8), (0x7D, 1), (0x2C, 0x40), (0x3C, 0xC0)]);
    // The length is used when the buffer starts, and the address one sample later.
    machine.samples(3);
    machine
}

/// The entry that is read next, after a whole sample.
fn entry(samples: usize) -> usize {
    usize::from(ECHO) + (samples % 512) * 4
}

#[test]
fn each_fir_coefficient_delays_by_its_place_and_is_for_both_sides() {
    for tap in 0..8 {
        for coefficient in [0x7F, 0x40, 0x01, 0xFF, 0x80] {
            let mut machine = echo();
            // One sample for the left side, and another one for the right.
            let at = machine.ram.len() / 2 + 512 * 4 - 4;
            machine.ram[at..at + 4].copy_from_slice(&[0x21, 0x43, 0x65, 0xE7]);
            machine.dsp.write(bits(0x0F, tap), coefficient);
            let output = machine.samples(530);
            // The filter works on 15 bits, and its result has 16, where the lowest is 0.
            let expected = |sample: i32, volume: i32| {
                let product = ((sample >> 1) * i32::from(coefficient as i8)) >> 6;
                (((product & !1) * volume) >> 7) as i16
            };
            let sounding: Vec<usize> =
                (0..530).filter(|&sample| output[sample] != (0, 0)).collect();
            let first = output.len() - 530 + 508 + 7 - usize::from(tap);
            let what = format!("FIR{tap} with {coefficient:02X}");
            let found = output.iter().find(|&&sample| sample != (0, 0)).copied();
            assert_eq!(
                found,
                Some((expected(0x4321, 0x40), expected(0xE765 - 0x10000, -0x40))),
                "{what}"
            );
            assert_eq!(sounding, [first], "{what}");
        }
    }
}

#[test]
fn the_fir_sum_wraps_for_the_first_seven_and_is_clamped_for_the_last() {
    let run = |samples: i16, coefficients: [u8; 8]| {
        let mut machine = echo();
        for at in (usize::from(ECHO)..usize::from(ECHO) + 2048).step_by(2) {
            machine.ram[at..at + 2].copy_from_slice(&samples.to_le_bytes());
        }
        for (tap, coefficient) in (0..).zip(coefficients) {
            machine.dsp.write(bits(0x0F, tap), coefficient);
        }
        machine.samples(20);
        machine.sample().0
    };
    // Each is $7F00 with $7F. Two in the first seven are $FE00, which is -$200.
    let product = 0x7F00;
    assert_eq!(run(0x7FFE, [0x7F, 0, 0, 0, 0, 0, 0, 0]), 0x3F7F);
    assert_eq!(run(-0x8000, [0x7F, 0, 0, 0, 0, 0, 0, 0]), (-product / 2) as i16);
    assert_eq!(run(-0x8000, [0x7F, 0x7F, 0, 0, 0, 0, 0, 0]), 0x100);
    // With the last one, the same sum is clamped.
    assert_eq!(run(-0x8000, [0x7F, 0, 0, 0, 0, 0, 0, 0x7F]), -0x4000);
    assert_eq!(run(0x7FFE, [0, 0, 0, 0, 0, 0, 0x7F, 0x7F]), 0x3FFF);
}

#[test]
fn the_echo_is_read_and_written_in_its_steps_and_wraps_at_the_end_of_ram() {
    let mut machine = Machine::new();
    machine.voice(0, 0, 0x40);
    machine.dsp.write(1, 0xE0);
    machine.writes(&[(0x4D, 1), (0x6D, 0xFF), (0x7D, 1), (FLG, 0)]);
    machine.play(1);
    let mut addresses = Vec::new();
    for _ in 0..600 {
        for step in 0..32 {
            let ram = machine.ram.clone();
            machine.step();
            let changed: Vec<usize> = (0..RAM_SIZE).filter(|&i| machine.ram[i] != ram[i]).collect();
            match step {
                29 | 30 => addresses.extend(changed),
                _ => assert!(changed.is_empty(), "step {step}"),
            }
        }
    }
    // The buffer is from $FF00 to $06FF.
    assert!(addresses.iter().all(|&address| !(0x0700..0xFF00).contains(&address)));
    assert!(addresses.contains(&0xFFFF) && addresses.contains(&0));
    let written = |at: usize| i16::from_le_bytes([machine.ram[at], machine.ram[at + 1]]);
    assert_eq!(i32::from(written(0x400)), HIGH_OUTPUT & !1);
    // Half of it, with the other sign, is -$1BC5. Its lowest bit is dropped.
    assert_eq!(written(0x402), -0x1BC6);
}

#[test]
fn the_write_protection_is_loaded_for_each_side() {
    // Says if the left and the right side were written, when it is off only before `step`.
    let run = |step: u8| {
        let mut machine = echo();
        machine.voice(0, 0, 0x7F);
        machine.dsp.write(0x4D, 1);
        machine.play(1);
        let before = machine.ram.clone();
        machine.run_to(step);
        machine.dsp.write(FLG, 0);
        machine.step();
        machine.dsp.write(FLG, NO_ECHO_WRITE);
        machine.run_to(0);
        let changed: Vec<usize> =
            (0..RAM_SIZE).filter(|&at| machine.ram[at] != before[at]).map(|at| at % 4).collect();
        (changed.iter().any(|&at| at < 2), changed.iter().any(|&at| at >= 2))
    };
    assert_eq!(run(27), (false, false));
    assert_eq!(run(28), (true, false));
    assert_eq!(run(29), (false, true));
    assert_eq!(run(30), (false, false));
}

#[test]
fn feedback_is_added_to_the_voices_and_clamped() {
    let mut machine = echo();
    for at in (usize::from(ECHO)..usize::from(ECHO) + 2048).step_by(2) {
        machine.ram[at..at + 2].copy_from_slice(&0x6000i16.to_le_bytes());
    }
    machine.writes(&[(0x7F, 0x40), (0x0D, 0x40), (FLG, 0)]);
    machine.run_to(0);
    machine.samples(12);
    machine.run_to(0);
    // $6000 is $3000 in 15 bits. Half of it in the filter, which works with 16 bits, and half
    // of that for the feedback.
    let value = i16::from_le_bytes([machine.ram[entry(10)], machine.ram[entry(10) + 1]]);
    assert_eq!(value, 0x1800);

    let mut machine = echo();
    for at in (usize::from(ECHO)..usize::from(ECHO) + 2048).step_by(2) {
        machine.ram[at..at + 2].copy_from_slice(&0x7FFEi16.to_le_bytes());
    }
    machine.voice(0, 0, 0x7F);
    machine.writes(&[(0x4D, 1), (0x7F, 0x7F), (0x0D, 0x7F)]);
    machine.play(1);
    machine.dsp.write(FLG, 0);
    machine.samples(3);
    let written = machine.ram[usize::from(ECHO)..][..2048].chunks(2);
    assert!(written.clone().any(|bytes| bytes == [0xFE, 0x7F]));
    assert!(written.clone().all(|bytes| bytes[0] & 1 == 0));
}

#[test]
fn a_new_echo_length_is_used_when_the_buffer_starts_again() {
    // Says how many samples it takes until the same entry is written again.
    let mut machine = echo();
    machine.voice(0, 0, 0x7F);
    machine.writes(&[(0x4D, 1), (FLG, 0)]);
    machine.play(1);
    let length = |machine: &mut Machine| {
        let first = usize::from(ECHO);
        let mut counts = Vec::new();
        let mut samples = 0;
        while counts.len() < 3 {
            machine.ram[first] = 1;
            machine.run_to(31);
            machine.run_to(0);
            samples += 1;
            if machine.ram[first] != 1 {
                counts.push(samples);
                samples = 0;
            }
        }
        counts[1..].to_vec()
    };
    assert_eq!(length(&mut machine), [512, 512]);
    // Just after the start of the buffer, the old length stays for this time.
    machine.dsp.write(0x7D, 0xF2);
    let first = usize::from(ECHO);
    let mut counts = Vec::new();
    let mut samples = 0;
    while counts.len() < 3 {
        machine.ram[first] = 1;
        machine.run_to(31);
        machine.run_to(0);
        samples += 1;
        if machine.ram[first] != 1 {
            counts.push(samples);
            samples = 0;
        }
    }
    assert_eq!(counts, [512, 1024, 1024]);
    // Length 0 is one entry.
    machine.dsp.write(0x7D, 0);
    assert_eq!(length(&mut machine), [1, 1]);
}

#[test]
fn a_new_echo_address_is_used_for_the_sample_after_the_one_that_loads_it() {
    let mut machine = echo();
    machine.voice(0, 0, 0x7F);
    machine.writes(&[(0x4D, 1), (FLG, 0)]);
    machine.play(1);
    machine.run_to(29);
    machine.dsp.write(0x6D, 0xA0);
    let count = |machine: &Machine| machine.ram[0xA000..0xA800].iter().filter(|&&b| b != 0).count();
    machine.run_to(0);
    assert_eq!(count(&machine), 0);
    machine.run_to(31);
    assert_ne!(count(&machine), 0);
}
