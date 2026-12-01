//! Where the chip's two registers are, for each kind of board.

/// One of the chip's two registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    /// DR: commands, inputs and outputs.
    Data,
    /// SR: the status, which can only be read.
    Status,
}

/// How a board connects the chip. The core chooses it from what it knows of the cartridge.
///
/// All are from fullsnes, "NEC uPD77C25 - Registers & Flags & Overview" ("DSP Mapping" and "SNES
/// I/O Ports"). The SNESdev Wiki's "DSP-1" has only two: [`LoRom30`](Self::LoRom30), and the first
/// half of [`HiRom00To1F`](Self::HiRom00To1F) (banks $00-0F). Each is also in the banks $80 higher.
/// fullsnes itself says that some of its board names may be wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wiring {
    /// LoROM with 1 MB and no RAM: banks $30-3F, data at $8000-BFFF, status at $C000-FFFF.
    LoRom30,
    /// LoROM with 1 MB and RAM: banks $20-3F, otherwise the same. In fullsnes' table of boards,
    /// it is only on those of the DSP-2 and DSP-3.
    LoRom20,
    /// LoROM with 2 MB and RAM: banks $60-6F, data at $0000-3FFF, status at $4000-7FFF. fullsnes
    /// says that it was only planned, or a prototype. That was not checked. **fullsnes names the
    /// maker's manual as a source for this one,** so an owner has to decide whether it stays.
    LoRom60,
    /// HiROM: banks $00-1F, data at $6000-6FFF, status at $7000-7FFF.
    HiRom00To1F,
    /// HiROM with the MAD-2 address decoder: banks $00-0F and $20-2F, otherwise the same.
    /// fullsnes' table of boards has both, and its table of ports only $00-0F.
    HiRom00To0F,
}

impl Wiring {
    /// The register at a 24-bit address, or `None` when the address is not the chip's. Where
    /// there is one, the chip answers and the ROM does not.
    #[must_use]
    pub fn port(self, address: u32) -> Option<Port> {
        let bank = address >> 16 & 0x7F;
        let offset = address & 0xFFFF;
        let (banks, data, status) = match self {
            Self::LoRom30 => ((0x30..0x40).contains(&bank), 0x8000..0xC000, 0xC000..0x1_0000),
            Self::LoRom20 => ((0x20..0x40).contains(&bank), 0x8000..0xC000, 0xC000..0x1_0000),
            Self::LoRom60 => ((0x60..0x70).contains(&bank), 0x0000..0x4000, 0x4000..0x8000),
            Self::HiRom00To1F => (bank < 0x20, 0x6000..0x7000, 0x7000..0x8000),
            Self::HiRom00To0F => (bank & 0x50 == 0, 0x6000..0x7000, 0x7000..0x8000),
        };
        if !banks {
            None
        } else if data.contains(&offset) {
            Some(Port::Data)
        } else if status.contains(&offset) {
            Some(Port::Status)
        } else {
            None
        }
    }
}
