//! How long everything takes. **All of the chip's timing is here.**
//!
//! fullsnes calls it "100% unknown", but ikari_01 measured it later, and the numbers here are from
//! there. Cycles are 50 ns (20 MHz). Where nothing was measured, it is the one rule that **each
//! thing takes one cycle, and the cartridge's waitstates come on top. This is a guess for:** what
//! $7F40-$7F5F start (they begin in the next cycle, and nothing comes before the first byte or
//! after the last), the instructions that ikari_01 did not time, and writing IP.

/// Most instructions, such as arithmetic, the data RAM and ROM, and a jump or call that is not taken.
/// A skipped instruction takes as long (ikari_01, "Instruction cycles").
pub const INSTRUCTION: u64 = 1;

/// A jump or call that is taken, and a return, near or far (ikari_01). Loading a page
/// comes after it: that this is on top is a guess.
pub const JUMP: u64 = 3;

/// How many cycles one unit of $7F56 to $7F5C suspends the chip (ikari_01).
pub const SUSPEND: u64 = 32;

/// One byte from or to the cartridge (ikari_01, "Instruction cycles" and 2018-09-09: 4 waitstates
/// take 250 ns). A page takes 512 times this.
///
/// [`Cx4::read`](crate::Cx4::read) has 0 for the main processor for as long. $1C00 waits for the
/// end, and always takes a cycle itself. This gives all the times that ikari_01 has for $612E
/// followed by $1C00, with 0, 1, 2 and 4 waitstates, with and without $4000 between the two.
#[must_use]
pub const fn cartridge(waitstates: u8) -> u64 {
    1 + waitstates as u64
}

/// One byte of a DMA. Where one side is the chip's RAM, reading and writing are done at the same
/// time. Between the ROM and the cartridge's RAM, one comes after the other (nocash,
/// 2018-09-07, which ikari_01 confirmed on 2018-09-09).
#[must_use]
pub const fn dma(from: Option<u8>, to: Option<u8>) -> u64 {
    match (from, to) {
        (Some(from), Some(to)) => cartridge(from) + cartridge(to),
        (Some(waitstates), None) | (None, Some(waitstates)) => cartridge(waitstates),
        (None, None) => 1,
    }
}

/// How many of the chip's cycles there are in how many of the console's master clocks. The chip
/// never has more cycles than the console has clocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    cycles: u32,
    clocks: u32,
}

impl Rate {
    /// 20 MHz, and 945/44 MHz (SNESdev Wiki, "Timing").
    pub const NTSC: Self = Self { cycles: 176, clocks: 189 };
    /// 20 MHz, and 21.281370 MHz (SNESdev Wiki, "Timing").
    pub const PAL: Self = Self { cycles: 2_000_000, clocks: 2_128_137 };

    /// The first cycle that does not start before a time. All cycles below it start before it.
    #[must_use]
    pub fn cycle(self, clock: u64) -> u64 {
        match clock.checked_mul(self.cycles.into()) {
            Some(product) => product.div_ceil(self.clocks.into()),
            None => {
                (u128::from(clock) * u128::from(self.cycles)).div_ceil(self.clocks.into()) as u64
            }
        }
    }

    /// The first time after the start of a cycle: the first that [`Rate::cycle`] puts after it.
    #[must_use]
    pub fn after(self, cycle: u64) -> u64 {
        let clock = u128::from(cycle) * u128::from(self.clocks) / u128::from(self.cycles) + 1;
        u64::try_from(clock).unwrap_or(u64::MAX)
    }
}
