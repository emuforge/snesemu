//! What the instructions compute.
//!
//! The results and flags are fullsnes's ("Load/Store", "ALU" and "Jump/Control Commands"), unless
//! a comment says otherwise. The tests agree with all of them (the crate's documentation says what
//! that is worth).

use crate::{Spc700, flag};

impl Spc700 {
    /// Sets or clears the flags in `mask`.
    #[inline]
    fn set_flag(&mut self, mask: u8, on: bool) {
        self.psw = if on { self.psw | mask } else { self.psw & !mask };
    }

    #[inline]
    fn carry(&self) -> bool {
        self.psw & flag::C != 0
    }

    /// Sets N and Z from a byte.
    #[inline]
    pub(crate) fn set_nz(&mut self, value: u8) {
        self.psw = self.psw & !(flag::N | flag::Z)
            | value & flag::N
            | if value == 0 { flag::Z } else { 0 };
    }

    /// Sets N and Z from a word.
    #[inline]
    pub(crate) fn set_nz16(&mut self, value: u16) {
        self.set_nz((value >> 8) as u8 | u8::from(value as u8 != 0));
    }

    /// `left + right + C`, with N, V, H, Z and C.
    #[inline]
    fn add(&mut self, left: u8, right: u8) -> u8 {
        let sum = u16::from(left) + u16::from(right) + u16::from(self.carry());
        let result = sum as u8;
        self.set_flag(flag::C, sum > 0xFF);
        self.set_flag(flag::H, (left ^ right ^ result) & 0x10 != 0);
        self.set_flag(flag::V, (left ^ result) & (right ^ result) & 0x80 != 0);
        self.set_nz(result);
        result
    }

    /// `left - right`, with N, Z and C.
    #[inline]
    fn compare(&mut self, left: u8, right: u8) {
        self.set_flag(flag::C, left >= right);
        self.set_nz(left.wrapping_sub(right));
    }

    /// The operation that the high three bits of the opcode choose. It returns `left` for `CMP`.
    #[inline]
    pub(crate) fn alu(&mut self, left: u8, right: u8) -> u8 {
        let result = match self.opcode >> 5 {
            0 => left | right,
            1 => left & right,
            2 => left ^ right,
            3 => {
                self.compare(left, right);
                return left;
            }
            4 => return self.add(left, right),
            // `left - right - not C` is `left + not right + C`. H and C are then "no borrow".
            _ => return self.add(left, !right),
        };
        self.set_nz(result);
        result
    }

    /// Uses a byte that was read, as [`Access::Load`](crate::Access::Load) does.
    #[inline]
    pub(crate) fn load(&mut self, value: u8) {
        match self.opcode {
            0xC8 | 0x3E | 0x1E => self.compare(self.x, value),
            0xAD | 0x7E | 0x5E => self.compare(self.y, value),
            0xCD | 0xE9 | 0xF8 | 0xF9 => {
                self.x = value;
                self.set_nz(value);
            }
            0x8D | 0xEB | 0xEC | 0xFB => {
                self.y = value;
                self.set_nz(value);
            }
            0xE0..=0xFF => {
                self.a = value;
                self.set_nz(value);
            }
            _ => self.a = self.alu(self.a, value),
        }
    }

    /// The byte that [`Access::Store`](crate::Access::Store) writes. No flag changes.
    #[inline]
    pub(crate) fn stored(&self) -> u8 {
        match self.opcode {
            0x8F => self.operand,
            0xC9 | 0xD8 | 0xD9 => self.x,
            0xCB | 0xCC | 0xDB => self.y,
            _ => self.a,
        }
    }

    /// What [`Access::Modify`](crate::Access::Modify) makes of a byte.
    #[inline]
    pub(crate) fn modify(&mut self, value: u8) -> u8 {
        let bit = 1 << (self.opcode >> 5);
        match self.opcode & 0x1F {
            0x02 => value | bit,
            0x12 => value & !bit,
            // NOT1. It is the only one in this column.
            0x0A => value ^ 1 << (self.operand & 7),
            _ => self.shift_or_step(value),
        }
    }

    /// A shift, a rotation, `DEC` or `INC`: the high three bits of the opcode choose.
    #[inline]
    fn shift_or_step(&mut self, value: u8) -> u8 {
        let carry = u8::from(self.carry());
        let result = match self.opcode >> 5 {
            0 => value << 1,
            1 => value << 1 | carry,
            2 => value >> 1,
            3 => value >> 1 | carry << 7,
            4 => value.wrapping_sub(1),
            _ => value.wrapping_add(1),
        };
        match self.opcode >> 5 {
            0 | 1 => self.set_flag(flag::C, value & 0x80 != 0),
            2 | 3 => self.set_flag(flag::C, value & 0x01 != 0),
            _ => {}
        }
        self.set_nz(result);
        result
    }

    /// `OR1`, `AND1`, `EOR1` and `MOV1 C,mem.bit`.
    #[inline]
    pub(crate) fn bit_to_carry(&mut self) {
        let bit = self.data >> (self.operand & 7) & 1 != 0;
        let carry = match self.opcode {
            0x0A => self.carry() | bit,
            0x2A => self.carry() | !bit,
            0x4A => self.carry() & bit,
            0x6A => self.carry() & !bit,
            0x8A => self.carry() ^ bit,
            _ => bit,
        };
        self.set_flag(flag::C, carry);
    }

    /// Whether a branch is taken. `BRA` always is.
    #[inline]
    pub(crate) fn condition(&self) -> bool {
        let mask = match self.opcode {
            0x10 | 0x30 => flag::N,
            0x50 | 0x70 => flag::V,
            0x90 | 0xB0 => flag::C,
            0xD0 | 0xF0 => flag::Z,
            _ => return true,
        };
        (self.psw & mask != 0) == (self.opcode & 0x20 != 0)
    }

    /// Whether `BBS`, `BBC` or `CBNE` is taken, for the byte in `data`.
    #[inline]
    pub(crate) fn test(&self) -> bool {
        let bit = self.data >> (self.opcode >> 5) & 1 != 0;
        match self.opcode & 0x1F {
            0x03 => bit,
            0x13 => !bit,
            _ => self.a != self.data,
        }
    }

    fn set_ya(&mut self, value: u16) {
        [self.a, self.y] = value.to_le_bytes();
    }

    /// `ADDW`, `SUBW` and `MOVW YA,dp`.
    ///
    /// H is the carry from bit 11 to bit 12, and V is the high byte's. The carry flag is not
    /// used. The Wiki says that it is. fullsnes shows none, and the tests agree with that in all
    /// 1,000 cases of each. With a carry, 497 (`ADDW`) and 487 (`SUBW`) would agree.
    pub(crate) fn load_word(&mut self, word: u16) {
        let [low, high] = word.to_le_bytes();
        let (low, high) = match self.opcode {
            0x7A => {
                self.psw &= !flag::C;
                (self.add(self.a, low), high)
            }
            0x9A => {
                self.psw |= flag::C;
                (self.add(self.a, !low), !high)
            }
            _ => {
                self.set_ya(word);
                self.set_nz16(word);
                return;
            }
        };
        let high = self.add(self.y, high);
        let result = u16::from_le_bytes([low, high]);
        self.set_ya(result);
        self.set_nz16(result);
    }

    /// `CMPW`.
    pub(crate) fn compare_word(&mut self, word: u16) {
        let ya = u16::from_le_bytes([self.a, self.y]);
        self.set_flag(flag::C, ya >= word);
        self.set_nz16(ya.wrapping_sub(word));
    }

    /// Does what an instruction with [`Access::Implied`](crate::Access::Implied) does.
    #[inline]
    pub(crate) fn implied(&mut self) {
        match self.opcode {
            0x1C | 0x3C | 0x5C | 0x7C | 0x9C | 0xBC => self.a = self.shift_or_step(self.a),
            0x1D | 0x3D => self.x = self.step_index(self.x, 0x3D),
            0xDC | 0xFC => self.y = self.step_index(self.y, 0xFC),
            0x5D => {
                self.x = self.a;
                self.set_nz(self.x);
            }
            0x7D => {
                self.a = self.x;
                self.set_nz(self.a);
            }
            0x9D => {
                self.x = self.sp;
                self.set_nz(self.x);
            }
            0xBD => self.sp = self.x,
            0xDD => {
                self.a = self.y;
                self.set_nz(self.a);
            }
            0xFD => {
                self.y = self.a;
                self.set_nz(self.y);
            }
            0x20 => self.psw &= !flag::P,
            0x40 => self.psw |= flag::P,
            0x60 => self.psw &= !flag::C,
            0x80 => self.psw |= flag::C,
            0xED => self.psw ^= flag::C,
            0xE0 => self.psw &= !(flag::V | flag::H),
            0xA0 => self.psw |= flag::I,
            0xC0 => self.psw &= !flag::I,
            0x9F => {
                self.a = self.a.rotate_left(4);
                self.set_nz(self.a);
            }
            0xCF => {
                self.set_ya(u16::from(self.y) * u16::from(self.a));
                self.set_nz(self.y);
            }
            0x9E => self.divide(),
            0xDF => self.adjust_after_add(),
            0xBE => self.adjust_after_subtract(),
            // NOP.
            _ => {}
        }
    }

    /// `INC` or `DEC` of X or Y.
    #[inline]
    fn step_index(&mut self, value: u8, increment: u8) -> u8 {
        let up = self.opcode == increment;
        let result = if up { value.wrapping_add(1) } else { value.wrapping_sub(1) };
        self.set_nz(result);
        result
    }

    /// `DIV YA,X`: the quotient goes to A, with its bit 8 in V, and the remainder to Y. N and Z
    /// are A's (the Wiki).
    ///
    /// The documents say only that the result is wrong when the quotient is over 511. How it is
    /// wrong is in none of them. This divides by shifting and subtracting, with a remainder of 8
    /// bits, and the bit that is shifted out inverts the comparison. That is a known way to
    /// describe this instruction. It was not derived from a measurement, and it was only checked
    /// against SingleStepTests' cases, which are another emulator's. When the quotient fits, it is
    /// the same as ordinary division. With X = 0, subtracting changes nothing, and A is the
    /// complement of the bits that were shifted out of Y, as in those cases. It gives their A and Y
    /// in all 1,000, of which 234 do not fit. Adding the bit to the comparison instead gives 3 of
    /// those 234.
    ///
    /// H compares the low halves of Y and X. The documents say only that it changes, and this too
    /// is from the tests, where all 1,000 cases agree. No measurement of a chip was found for
    /// either rule.
    fn divide(&mut self) {
        let (x, dividend) = (self.x, self.a);
        self.set_flag(flag::H, self.y & 0x0F >= x & 0x0F);
        let overflow = self.y >= x;
        self.set_flag(flag::V, overflow);
        let mut remainder = if overflow { self.y - x } else { self.y };
        let mut quotient = 0;
        for bit in (0..8).rev() {
            let out = remainder & 0x80 != 0;
            remainder = remainder << 1 | dividend >> bit & 1;
            let subtract = (remainder >= x) != out;
            if subtract {
                remainder = remainder.wrapping_sub(x);
            }
            quotient = quotient << 1 | u8::from(subtract);
        }
        self.a = quotient;
        self.y = remainder;
        self.set_nz(quotient);
    }

    /// `DAA`. fullsnes and the Wiki say what it is for and which flags it changes. Each digit is
    /// adjusted when it is over 9 or its carry is set. Both tests use A as it was. That is the
    /// usual rule for BCD. The documents do not give it, and SingleStepTests agree in all 1,000 cases.
    fn adjust_after_add(&mut self) {
        let before = self.a;
        if self.carry() || before > 0x99 {
            self.a = self.a.wrapping_add(0x60);
            self.psw |= flag::C;
        }
        if self.psw & flag::H != 0 || before & 0x0F > 9 {
            self.a = self.a.wrapping_add(0x06);
        }
        self.set_nz(self.a);
    }

    /// `DAS`, the same for a subtraction, where a clear C or H is a borrow.
    fn adjust_after_subtract(&mut self) {
        let before = self.a;
        if !self.carry() || before > 0x99 {
            self.a = self.a.wrapping_sub(0x60);
            self.psw &= !flag::C;
        }
        if self.psw & flag::H == 0 || before & 0x0F > 9 {
            self.a = self.a.wrapping_sub(0x06);
        }
        self.set_nz(self.a);
    }
}
