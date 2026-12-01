//! The console: the main processor on its [`Bus`], a frame at a time.

use snes_65816::Cpu;
use snes_ppu::Picture;

use crate::bus::Bus;
use crate::cartridge::{Cartridge, Error, Video};

/// What has to be the same for two runs to be the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// Which console it is. Without one, it is the one that the cartridge's country code is for.
    pub video: Option<Video>,
    /// What every byte of main memory has when the console is turned on.
    pub memory: u8,
}

/// A console that is on, with a game.
///
/// The same game, settings and buttons always give the same pictures and sound.
#[derive(Clone, Debug)]
pub struct Console {
    cpu: Cpu,
    bus: Bus,
    video: Video,
}

impl Console {
    /// Turns the console on with a game's file.
    ///
    /// # Errors
    /// The file is no game, or it needs a chip that is not there yet.
    pub fn load(file: &[u8], settings: &Settings) -> Result<Self, Error> {
        let cartridge = Cartridge::load(file)?;
        let video = settings.video.unwrap_or(cartridge.video());
        let bus = Bus::new(cartridge, video, settings.memory);
        Ok(Self { cpu: Cpu::new(), bus, video })
    }

    /// Presses the reset button.
    pub fn reset(&mut self) {
        self.bus.reset();
        self.cpu.reset();
    }

    /// Runs until the next picture is finished, at the start of V-blank. The buttons of both pads
    /// are as in [`crate::input::button`]. The sound is what was made since the last time.
    pub fn run_frame(&mut self, held: [u16; 2]) {
        self.bus.sound.clear_samples();
        self.bus.pads.set(held);
        let frame = self.bus.frames;
        while self.bus.frames == frame {
            self.cpu.step(&mut self.bus);
        }
        self.bus.finish_frame();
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

    /// Puts back what the battery keeps, and says whether it fits.
    pub fn load_battery(&mut self, kept: &[u8]) -> bool {
        self.bus.cartridge.load_battery(kept)
    }

    /// For tests and tools: the picture catches up at each access, and is drawn dot by dot. The
    /// result is the same, and it takes much longer.
    pub fn set_exact(&mut self, on: bool) {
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
