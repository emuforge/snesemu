//! The sound side: the sound processor, its memory, timers and ports, and the S-DSP.
//!
//! **It only runs when something could tell.** The main processor brings it up to its own time before
//! it uses a port, and at the end of a frame ([`Sound::catch_up`]). It never runs past that time,
//! as the sound processor can stop after any cycle. Within that:
//!
//! - **The sound processor does whole instructions** while there is time for the longest one.
//! - **The S-DSP is behind it,** and catches up before something could tell ([`late`]).
//! - **Waits are passed** ([`wait`]).
//!
//! [`Sound::set_exact`] does none of these.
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

mod late;
mod timer;
mod wait;

use forge_state::{StateIo, Stateful, state_struct};
use snes_dsp::{Dsp, RAM_SIZE};
use snes_spc700::{Bus, Spc700};

use crate::boot;
use crate::cartridge::Video;
use late::Late;
use timer::Timer;
use wait::Wait;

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
    /// A switch: see [`Sound::set_exact`].
    exact: bool,
    /// Optional scaled `(cycles, clocks)` ratio while scanline overclock is active so SPC700
    /// pitch and tempo remain at 100% real time. Not saved.
    overclock_ratio: Option<(u64, u64)>,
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
    /// The cycles since the console was turned on. During one, it is how many came before it. So the
    /// timers tick in the same cycles as the S-DSP's steps that they belong to (snes-dsp, "Power-on
    /// and reset").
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
    /// How far the S-DSP is behind. It is not behind when a state is saved.
    late: Late,
    /// Non-zero for pages where reads need the slow path (echo writes or active boot ROM).
    read_flags: [u8; 256],
    /// Non-zero for pages where writes need the slow path (S-DSP reads/writes or protected RAM).
    write_flags: [u8; 256],
    /// Whether anything changed, or could, since a [`Wait`] last looked, and the timers that were
    /// read and had nothing (bits).
    changed: bool,
    timers_read: u8,
    /// How many cycles of waits were passed, for tests.
    passed: u64,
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
} skip { samples, late, read_flags, write_flags, changed, timers_read, passed });

impl Stateful for Sound {
    /// All of it but for the samples, and for which console it is, which has to be the same. It is
    /// a section of its own. After it has failed, another state has to be loaded.
    ///
    /// Saving first brings the timers up to date. [`Sound::catch_up`] comes before it, and
    /// [`Sound::is_at`] after loading.
    fn state(&mut self, io: &mut StateIo) {
        if !io.loading() {
            let Rest { timers, now, late, .. } = &mut self.rest;
            debug_assert!(late.is_at(*now), "the S-DSP is behind");
            timers.iter_mut().for_each(|timer| timer.catch_up(*now));
        }
        io.section(*b"SND ", 1, |io, _| {
            let Self { cpu, rest, ratio: _, clock, part, exact: _, overclock_ratio: _ } = self;
            cpu.state(io);
            rest.state(io);
            clock.state(io);
            part.state(io);
            if io.loading() {
                rest.samples.clear();
                rest.late = Late::at(rest.now);
                rest.sync_flags();
                rest.changed = true;
                rest.timers_read = 0;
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
            late: Late::at(0),
            read_flags: [1; 256],
            write_flags: [1; 256],
            changed: false,
            timers_read: 0,
            passed: 0,
        };
        let cpu = Spc700::new(boot_vector());
        Self {
            cpu,
            rest,
            ratio: ratio(video),
            clock: 0,
            part: 0,
            exact: false,
            overclock_ratio: None,
        }
    }

    /// The reset button. Memory stays as it is, and the dividers of the timers go on.
    pub fn reset(&mut self, clock: u64) {
        self.catch_up(clock);
        let rest = &mut self.rest;
        rest.dsp.reset();
        rest.late = Late::at(rest.now);
        (rest.to_sound, rest.to_main) = ([0; 4], [0; 4]);
        (rest.test, rest.boot) = (TEST, true);
        rest.sync_flags();
        rest.changed = true;
        rest.timers_read = 0;
        for timer in &mut rest.timers {
            timer.set_on(false, rest.now);
            timer.set_running(true, rest.now);
        }
        self.cpu.reset(boot_vector());
    }

    /// For tests and tools: the sound processor and the S-DSP go in step, one cycle at a time, and no
    /// wait is passed. The result is the same.
    pub fn set_exact(&mut self, on: bool) {
        self.exact = on;
    }

    /// Scales the SPC700 clock ratio during extra VBlank scanline overclocking so audio keeps
    /// normal 100% pitch, tempo, and 32 kHz sample count per frame (`extra_lines == 0` restores
    /// stock hardware timing).
    pub fn set_overclock_scanlines(&mut self, base_lines: u64, extra_lines: u64) {
        if extra_lines == 0 {
            self.overclock_ratio = None;
            self.part %= self.ratio.1;
        } else {
            let (cycles, clocks) = self.ratio;
            let new_clocks = clocks * (base_lines + extra_lines);
            self.overclock_ratio = Some((cycles * base_lines, new_clocks));
            self.part %= new_clocks;
        }
    }

    /// Runs up to a master clock, which is not before the last one, with all that it made.
    pub fn catch_up(&mut self, clock: u64) {
        self.run_to(clock);
        self.rest.finish();
    }

    /// Runs up to a master clock, as far as the main processor can see it: the S-DSP can be behind.
    fn run_to(&mut self, clock: u64) {
        let count = if let Some((cycles, clocks)) = self.overclock_ratio {
            let total = u128::from(self.part) + u128::from(clock - self.clock) * u128::from(cycles);
            self.clock = clock;
            self.part = (total % u128::from(clocks)) as u64;
            (total / u128::from(clocks)) as u64
        } else {
            let (cycles, clocks) = self.ratio;
            self.part += (clock - self.clock) * cycles;
            self.clock = clock;
            let count = self.part / clocks;
            self.part %= clocks;
            count
        };
        if self.exact {
            (0..count).for_each(|_| self.exact_cycle());
        } else {
            self.run(count);
        }
    }

    /// Runs that many cycles. The main processor changes nothing while they run.
    fn run(&mut self, cycles: u64) {
        let Self { cpu, rest, .. } = self;
        let mut wait = Wait::new();
        let end = rest.now + cycles;
        while rest.now < end && !cpu.at_instruction_start() {
            rest.look_ahead(1);
            cpu.cycle(rest);
        }
        let most = u64::from(Spc700::MOST_CYCLES);
        while rest.now + most <= end && cpu.at_instruction_start() {
            rest.look_ahead(most);
            let pc = cpu.pc;
            cpu.instruction(rest);
            // Every loop goes back somewhere.
            if cpu.pc <= pc {
                wait.look(cpu, rest, end);
            }
        }
        // Short tails can still run whole instructions when the next opcode fits.
        while rest.now < end && cpu.at_instruction_start() {
            rest.look_ahead(1);
            let pc = cpu.pc;
            if rest.read_flags[(pc >> 8) as usize] != 0 || (pc & 0xFFF0) == 0x00F0 {
                break;
            }
            let bound = u64::from(Spc700::max_cycles(rest.ram[usize::from(pc)]));
            if rest.now + bound > end {
                break;
            }
            rest.look_ahead(bound);
            cpu.instruction(rest);
            if cpu.pc <= pc {
                wait.look(cpu, rest, end);
            }
        }
        while rest.now < end {
            rest.look_ahead(1);
            cpu.cycle(rest);
        }
    }

    /// One cycle, with the S-DSP in step.
    fn exact_cycle(&mut self) {
        // It uses the memory first in each cycle.
        self.rest.finish();
        self.rest.catch_up_to(self.rest.now + 1);
        self.cpu.cycle(&mut self.rest);
    }

    /// The main processor reads one of the four ports.
    pub fn read_port(&mut self, port: u32, clock: u64) -> u8 {
        self.run_to(clock);
        self.rest.to_main[port as usize & 3]
    }

    /// The main processor writes one.
    pub fn write_port(&mut self, port: u32, value: u8, clock: u64) {
        self.run_to(clock);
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
        self.rest.sync_flags();
        self.cpu.reset(at);
    }

    /// Sets the S-DSP voice sample interpolation mode (defaults to hardware Gaussian).
    pub fn set_interpolation(&mut self, mode: snes_dsp::Interpolation) {
        self.rest.dsp.set_interpolation(mode);
    }

    /// What was made since [`Sound::clear_samples`], left and right in turn. It is all there after
    /// [`Sound::catch_up`].
    #[must_use]
    pub fn samples(&self) -> &[i16] {
        &self.rest.samples
    }

    /// Mutable access to the current frame's interleaved L/R audio buffer (for expansion audio mixing).
    pub fn samples_mut(&mut self) -> &mut [i16] {
        &mut self.rest.samples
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
    #[inline(never)]
    fn read_register(&mut self, address: u16) -> u8 {
        match address {
            0xF2 => self.dsp_address,
            0xF3 => {
                if Dsp::is_status(self.dsp_address) {
                    self.catch_up_to(self.now + 1);
                    self.changed = true;
                }
                self.dsp.read(self.dsp_address)
            }
            0xF4..=0xF7 => self.to_sound[usize::from(address - 0xF4)],
            // They act as memory.
            0xF8 | 0xF9 => self.ram[usize::from(address)],
            0xFD..=0xFF => {
                let timer = address - 0xFD;
                let value = self.timers[usize::from(timer)].read(self.now);
                // Reading clears it.
                self.changed |= value != 0;
                self.timers_read |= 1 << timer;
                value
            }
            // The others can only be written.
            _ => 0,
        }
    }

    #[inline(never)]
    fn write_register(&mut self, address: u16, value: u8) {
        let now = self.now;
        self.changed |= match address {
            0xF2 => self.dsp_address != value,
            0xF3 => self.dsp.write_matters(self.dsp_address, value),
            0xF4..=0xF7 => self.to_main[usize::from(address - 0xF4)] != value,
            // They act as memory.
            0xF8 | 0xF9 => false,
            _ => true,
        };
        match address {
            0xF0 => {
                let before = self.test & 0x02;
                self.test = value;
                if value & 0x02 != before {
                    self.sync_write_flags();
                }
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
                let boot = value & 0x80 != 0;
                if self.boot != boot {
                    self.boot = boot;
                    self.sync_read_flags();
                }
            }
            0xF2 => self.dsp_address = value,
            0xF3 if self.dsp.write_matters(self.dsp_address, value) => {
                self.catch_up_to(now + 1);
                self.dsp.write(self.dsp_address, value);
                if Dsp::decides_access(self.dsp_address) {
                    self.late.forget();
                    self.sync_flags();
                }
            }
            0xF4..=0xF7 => self.to_main[usize::from(address - 0xF4)] = value,
            0xFA..=0xFC => self.timers[usize::from(address - 0xFA)].set_target(value, now),
            _ => {}
        }
    }

    #[inline(never)]
    fn read_slow(&mut self, address: u16) -> u8 {
        if self.late.is_written(address) {
            self.before_read(address);
        }
        let value = match address {
            0xF0..=0xFF => self.read_register(address),
            0xFFC0.. if self.boot => boot::PROGRAM[usize::from(address - 0xFFC0)],
            _ => self.ram[usize::from(address)],
        };
        self.now += 1;
        value
    }

    #[inline(never)]
    fn write_slow(&mut self, address: u16, value: u8) {
        // Writes to the ports and behind the boot program go to the memory too.
        if self.test & 0x02 != 0 {
            if self.late.is_used(address) {
                self.before_write(address, value);
            }
            let byte = &mut self.ram[usize::from(address)];
            self.changed |= *byte != value;
            *byte = value;
        }
        if let 0xF0..=0xFF = address {
            self.write_register(address, value);
        }
        self.now += 1;
    }
}

/// Each call is one cycle.
impl Bus for Rest {
    #[inline(always)]
    fn read(&mut self, address: u16) -> u8 {
        if self.read_flags[(address >> 8) as usize] == 0 && (address & 0xFFF0) != 0x00F0 {
            let value = self.ram[usize::from(address)];
            self.now += 1;
            return value;
        }
        self.read_slow(address)
    }

    #[inline(always)]
    fn write(&mut self, address: u16, value: u8) {
        if self.write_flags[(address >> 8) as usize] == 0 && (address & 0xFFF0) != 0x00F0 {
            let byte = &mut self.ram[usize::from(address)];
            self.changed |= *byte != value;
            *byte = value;
            self.now += 1;
            return;
        }
        self.write_slow(address, value);
    }

    #[inline(always)]
    fn idle(&mut self) {
        self.now += 1;
    }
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
            // The S-DSP is only behind until the sound is used.
            for main in [&mut often, &mut late] {
                main.sound.catch_up(main.clock);
            }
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

    fn random(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    /// A program that does what music programs do, again and again, from $0400 on. It waits for
    /// timers and for port 0, plays, uses the echo's memory, and changes itself.
    fn music(seed: &mut u64) -> Vec<u8> {
        let mut program = vec![0x8F, 0x03, 0xFA, 0x8F, 0x20, 0xFB, 0x8F, 0x09, 0xFC];
        program.extend([0x8F, 0x07, 0xF1]); // all timers are on
        program.extend([0x8F, 0x6C, 0xF2, 0x8F, (random(seed) as u8) & 0x3F, 0xF3]); // FLG
        // The directory is at $3000, and the blocks are somewhere after it.
        program.extend([0x8F, 0x5D, 0xF2, 0x8F, 0x30, 0xF3]);
        let start = 0x0400 + program.len() as u16;
        for _ in 0..4 + random(seed) % 12 {
            let [a, b, c, d, ..] = random(seed).to_le_bytes();
            let timer = 0xFD + a % 3;
            match random(seed) % 14 {
                // A wait for a timer: mov y, timer; beq back
                0 | 1 => program.extend([0xEB, timer, 0xF0, 0xFC]),
                // The same, and it writes the same value each time, or calls something.
                2 => program.extend([0x8F, b, 0x20, 0xE4, timer, 0xF0, 0xF9]),
                3 => program.extend([0x3F, 0x00, 0x03, 0xE4, timer, 0xF0, 0xF9]),
                // A wait for another value in port 0, which is also shown in port 1
                4 => program.extend([0xE4, 0xF4, 0xC4, 0xF5, 0x64, 0x22, 0xF0, 0xF8, 0xC4, 0x22]),
                // Registers of the S-DSP: any, and those that decide what it reads
                5 | 6 => program.extend([0x8F, a & 0x7F, 0xF2, 0x8F, b, 0xF3]),
                7 => {
                    let register =
                        [0x04, 0x13, 0x22, 0x33, 0x4C, 0x4C, 0x6D, 0x7D][usize::from(a % 8)];
                    let value = if register == 0x7D { b & 1 } else { b };
                    program.extend([0x8F, register, 0xF2, 0x8F, value, 0xF3]);
                }
                // A read of one, which goes to port 2
                8 => program.extend([0x8F, [0x7C, 0x08, 0x19, a][usize::from(b % 4)], 0xF2]),
                9 => program.extend([0xE4, 0xF3, 0xC4, 0xF6]),
                // Memory that the chip may use is added to, written and read
                10 => program.extend([0x60, 0x85, a, b, 0xC5, a, if b < 0x10 { 0x30 } else { b }]),
                // A count: mov x, #a; dec x; bne back
                11 => program.extend([0xCD, a, 0x1D, 0xD0, 0xFD]),
                // It changes the number of the next instruction: inc !here; mov $24, #n
                12 => {
                    let [low, high] = (0x0404 + program.len() as u16).to_le_bytes();
                    program.extend([0xAC, low, high, 0x8F, c, 0x24]);
                }
                // A timer is set up again, and a division
                _ => program.extend([0x8F, d, 0xFA + a % 3, 0xCD, 0x07, 0x9E]),
            }
        }
        let [low, high] = start.to_le_bytes();
        program.extend([0x5F, low, high]);
        program
    }

    #[test]
    fn being_behind_whole_instructions_and_passed_waits_are_the_same_as_each_cycle() {
        let mut seed = 0x0123_4567_89AB_CDEF;
        let (mut heard, mut passed, mut behind) = (0, 0, 0);
        for run in 0..120 {
            let video = if run % 2 == 0 { Video::Ntsc } else { Video::Pal };
            let mut fast = Sound::new(video);
            // Blocks of samples that loop, with their directory, and a subroutine that only returns
            for (at, byte) in fast.rest.ram[0x3000..].iter_mut().enumerate() {
                *byte = match at {
                    0..0x400 if at % 2 == 1 => 0x40 + (at >> 6) as u8,
                    _ => random(&mut seed) as u8,
                };
            }
            fast.rest.ram[0x0300] = 0x6F;
            let program = music(&mut seed);
            fast.start(&program, 0x0400);
            for register in [0x0C, 0x1C, 0x2C, 0x3C, 0x00, 0x11, 0x20, 0x31] {
                fast.rest.dsp.write(register, 0x7F);
            }
            for voice in 0..8 {
                fast.rest.dsp.write(voice << 4 | 3, 0x0F & random(&mut seed) as u8);
                fast.rest.dsp.write(voice << 4 | 7, 0x7F);
            }
            fast.rest.dsp.write(0x6C, 0x00);
            fast.rest.dsp.write(0x4C, 0xFF);
            let mut exact = fast.clone();
            exact.set_exact(true);
            let mut clock = 0;
            for step in 0..60 {
                clock += match random(&mut seed) % 4 {
                    0 => random(&mut seed) % 100,
                    1 => random(&mut seed) % 5_000,
                    _ => random(&mut seed) % 100_000,
                };
                let what = format!("run {run}, step {step}: {program:02X?}");
                let [port, value, kind, ..] = random(&mut seed).to_le_bytes();
                let sounds = [&mut fast, &mut exact];
                let seen = sounds.map(|sound| {
                    let seen = sound.read_port(port.into(), clock);
                    if kind % 2 == 0 {
                        sound.write_port((port >> 4).into(), value, clock);
                    }
                    seen
                });
                assert_eq!(seen[0], seen[1], "{what}");
                assert_eq!(fast.cpu, exact.cpu, "{what}");
                assert_eq!(fast.rest.now, exact.rest.now, "{what}");
                behind += u32::from(!fast.rest.late.is_at(fast.rest.now));
                if step % 8 == 7 {
                    let states = [&mut fast, &mut exact].map(|sound| {
                        sound.catch_up(clock);
                        let mut io = StateIo::save();
                        sound.state(&mut io);
                        io.into_bytes()
                    });
                    assert!(states[0] == states[1], "the states differ: {what}");
                    assert_eq!(fast.samples(), exact.samples(), "{what}");
                    heard += u32::from(fast.samples().iter().any(|&sample| sample != 0));
                    fast.clear_samples();
                    exact.clear_samples();
                    if kind % 8 == 0 {
                        // What was found ahead is not in a state.
                        let mut io = StateIo::load(states[0].clone());
                        fast.state(&mut io);
                        assert_eq!(io.failed(), None, "{what}");
                    }
                }
            }
            passed += fast.rest.passed;
        }
        assert!(heard > 300 && behind > 3_000, "heard {heard} times, and {behind} times behind");
        assert!(passed > 1_000_000, "only {passed} cycles were passed");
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
            (0..wait).for_each(|_| sound.exact_cycle());
            sound.cpu = Spc700::new(0x200);
            sound.exact_cycle();
            sound.exact_cycle();
            let step = sound.rest.dsp.next_step();
            sound.exact_cycle();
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
