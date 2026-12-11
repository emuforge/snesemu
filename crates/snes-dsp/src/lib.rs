//! The S-DSP, which makes the SNES's sound: eight voices that play BRR samples or noise, and
//! an echo, at 32,000 stereo samples a second.
//!
//! [`Dsp::step`] does one of the 32 steps of a sample. It is called once for each cycle of
//! the SPC700 (1.024 MHz), **before** that cycle's own memory or register access: in each
//! cycle, the DSP uses the RAM first, twice, and then the SPC700 can (fullsnes, "SNES APU
//! Low Level Timings"). [`Dsp::read`] and [`Dsp::write`] are the SPC700's accesses through
//! $F3. Each register is used in the step that the table below says, so that a write between
//! two steps reaches only what comes after it.
//!
//! The steps have the numbers of anomie's S-DSP document (with jwdonal's updates of 2015).
//! fullsnes numbers them one higher. Where no other source is named, the crate follows
//! anomie's document.
//!
//! **The interpolation table is an approximation,** and not the chip's: see `gauss.rs`.
//!
//! # Getting behind, and catching up
//!
//! [`Dsp::run`] does many steps at once, with the same result as [`Dsp::step`] to the last
//! bit. So the chip can get behind the SPC700, as long as it catches up before anything
//! could see or change what it does:
//!
//! - **Before a register that it changes by itself is read** ([`Dsp::is_status`]), **and before a
//!   write to one that could do anything** ([`Dsp::write_matters`]). Also before a reset or a change of the
//!   sound setting.
//! - **Before the SPC700 changes a byte that the chip could use** ([`Access::uses`]), **and before it uses one that
//!   the echo could write** ([`Access::changes`]). [`Dsp::access`] gives them for a number of samples, and
//!   says when they have to be found again. Nearly all addresses are on none of its pages,
//!   so these are a quick look. The chip also catches up when it did not for that long.
//! - **Before a copy of it is saved,** and where the sound is needed.
//!
//! Catching up goes to the end of the step that comes before the access in the same cycle.
//! What the voices read is only known as pages. Where that is a page that the SPC700 often changes, each of
//! those changes makes the chip catch up. The echo's bytes are exact, as with ESA 0 they are in page 0, which
//! programs use all the time.
//!
//! [`Dsp::set_sound`] turns off what can only be heard.
//!
//! The chip can always read a voice's BRR bytes. Here, they are only read when something uses them,
//! and what was loaded and is used up is cleared. Neither can be seen. Without this, voices that were never
//! used would always need page 0, and states would differ with what did not matter.
//!
//! # Steps
//!
//! A voice has nine steps. Step 3 is in three parts for voice 0, and one step for the others.
//!
//! | Voice step | |
//! |---|---|
//! | S1 | Loads VxSRCN |
//! | S2 | Reads the start or loop address from the directory (2 bytes). Loads VxPITCHL and VxADSR1 |
//! | S3a | Loads VxPITCHH, and modulates the pitch with the voice before |
//! | S3b | Reads the BRR header and the first of the next two BRR bytes |
//! | S3c | Makes the output sample. Then FLG's reset bit, the end of the sample, key off and key on. Loads VxADSR2 or VxGAIN, and updates the envelope |
//! | S4 | VxVOLL. Reads the second BRR byte and decodes four samples, if they are needed. Moves on by the pitch |
//! | S5 | VxVOLR. Prepares ENDX |
//! | S6 | Prepares VxOUTX |
//! | S7 | ENDX can be read. Prepares VxENVX |
//! | S8 | VxOUTX can be read |
//! | S9 | VxENVX can be read |
//!
//! S1 of voice 2 is in step 31, and each later voice's is 3 steps after that. S2 of voice 1 is in step 0,
//! S3 in step 1, and so on to S9 in step 7, and each later voice is 3 steps after the one before.
//! Voice 0 has S1, S2 and S3 (a, b and c) in steps 17, 21, 22, 25 and 30, and then S4 in step 31
//! and S5 to S9 in steps 0 to 4. S1 of voice 1 is in step 20. The rest is:
//!
//! | Step | RAM | |
//! |---|---|---|
//! | 22 | Reads the left echo sample (2 bytes) | Its address is made from the ESA loaded before. FIR0 |
//! | 23 | Reads the right echo sample (2 bytes) | FIR1 and FIR2 |
//! | 24 | | FIR3, FIR4 and FIR5 |
//! | 25 | | FIR6 and FIR7 |
//! | 26 | | MVOLL and EVOLL: the left sample. EFB: what goes into the echo buffer |
//! | 27 | | MVOLR and EVOLR: the right sample, and **`step` returns both**. PMON |
//! | 28 | | NON, EON and DIR. FLG's echo bit, for the left side |
//! | 29 | Writes the left echo sample, if allowed | The global counter. EDL (only used at the start of the buffer) and ESA. FLG's echo bit, for the right side. Every second sample, the key on bits that were used are cleared |
//! | 30 | Writes the right echo sample, if allowed | The next place in the echo buffer. FLG's noise rate, and the noise. Every second sample, KOFF and the key on bits are loaded, first in this step |
//!
//! # Where the documents differ
//!
//! - **The order inside step 30.** Voice 0's S3c, the loading of KON and KOFF, and the noise
//!   are all there. fullsnes's chart has KOFF's access before voice 0's VxADSR2, so KON and
//!   KOFF are loaded first, and all voices use them in the same pass. That voice 0
//!   still has the noise from before this step is a guess, from anomie's order.
//! - **ENDX** is set when the last group of a block that has the end bit was decoded, as the
//!   steps and "BRR Decoding" in anomie's document say. Its register list, and fullsnes, say
//!   that it is at the start of decoding the block.
//! - **Pitch modulation of a voice that plays noise** still changes how fast its BRR sample is
//!   decoded. anomie's document says so for NON, and fullsnes's formula has no exception. A formula in
//!   anomie's document leaves such voices out. It only matters for when the sample ends.
//! - **Key on and key off** are used only in the pass after they are loaded, every second
//!   sample (fullsnes). anomie's document says that a voice that has both is turned off two samples
//!   after it was keyed on.
//! - **Interpolation** has fullsnes's widths (see `gauss.rs`).
//! - **The FIR filter:** a product that does not fit in 16 bits wraps. fullsnes warns of
//!   "multiply overflows" for a coefficient of -128, but does not say what they do: that they
//!   wrap is a guess. For FIR0 to FIR6 it makes no difference.
//! - **Bent increase** compares the level before it is cut to 11 bits (anomie), and fullsnes
//!   cuts it first (see `envelope.rs`).
//! - **When FLG's mute bit is used** is in none of them. Here, it is when the sample goes
//!   out, for each side: in steps 26 and 27. It is a guess.
//! - fullsnes also has the sample inverted at the end. It says that the amplifier after the
//!   chip does that, so it is not done here.
//!
//! # Power-on and reset
//!
//! The registers hold values that differ from chip to chip, so any choice is a guess: here
//! they are 0. FLG works as if it was $E0 until it is written, but that is not what is read.
//! ENDX, VxENVX and VxOUTX are 0, all voices are released, the counter is 0 and the
//! noise $4000. **A reset keeps the registers**, except for those.
//!
//! The step that the chip starts with is called 0, and KON and KOFF are first loaded in the second
//! sample. For the timers, it should be the same start: timer 2's stage ticks in steps 0 and
//! 16, and that of timers 0 and 1 in step 0 of every fourth sample. KON and KOFF
//! are then loaded 62 and 126 cycles after that tick, which is the more frequent of the two
//! ways in which the chip starts. What else there is inside the chip is not documented: that a
//! reset sets all of it as at power-on is a guess. So are the zeros in the BRR and FIR
//! buffers.
#![forbid(unsafe_code)]

mod access;
mod brr;
mod dsp;
mod envelope;
mod gauss;
mod run;
mod state;
#[cfg(test)]
mod tests;

pub use access::{Access, EchoBytes, Pages};
pub use dsp::{Dsp, RAM_SIZE, STEPS};
pub use gauss::Interpolation;

/// What a modulated pitch is, for the sample of the voice before (15 bits). A factor is
/// from 0 to nearly 2, so the result is from 0 to $7FEE.
#[inline(always)]
fn modulated(pitch: u16, by: i16) -> u16 {
    let pitch = i32::from(pitch);
    (pitch + ((i32::from(by >> 4) * pitch) >> 10)) as u16
}

/// Clamps to what 16 bits can hold.
#[inline(always)]
fn clamp16(value: i32) -> i32 {
    value.clamp(-0x8000, 0x7FFF)
}
