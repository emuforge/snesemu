//! The SPC7110, which decompresses data in cartridges, reads their data ROM, and multiplies and
//! divides. It can have a clock with it, the RTC-4513.
//!
//! [`Spc7110`] is all of the chip. The ROM and the cartridge's RAM belong to the core, which lends
//! them to each call. The ROM is the whole file: the program ROM of 1 MB ([`PROGRAM`]), and then the
//! data ROM.
//!
//! **The decompression has three modes,** which the data's directory names: 0 for bytes, 1 for tiles with 2
//! bits for each pixel, and 2 for 4 bits.
//!
//! | | What it is |
//! |---|---|
//! | `mode0.rs` | **A port of neviksti's decompressor:** all of mode 0, and the coder, which gives the symbols in all modes. `ATTRIBUTION.md` has the permission |
//! | `pixels.rs` | **Our own,** from fullsnes: all of modes 1 and 2 but the coder |
//!
//! No other mode is known. With one, a game gets zeros, and [`Spc7110::missing`] counts it, for
//! the core to report. fullsnes' example is right in all three modes. Games' own
//! self-test says that the chip is right, and two games show menus (docs/hw/spc7110.md).
//! `src/tests.rs` says what the tests cannot show.
//!
//! # Time
//!
//! Times are the console's master clocks since power-on. **Only the clock depends on them.** The chip
//! itself does nothing on its own: how long it takes to decompress, multiply or divide is not
//! known, so each result is there at once. It has no interrupt. So there is nothing to run
//! and no next event, and it can be left alone. The clock catches up when it is used.
//!
//! # What the core does
//!
//! - **The map:** [`Spc7110::place`] says what an address of the main processor has. The core sends
//!   reads and writes to [`Spc7110::read`] and [`Spc7110::write`]. `None` is open bus. DMA and HDMA read
//!   through the same calls, and need nothing else: a game sets the DMA's address to $4800, with a
//!   fixed address, or to bank $50.
//! - **Each read counts.** Reads of $4800, $480C, $4810, $481A, $4841 and bank $50 change the chip.
//!   The ROM does not change by reading, and [`Spc7110::rom_address`] is the quick way to it. Ask
//!   again after a write to $4831-$4833. [`Spc7110::ram_address`] is the same for the RAM, and
//!   depends on $4830.
//! - **Which cartridge:** the header's map mode is $xA, and its chip byte $Fx with subtype 0. **$F9 says
//!   that it has an RTC-4513,** and then it is made with [`Spc7110::with_rtc`]. fullsnes has Tengai
//!   Makyou Zero as the only game with one.
//! - **Saving:** the cartridge's RAM, and [`Spc7110::battery`] for the clock. The chip's state is its
//!   [`forge_state::Stateful`], for savestates.
//! - **Reset:** [`Spc7110::reset`].
//!
//! # How the core gives the time
//!
//! The core reads no clock. **A time is a `u64`: the whole seconds from 1970-01-01 00:00:00 to what the
//! clock on the player's wall shows.** It has no time zone and no daylight saving time, so the
//! front end adds those. In between, the clock goes on with the master clock. Nothing in the four
//! calls is special to this clock, so a crate for another one, such as the S-RTC, can have the same ones:
//!
//! | Call | When |
//! |---|---|
//! | `new(time, rate)` | At power-on (clock 0). A clock that was never set shows this time. [`Rate`] is the console's master clock |
//! | `load_battery(saved, time, clock)` | After that, if there is a save. The clock goes on from it, by the time that has passed since then |
//! | `set_time(time, clock)` | When the front end has a new time: after a savestate was loaded, a pause or fast forward. The clock moves by what the core did not know of |
//! | `battery(clock)` | To save it: bytes of a fixed size, with the clock's own registers and the time that they are for |
//!
//! - **What a game sets stays.** The clock keeps its own time beside the player's, and each call only
//!   moves it by how much the player's differs from what was expected.
//! - **It can be called often.** Differences of up to one second change nothing.
//! - **Each time is input,** like a button. For movies, tests and netplay, it has to be the same each
//!   time, and at the same clock. Without one, use a fixed time.
//! - It is a value of the core's, like its region, and not of this chip: one time for all of a
//!   console. A cartridge without a clock ignores it.
//!
//! # Registers
//!
//! | | |
//! |---|---|
//! | $4800, bank $50 | The next decompressed byte. Each read lowers $4809-$480A by 1 |
//! | $4801-$4803, $4804 | Where the directory is in the data ROM, and which entry |
//! | $4805-$4806 | How many bytes to skip. **Writing $4806 starts the decompression** |
//! | $4807, $4808 | Only kept. What they do is not known |
//! | $4809-$480A | The counter. It stops nothing |
//! | $480B | Bit 1: whether the mode also says how many bytes to skip (a guess) |
//! | $480C | Bit 7: there is data. Reading it clears it |
//! | $4810-$4818, $481A | The data ROM's port (`port.rs`) |
//! | $4820-$482F | Multiplying and dividing (`math.rs`) |
//! | $4830 | Bit 7: the RAM can be used. It is off at first |
//! | $4831-$4833 | Which 1 MB of the data ROM is at $D0-$DF, $E0-$EF and $F0-$FF. 0, 1 and 2 at first |
//! | $4834 | Only kept. What it does is not known |
//! | $4840-$4842 | The clock: select, data, and bit 7 for ready ([`Rtc4513`]) |
//!
//! They are in $00-$3F and $80-$BF. The rest of the map:
//!
//! | | |
//! |---|---|
//! | $00-$3F, $80-$BF:$6000-$7FFF | The cartridge's RAM, 8 KB |
//! | $00-$1F, $80-$9F:$8000-$FFFF | The program ROM, as in $C0-$CF |
//! | $20-$3F, $A0-$BF:$8000-$FFFF | The data ROM, as in $E0-$FF |
//! | $C0-$CF | The program ROM |
//! | $D0-$FF | The data ROM, in three blocks |
//!
//! # Sources
//!
//! The comments name them in short. Only `mode0.rs` is a port. None is an emulator's source.
//! neviksti's later files with modes 1 and 2 were not opened.
//!
//! - **neviksti:** `DecompTest.c`, and his posts on what he measured, in "SPC7110 Reverse Engineering
//!   Project" (2008): <https://forums.nesdev.org/viewtopic.php?t=4106>. Other people's code there was
//!   not read. Posts by others are named by their author and date. The times of posts are the forum's.
//! - **fullsnes:** Martin Korth, "fullsnes", all sections named "SNES Cart SPC7110":
//!   <https://problemkaputt.de/fullsnes.htm>. **Modes 1 and 2 rest on its "Decompression
//!   Algorithm",** and mode 0's table and contexts were compared with it. A text in its "Notes"
//!   is compressed in each mode, and tests all three.
//! - **Dark Force:** his document on the registers, with what The Dumper added:
//!   <https://wiki.superfamicom.org/spc7110>. neviksti quotes a later version of it on 2008-07-11.
//!   The files with C code that the page links were not opened.
//! - **Epson:** the RTC-4513's data sheet,
//!   <https://download.epson.eu/pub/electronics-de/quartz/rtc4513.pdf>.
//!
//! # Guesses
//!
//! Each module lists its own. These are for all of the chip:
//!
//! - **Registers that are only described for writing** give what was written.
//! - **While the RAM is off,** it is open bus, and writes are ignored.
//! - **Bank $58** is open bus. MacDonald saw a "data port" there, and neviksti does not know what
//!   that is (2008-07-11).
//! - **Sizes that do not fill their place** repeat, also for addresses of the port and the decompressor.
//!   Without a data ROM, those read 0.
//! - **$480B and $4834** turn nothing on or off. Dark Force says that $480B chooses between
//!   decompressing and reading the data ROM directly. fullsnes has that as "reportedly", and the wiki's
//!   version of his document as "really - disable offset modes".
#![forbid(unsafe_code)]

mod chip;
mod decompress;
mod map;
mod math;
mod mode0;
mod pixels;
mod port;
mod rtc;
#[cfg(test)]
mod tests;

pub use chip::Spc7110;
pub use decompress::Missing;
pub use map::{PROGRAM, Place, mirror};
pub use rtc::{BATTERY, Rate, Rtc4513};
