//! The sound side: the sound processor, its memory, timers and ports, and the S-DSP.
//!
//! **It only runs when something could tell.** The main processor brings it up to its own time before
//! it uses a port, and at the end of a frame ([`Sound::catch_up`]). It never runs past that time,
//! as the sound processor can stop after any cycle.
//!
//! The documents are the SNESdev Wiki's "S-SMP" (<https://snes.nesdev.org/wiki/S-SMP>) and "Timing",
//! and "SNES APU Memory and I/O Map" and "SNES APU SPC700 I/O Ports" in fullsnes
//! (<https://problemkaputt.de/fullsnes.htm>). What is not there, or a guess:
//!
//! - **The clock is 1.024 MHz,** which is what its crystal says. Consoles that people measured
//!   are up to about 0.5% faster, and no two are the same. A fixed ratio to the main clock keeps
//!   the console deterministic. This one is a choice.
//! - A port that is read and written at the same time gives one of the two values, and not both
//!   with OR.
//! - TEST's waits, and what it does to reading memory, are missing. Only whether memory can be
//!   written and the timers run is there. The S-DSP can always write.
//! - What memory has when the console is turned on is one pattern that was seen: 32 bytes of 0 and 32 of
//!   $FF, again and again. Other chips have others.

mod timer;

use forge_state::{StateIo, Stateful, state_struct};
use snes_dsp::{Dsp, RAM_SIZE};
use snes_spc700::{Bus, Spc700};

use crate::boot;
use crate::cartridge::Video;
use timer::Timer;

/// Room for 2,048 samples, left and right. A frame has at most about 650.
const SAMPLES: usize = 2 * 2048;

/// TEST when the console is turned on: memory can be written, and the timers run.
const TEST: u8 = 0x0A;

/// The sound processor's cycles for each master clock, as a fraction. The main clock is 945/44 MHz
/// with NTSC, and 21.28137 MHz with PAL ("Timing").
const fn ratio(video: Video) -> (u64, u64) {
    match video {
        // 1,024,000 * 44 / 945,000,000
        Video::Ntsc => (5_632, 118_125),
        // 1,024,000 / 21,281,370
        Video::Pal => (102_400, 2_128_137),
    }
}

/// All of the sound side.
#[derive(Clone, Debug)]
pub struct Sound {
    cpu: Spc700,
    rest: Rest,
    ratio: (u64, u64),
    /// The master clock that it was last brought up to.
    clock: u64,
    /// What is left of a cycle, in parts of the ratio.
    part: u64,
}

/// See [`Sound::ports`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ports {
    /// What the main processor wrote.
    pub to_sound: [u8; 4],
    /// What the sound processor wrote.
    pub to_main: [u8; 4],
    /// Where the sound processor is.
    pub pc: u16,
    /// Whether the boot program is shown.
    pub boot: bool,
    /// Whether the sound processor has stopped itself.
    pub halted: bool,
}

/// What the sound processor is connected to.
#[derive(Clone, Debug)]
struct Rest {
    ram: Box<[u8; RAM_SIZE]>,
    dsp: Dsp,
    /// The cycles since the console was turned on.
    now: u64,
    timers: [Timer; 3],
    /// What each side wrote for the other one.
    to_sound: [u8; 4],
    to_main: [u8; 4],
    dsp_address: u8,
    test: u8,
    /// Whether our boot program is at $FFC0.
    boot: bool,
    samples: Vec<i16>,
}
state_struct!(Rest {
    ram,
    dsp,
    now,
    timers,
    to_sound,
    to_main,
    dsp_address,
    test,
    boot,
} skip { samples });

impl Stateful for Sound {
    /// All of it but for the samples, and for which console it is, which has to be the same. It is
    /// a section of its own. After it has failed, another state has to be loaded.
    ///
    /// Saving first brings the timers up to date. [`Sound::catch_up`] comes before it, and
    /// [`Sound::is_at`] after loading.
    fn state(&mut self, io: &mut StateIo) {
        if !io.loading() {
            let Rest { timers, now, .. } = &mut self.rest;
            timers.iter_mut().for_each(|timer| timer.catch_up(*now));
        }
        io.section(*b"SND ", 1, |io, _| {
            let Self { cpu, rest, ratio: _, clock, part } = self;
            cpu.state(io);
            rest.state(io);
            clock.state(io);
            part.state(io);
            if io.loading() {
                rest.samples.clear();
                if !rest.timers.iter().all(|timer| timer.is_sane(rest.now)) {
                    io.fail("a timer of the sound side has values that it cannot have");
                }
            }
        });
    }
}

impl Sound {
    /// Whether it was brought up to this master clock, and has done as many cycles as there are until
    /// then. This is for one that was loaded.
    #[must_use]
    pub fn is_at(&self, clock: u64) -> bool {
        let (cycles, clocks) = self.ratio;
        let parts = u128::from(self.rest.now) * u128::from(clocks) + u128::from(self.part);
        self.clock == clock && self.part < clocks && parts == u128::from(clock) * u128::from(cycles)
    }

    /// The sound side as it is turned on, at master clock 0.
    #[must_use]
    pub fn new(video: Video) -> Self {
        let mut ram = Box::new([0; RAM_SIZE]);
        for (at, byte) in ram.iter_mut().enumerate() {
            *byte = if at & 0x20 == 0 { 0 } else { 0xFF };
        }
        let rest = Rest {
            ram,
            dsp: Dsp::new(),
            now: 0,
            timers: [Timer::new(7), Timer::new(7), Timer::new(4)],
            to_sound: [0; 4],
            to_main: [0; 4],
            dsp_address: 0xFF,
            test: TEST,
            boot: true,
            samples: Vec::with_capacity(SAMPLES),
        };
        let cpu = Spc700::new(boot_vector());
        Self { cpu, rest, ratio: ratio(video), clock: 0, part: 0 }
    }

    /// The reset button. Memory stays as it is, and the dividers of the timers go on.
    pub fn reset(&mut self, clock: u64) {
        self.catch_up(clock);
        let rest = &mut self.rest;
        rest.dsp.reset();
        (rest.to_sound, rest.to_main) = ([0; 4], [0; 4]);
        (rest.test, rest.boot) = (TEST, true);
        for timer in &mut rest.timers {
            timer.set_on(false, rest.now);
            timer.set_running(true, rest.now);
        }
        self.cpu.reset(boot_vector());
    }

    /// Runs up to a master clock, which is not before the last one.
    pub fn catch_up(&mut self, clock: u64) {
        let (cycles, clocks) = self.ratio;
        self.part += (clock - self.clock) * cycles;
        self.clock = clock;
        for _ in 0..self.part / clocks {
            self.cycle();
        }
        self.part %= clocks;
    }

    #[inline]
    fn cycle(&mut self) {
        // While it runs, `now` is how many cycles came before this one. So the timers tick in the
        // same cycles as the S-DSP's steps that they belong to (snes-dsp, "Power-on and reset").
        let rest = &mut self.rest;
        // It uses the memory first in each cycle.
        if let Some((left, right)) = rest.dsp.step(&mut rest.ram)
            && rest.samples.len() < SAMPLES
        {
            rest.samples.extend([left, right]);
        }
        self.cpu.cycle(rest);
        self.rest.now += 1;
    }

    /// The main processor reads one of the four ports.
    pub fn read_port(&mut self, port: u32, clock: u64) -> u8 {
        self.catch_up(clock);
        self.rest.to_main[port as usize & 3]
    }

    /// The main processor writes one.
    pub fn write_port(&mut self, port: u32, value: u8, clock: u64) {
        self.catch_up(clock);
        self.rest.to_sound[port as usize & 3] = value;
    }

    /// What each side wrote for the other, and where the sound processor is: for tests and
    /// tools.
    #[must_use]
    pub fn ports(&self) -> Ports {
        let Rest { to_sound, to_main, boot, .. } = self.rest;
        Ports { to_sound, to_main, pc: self.cpu.pc, boot, halted: self.cpu.is_halted() }
    }

    /// Puts a program into memory and starts it.
    #[cfg(test)]
    pub(crate) fn start(&mut self, program: &[u8], at: u16) {
        self.rest.ram[usize::from(at)..][..program.len()].copy_from_slice(program);
        self.rest.boot = false;
        self.cpu.reset(at);
    }

    /// What was made since [`Sound::clear_samples`], left and right in turn.
    #[must_use]
    pub fn samples(&self) -> &[i16] {
        &self.rest.samples
    }

    /// Forgets these. If nobody does for longer than a frame, later ones are left out.
    pub fn clear_samples(&mut self) {
        self.rest.samples.clear();
    }
}

fn boot_vector() -> u16 {
    u16::from_le_bytes([boot::PROGRAM[0x3E], boot::PROGRAM[0x3F]])
}

impl Rest {
    fn read_register(&mut self, address: u16) -> u8 {
        match address {
            0xF2 => self.dsp_address,
            0xF3 => self.dsp.read(self.dsp_address),
            0xF4..=0xF7 => self.to_sound[usize::from(address - 0xF4)],
            // They act as memory.
            0xF8 | 0xF9 => self.ram[usize::from(address)],
            0xFD..=0xFF => self.timers[usize::from(address - 0xFD)].read(self.now),
            // The others can only be written.
            _ => 0,
        }
    }

    fn write_register(&mut self, address: u16, value: u8) {
        let now = self.now;
        match address {
            0xF0 => {
                self.test = value;
                let running = value & 0x09 == 0x08;
                self.timers.iter_mut().for_each(|timer| timer.set_running(running, now));
            }
            0xF1 => {
                for (bit, timer) in self.timers.iter_mut().enumerate() {
                    timer.set_on(value & 1 << bit != 0, now);
                }
                if value & 0x10 != 0 {
                    self.to_sound[..2].fill(0);
                }
                if value & 0x20 != 0 {
                    self.to_sound[2..].fill(0);
                }
                self.boot = value & 0x80 != 0;
            }
            0xF2 => self.dsp_address = value,
            0xF3 => self.dsp.write(self.dsp_address, value),
            0xF4..=0xF7 => self.to_main[usize::from(address - 0xF4)] = value,
            0xFA..=0xFC => self.timers[usize::from(address - 0xFA)].set_target(value, now),
            _ => {}
        }
    }
}

impl Bus for Rest {
    #[inline]
    fn read(&mut self, address: u16) -> u8 {
        match address {
            0xF0..=0xFF => self.read_register(address),
            0xFFC0.. if self.boot => boot::PROGRAM[usize::from(address - 0xFFC0)],
            _ => self.ram[usize::from(address)],
        }
    }

    #[inline]
    fn write(&mut self, address: u16, value: u8) {
        // Writes to the ports and behind the boot program go to the memory too.
        if self.test & 0x02 != 0 {
            self.ram[usize::from(address)] = value;
        }
        if let 0xF0..=0xFF = address {
            self.write_register(address, value);
        }
    }

    #[inline]
    fn idle(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The main processor's side: each use of a port takes some clocks.
    struct Main {
        sound: Sound,
        clock: u64,
    }

    impl Main {
        fn new(video: Video) -> Self {
            Self { sound: Sound::new(video), clock: 0 }
        }

        fn read(&mut self, port: u32) -> u8 {
            self.clock += 30;
            self.sound.read_port(port, self.clock)
        }

        fn write(&mut self, port: u32, value: u8) {
            self.clock += 30;
            self.sound.write_port(port, value, self.clock);
        }

        fn wait(&mut self, port: u32, value: u8) {
            let end = self.clock + 1_000_000;
            while self.read(port) != value {
                assert!(self.clock < end, "port {port} is not {value:02X}");
            }
        }

        /// Sends a program by the protocol, and starts it.
        fn start(&mut self, program: &[u8], at: u16) {
            self.wait(0, 0xAA);
            self.wait(1, 0xBB);
            let [low, high] = at.to_le_bytes();
            self.write(2, low);
            self.write(3, high);
            self.write(1, 1);
            self.write(0, 0xCC);
            self.wait(0, 0xCC);
            for (n, &byte) in program.iter().enumerate() {
                self.write(1, byte);
                self.write(0, n as u8);
                self.wait(0, n as u8);
            }
            self.write(2, low);
            self.write(3, high);
            self.write(1, 0);
            let signal = match (program.len() as u8).wrapping_add(1) {
                0 => 1,
                signal => signal,
            };
            self.write(0, signal);
            self.wait(0, signal);
        }
    }

    #[test]
    fn a_second_has_32000_samples_and_1024000_cycles() {
        for (video, clocks) in [(Video::Ntsc, 945_000_000 / 44), (Video::Pal, 21_281_370)] {
            let mut sound = Sound::new(video);
            let mut samples = 0;
            for frame in 1..=60 {
                sound.catch_up(clocks * frame / 60);
                samples += sound.samples().len() / 2;
                sound.clear_samples();
            }
            assert!(sound.rest.now.abs_diff(1_024_000) <= 1, "{}", sound.rest.now);
            assert!(samples.abs_diff(32_000) <= 1, "{samples}");
        }
    }

    #[test]
    fn a_program_is_sent_started_and_answers() {
        let mut main = Main::new(Video::Ntsc);
        // It adds 1 to what is in port 2, and shows the sum in port 3.
        let program = [
            0xE4, 0xF6, // mov a, $f6
            0xBC, //       inc a
            0xC4, 0xF7, // mov $f7, a
            0x2F, 0xF9, // bra the start
        ];
        main.start(&program, 0x0200);
        assert_eq!(&main.sound.rest.ram[0x200..0x207], &program);
        for value in [0x00, 0x41, 0xFF] {
            main.write(2, value);
            main.wait(3, value.wrapping_add(1));
        }
    }

    #[test]
    fn catching_up_late_is_the_same_as_for_each_clock() {
        // It turns on all timers, adds up what they count, and shows that in port 3. It also
        // plays with the S-DSP: noise on voice 0, with echo.
        let program = [
            0x8F, 0x03, 0xFA, 0x8F, 0x05, 0xFB, 0x8F, 0x02, 0xFC, 0x8F, 0x07, 0xF1, // timers
            0x8F, 0x6C, 0xF2, 0x8F, 0x1F, 0xF3, 0x8F, 0x3D, 0xF2, 0x8F, 0x01,
            0xF3, // FLG, NON
            0x8F, 0x07, 0xF2, 0x8F, 0x7F, 0xF3, 0x8F, 0x00, 0xF2, 0x8F, 0x7F,
            0xF3, // GAIN, VOL
            0x8F, 0x0C, 0xF2, 0x8F, 0x7F, 0xF3, 0x8F, 0x4C, 0xF2, 0x8F, 0x01,
            0xF3, // MVOL, KON
            0x60, 0x84, 0xFD, 0x60, 0x84, 0xFE, 0x60, 0x84, 0xFF, // clrc, adc a, each output
            0x60, 0x84, 0xF6, 0xC4, 0xF7, // and what is in port 2; mov $f7, a
            0xC5, 0x00, 0x30, 0x2F, 0xED, // mov !$3000, a; bra to the first clrc
        ];
        let mut often = Main::new(Video::Pal);
        often.start(&program, 0x0200);
        let mut late = Main { sound: often.sound.clone(), clock: often.clock };
        let mut sounds = [false; 2];
        for step in 0..400u32 {
            let clocks = u64::from(step.wrapping_mul(2_654_435_761) >> 18);
            for _ in 0..clocks {
                often.clock += 1;
                often.sound.catch_up(often.clock);
            }
            late.clock += clocks;
            for main in [&mut often, &mut late] {
                if step % 3 == 0 {
                    main.write(2, step as u8);
                }
            }
            assert_eq!(often.read(3), late.read(3), "{step}");
            assert_eq!(often.sound.samples(), late.sound.samples(), "{step}");
            sounds[usize::from(often.sound.samples().iter().any(|&sample| sample != 0))] = true;
            often.sound.clear_samples();
            late.sound.clear_samples();
        }
        assert_eq!(often.sound.cpu, late.sound.cpu);
        assert_eq!(often.sound.rest.ram, late.sound.rest.ram);
        assert_eq!(often.sound.rest.dsp, late.sound.rest.dsp);
        assert_eq!(often.sound.rest.now, late.sound.rest.now);
        assert!(sounds[1], "the voice is not heard, so this tests less than it says");
    }

    #[test]
    fn the_boot_program_hides_memory_that_can_still_be_written() {
        let mut rest = Sound::new(Video::Ntsc).rest;
        rest.write(0xFFC0, 0x42);
        assert_eq!(rest.read(0xFFC0), boot::PROGRAM[0]);
        rest.write(0xF1, 0x00);
        assert_eq!(rest.read(0xFFC0), 0x42);
        rest.write(0xF1, 0x80);
        assert_eq!(rest.read(0xFFC0), boot::PROGRAM[0]);
    }

    /// Reads a timer's output one cycle later each time, and gives the S-DSP's step of the cycles in
    /// which it is the first one that is not 0.
    fn first_tick(timer: usize, cycles: u32) -> Option<(u32, u8)> {
        (0..cycles).find_map(|wait| {
            let mut sound = Sound::new(Video::Ntsc);
            sound.rest.boot = false;
            sound.rest.timers[timer].set_target(1, 0);
            sound.rest.timers[timer].set_on(true, 0);
            // bra to itself, and mov a, $fd + timer, whose third cycle reads it
            sound.rest.ram[0x300..0x302].copy_from_slice(&[0x2F, 0xFE]);
            sound.rest.ram[0x200..0x202].copy_from_slice(&[0xE4, 0xFD + timer as u8]);
            sound.cpu = Spc700::new(0x300);
            (0..wait).for_each(|_| sound.cycle());
            sound.cpu = Spc700::new(0x200);
            sound.cycle();
            sound.cycle();
            let step = sound.rest.dsp.next_step();
            sound.cycle();
            (sound.cpu.a != 0).then_some((wait + 2, step))
        })
    }

    /// The S-DSP's steps and the timers have the same start: timer 2 ticks in steps 0 and 16, and the
    /// others in step 0 of every fourth sample (anomie's S-DSP document).
    #[test]
    fn the_timers_tick_in_the_documented_steps_of_the_dsp() {
        assert_eq!(first_tick(2, 100), Some((16, 16)));
        assert_eq!(first_tick(0, 300), Some((128, 0)));
        assert_eq!(first_tick(1, 300), Some((128, 0)));
    }

    #[test]
    fn control_clears_the_ports_in_pairs_and_test_protects_memory() {
        let mut rest = Sound::new(Video::Ntsc).rest;
        rest.to_sound = [1, 2, 3, 4];
        rest.write(0xF1, 0x10);
        assert_eq!(rest.to_sound, [0, 0, 3, 4]);
        rest.write(0xF1, 0x20);
        assert_eq!(rest.to_sound, [0; 4]);
        rest.write(0x1234, 1);
        rest.write(0xF0, 0x08);
        rest.write(0x1234, 2);
        assert_eq!(rest.read(0x1234), 1);
        // What can only be written reads as 0, and the ports are apart for each side.
        assert_eq!([0xF0, 0xF1, 0xFA, 0xFC].map(|at| rest.read(at)), [0; 4]);
        rest.write(0xF4, 9);
        assert_eq!((rest.read(0xF4), rest.to_main[0]), (0, 9));
    }

    #[test]
    fn a_reset_starts_the_boot_program_again_and_keeps_memory() {
        let mut main = Main::new(Video::Ntsc);
        main.start(&[0x2F, 0xFE], 0x0200);
        main.sound.reset(main.clock);
        assert_eq!(main.sound.rest.ram[0x200], 0x2F);
        main.start(&[0xFC, 0x2F, 0xFD], 0x0300);
        assert_eq!(&main.sound.rest.ram[0x300..0x303], &[0xFC, 0x2F, 0xFD]);
    }
}
