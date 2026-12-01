//! The S-DD1, which decompresses graphics in cartridges while a DMA reads them.
//!
//! [`Sdd1`] is all of the chip. The ROM and the cartridge's RAM belong to the core, which lends the
//! ROM to each call.
//!
//! # Time
//!
//! **The chip does nothing by itself.** It has no interrupt, and nothing in it depends on the
//! time, so there is nothing to run, no next event, and no clock in its calls. A byte is
//! decompressed when a DMA reads it.
//!
//! # What the core does
//!
//! - **The map:** [`Sdd1::place`] says what an address of the main processor has. It depends on the
//!   chip's registers, so it has to be asked again after each write to $4800-$4807.
//!   [`Sdd1::read`] is the same with the byte. `None` is open bus. [`mirror`] says how ROM and
//!   RAM of any size repeat.
//! - **Registers:** it sends writes to $4800-$4807 in $00-$3F and $80-$BF to [`Sdd1::write`].
//! - **The DMA's registers:** it also sends each write of the main processor to $4300-$437F there to
//!   [`Sdd1::watch`], besides doing it. Only writes matter. What DMA and HDMA change in their
//!   registers by themselves is not sent.
//! - **DMA:** for each byte that a **DMA** moves from the A-bus to the B-bus, it first asks
//!   [`Sdd1::dma_read`] with the channel and the address. `Some` is the byte, and the cartridge is
//!   not read. With `None`, it reads the address as always. It moves its address and counts as
//!   always, and the byte takes the same 8 clocks. That is all that the DMA knows of the chip.
//! - **HDMA:** it never asks, and reads the cartridge as always, for its tables and its data.
//! - **Saving:** the battery's part is the cartridge's RAM alone. The chip's state is its
//!   [`forge_state::Stateful`], for savestates.
//! - **Reset:** [`Sdd1::reset`].
//!
//! ## When a run begins and ends
//!
//! A run is what is decompressed from one start.
//!
//! - **It begins** with the first byte that is asked for, if the channel's bit is set in both $4800
//!   and $4801, its control register ($43x0) says from the A-bus to the B-bus with a **fixed**
//!   address, and the address has ROM and is what was written to $43x2-$43x4. The compressed
//!   data starts at that address.
//! - **It goes on** with each further byte for the same channel and address.
//! - **It ends** after as many bytes as were written to $43x5-$43x6, where 0 is 65536. Then the
//!   channel's bit in $4801 is cleared, and the one in $4800 stays. The chip's copy of the count is 0
//!   then, as the DMA's own is. Writing $4800, $4801, or $43x0 or $43x2-$43x6 of that channel
//!   also ends it, and so does a run of another channel. Those do not clear the bit.
//! - **With several channels,** each has a run of its own, with its own header, one after another.
//! - **HDMA in the middle of a DMA** changes nothing: its addresses are not the run's. The next
//!   byte of the DMA is the next one of the run. If HDMA on the same channel ends the DMA, the
//!   rest of the run is not read, and stays until one of the above ends it.
//!
//! # What the main processor sees
//!
//! | | |
//! |---|---|
//! | $4800 | Which channels can decompress. It stays as it is after a DMA |
//! | $4801 | Which ones do so in the next DMA. Each bit is cleared when that is done |
//! | $4804-$4807 | Bits 0-3: which 1 MB of the ROM is at $C0-$CF, $D0-$DF, $E0-$EF and $F0-$FF. Bits 4-6 are always 0 |
//! | $4805, bit 7 | $20-$3F:$8000-$FFFF has the same as $00-$1F |
//! | $4807, bit 7 | $A0-$BF:$8000-$FFFF has the same as $80-$9F |
//! | $4804 and $4806, bit 7 | It is only kept |
//! | $4802, $4803, $4808-$480F | They read the ROM, at $4802 and so on from its start. Writing does nothing |
//! | $00-$3F, $80-$BF:$6000-$7FFF | The cartridge's RAM, the same 8 KB in each bank |
//! | $70-$73 | The cartridge's RAM |
//! | $00-$3F, $80-$BF:$8000-$FFFF | The first 2 MB of the ROM, in blocks of 32 KB |
//! | $C0-$FF | The ROM in its blocks of 1 MB |
//!
//! # What is compressed
//!
//! [`decoder`] describes it.
//!
//! # Sources
//!
//! The comments name them in short. None is an emulator's source, and nothing is ported.
//!
//! - **Naive:** Andreas Naive's description of the algorithm in words (2003-2004),
//!   <https://wiki.superfamicom.org/s-dd1>. **All of the decompression rests on his research,**
//!   and the table of states and the codes are the ones that he published. The archive with C++
//!   code that the page links was not opened.
//! - **fullsnes:** Martin Korth, "fullsnes", "SNES Cart S-DD1 (Data Decompressor)" with its part
//!   "Decompression Algorithm": <https://problemkaputt.de/fullsnes.htm>.
//! - **Near:** what he measured on a console with Star Ocean, in posts of 2016-04-29 on the
//!   map and on registers: <https://forums.nesdev.org/viewtopic.php?t=14156>. AWJ found in that thread
//!   that the registers that cannot be read are the ROM. Code in posts was not read.
//!
//! # Guesses
//!
//! No source says these:
//!
//! - **How the chip knows of a transfer.** It watches $4300-$437F. That is what others conclude
//!   from outside, and nobody has measured it (Near and AWJ in the thread above, and Near on
//!   2013-08-27, <https://forums.nesdev.org/viewtopic.php?t=10376>). Near concludes that it
//!   **needs a fixed address,** as a changed game leaves the chip on, and its DMA
//!   without one gets plain data. Looking at $43x0 for that is our guess. So is everything that
//!   ends a run early, and what a run does that is not read to its end.
//! - **At power-on and after reset,** $4800 and $4801 are 0, and $4804-$4807 are 0, 1, 2 and 3.
//! - **ROM and RAM that are smaller than their place** repeat. Near did not measure blocks after the
//!   end of the ROM.
//! - **A run can start at any address that has ROM** (fullsnes only says "DMA from ROM"). It reads the
//!   ROM as the main processor would: after the end of 1 MB, it goes on in the next block's, and
//!   after $FF:$FFFF at $C0:$0000. Outside of $C0-$FF, it only goes through the upper halves of
//!   the banks. Where there is no ROM, it reads 0.
//! - **$4802 and $4803** do nothing when they are written. Star Ocean writes 0 to both (fullsnes).
//!
//! **Not emulated:** the chip's speed. It reads at most 16 bits for each byte that it gives, so
//! with data that needs more for a long time, it repeats a byte or hangs. Naive describes it,
//! and says that when depends on the buses. Data that a game really uses does not do it, as
//! far as he saw. How early a run has to be set up before its DMA is not emulated either.
#![forbid(unsafe_code)]

mod chip;
pub mod decoder;
mod map;

pub use chip::Sdd1;
pub use map::{Place, mirror};
