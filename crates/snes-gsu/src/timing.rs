//! How long things take.
//!
//! fullsnes has a range of cycles for each instruction from the code cache ("GSU-n CPU MOV
//! Opcodes", "ALU Opcodes" and "JMP and Prefix Opcodes", column "Clks"). Those are used. What
//! is outside of them is in "GSU-n CPU Misc", "Uncached ROM/RAM-Read-Timings":
//!
//! - A byte from the ROM takes **3 cycles at 10.7 MHz and 5 at 21.4 MHz**, and a word to the
//!   RAM takes 10 at 21.4 MHz.
//! - It says "possibly" that all accesses take the same time for a byte, and twice that
//!   for a word. **That is a guess, and it is used here.** The bus to the RAM has 8 bits
//!   ("Pinouts GSU Chips"), so a word is two accesses.
//! - It has a question mark at 3 cycles for a byte of code at both speeds. With the guess
//!   above, it is 5 at 21.4 MHz, as for any other byte. **Also a guess.**
//!
//! Its ranges fit this, at 10.7 MHz:
//!
//! - **PLOT takes up to 48 cycles:** 16 accesses of 3, to read and write 8 planes.
//! - **RPIX takes up to 74:** these 48, 8 more accesses, and 2 for ALT1 and RPIX.
//!   Its least, 20, is not reached here: with nothing to write, it is 8 with 4 colours.
//! - **STW takes up to 6:** the two accesses of the word before it.
//! - **LDW takes 7:** 1, and two accesses. LDB, LM and LMS take one cycle more than this rule
//!   gives. Here they do too, and at 21.4 MHz their accesses are slower. **That
//!   the table is for 10.7 MHz is our conclusion.**
//! - **GETB takes up to 6, and GETBH, GETBL and GETBS, with their prefix, too.** Both fit when
//!   the ROM buffer takes one access and one more cycle, at 21.4 MHz. At 10.7 MHz, that is 4
//!   cycles, which is also how long CACHE has to stay away from a change of R14 ("GSU-n Other
//!   Caches").
//!
//! Not everything fits: the most for STB, SM and SMS is their own time and the wait, where
//! here the wait for an earlier write also runs while the instruction is fetched.
//!
//! **Guesses, the simplest there is:** something that waits starts when the bus is free. The
//! RAM buffer and the second pixel cache take turns in the order in which they were filled. A
//! fetch or a read from a memory waits for the buffers that use it. Reading code from the cache
//! does not.

/// The most time, in master clocks, from an instruction's start until the next one can
/// start. This is how early what it does can be seen ([why](crate#time)).
///
/// The longest is RPIX from RAM: 31 accesses to end a line and load the start of another, after
/// up to 18 to wait for the RAM buffer and the second pixel cache, and 24 to write the first
/// pixel cache and read 8 planes. With what is left of other instructions (2 more fetches, 8
/// cycles), that is below 100 accesses of 6 clocks.
pub const LONGEST: u64 = 600;

/// Times at a speed, in master clocks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pace {
    /// A cycle.
    pub cycle: u64,
    /// A byte from or to the ROM or the RAM.
    pub access: u64,
}

impl Pace {
    /// CLSR chooses between 10.7 and 21.4 MHz (fullsnes, "GSU-n General I/O Ports").
    pub const fn new(fast: bool) -> Self {
        if fast { Self { cycle: 1, access: 5 } } else { Self { cycle: 2, access: 2 * 3 } }
    }

    /// How long the ROM buffer takes to read.
    pub const fn rom_buffer(self) -> u64 {
        self.access + self.cycle
    }
}
