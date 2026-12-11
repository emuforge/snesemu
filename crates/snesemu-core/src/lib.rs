//! The Super Nintendo Entertainment System as a library.
//!
//! Every mode of the one binary (standalone, `--core`, the C API and libretro)
//! uses it through emuforge's own interface, and so do the lab and the tests.
//! The core has no window, sound device, gamepad, clock or file dialog: a mode
//! gives it input and shows what it makes. The same settings, game and input
//! give the same output on every machine.
#![forbid(unsafe_code)]

pub mod boot;
mod bus;
pub mod cartridge;
mod chip;
mod console;
mod dma;
pub mod input;
mod math;
pub mod msu1;
pub mod nec;
pub mod sound;

pub use console::{Console, Settings};
pub use snes_dsp::Interpolation;
pub use snes_ppu::{Mode7Line, Picture};
