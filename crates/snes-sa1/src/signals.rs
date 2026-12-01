//! Control, messages, interrupts and vectors between the two processors: $2200 to $220F, $2300
//! and $2301. From fullsnes, "SA-1 Interrupt/Control", for both sides.
//!
//! These are guesses, as it does not say or only asks:
//!
//! - A 0 in the bits that raise an interrupt changes nothing.
//! - Interrupts that are off still set their flags. (It says that it "sounds" so.)
//! - **The reset bit** stops and resets only the SA-1's processor. The chip's registers, timer
//!   and DMA go on.
//! - **The wait bit** stops only the processor.
//! - **NMI is an edge** of its flag and its switch together, as in the main processor. So the next
//!   one comes only after the flag was cleared, or its switch was off.

use forge_state::state_struct;

use crate::timing::CYCLE;

/// The bits of CFR, CIE and CIC, and of CCNT for the first and last.
pub(crate) mod own {
    pub const MAIN_IRQ: u8 = 0x80;
    pub const TIMER: u8 = 0x40;
    pub const DMA: u8 = 0x20;
    pub const NMI: u8 = 0x10;
    pub const IRQS: u8 = MAIN_IRQ | TIMER | DMA;
}

/// The bits of SFR, SIE and SIC, and of SCNT for the first.
pub(crate) mod main {
    pub const IRQ: u8 = 0x80;
    pub const CONVERSION: u8 = 0x20;
    pub const IRQS: u8 = IRQ | CONVERSION;
}

/// Bits of CCNT, the SA-1's control.
const RESET: u8 = 0x20;
const WAIT: u8 = 0x40;
/// Bits of SCNT: the main processor's vectors that are replaced.
const NMI_VECTOR: u8 = 0x10;
const IRQ_VECTOR: u8 = 0x40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Signals {
    /// CCNT.
    control: u8,
    /// CRV, CNV and CIV.
    vectors: [u8; 6],
    /// CFR's flags, and CIE.
    pub flags: u8,
    pub enabled: u8,
    /// The NMI input, and its latch.
    nmi_line: bool,
    pub nmi_latch: bool,
    /// SCNT.
    main_control: u8,
    /// SNV and SIV.
    main_vectors: [u8; 4],
    /// SFR's flags, and SIE.
    pub main_flags: u8,
    pub main_enabled: u8,
}
state_struct!(Signals {
    control,
    vectors,
    flags,
    enabled,
    nmi_line,
    nmi_latch,
    main_control,
    main_vectors,
    main_flags,
    main_enabled,
});

impl Signals {
    /// When the console is turned on. What has no documented value is 0.
    pub(crate) const POWER_ON: Self = Self {
        control: RESET,
        vectors: [0; 6],
        flags: 0,
        enabled: 0,
        nmi_line: false,
        nmi_latch: false,
        main_control: 0,
        main_vectors: [0; 4],
        main_flags: 0,
        main_enabled: 0,
    };

    /// Whether they can be like this: they were loaded. There are no other flags, and the latch is
    /// set with the line.
    pub(crate) fn is_sane(&self) -> bool {
        let line = self.flags & self.enabled & own::NMI != 0;
        self.flags & !(own::IRQS | own::NMI) == 0
            && self.main_flags & !main::IRQS == 0
            && self.nmi_line == line
    }

    /// The console's reset. The vectors have no documented value, and stay.
    pub(crate) fn reset(&mut self) {
        let (vectors, main_vectors) = (self.vectors, self.main_vectors);
        *self = Self { vectors, main_vectors, ..Self::POWER_ON };
    }

    /// Whether neither reset nor wait stops the SA-1's processor.
    pub(crate) fn runs(&self) -> bool {
        self.control & (RESET | WAIT) == 0
    }

    /// Writes CCNT, and says whether the SA-1's processor leaves its reset.
    pub(crate) fn write_control(&mut self, value: u8) -> bool {
        let leaves_reset = self.control & !value & RESET != 0;
        self.control = value;
        if leaves_reset {
            self.nmi_latch = false;
        }
        self.flags |= value & (own::MAIN_IRQ | own::NMI);
        self.update_nmi();
        leaves_reset
    }

    /// When the SA-1's processor starts after it was stopped: on one of its cycles.
    pub(crate) fn start_time(clock: u64) -> u64 {
        clock.next_multiple_of(CYCLE)
    }

    /// Writes SCNT.
    pub(crate) fn write_main_control(&mut self, value: u8) {
        self.main_control = value;
        self.main_flags |= value & main::IRQ;
    }

    /// Writes CIE.
    pub(crate) fn write_enabled(&mut self, value: u8) {
        self.enabled = value;
        self.update_nmi();
    }

    /// Writes CIC.
    pub(crate) fn clear(&mut self, value: u8) {
        self.flags &= !value;
        self.update_nmi();
    }

    fn update_nmi(&mut self) {
        let line = self.flags & self.enabled & own::NMI != 0;
        self.nmi_latch |= line && !self.nmi_line;
        self.nmi_line = line;
    }

    /// Writes a byte of CRV, CNV and CIV, $2203 to $2208.
    pub(crate) fn write_vector(&mut self, register: u16, value: u8) {
        self.vectors[usize::from(register - 0x2203) % 6] = value;
    }

    /// Writes a byte of SNV and SIV, $220C to $220F.
    pub(crate) fn write_main_vector(&mut self, register: u16, value: u8) {
        self.main_vectors[usize::from(register & 3)] = value;
    }

    /// CFR, with these flags.
    pub(crate) fn read_flags(&self, flags: u8) -> u8 {
        flags | self.control & 0x0F
    }

    /// SFR.
    pub(crate) fn read_main_flags(&self) -> u8 {
        self.main_flags | self.main_control & (0x0F | NMI_VECTOR | IRQ_VECTOR)
    }

    /// Whether the main processor's IRQ line is active.
    pub(crate) fn main_irq(&self) -> bool {
        self.main_flags & self.main_enabled & main::IRQS != 0
    }

    /// A byte of one of the SA-1's own vectors, which are never in ROM. Those of BRK and COP are.
    /// In emulation mode, BRK uses the same address as IRQ, and so it gets that vector. This
    /// follows from the address, and no document says it.
    pub(crate) fn vector(&self, address: u32) -> Option<u8> {
        let vector = match address & 0xFF_FFFE {
            0xFFFC => 0,
            0xFFEA | 0xFFFA => 2,
            0xFFEE | 0xFFFE => 4,
            _ => return None,
        };
        Some(self.vectors[vector + (address & 1) as usize])
    }

    /// A byte of one of the main processor's vectors, if it is replaced. Only the ones of native
    /// mode can be (fullsnes: $FFEA and $FFEE).
    pub(crate) fn main_vector(&self, address: u32) -> Option<u8> {
        let (bit, vector) = match address & 0xFF_FFFE {
            0xFFEA => (NMI_VECTOR, 0),
            0xFFEE => (IRQ_VECTOR, 2),
            _ => return None,
        };
        (self.main_control & bit != 0).then(|| self.main_vectors[vector + (address & 1) as usize])
    }
}
