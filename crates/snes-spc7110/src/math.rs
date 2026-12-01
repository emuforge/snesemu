//! The unit that multiplies and divides, $4820-$482F.
//!
//! fullsnes' "SPC7110 Multiply/Divide Unit" and Dark Force's document have the registers. They differ
//! on $482E. In fullsnes, writing it resets $4820-$482D, for which it doubts, and bit 0 is
//! "reportedly" for signed numbers. That is also what Dark Force's later version has (neviksti
//! quotes it on 2008-07-11). **Here, bit 0 chooses signed numbers, and nothing is reset.**
//!
//! **Guesses,** as no source says them:
//! - The result is there at once, so $482F is always 0. How long it takes is not known.
//! - Signed division rounds toward 0, and the remainder has the dividend's sign.
//!   $80000000 / -1 gives $80000000 and 0.
//! - Multiplying leaves the remainder as it is.

use forge_state::state_struct;

/// The registers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Math {
    /// $4820-$4823. The lower half is the first factor.
    dividend: [u8; 4],
    /// $4824-$4825.
    factor: [u8; 2],
    /// $4826-$4827.
    divisor: [u8; 2],
    /// $4828-$482B.
    result: u32,
    /// $482C-$482D.
    remainder: u16,
    /// $482E.
    mode: u8,
}

impl Math {
    /// Reads $4820 and so on. `register` is 0 to 15.
    pub fn read(&self, register: u32) -> u8 {
        let at = register as usize;
        match register {
            0x0..=0x3 => self.dividend[at],
            0x4..=0x5 => self.factor[at - 0x4],
            0x6..=0x7 => self.divisor[at - 0x6],
            0x8..=0xB => self.result.to_le_bytes()[at - 0x8],
            0xC..=0xD => self.remainder.to_le_bytes()[at - 0xC],
            0xE => self.mode,
            // Bit 7: it is still working.
            _ => 0,
        }
    }

    /// Writes one of them. The result cannot be written.
    pub fn write(&mut self, register: u32, value: u8) {
        let at = register as usize;
        match register {
            0x0..=0x3 => self.dividend[at] = value,
            0x4..=0x5 => self.factor[at - 0x4] = value,
            0x6..=0x7 => self.divisor[at - 0x6] = value,
            0xE => self.mode = value,
            _ => {}
        }
        match register {
            0x5 => self.multiply(),
            0x7 => self.divide(),
            _ => {}
        }
    }

    const fn signed(&self) -> bool {
        self.mode & 1 != 0
    }

    fn multiply(&mut self) {
        let a = [self.dividend[0], self.dividend[1]];
        self.result = if self.signed() {
            let (a, b) = (i16::from_le_bytes(a), i16::from_le_bytes(self.factor));
            (i32::from(a) * i32::from(b)) as u32
        } else {
            let (a, b) = (u16::from_le_bytes(a), u16::from_le_bytes(self.factor));
            u32::from(a) * u32::from(b)
        };
    }

    fn divide(&mut self) {
        let dividend = u32::from_le_bytes(self.dividend);
        let divisor = u16::from_le_bytes(self.divisor);
        (self.result, self.remainder) = if divisor == 0 {
            // "result=00000000h, remainder=dividend AND FFFFh" (fullsnes, "reportedly").
            (0, dividend as u16)
        } else if self.signed() {
            let (a, b) = (dividend as i32, i32::from(divisor as i16));
            (a.wrapping_div(b) as u32, a.wrapping_rem(b) as u16)
        } else {
            let divisor = u32::from(divisor);
            (dividend / divisor, (dividend % divisor) as u16)
        };
    }
}

state_struct!(Math { dividend, factor, divisor, result, remainder, mode });
