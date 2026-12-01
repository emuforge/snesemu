//! The port through which the main processor reads the data ROM, $4810-$481A.
//!
//! fullsnes' "SPC7110 Direct Data ROM Access" has all of this, and Dark Force's document has the same.
//! [`Port::write`] takes over a new mode only when both $4814 and $4815 were written, in any
//! order, as both say. Then that can also add the offset to the base.
//!
//! **Not emulated:** fullsnes says that "reportedly" the port does nothing at first. Writing something
//! other than 0 to $4813 turns it on, and so does something that is not known. As not every way
//! to turn it on is known, it is always on here.
//!
//! **Guesses:** a read of $4818 gives its value ("performs action instead of returning value,
//! unknown purpose"). A write of $4814 or $4815 counts for the pair also when $4818 is written
//! between them.

use crate::map::data_byte;

/// The bits of the mode.
mod mode {
    /// $4810 adds the step, and not 1.
    pub const STEP: u8 = 0x01;
    /// $4810 reads at base and offset.
    pub const OFFSET: u8 = 0x02;
    pub const SIGNED_STEP: u8 = 0x04;
    pub const SIGNED_OFFSET: u8 = 0x08;
    /// $4810 adds to the offset, and not to the base.
    pub const TO_OFFSET: u8 = 0x10;
    /// What adds the offset to the base: these two bits.
    pub const ADD: u8 = 0x60;
    /// Both $4814 and $4815 were written. Only $4814 is added.
    pub const ADD_BYTE: u8 = 0x20;
    /// The same, with both.
    pub const ADD_WORD: u8 = 0x40;
    /// $481A was read.
    pub const ADD_AFTER_READ: u8 = 0x60;
}

/// The registers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Port {
    /// $4811-$4813.
    base: u32,
    /// $4814-$4815.
    offset: [u8; 2],
    /// $4816-$4817.
    step: [u8; 2],
    /// $4818 as it was written, and as it is used.
    next_mode: u8,
    mode: u8,
    /// Which of $4814 (bit 0) and $4815 (bit 1) were written since both last were.
    written: u8,
}

/// 16 bits as 24, which can be signed.
const fn extended(value: u16, signed: bool) -> u32 {
    (if signed { value as i16 as i32 as u32 } else { value as u32 }) & 0xFF_FFFF
}

impl Port {
    const fn has(&self, bit: u8) -> bool {
        self.mode & bit != 0
    }

    fn offset(&self) -> u32 {
        extended(u16::from_le_bytes(self.offset), self.has(mode::SIGNED_OFFSET))
    }

    fn add_to_base(&mut self, value: u32) {
        self.base = (self.base + value) & 0xFF_FFFF;
    }

    /// Reads $4810 and so on. `register` is 0 to 8, or 10.
    pub fn read(&mut self, register: u32, rom: &[u8]) -> u8 {
        match register {
            0x0 => self.read_and_step(rom),
            0x1..=0x3 => self.base.to_le_bytes()[register as usize - 1],
            0x4..=0x5 => self.offset[register as usize - 4],
            0x6..=0x7 => self.step[register as usize - 6],
            0x8 => self.next_mode,
            _ => {
                let offset = self.offset();
                let byte = data_byte((self.base + offset) & 0xFF_FFFF, rom);
                if self.mode & mode::ADD == mode::ADD_AFTER_READ {
                    self.add_to_base(offset);
                }
                byte
            }
        }
    }

    fn read_and_step(&mut self, rom: &[u8]) -> u8 {
        let offset = if self.has(mode::OFFSET) { self.offset() } else { 0 };
        let byte = data_byte((self.base + offset) & 0xFF_FFFF, rom);
        let step = if self.has(mode::STEP) { u16::from_le_bytes(self.step) } else { 1 };
        if self.has(mode::TO_OFFSET) {
            self.offset = u16::from_le_bytes(self.offset).wrapping_add(step).to_le_bytes();
        } else {
            let signed = self.has(mode::STEP) && self.has(mode::SIGNED_STEP);
            self.add_to_base(extended(step, signed));
        }
        byte
    }

    /// Writes one of them.
    pub fn write(&mut self, register: u32, value: u8) {
        match register {
            0x1..=0x3 => {
                let mut bytes = self.base.to_le_bytes();
                bytes[register as usize - 1] = value;
                self.base = u32::from_le_bytes(bytes);
            }
            0x4..=0x5 => {
                self.offset[register as usize - 4] = value;
                self.written |= 1 << (register - 4);
                if self.written == 3 {
                    (self.written, self.mode) = (0, self.next_mode);
                    self.after_offset();
                }
            }
            0x6..=0x7 => self.step[register as usize - 6] = value,
            0x8 => self.next_mode = value,
            _ => {}
        }
    }

    fn after_offset(&mut self) {
        match self.mode & mode::ADD {
            mode::ADD_BYTE => {
                let [low, _] = self.offset;
                let signed = self.has(mode::SIGNED_OFFSET);
                let word = if signed { low as i8 as u16 } else { low.into() };
                self.add_to_base(extended(word, signed));
            }
            mode::ADD_WORD => self.add_to_base(self.offset()),
            _ => {}
        }
    }
}

impl forge_state::Stateful for Port {
    fn state(&mut self, io: &mut forge_state::StateIo) {
        let Self { base, offset, step, next_mode, mode, written } = self;
        base.state(io);
        *base &= 0xFF_FFFF;
        offset.state(io);
        step.state(io);
        next_mode.state(io);
        mode.state(io);
        written.state(io);
        *written &= 3;
    }
}
