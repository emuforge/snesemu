//! The console: the main processor on its [`Bus`], a frame at a time.

use forge_state::{StateIo, Stateful};
use snes_65816::Cpu;
use snes_ppu::Picture;

use crate::bus::Bus;
use crate::bus::wait::Waits;
use crate::cartridge::{Cartridge, ChipKind, Error, Video};
use crate::chip::Chip;
use crate::nec::{Nec, NecChips};

/// What has to be the same for two runs to be the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// Which console it is. Without one, it is the one that the cartridge's country code is for.
    pub video: Option<Video>,
    /// What every byte of main memory has when the console is turned on.
    pub memory: u8,
    /// What time it is for the player when the console is turned on, for a cartridge with a clock:
    /// whole seconds from 1970-01-01 00:00:00 to what their clock shows, without a time zone.
    pub time: u64,
}

/// A console that is on, with a game.
///
/// The same game, settings and buttons always give the same pictures and sound.
#[derive(Clone, Debug)]
pub struct Console {
    cpu: Cpu,
    bus: Bus,
    waits: Waits,
    video: Video,
    time: u64,
    /// What the battery keeps, for a cartridge with a clock: its RAM, and then the clock.
    kept: Option<Vec<u8>>,
}

impl Console {
    /// Turns the console on with a game's file.
    ///
    /// # Errors
    /// The file is no game, or it needs a chip that is not there yet.
    pub fn load(file: &[u8], settings: &Settings) -> Result<Self, Error> {
        Self::load_with(file, settings, |_, _| None)
    }

    /// The same with [chips from another crate](crate::nec). They are asked first, also for a chip
    /// that the core has.
    ///
    /// # Errors
    /// The file is no game, or it needs a chip that is not there yet.
    pub fn load_with(file: &[u8], settings: &Settings, chips: NecChips) -> Result<Self, Error> {
        Self::load_with_ram(file, settings, chips, None)
    }

    /// As [`Console::load_with`], with an optional custom 128 KiB initial main memory image.
    ///
    /// # Errors
    /// The file is no game, or it needs a chip that is not there yet.
    pub fn load_with_ram(
        file: &[u8],
        settings: &Settings,
        chips: NecChips,
        initial_ram: Option<Box<[u8; 0x2_0000]>>,
    ) -> Result<Self, Error> {
        let cartridge = Cartridge::load(file)?;
        let video = settings.video.unwrap_or(cartridge.video());
        let (map, size) = (cartridge.map(), cartridge.rom_size());
        let chip =
            cartridge.chip().map(|kind| Chip::new(kind, video, map, size, settings.time, chips));
        let bus = match initial_ram {
            Some(ram) => Bus::new_with_ram(cartridge, video, ram, chip.transpose()?),
            None => Bus::new(cartridge, video, settings.memory, chip.transpose()?),
        };
        let (cpu, waits) = (Cpu::new(), Waits::new());
        let mut console = Self { cpu, bus, waits, video, time: settings.time, kept: None };
        console.keep();
        Ok(console)
    }

    /// Presses the reset button.
    pub fn reset(&mut self) {
        self.bus.reset();
        self.cpu.reset();
    }

    /// Runs until the next picture is finished, at the start of V-blank. The buttons of both pads
    /// are as in [`crate::input::button`]. The sound is what is made from now until then.
    pub fn run_frame(&mut self, held: [u16; 2]) {
        // Only after a step is anything late, and that is from before these buttons and this sound.
        self.bus.catch_up();
        self.bus.sound.clear_samples();
        self.bus.pads.set(held);
        let frame = self.bus.frames;
        self.waits.run(&mut self.cpu, &mut self.bus, frame);
        self.bus.catch_up();
        if let Some(msu1) = self.bus.msu1.0.as_mut() {
            msu1.mix_audio(self.bus.sound.samples_mut(), Self::SOUND_RATE);
        }
        self.keep();
    }

    /// Runs one step of the main processor, for tests and tools.
    pub fn step(&mut self) {
        self.cpu.step(&mut self.bus);
    }

    /// The last picture.
    #[must_use]
    pub fn picture(&self) -> Picture<'_> {
        self.bus.ppu.picture()
    }

    /// The last frame's sound, left and right in turn, at [`Console::SOUND_RATE`].
    #[must_use]
    pub fn sound(&self) -> &[i16] {
        self.bus.sound.samples()
    }

    /// How many samples a second has for each side.
    pub const SOUND_RATE: u32 = 32_000;

    /// How many frames a second has, when the picture is not interlaced, as a fraction. Every second NTSC
    /// frame is 4 clocks shorter.
    #[must_use]
    pub const fn frame_rate(&self) -> (u64, u64) {
        match self.video {
            // Two frames take 2 * 262 * 1364 - 4 clocks, of which a second has 945,000,000 / 44.
            Video::Ntsc => (2 * 945_000_000, 44 * (2 * 262 * 1364 - 4)),
            Video::Pal => (21_281_370, 312 * 1364),
        }
    }

    /// Which console it is.
    #[must_use]
    pub const fn video(&self) -> Video {
        self.video
    }

    /// The game.
    #[must_use]
    pub const fn cartridge(&self) -> &Cartridge {
        &self.bus.cartridge
    }

    /// What the battery keeps, after a frame, if there is one. With a clock, it is the cartridge's
    /// RAM and then the clock's registers with the time that they were from. These only change
    /// when the game uses the clock, as the time since then is added when they are put back. A
    /// chip with memory of its own has that there instead.
    #[must_use]
    pub fn battery(&self) -> Option<&[u8]> {
        self.kept.as_deref().or_else(|| self.bus.cartridge.battery())
    }

    /// Puts back what the battery keeps, and says whether it fits. The clock moves by the time from
    /// then to [`Settings::time`], so this comes right after the console is turned on. A save of
    /// the RAM alone fits too, and leaves the clock.
    pub fn load_battery(&mut self, kept: &[u8]) -> bool {
        self.bus.forget_ram();
        let size = self.bus.cartridge.ram_size();
        let Some((ram, rest)) = kept.split_at_checked(size).filter(|_| self.kept.is_some()) else {
            return self.bus.cartridge.load_battery(kept);
        };
        // Nothing changes unless both fit.
        let mut chip = self.bus.chip.clone();
        let fits = if rest.is_empty() {
            size != 0
        } else {
            let now = self.bus.clock;
            chip.as_mut().is_some_and(|chip| chip.load_kept(rest, self.time, now))
        };
        if fits && (size == 0 || self.bus.cartridge.load_battery(ram)) {
            self.bus.chip = chip;
            self.bus.clock_written = true;
            self.keep();
            return true;
        }
        false
    }

    /// Takes what the battery keeps, for a chip with a clock or memory.
    fn keep(&mut self) {
        let now = self.bus.clock;
        if self.bus.clock_written {
            self.bus.clock_written = false;
            let clock = self.bus.chip.as_mut().and_then(|chip| chip.kept(now));
            self.kept = clock.map(|clock| [&*self.bus.cartridge.ram_mut(), &clock].concat());
        } else if let Some(kept) = &mut self.kept {
            let ram = self.bus.cartridge.ram_mut();
            let (first, rest) = kept.split_at_mut(ram.len());
            first.copy_from_slice(ram);
            let memory = self.bus.chip.as_ref().and_then(Chip::memory);
            if let Some(memory) = memory.filter(|memory| memory.len() == rest.len()) {
                rest.copy_from_slice(memory);
            }
        }
    }

    /// Everything that can change, and nothing of the game's file. It can be saved at any time, also
    /// between two [`Console::step`]s, and the console goes on as without it. The same moment
    /// always has the same state, also with [`Console::set_exact`].
    ///
    /// It has both processors, all memory and the battery's, the registers, latches and times of
    /// everything, and the cartridge's chip. **It does not have the finished picture and
    /// the frame's sound.** In the middle of a picture, or when it was interlaced, it has what
    /// later pictures need, so they are the same as without the state.
    ///
    /// It says which console it is from and what the cartridge is like (the map, the sizes of both
    /// memories, and the chip), and not which game it is. Forge's `pack` adds that.
    #[must_use]
    pub fn save_state(&mut self) -> Vec<u8> {
        self.bus.for_state();
        let mut io = StateIo::save();
        self.state(&mut io);
        io.into_bytes()
    }

    /// Goes on from a state of the same game. One that cannot be used changes nothing. Until the
    /// next frame is finished, there is no sound, and the picture is black or, where the state
    /// has it, the last one.
    ///
    /// # Errors
    ///
    /// Why it cannot be used, in words for the player.
    pub fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        let mut tags = vec![*b"CONS", *b"C816"];
        tags.extend(self.bus.tags());
        if forge_state::check(state)? != tags {
            return Err("this is not a state of this kind of console and cartridge".into());
        }
        let mut io = StateIo::load(state.to_vec());
        // It is loaded into a copy. Only the ROM is moved there and back, as it can be large.
        let rom = self.bus.cartridge.replace_rom(Vec::new());
        let mut loaded = self.clone();
        loaded.bus.cartridge.replace_rom(rom);
        loaded.state(&mut io);
        if let Some(why) = io.failed() {
            let rom = loaded.bus.cartridge.replace_rom(Vec::new());
            self.bus.cartridge.replace_rom(rom);
            return Err(why.to_owned());
        }
        *self = loaded;
        self.bus.clock_written = true;
        self.keep();
        Ok(())
    }

    fn state(&mut self, io: &mut StateIo) {
        self.kind(io);
        self.cpu.state(io);
        self.bus.state(io);
    }

    /// What a state has to be from.
    fn kind(&self, io: &mut StateIo) {
        io.section(*b"CONS", 1, |io, _| {
            let mut video = self.video;
            video.state(io);
            if video != self.video {
                let name = if video == Video::Ntsc { "an NTSC" } else { "a PAL" };
                io.fail(format!("this state is from {name} console"));
            }
            let cartridge = &self.bus.cartridge;
            let chip = match cartridge.chip() {
                None => 0u8,
                Some(ChipKind::Cx4) => 1,
                Some(ChipKind::SuperFx) => 2,
                Some(ChipKind::Sa1) => 3,
                Some(ChipKind::Nec(Nec::Dsp1)) => 4,
                Some(ChipKind::Nec(Nec::Dsp2)) => 10,
                Some(ChipKind::Nec(Nec::Dsp3)) => 11,
                Some(ChipKind::Nec(Nec::Dsp4)) => 12,
                Some(ChipKind::Nec(Nec::St010)) => 13,
                Some(ChipKind::Sdd1) => 5,
                Some(ChipKind::Spc7110 { clock: false }) => 6,
                Some(ChipKind::Spc7110 { clock: true }) => 7,
                Some(ChipKind::Obc1) => 8,
                Some(ChipKind::Srtc) => 9,
            };
            let sizes = [cartridge.rom_size(), cartridge.ram_size()];
            let mut there = (cartridge.map(), sizes, chip);
            there.state(io);
            if there != (cartridge.map(), sizes, chip) {
                io.fail("this state is from another kind of cartridge");
            }
        });
    }

    /// For tests and tools: the picture catches up at each access, and is drawn dot by dot. The
    /// sound side goes cycle by cycle, and each step of the main processor is run. The result is
    /// the same, and it takes much longer.
    pub fn set_exact(&mut self, on: bool) {
        self.waits.off = on;
        self.bus.sound.set_exact(on);
        self.bus.ppu.set_exact(on);
    }

    /// What the game used of its chip that is not known, for tests and tools.
    #[must_use]
    pub fn unknown_to_chip(&self) -> Option<String> {
        self.bus.chip.as_ref()?.unknown()
    }

    /// The main memory, for tests and tools.
    #[must_use]
    pub fn main_memory(&self) -> &[u8] {
        self.bus.main_memory()
    }

    /// Mutable access to the 128 KiB main work RAM.
    pub fn main_memory_mut(&mut self) -> &mut [u8] {
        self.bus.main_memory_mut()
    }

    /// Attaches or removes an optional MSU-1 expansion device (`$2000-$2007`).
    pub fn set_msu1(&mut self, device: Option<Box<dyn crate::msu1::Msu1Device>>) {
        self.bus.msu1.0 = device;
    }

    /// Sets extra VBlank scanlines inserted per frame for CPU overclocking (`0` = stock hardware).
    pub fn set_extra_scanlines(&mut self, lines: u16) {
        self.bus.extra_scanlines = lines;
        if lines == 0 {
            self.bus.extra_vblank_left = 0;
        }
        let base_lines = match self.video {
            Video::Ntsc => 262,
            Video::Pal => 312,
        };
        self.bus.sound.set_overclock_scanlines(base_lines, u64::from(lines));
    }

    /// Sets the Super FX clock speed multiplier in percent (`100` = stock hardware).
    pub fn set_superfx_speed(&mut self, percent: u32) {
        if let Some(chip) = &mut self.bus.chip {
            chip.set_superfx_speed(percent);
        }
    }

    /// Enables or disables rendering sprites beyond the 32-object / 34-tile per-scanline limit.
    pub fn set_no_sprite_limit(&mut self, on: bool) {
        self.bus.ppu.set_no_sprite_limit(on);
    }

    /// Enables or disables per-scanline Mode 7 trace capture for optional HD/widescreen extras.
    pub fn set_mode7_trace(&mut self, on: bool) {
        self.bus.ppu.set_mode7_trace(on);
    }

    /// Per-scanline Mode 7 trace for the most recent frame, if capture is enabled.
    #[must_use]
    pub fn mode7_trace(&self) -> Option<&[snes_ppu::Mode7Line]> {
        self.bus.ppu.mode7_trace()
    }

    /// Read-only view of the 32K 16-bit words of PPU VRAM.
    #[must_use]
    pub fn vram_words(&self) -> &[u16; 0x8000] {
        self.bus.ppu.vram_words()
    }

    /// Read-only view of the 256 15-bit RGB555 colors in PPU CGRAM.
    #[must_use]
    pub fn cgram_colours(&self) -> &[u16; 256] {
        self.bus.ppu.cgram_colours()
    }

    /// Sets the S-DSP voice sample interpolation mode (defaults to hardware Gaussian).
    pub fn set_audio_interpolation(&mut self, mode: snes_dsp::Interpolation) {
        self.bus.sound.set_interpolation(mode);
    }

    /// The ports between both sides, for tests and tools.
    #[must_use]
    pub fn sound_ports(&self) -> crate::sound::Ports {
        self.bus.sound.ports()
    }

    /// The main processor, for tests and tools.
    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
        &self.cpu
    }
}

#[cfg(test)]
mod tests;
