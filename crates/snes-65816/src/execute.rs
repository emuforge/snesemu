//! The 256 instructions.
//!
//! The order of the cycles is that of the data sheet's table 5-7. Its rows are named where
//! an instruction has one of its own. Each instruction calls [`Cpu::sample`] just before
//! its last cycle.

use crate::address::{Access, Operand};
use crate::alu::{self, Sum};
use crate::{BRK, Bus, COP, Cpu, flag};

use Access::{Read, Write};

/// What ASL, ROL, INC and so on do to a value. With 8 bits (the last argument is false), its
/// high byte is 0, and that of the result is not used.
type Change = fn(&mut Cpu, u16, bool) -> u16;

impl Cpu {
    /// Runs an instruction whose opcode was read.
    pub(crate) fn execute<B: Bus>(&mut self, bus: &mut B, opcode: u8) {
        /// Reads an operand as wide as A, and passes it to an instruction.
        macro_rules! with_a {
            ($instruction:ident, $mode:ident $(, $argument:expr)*) => {{
                let operand = self.$mode(bus $(, $argument)*);
                let value = self.load(bus, operand, self.a_is_wide());
                self.$instruction(value);
            }};
        }
        /// The same for an operand as wide as X and Y.
        macro_rules! with_index {
            ($instruction:ident, $mode:ident $(, $argument:expr)*) => {{
                let operand = self.$mode(bus $(, $argument)*);
                let value = self.load(bus, operand, self.index_is_wide());
                self.$instruction(value);
            }};
        }
        /// Writes a register as wide as A.
        macro_rules! store_a {
            ($value:expr, $mode:ident $(, $argument:expr)*) => {{
                let operand = self.$mode(bus $(, $argument)*);
                self.store(bus, operand, $value, self.a_is_wide());
            }};
        }
        /// Writes a register as wide as X and Y.
        macro_rules! store_index {
            ($value:expr, $mode:ident $(, $argument:expr)*) => {{
                let operand = self.$mode(bus $(, $argument)*);
                self.store(bus, operand, $value, self.index_is_wide());
            }};
        }
        /// Reads an operand, changes it and writes it.
        macro_rules! modify {
            ($change:ident, $mode:ident $(, $argument:expr)*) => {{
                let operand = self.$mode(bus $(, $argument)*);
                self.modify(bus, operand, Self::$change);
            }};
        }
        /// Passes an immediate operand as wide as A to an instruction.
        macro_rules! immediate_a {
            ($instruction:ident) => {{
                let value = self.immediate(bus, self.a_is_wide());
                self.$instruction(value);
            }};
        }
        /// Passes an immediate operand as wide as X and Y to an instruction.
        macro_rules! immediate_index {
            ($instruction:ident) => {{
                let value = self.immediate(bus, self.index_is_wide());
                self.$instruction(value);
            }};
        }

        match opcode {
            0x09 => immediate_a!(ora),
            0x05 => with_a!(ora, direct),
            0x15 => with_a!(ora, direct_indexed, self.x),
            0x0d => with_a!(ora, absolute),
            0x1d => with_a!(ora, absolute_x, Read),
            0x19 => with_a!(ora, absolute_y, Read),
            0x0f => with_a!(ora, absolute_long),
            0x1f => with_a!(ora, absolute_long_x),
            0x12 => with_a!(ora, direct_indirect),
            0x01 => with_a!(ora, direct_x_indirect),
            0x11 => with_a!(ora, direct_indirect_y, Read),
            0x07 => with_a!(ora, direct_indirect_long),
            0x17 => with_a!(ora, direct_indirect_long_y),
            0x03 => with_a!(ora, stack_relative),
            0x13 => with_a!(ora, stack_relative_indirect_y),

            0x29 => immediate_a!(and),
            0x25 => with_a!(and, direct),
            0x35 => with_a!(and, direct_indexed, self.x),
            0x2d => with_a!(and, absolute),
            0x3d => with_a!(and, absolute_x, Read),
            0x39 => with_a!(and, absolute_y, Read),
            0x2f => with_a!(and, absolute_long),
            0x3f => with_a!(and, absolute_long_x),
            0x32 => with_a!(and, direct_indirect),
            0x21 => with_a!(and, direct_x_indirect),
            0x31 => with_a!(and, direct_indirect_y, Read),
            0x27 => with_a!(and, direct_indirect_long),
            0x37 => with_a!(and, direct_indirect_long_y),
            0x23 => with_a!(and, stack_relative),
            0x33 => with_a!(and, stack_relative_indirect_y),

            0x49 => immediate_a!(eor),
            0x45 => with_a!(eor, direct),
            0x55 => with_a!(eor, direct_indexed, self.x),
            0x4d => with_a!(eor, absolute),
            0x5d => with_a!(eor, absolute_x, Read),
            0x59 => with_a!(eor, absolute_y, Read),
            0x4f => with_a!(eor, absolute_long),
            0x5f => with_a!(eor, absolute_long_x),
            0x52 => with_a!(eor, direct_indirect),
            0x41 => with_a!(eor, direct_x_indirect),
            0x51 => with_a!(eor, direct_indirect_y, Read),
            0x47 => with_a!(eor, direct_indirect_long),
            0x57 => with_a!(eor, direct_indirect_long_y),
            0x43 => with_a!(eor, stack_relative),
            0x53 => with_a!(eor, stack_relative_indirect_y),

            0x69 => immediate_a!(adc),
            0x65 => with_a!(adc, direct),
            0x75 => with_a!(adc, direct_indexed, self.x),
            0x6d => with_a!(adc, absolute),
            0x7d => with_a!(adc, absolute_x, Read),
            0x79 => with_a!(adc, absolute_y, Read),
            0x6f => with_a!(adc, absolute_long),
            0x7f => with_a!(adc, absolute_long_x),
            0x72 => with_a!(adc, direct_indirect),
            0x61 => with_a!(adc, direct_x_indirect),
            0x71 => with_a!(adc, direct_indirect_y, Read),
            0x67 => with_a!(adc, direct_indirect_long),
            0x77 => with_a!(adc, direct_indirect_long_y),
            0x63 => with_a!(adc, stack_relative),
            0x73 => with_a!(adc, stack_relative_indirect_y),

            0xe9 => immediate_a!(sbc),
            0xe5 => with_a!(sbc, direct),
            0xf5 => with_a!(sbc, direct_indexed, self.x),
            0xed => with_a!(sbc, absolute),
            0xfd => with_a!(sbc, absolute_x, Read),
            0xf9 => with_a!(sbc, absolute_y, Read),
            0xef => with_a!(sbc, absolute_long),
            0xff => with_a!(sbc, absolute_long_x),
            0xf2 => with_a!(sbc, direct_indirect),
            0xe1 => with_a!(sbc, direct_x_indirect),
            0xf1 => with_a!(sbc, direct_indirect_y, Read),
            0xe7 => with_a!(sbc, direct_indirect_long),
            0xf7 => with_a!(sbc, direct_indirect_long_y),
            0xe3 => with_a!(sbc, stack_relative),
            0xf3 => with_a!(sbc, stack_relative_indirect_y),

            0xc9 => immediate_a!(cmp),
            0xc5 => with_a!(cmp, direct),
            0xd5 => with_a!(cmp, direct_indexed, self.x),
            0xcd => with_a!(cmp, absolute),
            0xdd => with_a!(cmp, absolute_x, Read),
            0xd9 => with_a!(cmp, absolute_y, Read),
            0xcf => with_a!(cmp, absolute_long),
            0xdf => with_a!(cmp, absolute_long_x),
            0xd2 => with_a!(cmp, direct_indirect),
            0xc1 => with_a!(cmp, direct_x_indirect),
            0xd1 => with_a!(cmp, direct_indirect_y, Read),
            0xc7 => with_a!(cmp, direct_indirect_long),
            0xd7 => with_a!(cmp, direct_indirect_long_y),
            0xc3 => with_a!(cmp, stack_relative),
            0xd3 => with_a!(cmp, stack_relative_indirect_y),

            0xa9 => immediate_a!(lda),
            0xa5 => with_a!(lda, direct),
            0xb5 => with_a!(lda, direct_indexed, self.x),
            0xad => with_a!(lda, absolute),
            0xbd => with_a!(lda, absolute_x, Read),
            0xb9 => with_a!(lda, absolute_y, Read),
            0xaf => with_a!(lda, absolute_long),
            0xbf => with_a!(lda, absolute_long_x),
            0xb2 => with_a!(lda, direct_indirect),
            0xa1 => with_a!(lda, direct_x_indirect),
            0xb1 => with_a!(lda, direct_indirect_y, Read),
            0xa7 => with_a!(lda, direct_indirect_long),
            0xb7 => with_a!(lda, direct_indirect_long_y),
            0xa3 => with_a!(lda, stack_relative),
            0xb3 => with_a!(lda, stack_relative_indirect_y),

            0x85 => store_a!(self.a, direct),
            0x95 => store_a!(self.a, direct_indexed, self.x),
            0x8d => store_a!(self.a, absolute),
            0x9d => store_a!(self.a, absolute_x, Write),
            0x99 => store_a!(self.a, absolute_y, Write),
            0x8f => store_a!(self.a, absolute_long),
            0x9f => store_a!(self.a, absolute_long_x),
            0x92 => store_a!(self.a, direct_indirect),
            0x81 => store_a!(self.a, direct_x_indirect),
            0x91 => store_a!(self.a, direct_indirect_y, Write),
            0x87 => store_a!(self.a, direct_indirect_long),
            0x97 => store_a!(self.a, direct_indirect_long_y),
            0x83 => store_a!(self.a, stack_relative),
            0x93 => store_a!(self.a, stack_relative_indirect_y),

            0x64 => store_a!(0, direct),
            0x74 => store_a!(0, direct_indexed, self.x),
            0x9c => store_a!(0, absolute),
            0x9e => store_a!(0, absolute_x, Write),

            0x86 => store_index!(self.x, direct),
            0x96 => store_index!(self.x, direct_indexed, self.y),
            0x8e => store_index!(self.x, absolute),
            0x84 => store_index!(self.y, direct),
            0x94 => store_index!(self.y, direct_indexed, self.x),
            0x8c => store_index!(self.y, absolute),

            0xa2 => immediate_index!(ldx),
            0xa6 => with_index!(ldx, direct),
            0xb6 => with_index!(ldx, direct_indexed, self.y),
            0xae => with_index!(ldx, absolute),
            0xbe => with_index!(ldx, absolute_y, Read),
            0xa0 => immediate_index!(ldy),
            0xa4 => with_index!(ldy, direct),
            0xb4 => with_index!(ldy, direct_indexed, self.x),
            0xac => with_index!(ldy, absolute),
            0xbc => with_index!(ldy, absolute_x, Read),
            0xe0 => immediate_index!(cpx),
            0xe4 => with_index!(cpx, direct),
            0xec => with_index!(cpx, absolute),
            0xc0 => immediate_index!(cpy),
            0xc4 => with_index!(cpy, direct),
            0xcc => with_index!(cpy, absolute),

            0x89 => immediate_a!(bit_immediate),
            0x24 => with_a!(bit, direct),
            0x34 => with_a!(bit, direct_indexed, self.x),
            0x2c => with_a!(bit, absolute),
            0x3c => with_a!(bit, absolute_x, Read),

            0x0a => self.modify_a(bus, Self::asl),
            0x06 => modify!(asl, direct),
            0x16 => modify!(asl, direct_indexed, self.x),
            0x0e => modify!(asl, absolute),
            0x1e => modify!(asl, absolute_x, Write),
            0x2a => self.modify_a(bus, Self::rol),
            0x26 => modify!(rol, direct),
            0x36 => modify!(rol, direct_indexed, self.x),
            0x2e => modify!(rol, absolute),
            0x3e => modify!(rol, absolute_x, Write),
            0x4a => self.modify_a(bus, Self::lsr),
            0x46 => modify!(lsr, direct),
            0x56 => modify!(lsr, direct_indexed, self.x),
            0x4e => modify!(lsr, absolute),
            0x5e => modify!(lsr, absolute_x, Write),
            0x6a => self.modify_a(bus, Self::ror),
            0x66 => modify!(ror, direct),
            0x76 => modify!(ror, direct_indexed, self.x),
            0x6e => modify!(ror, absolute),
            0x7e => modify!(ror, absolute_x, Write),
            0x1a => self.modify_a(bus, Self::inc),
            0xe6 => modify!(inc, direct),
            0xf6 => modify!(inc, direct_indexed, self.x),
            0xee => modify!(inc, absolute),
            0xfe => modify!(inc, absolute_x, Write),
            0x3a => self.modify_a(bus, Self::dec),
            0xc6 => modify!(dec, direct),
            0xd6 => modify!(dec, direct_indexed, self.x),
            0xce => modify!(dec, absolute),
            0xde => modify!(dec, absolute_x, Write),
            0x04 => modify!(tsb, direct),
            0x0c => modify!(tsb, absolute),
            0x14 => modify!(trb, direct),
            0x1c => modify!(trb, absolute),

            0xe8 => self.index_to_x(bus, self.x.wrapping_add(1)),
            0xca => self.index_to_x(bus, self.x.wrapping_sub(1)),
            0xc8 => self.index_to_y(bus, self.y.wrapping_add(1)),
            0x88 => self.index_to_y(bus, self.y.wrapping_sub(1)),
            0xaa => self.index_to_x(bus, self.a),
            0xa8 => self.index_to_y(bus, self.a),
            0xba => self.index_to_x(bus, self.s),
            0xbb => self.index_to_x(bus, self.y),
            0x9b => self.index_to_y(bus, self.x),
            0x8a => self.index_to_a(bus, self.x),
            0x98 => self.index_to_a(bus, self.y),
            0x9a => self.set_stack_pointer(bus, self.x),
            0x1b => self.set_stack_pointer(bus, self.a),
            0x3b => {
                self.last_idle(bus);
                self.a = self.s;
                self.set_nz(self.a, true);
            }
            0x5b => {
                self.last_idle(bus);
                self.d = self.a;
                self.set_nz(self.d, true);
            }
            0x7b => {
                self.last_idle(bus);
                self.a = self.d;
                self.set_nz(self.a, true);
            }
            // XBA (19b). N and Z are those of the new low byte, whatever M is.
            0xeb => {
                bus.idle();
                self.last_idle(bus);
                self.a = self.a.swap_bytes();
                self.set_nz(self.a, false);
            }

            0x18 => self.change_flag(bus, flag::C, false),
            0x38 => self.change_flag(bus, flag::C, true),
            0x58 => self.change_flag(bus, flag::I, false),
            0x78 => self.change_flag(bus, flag::I, true),
            0xb8 => self.change_flag(bus, flag::V, false),
            0xd8 => self.change_flag(bus, flag::D, false),
            0xf8 => self.change_flag(bus, flag::D, true),
            // REP and SEP. The last cycle is internal (note 1 of table 5-7).
            0xc2 => {
                let bits = self.fetch(bus);
                self.last_idle(bus);
                self.set_p(self.p & !bits);
            }
            0xe2 => {
                let bits = self.fetch(bus);
                self.last_idle(bus);
                self.set_p(self.p | bits);
            }
            // XCE. Turning on emulation mode changes other registers (7.10).
            0xfb => {
                self.last_idle(bus);
                let carry = self.e;
                self.e = self.p & flag::C != 0;
                self.set_flag(flag::C, carry);
                self.settle();
            }

            0x10 => self.branch(bus, self.p & flag::N == 0),
            0x30 => self.branch(bus, self.p & flag::N != 0),
            0x50 => self.branch(bus, self.p & flag::V == 0),
            0x70 => self.branch(bus, self.p & flag::V != 0),
            0x90 => self.branch(bus, self.p & flag::C == 0),
            0xb0 => self.branch(bus, self.p & flag::C != 0),
            0xd0 => self.branch(bus, self.p & flag::Z == 0),
            0xf0 => self.branch(bus, self.p & flag::Z != 0),
            0x80 => self.branch(bus, true),
            // BRL (21).
            0x82 => {
                let offset = self.fetch_word(bus);
                self.last_idle(bus);
                self.pc = self.pc.wrapping_add(offset);
            }

            0x4c => self.pc = self.immediate(bus, true),
            0x5c => self.jump_long(bus),
            0x6c => self.jump_indirect(bus),
            0x7c => self.jump_indexed_indirect(bus),
            0xdc => self.jump_indirect_long(bus),
            0x20 => self.jsr(bus),
            0x22 => self.jsl(bus),
            0xfc => self.jsr_indexed_indirect(bus),
            0x60 => self.rts(bus),
            0x6b => self.rtl(bus),
            0x40 => self.rti(bus),
            // BRK and COP (22j). The byte after the opcode is read and not used. In
            // emulation mode, the P that is pushed has B set, as it is the X flag.
            0x00 => {
                self.fetch(bus);
                self.enter_interrupt(bus, BRK, self.p);
            }
            0x02 => {
                self.fetch(bus);
                self.enter_interrupt(bus, COP, self.p);
            }

            0x48 => self.push_register(bus, self.a, self.a_is_wide()),
            0xda => self.push_register(bus, self.x, self.index_is_wide()),
            0x5a => self.push_register(bus, self.y, self.index_is_wide()),
            0x08 => self.push_register(bus, u16::from(self.p), false),
            0x4b => self.push_register(bus, u16::from(self.pbr), false),
            0x8b => self.push_register(bus, u16::from(self.dbr), false),
            0x0b => {
                bus.idle();
                self.push_word_linear(bus, self.d);
            }
            0x68 => {
                let value = self.pull_register(bus, self.a_is_wide());
                self.lda(value);
            }
            0xfa => {
                let value = self.pull_register(bus, self.index_is_wide());
                self.ldx(value);
            }
            0x7a => {
                let value = self.pull_register(bus, self.index_is_wide());
                self.ldy(value);
            }
            0x28 => {
                let value = self.pull_register(bus, false);
                self.set_p(value as u8);
            }
            0xab => self.plb(bus),
            0x2b => self.pld(bus),
            // PEA (22d).
            0xf4 => {
                let value = self.fetch_word(bus);
                self.push_word_linear(bus, value);
            }
            // PEI (22e). Its operand does not wrap in the direct page (7.2).
            0xd4 => {
                let operand = self.direct(bus);
                let low = bus.read(operand.low);
                let high = bus.read(operand.high);
                self.push_word_linear(bus, u16::from_le_bytes([low, high]));
            }
            // PER (22f).
            0x62 => {
                let offset = self.fetch_word(bus);
                bus.idle();
                self.push_word_linear(bus, self.pc.wrapping_add(offset));
            }

            0x54 => self.move_byte(bus, 1),
            0x44 => self.move_byte(bus, u16::MAX),

            0xea => self.last_idle(bus),
            // WDM. It does nothing (7.16), in 2 cycles, and skips a byte (Clark, 6.7).
            // Sources differ about the second cycle. Clark says that it reads that byte.
            // Here it is internal, as in all 20,000 cases of SingleStepTests' set. That
            // also fits table 5-4, which lists WDM as implied (19a in table 5-7).
            0x42 => {
                self.last_idle(bus);
                self.pc = self.pc.wrapping_add(1);
            }
            0xcb => self.wait(bus),
            0xdb => self.stop(bus),
        }
    }

    /// Whether A and memory have 16 bits.
    #[inline]
    fn a_is_wide(&self) -> bool {
        self.p & flag::M == 0
    }

    /// Whether X and Y have 16 bits.
    #[inline]
    fn index_is_wide(&self) -> bool {
        self.p & flag::X == 0
    }

    /// Samples the inputs, and then runs an internal cycle, which is the last one.
    #[inline]
    fn last_idle<B: Bus>(&mut self, bus: &mut B) {
        self.sample(bus);
        bus.idle();
    }

    /// Reads an operand, which ends the instruction. With 8 bits, the high byte is 0.
    #[inline]
    fn load<B: Bus>(&mut self, bus: &mut B, operand: Operand, wide: bool) -> u16 {
        if wide {
            let low = bus.read(operand.low);
            self.sample(bus);
            u16::from_le_bytes([low, bus.read(operand.high)])
        } else {
            self.sample(bus);
            u16::from(bus.read(operand.low))
        }
    }

    /// Reads an immediate operand (18), which ends the instruction.
    #[inline]
    fn immediate<B: Bus>(&mut self, bus: &mut B, wide: bool) -> u16 {
        let mut bytes = [0; 2];
        if wide {
            bytes[0] = self.fetch(bus);
            self.sample(bus);
            bytes[1] = self.fetch(bus);
        } else {
            self.sample(bus);
            bytes[0] = self.fetch(bus);
        }
        u16::from_le_bytes(bytes)
    }

    /// Writes an operand, low byte first, which ends the instruction.
    #[inline]
    fn store<B: Bus>(&mut self, bus: &mut B, operand: Operand, value: u16, wide: bool) {
        let [low, high] = value.to_le_bytes();
        if wide {
            bus.write(operand.low, low);
            self.sample(bus);
            bus.write(operand.high, high);
        } else {
            self.sample(bus);
            bus.write(operand.low, low);
        }
    }

    /// Reads an operand, changes it and writes it, high byte first (1d, 6b, 10b, 16b).
    ///
    /// In emulation mode, RWB is already low in the cycle between (note 17 of table 5-7),
    /// but VDA and VPA are low too. Here it is an internal cycle in both modes. That the
    /// 5A22 writes nothing in it is a guess: no source that was found says what it does.
    #[inline]
    fn modify<B: Bus>(&mut self, bus: &mut B, operand: Operand, change: Change) {
        if self.a_is_wide() {
            let low = bus.read(operand.low);
            let high = bus.read(operand.high);
            bus.idle();
            let [low, high] = change(self, u16::from_le_bytes([low, high]), true).to_le_bytes();
            bus.write(operand.high, high);
            self.sample(bus);
            bus.write(operand.low, low);
        } else {
            let value = bus.read(operand.low);
            bus.idle();
            let value = change(self, u16::from(value), false);
            self.sample(bus);
            bus.write(operand.low, value as u8);
        }
    }

    /// Changes A (8).
    #[inline]
    fn modify_a<B: Bus>(&mut self, bus: &mut B, change: Change) {
        self.last_idle(bus);
        let wide = self.a_is_wide();
        let value = change(self, if wide { self.a } else { self.a & 0x00ff }, wide);
        self.set_a(value, wide);
    }

    /// Sets or clears one flag.
    #[inline]
    fn set_flag(&mut self, bit: u8, on: bool) {
        self.p = (self.p & !bit) | if on { bit } else { 0 };
    }

    /// Sets N and Z for a value. With 8 bits, only its low byte counts.
    #[inline]
    fn set_nz(&mut self, value: u16, wide: bool) {
        let (zero, sign) =
            if wide { (value == 0, (value >> 8) as u8) } else { (value as u8 == 0, value as u8) };
        self.p = (self.p & !(flag::N | flag::Z)) | (sign & flag::N) | (u8::from(zero) << 1);
    }

    /// Sets all of P, and what follows from M and X. This does not change M and X in
    /// emulation mode (7.8.3).
    #[inline]
    fn set_p(&mut self, value: u8) {
        self.p = value;
        self.settle();
    }

    /// Sets A, without flags. With 8 bits, B stays as it is.
    #[inline]
    fn set_a(&mut self, value: u16, wide: bool) {
        self.a = if wide { value } else { (self.a & 0xff00) | (value & 0x00ff) };
    }

    #[inline]
    fn lda(&mut self, value: u16) {
        let wide = self.a_is_wide();
        self.set_a(value, wide);
        self.set_nz(value, wide);
    }

    #[inline]
    fn ldx(&mut self, value: u16) {
        self.x = if self.index_is_wide() { value } else { value & 0x00ff };
        self.set_nz(self.x, self.index_is_wide());
    }

    #[inline]
    fn ldy(&mut self, value: u16) {
        self.y = if self.index_is_wide() { value } else { value & 0x00ff };
        self.set_nz(self.y, self.index_is_wide());
    }

    #[inline]
    fn ora(&mut self, value: u16) {
        self.lda(self.a | value);
    }

    #[inline]
    fn and(&mut self, value: u16) {
        self.lda(self.a & value);
    }

    #[inline]
    fn eor(&mut self, value: u16) {
        self.lda(self.a ^ value);
    }

    #[inline]
    fn adc(&mut self, value: u16) {
        let sum =
            alu::add(self.a, value, self.p & flag::C != 0, self.p & flag::D != 0, self.a_is_wide());
        self.finish_sum(sum);
    }

    #[inline]
    fn sbc(&mut self, value: u16) {
        let sum = alu::subtract(
            self.a,
            value,
            self.p & flag::C != 0,
            self.p & flag::D != 0,
            self.a_is_wide(),
        );
        self.finish_sum(sum);
    }

    #[inline]
    fn finish_sum(&mut self, sum: Sum) {
        self.set_flag(flag::C, sum.carry);
        self.set_flag(flag::V, sum.overflow);
        self.lda(sum.value);
    }

    #[inline]
    fn compare(&mut self, register: u16, value: u16, wide: bool) {
        let difference = alu::subtract(register, value, true, false, wide);
        self.set_flag(flag::C, difference.carry);
        self.set_nz(difference.value, wide);
    }

    #[inline]
    fn cmp(&mut self, value: u16) {
        self.compare(self.a, value, self.a_is_wide());
    }

    #[inline]
    fn cpx(&mut self, value: u16) {
        self.compare(self.x, value, self.index_is_wide());
    }

    #[inline]
    fn cpy(&mut self, value: u16) {
        self.compare(self.y, value, self.index_is_wide());
    }

    /// BIT with memory: N and V are the top two bits of the value.
    #[inline]
    fn bit(&mut self, value: u16) {
        let top = if self.a_is_wide() { (value >> 8) as u8 } else { value as u8 };
        self.p = (self.p & !(flag::N | flag::V)) | (top & (flag::N | flag::V));
        self.bit_immediate(value);
    }

    /// `BIT #`, which only changes Z.
    #[inline]
    fn bit_immediate(&mut self, value: u16) {
        self.set_flag(flag::Z, self.masked_a(self.a_is_wide()) & value == 0);
    }

    /// A, or its low byte alone.
    #[inline]
    fn masked_a(&self, wide: bool) -> u16 {
        if wide { self.a } else { self.a & 0x00ff }
    }

    #[inline]
    fn tsb(&mut self, value: u16, wide: bool) -> u16 {
        let a = self.masked_a(wide);
        self.set_flag(flag::Z, a & value == 0);
        value | a
    }

    #[inline]
    fn trb(&mut self, value: u16, wide: bool) -> u16 {
        let a = self.masked_a(wide);
        self.set_flag(flag::Z, a & value == 0);
        value & !a
    }

    /// Shifts left and puts `bit` in the lowest one.
    #[inline]
    fn shift_left(&mut self, value: u16, bit: bool, wide: bool) -> u16 {
        self.set_flag(flag::C, value & if wide { 0x8000 } else { 0x80 } != 0);
        let value = value << 1 | u16::from(bit);
        self.set_nz(value, wide);
        value
    }

    /// Shifts right and puts `bit` in the highest one.
    #[inline]
    fn shift_right(&mut self, value: u16, bit: bool, wide: bool) -> u16 {
        self.set_flag(flag::C, value & 1 != 0);
        let value = value >> 1 | u16::from(bit) << if wide { 15 } else { 7 };
        self.set_nz(value, wide);
        value
    }

    #[inline]
    fn asl(&mut self, value: u16, wide: bool) -> u16 {
        self.shift_left(value, false, wide)
    }

    #[inline]
    fn rol(&mut self, value: u16, wide: bool) -> u16 {
        self.shift_left(value, self.p & flag::C != 0, wide)
    }

    #[inline]
    fn lsr(&mut self, value: u16, wide: bool) -> u16 {
        self.shift_right(value, false, wide)
    }

    #[inline]
    fn ror(&mut self, value: u16, wide: bool) -> u16 {
        self.shift_right(value, self.p & flag::C != 0, wide)
    }

    #[inline]
    fn inc(&mut self, value: u16, wide: bool) -> u16 {
        let value = value.wrapping_add(1);
        self.set_nz(value, wide);
        value
    }

    #[inline]
    fn dec(&mut self, value: u16, wide: bool) -> u16 {
        let value = value.wrapping_sub(1);
        self.set_nz(value, wide);
        value
    }

    /// Puts a value in X. The size of X decides how much of it, and the flags (7.20).
    #[inline]
    fn index_to_x<B: Bus>(&mut self, bus: &mut B, value: u16) {
        self.last_idle(bus);
        self.ldx(value);
    }

    /// Puts a value in Y, like [`index_to_x`](Cpu::index_to_x).
    #[inline]
    fn index_to_y<B: Bus>(&mut self, bus: &mut B, value: u16) {
        self.last_idle(bus);
        self.ldy(value);
    }

    /// Puts X or Y in A. The size of A decides how much of it, and the flags (7.20).
    #[inline]
    fn index_to_a<B: Bus>(&mut self, bus: &mut B, value: u16) {
        self.last_idle(bus);
        self.lda(value);
    }

    /// TXS and TCS, which change no flags. In emulation mode, S stays in page 1 (7.21).
    #[inline]
    fn set_stack_pointer<B: Bus>(&mut self, bus: &mut B, value: u16) {
        self.last_idle(bus);
        self.s = value;
        self.settle_stack();
    }

    /// CLC, SEC and so on. The flag changes in the last cycle, after the sample.
    #[inline]
    fn change_flag<B: Bus>(&mut self, bus: &mut B, bit: u8, on: bool) {
        self.last_idle(bus);
        self.set_flag(bit, on);
    }

    /// A branch (20). When it is taken, there is another cycle, and in emulation mode one
    /// more if it goes to another page (notes 5 and 6 of table 5-7). It stays in its bank
    /// (3.4).
    ///
    /// The inputs are sampled before its last cycle, like everywhere else. No source that
    /// was found has an exception for branches.
    #[inline]
    fn branch<B: Bus>(&mut self, bus: &mut B, taken: bool) {
        if !taken {
            self.sample(bus);
            self.fetch(bus);
            return;
        }
        let offset = self.fetch(bus) as i8;
        let target = self.pc.wrapping_add_signed(i16::from(offset));
        if self.e && (target ^ self.pc) & 0xff00 != 0 {
            bus.idle();
        }
        self.last_idle(bus);
        self.pc = target;
    }

    /// `JMP al` (4b).
    fn jump_long<B: Bus>(&mut self, bus: &mut B) {
        let target = self.fetch_word(bus);
        self.sample(bus);
        self.pbr = self.fetch(bus);
        self.pc = target;
    }

    /// `JMP (a)` (3b). The pointer is in bank 0 (7.9).
    fn jump_indirect<B: Bus>(&mut self, bus: &mut B) {
        let pointer = self.fetch_word(bus);
        let low = bus.read(u32::from(pointer));
        self.sample(bus);
        let high = bus.read(u32::from(pointer.wrapping_add(1)));
        self.pc = u16::from_le_bytes([low, high]);
    }

    /// `JML (a)` (3a), also written `JMP [a]`. The pointer is in bank 0 (7.9).
    fn jump_indirect_long<B: Bus>(&mut self, bus: &mut B) {
        let pointer = self.fetch_word(bus);
        let low = bus.read(u32::from(pointer));
        let high = bus.read(u32::from(pointer.wrapping_add(1)));
        self.sample(bus);
        self.pbr = bus.read(u32::from(pointer.wrapping_add(2)));
        self.pc = u16::from_le_bytes([low, high]);
    }

    /// `JMP (a,x)` (2a). The pointer is in the program bank (7.9).
    fn jump_indexed_indirect<B: Bus>(&mut self, bus: &mut B) {
        let base = self.fetch_word(bus);
        bus.idle();
        self.jump_through_program_bank(bus, base.wrapping_add(self.x));
    }

    /// Reads PC from a pointer in the program bank, where the pointer stays. This ends the
    /// instruction.
    fn jump_through_program_bank<B: Bus>(&mut self, bus: &mut B, pointer: u16) {
        let low = bus.read(self.program_address(pointer));
        self.sample(bus);
        let high = bus.read(self.program_address(pointer.wrapping_add(1)));
        self.pc = u16::from_le_bytes([low, high]);
    }

    /// `JSR a` (1c). It pushes the address of its own last byte, as all of them do.
    fn jsr<B: Bus>(&mut self, bus: &mut B) {
        let target = self.fetch_word(bus);
        bus.idle();
        let [low, high] = self.pc.wrapping_sub(1).to_le_bytes();
        self.push(bus, high);
        self.sample(bus);
        self.push(bus, low);
        self.pc = target;
    }

    /// `JSL al` (4c).
    fn jsl<B: Bus>(&mut self, bus: &mut B) {
        let target = self.fetch_word(bus);
        self.push_linear(bus, self.pbr);
        bus.idle();
        // PC is at the last byte now, which is what is pushed.
        let return_address = self.pc;
        let bank = self.fetch(bus);
        self.push_word_linear(bus, return_address);
        self.pbr = bank;
        self.pc = target;
    }

    /// `JSR (a,x)` (2b). It pushes PC before it reads the last byte of the instruction.
    fn jsr_indexed_indirect<B: Bus>(&mut self, bus: &mut B) {
        let base_low = self.fetch(bus);
        let [low, high] = self.pc.to_le_bytes();
        self.push_linear(bus, high);
        self.push_linear(bus, low);
        let base_high = self.fetch(bus);
        bus.idle();
        let base = u16::from_le_bytes([base_low, base_high]);
        self.jump_through_program_bank(bus, base.wrapping_add(self.x));
        self.settle_stack();
    }

    /// RTS (22h).
    fn rts<B: Bus>(&mut self, bus: &mut B) {
        bus.idle();
        bus.idle();
        let low = self.pull(bus);
        let high = self.pull(bus);
        self.last_idle(bus);
        self.pc = u16::from_le_bytes([low, high]).wrapping_add(1);
    }

    /// RTL (22i).
    fn rtl<B: Bus>(&mut self, bus: &mut B) {
        bus.idle();
        bus.idle();
        let low = self.pull_linear(bus);
        let high = self.pull_linear(bus);
        self.sample(bus);
        self.pbr = self.pull_linear(bus);
        self.settle_stack();
        self.pc = u16::from_le_bytes([low, high]).wrapping_add(1);
    }

    /// RTI (22g). It pulls P before PC, so the new I counts when the inputs are sampled.
    /// In emulation mode, it does not pull PBR.
    fn rti<B: Bus>(&mut self, bus: &mut B) {
        bus.idle();
        bus.idle();
        let status = self.pull(bus);
        self.set_p(status);
        let low = self.pull(bus);
        if self.e {
            self.sample(bus);
            let high = self.pull(bus);
            self.pc = u16::from_le_bytes([low, high]);
        } else {
            let high = self.pull(bus);
            self.sample(bus);
            self.pbr = self.pull(bus);
            self.pc = u16::from_le_bytes([low, high]);
        }
    }

    /// PHA, PHX, PHY, PHP, PHK and PHB (22c). 16 bits are only pushed in native mode.
    #[inline]
    fn push_register<B: Bus>(&mut self, bus: &mut B, value: u16, wide: bool) {
        let [low, high] = value.to_le_bytes();
        bus.idle();
        if wide {
            self.push(bus, high);
        }
        self.sample(bus);
        self.push(bus, low);
    }

    /// PLA, PLX, PLY and PLP (22b). With 8 bits, the high byte is 0.
    #[inline]
    fn pull_register<B: Bus>(&mut self, bus: &mut B, wide: bool) -> u16 {
        bus.idle();
        bus.idle();
        if wide {
            let low = self.pull(bus);
            self.sample(bus);
            u16::from_le_bytes([low, self.pull(bus)])
        } else {
            self.sample(bus);
            u16::from(self.pull(bus))
        }
    }

    /// Pushes two bytes for the instructions that the 65816 added, which ends them.
    fn push_word_linear<B: Bus>(&mut self, bus: &mut B, value: u16) {
        let [low, high] = value.to_le_bytes();
        self.push_linear(bus, high);
        self.sample(bus);
        self.push_linear(bus, low);
        self.settle_stack();
    }

    /// PLB (22b). In emulation mode with S at $01FF, it reads from $0200 (Clark, appendix,
    /// and the README of gilyon's test ROM, see `direct_pointer`). The data sheet's list of
    /// what can leave page 1 (7.1) is of instructions that use two or three bytes, and does
    /// not have it.
    fn plb<B: Bus>(&mut self, bus: &mut B) {
        bus.idle();
        bus.idle();
        self.sample(bus);
        self.dbr = self.pull_linear(bus);
        self.settle_stack();
        self.set_nz(u16::from(self.dbr), false);
    }

    /// PLD (22b).
    fn pld<B: Bus>(&mut self, bus: &mut B) {
        bus.idle();
        bus.idle();
        let low = self.pull_linear(bus);
        self.sample(bus);
        let high = self.pull_linear(bus);
        self.settle_stack();
        self.d = u16::from_le_bytes([low, high]);
        self.set_nz(self.d, true);
    }

    /// One byte of MVN or MVP (9a, 9b). `step` is what X and Y change by.
    ///
    /// It runs as a whole instruction for each byte. As long as there are bytes left, PC
    /// goes back to it. So an interrupt comes between two bytes, pushes the address of the
    /// instruction, and RTI goes on with the move. It counts all 16 bits of A, whatever
    /// M is. X and Y have their usual size, and each stays in its bank (Clark, 5.19).
    fn move_byte<B: Bus>(&mut self, bus: &mut B, step: u16) {
        let instruction = self.pc.wrapping_sub(1);
        let destination = self.fetch(bus);
        let source = self.fetch(bus);
        self.dbr = destination;
        let value = bus.read(u32::from(source) << 16 | u32::from(self.x));
        bus.write(u32::from(destination) << 16 | u32::from(self.y), value);
        bus.idle();
        self.last_idle(bus);
        let mask = if self.index_is_wide() { 0xffff } else { 0x00ff };
        self.x = self.x.wrapping_add(step) & mask;
        self.y = self.y.wrapping_add(step) & mask;
        self.a = self.a.wrapping_sub(1);
        if self.a != 0xffff {
            self.pc = instruction;
        }
    }
}
