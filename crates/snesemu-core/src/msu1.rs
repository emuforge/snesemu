//! Optional MSU-1 expansion device interface (`$2000-$2007`).
//!
//! Implementations live outside `snesemu-core` (for example `extras/msu1`) so the core stays pure
//! and incurs zero overhead when no MSU-1 device is attached.

/// Hardware register and audio mixing interface for an MSU-1 device plugged into `$2000-$2007`.
pub trait Msu1Device: Send + std::fmt::Debug {
    /// Reads an MSU-1 register (`0..=7`, corresponding to `$2000..=$2007`).
    fn read(&mut self, reg: u8) -> u8;

    /// Writes an MSU-1 register (`0..=7`, corresponding to `$2000..=$2007`).
    fn write(&mut self, reg: u8, value: u8);

    /// Resets MSU-1 registers and playback state when the console resets.
    fn reset(&mut self);

    /// Mixes one frame of MSU-1 stereo PCM audio into `samples` (interleaved L/R at `sample_rate` Hz).
    fn mix_audio(&mut self, samples: &mut [i16], sample_rate: u32);

    /// Clones this boxed device (used when `Console` is cloned during savestate loading).
    fn clone_box(&self) -> Box<dyn Msu1Device>;
}
