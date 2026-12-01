//! The cycles that find an address.
//!
//! Each arm is one [`Addressing`], and each step in it is one cycle, as Bleakley's table has them.
//! The opcode's own cycle came before.

use crate::{Addressing, Bus, Spc700, decode};

impl Spc700 {
    /// Does one cycle of the addressing. Returns whether it was the last.
    #[inline]
    pub(crate) fn address_cycle(&mut self, bus: &mut impl Bus) -> bool {
        let step = self.step;
        match decode::TABLE[self.opcode as usize].0 {
            // These take no cycles, so `cycle` never comes here with them. Only a damaged state does.
            Addressing::None | Addressing::Immediate => bus.idle(),
            Addressing::Direct => {
                let offset = self.fetch(bus);
                self.addr = self.direct(offset);
            }
            Addressing::DirectX => return self.direct_indexed(bus, self.x),
            Addressing::DirectY => return self.direct_indexed(bus, self.y),
            Addressing::Absolute => return self.absolute(bus),
            Addressing::AbsoluteX => return self.absolute_indexed(bus, self.x),
            Addressing::AbsoluteY => return self.absolute_indexed(bus, self.y),
            Addressing::IndirectX => {
                self.dummy_fetch(bus);
                self.addr = self.direct(self.x);
            }
            Addressing::IndexedIndirect => match step {
                0 => {
                    self.operand = self.fetch(bus);
                    return false;
                }
                1 => {
                    bus.idle();
                    self.operand = self.operand.wrapping_add(self.x);
                    return false;
                }
                2 => {
                    self.data = bus.read(self.direct(self.operand));
                    return false;
                }
                _ => self.pointer_high(bus),
            },
            // The wait is after the pointer (Bleakley, 10, for loads and the store alike). The
            // tests have that for the store (D7). For the seven loads they have it before the
            // pointer. Bleakley's is used, as the only document that has this order. No
            // measurement was found that settles it. The last read is in the same cycle in both.
            Addressing::IndirectIndexed => match step {
                0 => {
                    self.operand = self.fetch(bus);
                    return false;
                }
                1 => {
                    self.data = bus.read(self.direct(self.operand));
                    return false;
                }
                2 => {
                    self.pointer_high(bus);
                    return false;
                }
                _ => {
                    bus.idle();
                    self.addr = self.addr.wrapping_add(u16::from(self.y));
                }
            },
            Addressing::DirectDirect => match step {
                0 => {
                    self.operand = self.fetch(bus);
                    return false;
                }
                1 => {
                    self.operand = bus.read(self.direct(self.operand));
                    return false;
                }
                _ => {
                    let offset = self.fetch(bus);
                    self.addr = self.direct(offset);
                }
            },
            Addressing::DirectImmediate => {
                let value = self.fetch(bus);
                if step == 0 {
                    self.operand = value;
                    return false;
                }
                self.addr = self.direct(value);
            }
            Addressing::IndirectIndirect => {
                if step == 0 {
                    self.dummy_fetch(bus);
                    return false;
                }
                self.operand = bus.read(self.direct(self.y));
                self.addr = self.direct(self.x);
            }
            Addressing::MemoryBit => {
                if !self.absolute(bus) {
                    return false;
                }
                // The address has 13 bits (fullsnes, "Addressing Modes"). The 3 above them are
                // the number of the bit.
                self.operand = (self.addr >> 13) as u8;
                self.addr &= 0x1FFF;
            }
        }
        true
    }

    #[inline]
    fn direct_indexed(&mut self, bus: &mut impl Bus, index: u8) -> bool {
        if self.step == 0 {
            self.operand = self.fetch(bus);
            return false;
        }
        bus.idle();
        self.addr = self.direct(self.operand.wrapping_add(index));
        true
    }

    #[inline]
    fn absolute(&mut self, bus: &mut impl Bus) -> bool {
        let value = self.fetch(bus);
        if self.step == 0 {
            self.operand = value;
            return false;
        }
        self.addr = u16::from_le_bytes([self.operand, value]);
        true
    }

    #[inline]
    fn absolute_indexed(&mut self, bus: &mut impl Bus, index: u8) -> bool {
        if self.step < 2 {
            self.absolute(bus);
            return false;
        }
        bus.idle();
        self.addr = self.addr.wrapping_add(u16::from(index));
        true
    }

    /// Reads the high byte of a pointer, whose low byte is in `data`. It is in the same page, also
    /// when the low byte is at its end (fullsnes, "Addressing Modes", and the tests).
    #[inline]
    fn pointer_high(&mut self, bus: &mut impl Bus) {
        let high = bus.read(self.direct(self.operand.wrapping_add(1)));
        self.addr = u16::from_le_bytes([self.data, high]);
    }
}
