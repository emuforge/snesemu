//! How long the SA-1's accesses take. **All that is guessed about it is in [`Costs::new`].**
//!
//! Documented (fullsnes): the SA-1 runs at 10.74 MHz, which is 2 master clocks for each cycle. It
//! can use memory at that rate, "or less" when the SNES uses the cartridge's memory too. The Super
//! Famicom Development Wiki ("SA-1") names three such cases: both use the ROM, both use BW-RAM, or
//! both use I-RAM. Neither says how long a wait is, and fullsnes calls the chip's timing
//! missing ("XXX").

use forge_state::state_struct;

/// The clocks of one cycle.
pub(crate) const CYCLE: u64 = 2;

/// How many clocks a byte takes in a normal DMA (fullsnes, "SA-1 DMA Transfers"): 10.74 MHz from
/// ROM to I-RAM, and 5.37 MHz for everything else.
pub(crate) const DMA_FAST: u64 = 2;
pub(crate) const DMA_SLOW: u64 = 4;

/// How many more clocks an access takes when something else uses the same memory. A guess.
const WAIT: u64 = CYCLE;

/// The longest step, in clocks: a 16-bit instruction like `INC a,x` on BW-RAM, with its code in
/// BW-RAM and waits everywhere. It has 7 accesses and 2 internal cycles.
pub(crate) const LONGEST: u64 = 7 * (2 * CYCLE + WAIT) + 2 * CYCLE;

/// The fewest clocks from the start of a step to its first write, in its third cycle: `STA d` and
/// PHA with 8 bits, and the sequence that enters an interrupt. No instruction writes earlier.
pub(crate) const FIRST_WRITE: u64 = 3 * CYCLE;

/// Kinds of memory in the cartridge that something uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    /// The ROM.
    pub rom: bool,
    /// BW-RAM, also as a bitmap.
    pub bw_ram: bool,
    /// I-RAM.
    pub i_ram: bool,
}
state_struct!(Uses { rom, bw_ram, i_ram });

/// How many clocks an access to each kind of memory takes now. Registers, addresses that have
/// nothing, and internal cycles always take one cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Costs {
    pub rom: u64,
    pub bw_ram: u64,
    pub i_ram: u64,
}

impl Costs {
    /// The only place with the rule. `main` is what the main processor uses, and `dma` what a
    /// normal DMA with priority uses.
    ///
    /// These are guesses:
    /// - **BW-RAM takes two cycles.** The documents give that rate for DMA only.
    /// - **A shared memory takes one more cycle for each access.** This is one wait, also when
    ///   both the main processor and DMA use it.
    /// - A DMA never waits, and one without priority (DCNT bit 6) makes nothing wait.
    /// - The console's refresh does not stop the SA-1.
    pub(crate) fn new(main: Uses, dma: Uses) -> Self {
        let cost = |clocks, shared| if shared { clocks + WAIT } else { clocks };
        Self {
            rom: cost(CYCLE, main.rom || dma.rom),
            bw_ram: cost(2 * CYCLE, main.bw_ram || dma.bw_ram),
            i_ram: cost(CYCLE, main.i_ram || dma.i_ram),
        }
    }
}
