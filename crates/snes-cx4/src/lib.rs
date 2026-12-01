//! The Cx4 (Hitachi HG51B169), a processor for mathematics in cartridges. It runs the program that
//! is in the game's ROM, and its own ROM with tables is [worked out](tables) from formulas.
//!
//! [`Cx4`] is all of the chip. The ROM and the cartridge's RAM belong to the core, which lends them
//! for each call.
//!
//! # Time
//!
//! Times are the console's master clocks since power-on. The chip has its own 20 MHz crystal, and
//! [`Rate`] has how the two compare. How they are aligned at power-on cannot be known, so both
//! start at 0.
//!
//! **Everything has one cycle in which it happens,** and it happens in [`Cx4::run_to`] if that
//! cycle starts before the time given. An instruction happens in its first cycle, as does moving a
//! byte, and an access to the cartridge by the program happens when its data is there. So nothing
//! that starts at that time or later is ever done, and running in any pieces gives the same state.
//! The last thing that was begun can still *take* time after it: at most 8 cycles for an
//! instruction, or 16 for a byte of a DMA.
//!
//! How long each thing takes is in [`timing`].
//!
//! # What the core does
//!
//! - **It sends these addresses to [`Cx4::read`] and [`Cx4::write`],** with the time of the access:
//!   $00-$3F and $80-$BF:$6000-$FFFF (the chip and the ROM), and $70-$77:$0000-$7FFF (the
//!   cartridge's RAM). Anything else is open bus, for which [`Cx4::read`] gives `None` (ikari_01,
//!   2018-09-09).
//! - **While [`Cx4::is_quiet`] is true, it can read and write the ROM and RAM without the chip.**
//!   Only a write to $00-$3F or $80-$BF:$7F40-$7FFF can end that, so nothing has to be called until
//!   then. A chip that is quiet costs nothing.
//! - Otherwise, the chip can use the cartridge at any time. **Interrupt vectors come from the chip
//!   then,** so they have to be read through [`Cx4::read`] too. The core also calls [`Cx4::run_to`]
//!   before it looks at the cartridge's RAM in another way, such as to save it.
//! - [`Cx4::irq`] is the interrupt line. [`Cx4::next_event`] gives a time that is never later than
//!   when that line next changes by itself, and it has to be asked again after each call of
//!   [`Cx4::write`], and when that time is reached.
//! - **Savestates:** [`Cx4`] is forge's `Stateful`. [`Cx4::run_to`] comes before saving, and
//!   [`Cx4::fits`] says whether one that was loaded can be at that time.
//!
//! # What the main processor sees
//!
//! | | |
//! |---|---|
//! | $6000-$6BFF, again at $7000 | The chip's RAM. All of $6000-$7F3F reads $FF, and cannot be written, while the program runs or a DMA uses the chip's RAM |
//! | $7F40-$7F46 | DMA: where from (3 bytes), how many bytes (2), where to (2) |
//! | $7F47 | DMA: the bank of where to. **Writing it starts the DMA** |
//! | $7F48 | Which half of the cache to load. **Writing it loads that half** |
//! | $7F49-$7F4B | Where page 0 of the program is |
//! | $7F4C | Locks: bit 0 for half 0 of the cache, and bit 1 for half 1 |
//! | $7F4D-$7F4E | The page to start in or to load (15 bits) |
//! | $7F4F | Where in that page to start. **Writing it starts the program** |
//! | $7F50 | Waitstates: bits 6-4 for ROM, bits 2-0 for the cartridge's RAM |
//! | $7F51 | Bit 0: 1 ends the interrupt and keeps new ones off |
//! | $7F52 | Bit 0: how the ROM chips are selected. It is only kept (see below) |
//! | $7F53-$7F5F | Reads the status, but at $7F58 and $7F5A. Bit 7: the chip uses the cartridge, 6: it is busy, 1: an interrupt waits, 0: it is suspended |
//! | $7F53 | Writing it stops everything |
//! | $7F55 | Writing it suspends the chip |
//! | $7F56-$7F5C | Writing one suspends it for 32, 64, ... 224 cycles |
//! | $7F5D | Writing it resumes |
//! | $7F5E | Writing it clears status bit 1, and not the interrupt line |
//! | $7F60-$7F7F | What is read at $00:$FFE0-$FFFF while the chip is busy. $7F40-$7F5F are at $00:$FFC0-$FFDF then |
//! | $7F80-$7FAF, again at $7FC0 | The registers R0 to R15, three bytes each |
//!
//! While the chip uses the cartridge, the main processor reads 0 from the ROM and the cartridge's
//! RAM. Between its accesses, and while it is suspended, the main processor can use both.
//!
//! # The cache
//!
//! A program runs only from the cache, which has two halves with a page (256 instructions) each. A
//! far jump or call goes to the page in P. A return goes to the page of its call. If no half has
//! that page, it is loaded while the program waits: into the half that the program is not in, or if
//! that is locked, into its own. If both are locked, the program stops. At the end of half 0 it
//! goes on in half 1, with the page in P, and at the end of half 1 it stops.
//!
//! # Instructions that are not known
//!
//! They do nothing for one cycle. [`Cx4::unknown`] counts them and has the last one, so that the
//! core can report them. Two of them are in one source and not in the other:
//!
//! - **$09xx, $0Bxx and the other jumps and calls with bit 8 set.** Overload's page leaves that bit
//!   open. Later he wrote that the program with which he tested the chip had it as 0, and that he
//!   took them for instructions that do nothing (2018-09-06).
//! - **$78xx and $79xx.** fullsnes has them as moves to the low and high byte of P, with "?" as
//!   their flags and times, like all others. Overload's page, whose authors tested the chip, does
//!   not have them.
//!
//! # Sources
//!
//! The comments name them in short. All of them describe the chip, and none is an emulator's
//! source.
//!
//! - **Overload:** Overload and Segher's "Capcom CX4" (2003-2011), with the registers, instructions and
//!   flags, which they tested on the chip. It was at `http://users.tpg.com.au/advlink/dsp/cx4.html`,
//!   and was read as the Internet Archive kept it:
//!   <https://web.archive.org/web/20190118204242/http://users.tpg.com.au/advlink/dsp/cx4.html>
//! - **ikari_01:** "Cx4 notes" 0.2, and the posts after them, with what was measured on a console:
//!   <https://forums.nesdev.org/viewtopic.php?t=14647>. Posts by others are named by their author
//!   and date.
//! - **fullsnes:** Martin Korth, "fullsnes", "SNES Cart Capcom CX4" with its parts "I/O Ports" and
//!   "Opcodes": <https://problemkaputt.de/fullsnes.htm>. Its part on what the games' programs do
//!   was not used.
//!
//! # Where the sources differ
//!
//! - **The stack** has 8 entries of 23 bits and wraps: Overload tested that (2018-09-06). fullsnes also
//!   has 16 entries.
//! - **Register 0** reads as 0: Overload says that registers that are not in his table do, and that he
//!   remembers it for this one (2019-11-22). fullsnes has the accumulator there, and its author did not
//!   know which is right (2018-09-12).
//! - **$4000** only adds 1 to MAR, as ikari_01 and fullsnes say. Overload's page also has it
//!   read the bus, which he could not test.
//!
//! # Guesses
//!
//! No source says these:
//!
//! - **Starting:** the main processor's registers are copied. If no half has the page, half 0 is
//!   loaded, or half 1 if 0 is locked.
//! - **A half has a page** if it was loaded from the same address. So after the base ($7F49-$7F4B)
//!   changes, pages are loaded again. $7F48 always loads. A half that was only partly loaded has no
//!   page.
//! - **At the end of half 0,** P is the next page. ikari_01 wrote this with a question mark. If half
//!   1 is locked and has another page, the program stops.
//! - **The product of a multiplication** is there at once. fullsnes says to wait for one
//!   instruction, so programs cannot tell.
//! - **Writing IP** (register $20) jumps in the same page, and takes as long as a jump. A call at
//!   the end of a page returns to its start.
//! - **The cartridge:** reading through register $2E or writing or reading through $2F uses
//!   whatever is at the address. Only the waitstates differ. Where there is nothing it reads 0, and
//!   what is there cannot always be written. The chip's own RAM cannot be reached. Only $612E,
//!   $612F and $E12F use them, and other instructions read 0 there. MBR has its old value until the
//!   data is there. **On the chip, a new access before the last one is done crashes** (ikari_01).
//!   Here it waits for it.
//! - **The data RAM** ends at $BFF. After it, the program reads 0, and cannot write. Addresses have 12
//!   bits, and those of the data ROM 10.
//! - **DMA:** addresses have 24 bits and count up. A length of 0 copies nothing, and the registers
//!   do not change. $7000-$7BFF is the chip's RAM too, and its ports count as nothing. Whether a
//!   byte can be copied is looked at when it is its turn. Where it cannot, the chip stays busy
//!   until $7F53 is written (ikari_01).
//! - **Loading a page from where there is no ROM or cartridge RAM** gives instructions that are 0.
//! - **While the chip is suspended or busy,** writing a register that starts something only sets
//!   the register. ikari_01 says so for DMA and loading while it is busy. A new time to be
//!   suspended replaces the last one, and begins when it is written.
//! - **Writing $7F53** also ends an access of the program. It makes no interrupt, and does not resume.
//! - **Interrupts:** the end of the program, a DMA or a load makes one, unless $7F51 keeps them
//!   off. Then status bit 1 does not change either. Writing 1 to $7F51 also clears that bit.
//! - **Reading:** $6C00-$6FFF and $7C00-$7F3F, which have a pattern that ikari_01 does not give,
//!   read 0. So do $7F58 and $7F5A. While the program runs, $7F80-$7FAF has the bytes of R0 again
//!   and again, which ikari_01 saw at times, and cannot be written. The vectors are only in bank 0.
//! - **The cartridge's RAM** cannot be written while the chip uses the cartridge. Where a
//!   cartridge has none, it reads 0, as fullsnes says.
//! - **Power-on:** the RAM, the cache, the stack and what else is not known are 0, and no half has
//!   a page. Both waitstates are 3 (ikari_01, 2018-09-09). $7F52 is 1, which ikari_01's "leaving it
//!   at $01" suggests. A reset keeps the RAM and nothing else.
//!
//! # What is not there
//!
//! - **$7F52's effect:** it only matters where a cartridge has two ROM chips, which no header says. The
//!   ROM is always one block here, and repeats as its size needs.
//! - **The HiROM map,** which a pin selects. No game that is known uses it, and ikari_01 found that
//!   it mixes up the ROM's addresses.
//! - The pin that takes the ROM and RAM away from the chip.
#![forbid(unsafe_code)]

mod bus;
mod cpu;
mod ports;
mod state;
pub mod tables;
pub mod timing;

pub use bus::{Access, Half, Suspension, Work};
pub use cpu::{Cpu, Flags, Unknown};
pub use ports::{Ports, status};
pub use timing::Rate;

/// The size of the chip's data RAM.
pub const RAM_SIZE: usize = 0xC00;

/// The chip. All of it is plain data, and a copy goes on from the same cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cx4 {
    /// The processor.
    pub cpu: Cpu,
    /// The data RAM.
    pub ram: [u8; RAM_SIZE],
    /// The two halves of the program's cache.
    pub cache: [Half; 2],
    /// The main processor's registers.
    pub ports: Ports,
    /// What the chip is doing.
    pub work: Work,
    /// The cycle in which the next part of that begins. It means nothing more than the end of the
    /// last work if there is none.
    pub now: u64,
    /// The program's access to the cartridge that is not done yet.
    pub access: Option<Access>,
    /// Set while the chip is suspended.
    pub suspension: Option<Suspension>,
    /// Whether the interrupt line is active.
    pub irq_line: bool,
    /// Status bit 1.
    pub irq_waits: bool,
    /// Instructions that are not known.
    pub unknown: Unknown,
    /// How its cycles and the console's clocks compare.
    pub rate: Rate,
}

impl Cx4 {
    /// The chip at power-on, which is time 0.
    #[must_use]
    pub fn new(rate: Rate) -> Self {
        Self {
            cpu: Cpu::default(),
            ram: [0; RAM_SIZE],
            cache: [Half::default(); 2],
            ports: Ports::default(),
            work: Work::Idle,
            now: 0,
            access: None,
            suspension: None,
            irq_line: false,
            irq_waits: false,
            unknown: Unknown::default(),
            rate,
        }
    }

    /// Resets the chip at a time up to which it ran. The RAM and [`Cx4::unknown`] stay.
    pub fn reset(&mut self, clock: u64) {
        let (ram, unknown) = (self.ram, self.unknown);
        *self = Self { ram, unknown, now: self.rate.cycle(clock), ..Self::new(self.rate) };
    }

    /// Whether the interrupt line is active.
    #[must_use]
    pub fn irq(&self) -> bool {
        self.irq_line
    }

    /// Whether the chip does nothing, so that the main processor can use the ROM and the cartridge's
    /// RAM without it. Only a write to its registers can end this.
    #[must_use]
    pub fn is_quiet(&self) -> bool {
        self.work == Work::Idle && self.access.is_none()
    }
}
