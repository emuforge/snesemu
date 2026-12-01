//! The addressing modes: the cycles that work out where an operand is.
//!
//! The order of the cycles is that of the data sheet's table 5-7, and each function names
//! its row. The rules for wrapping are in chapters 3 and 7 of the data sheet, in anomie's
//! "Instruction Wrapping" and in chapter 5 of Clark's "65C816 Opcodes".

use crate::{Bus, Cpu, flag};

/// Where the two bytes of an operand are. An 8-bit operand only has the first.
#[derive(Clone, Copy)]
pub(crate) struct Operand {
    pub low: u32,
    pub high: u32,
}

/// What an instruction does with its operand. The indexed modes can skip a cycle for a
/// read, and never for anything else.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    /// It writes it, or reads, changes and writes it.
    Write,
}

/// An operand anywhere. Its second byte can be in the next bank.
#[inline]
fn anywhere(address: u32) -> Operand {
    Operand { low: address & 0xff_ffff, high: address.wrapping_add(1) & 0xff_ffff }
}

/// An operand in the direct page or on the stack. It stays in bank 0.
#[inline]
fn in_bank_0(address: u16) -> Operand {
    Operand { low: u32::from(address), high: u32::from(address.wrapping_add(1)) }
}

/// Puts an address together from its bytes.
#[inline]
fn long(low: u8, high: u8, bank: u8) -> u32 {
    u32::from_le_bytes([low, high, bank, 0])
}

impl Cpu {
    /// An address in the data bank.
    #[inline]
    fn data_address(&self, offset: u16) -> u32 {
        u32::from(self.dbr) << 16 | u32::from(offset)
    }

    /// Whether the direct page wraps like the zero page of a 6502. It does in emulation
    /// mode when the low byte of D is 0, for the modes that a 6502 or 65C02 has (data
    /// sheet, 7.2).
    #[inline]
    fn direct_page_wraps(&self) -> bool {
        self.e && self.d & 0x00ff == 0
    }

    /// Reads the offset into the direct page. This takes another cycle if the low byte of
    /// D is not 0 (note 2 of table 5-7).
    #[inline]
    fn direct_offset<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let offset = self.fetch(bus);
        if self.d & 0x00ff != 0 {
            bus.idle();
        }
        u16::from(offset)
    }

    /// Adds an index to an offset into the direct page.
    #[inline]
    fn direct_index(&self, offset: u16, index: u16) -> u16 {
        if self.direct_page_wraps() {
            self.d | (offset.wrapping_add(index) & 0x00ff)
        } else {
            self.d.wrapping_add(offset).wrapping_add(index)
        }
    }

    /// Reads a 16-bit pointer from the direct page, for the modes that a 6502 or 65C02
    /// has.
    ///
    /// **Sources differ** about `(d,x)` in emulation mode when the low byte of D is not 0
    /// and the pointer starts at the end of a page. Here its second byte is in the next
    /// page: the data sheet (7.2.3), Clark (5.11) and SingleStepTests' set (264 cases) say
    /// so. anomie does too, as "theoretically". The README of gilyon's test ROM
    /// (<https://github.com/gilyon/snes-tests>, `cputest`) says that it is at the start
    /// of the same page, in this mode only. None of them names a run on a console, so
    /// this is open.
    #[inline]
    fn direct_pointer<B: Bus>(&mut self, bus: &mut B, address: u16) -> u16 {
        let next = if self.direct_page_wraps() {
            self.d | (address.wrapping_add(1) & 0x00ff)
        } else {
            address.wrapping_add(1)
        };
        let low = bus.read(u32::from(address));
        let high = bus.read(u32::from(next));
        u16::from_le_bytes([low, high])
    }

    /// Reads a 24-bit pointer from the direct page. This never wraps in the page, also in
    /// emulation mode (data sheet, 7.2).
    #[inline]
    fn direct_pointer_long<B: Bus>(&mut self, bus: &mut B) -> u32 {
        let address = self.d.wrapping_add(self.direct_offset(bus));
        let low = bus.read(u32::from(address));
        let high = bus.read(u32::from(address.wrapping_add(1)));
        let bank = bus.read(u32::from(address.wrapping_add(2)));
        long(low, high, bank)
    }

    /// Adds an index to a 16-bit address in the data bank, which can reach the next bank.
    /// This takes another cycle for a write, for a 16-bit index, and when it crosses a
    /// page (note 4 of table 5-7).
    #[inline]
    fn data_index<B: Bus>(
        &mut self,
        bus: &mut B,
        base: u16,
        index: u16,
        access: Access,
    ) -> Operand {
        let crosses = (base & 0x00ff) + (index & 0x00ff) > 0x00ff;
        if access == Access::Write || self.p & flag::X == 0 || crosses {
            bus.idle();
        }
        anywhere(self.data_address(base) + u32::from(index))
    }

    /// `a` (1a, 1d).
    #[inline]
    pub(crate) fn absolute<B: Bus>(&mut self, bus: &mut B) -> Operand {
        let offset = self.fetch_word(bus);
        anywhere(self.data_address(offset))
    }

    /// `a,x` (6a, 6b).
    #[inline]
    pub(crate) fn absolute_x<B: Bus>(&mut self, bus: &mut B, access: Access) -> Operand {
        let base = self.fetch_word(bus);
        self.data_index(bus, base, self.x, access)
    }

    /// `a,y` (7).
    #[inline]
    pub(crate) fn absolute_y<B: Bus>(&mut self, bus: &mut B, access: Access) -> Operand {
        let base = self.fetch_word(bus);
        self.data_index(bus, base, self.y, access)
    }

    /// `al` (4a).
    #[inline]
    pub(crate) fn absolute_long<B: Bus>(&mut self, bus: &mut B) -> Operand {
        let [low, high] = self.fetch_word(bus).to_le_bytes();
        let bank = self.fetch(bus);
        anywhere(long(low, high, bank))
    }

    /// `al,x` (5).
    #[inline]
    pub(crate) fn absolute_long_x<B: Bus>(&mut self, bus: &mut B) -> Operand {
        let base = self.absolute_long(bus).low;
        anywhere(base + u32::from(self.x))
    }

    /// `d` (10a, 10b).
    #[inline]
    pub(crate) fn direct<B: Bus>(&mut self, bus: &mut B) -> Operand {
        let offset = self.direct_offset(bus);
        in_bank_0(self.d.wrapping_add(offset))
    }

    /// `d,x` and `d,y` (16a, 16b, 17).
    #[inline]
    pub(crate) fn direct_indexed<B: Bus>(&mut self, bus: &mut B, index: u16) -> Operand {
        let offset = self.direct_offset(bus);
        bus.idle();
        in_bank_0(self.direct_index(offset, index))
    }

    /// `(d)` (12).
    #[inline]
    pub(crate) fn direct_indirect<B: Bus>(&mut self, bus: &mut B) -> Operand {
        let offset = self.direct_offset(bus);
        let pointer = self.direct_pointer(bus, self.d.wrapping_add(offset));
        anywhere(self.data_address(pointer))
    }

    /// `(d,x)` (11).
    #[inline]
    pub(crate) fn direct_x_indirect<B: Bus>(&mut self, bus: &mut B) -> Operand {
        let offset = self.direct_offset(bus);
        bus.idle();
        let pointer = self.direct_pointer(bus, self.direct_index(offset, self.x));
        anywhere(self.data_address(pointer))
    }

    /// `(d),y` (13).
    #[inline]
    pub(crate) fn direct_indirect_y<B: Bus>(&mut self, bus: &mut B, access: Access) -> Operand {
        let offset = self.direct_offset(bus);
        let pointer = self.direct_pointer(bus, self.d.wrapping_add(offset));
        self.data_index(bus, pointer, self.y, access)
    }

    /// `[d]` (15).
    #[inline]
    pub(crate) fn direct_indirect_long<B: Bus>(&mut self, bus: &mut B) -> Operand {
        anywhere(self.direct_pointer_long(bus))
    }

    /// `[d],y` (14).
    #[inline]
    pub(crate) fn direct_indirect_long_y<B: Bus>(&mut self, bus: &mut B) -> Operand {
        anywhere(self.direct_pointer_long(bus) + u32::from(self.y))
    }

    /// `d,s` (23). It can leave page 1 in emulation mode too.
    #[inline]
    pub(crate) fn stack_relative<B: Bus>(&mut self, bus: &mut B) -> Operand {
        let offset = self.fetch(bus);
        bus.idle();
        in_bank_0(self.s.wrapping_add(u16::from(offset)))
    }

    /// `(d,s),y` (24). Its pointer can leave page 1 in emulation mode too.
    #[inline]
    pub(crate) fn stack_relative_indirect_y<B: Bus>(&mut self, bus: &mut B) -> Operand {
        let pointer = self.stack_relative(bus);
        let low = bus.read(pointer.low);
        let high = bus.read(pointer.high);
        bus.idle();
        let base = self.data_address(u16::from_le_bytes([low, high]));
        anywhere(base + u32::from(self.y))
    }
}
