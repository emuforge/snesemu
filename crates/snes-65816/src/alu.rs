//! Addition and subtraction, in binary and in decimal (BCD).
//!
//! Decimal mode follows Bruce Clark's "Decimal Mode" tutorial on 6502.org
//! (<http://www.6502.org/tutorials/decimal_mode.html>), appendix A for how the 65816
//! works out 8 bits, and appendix C for 16 bits: a 16-bit operation is two 8-bit ones,
//! from the low byte to the high one. Both also hold for digits above 9.

/// What an addition or subtraction gives. N and Z always follow `value`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sum {
    /// The result. With 8 bits, its high byte is 0.
    pub value: u16,
    /// The new C flag. After a subtraction, it is clear when there was a borrow.
    pub carry: bool,
    /// The new V flag.
    pub overflow: bool,
}

/// `a + b + carry`. With 8 bits (`wide` is false), only the low bytes count.
#[inline]
pub(crate) fn add(a: u16, b: u16, carry: bool, decimal: bool, wide: bool) -> Sum {
    if decimal { by_byte(a, b, carry, wide, add_decimal) } else { add_binary(a, b, carry, wide) }
}

/// `a - b - !carry`. With 8 bits (`wide` is false), only the low bytes count.
#[inline]
pub(crate) fn subtract(a: u16, b: u16, carry: bool, decimal: bool, wide: bool) -> Sum {
    if decimal {
        by_byte(a, b, carry, wide, subtract_decimal)
    } else {
        add_binary(a, !b, carry, wide)
    }
}

/// Binary addition. Subtraction is the same, with the bits of `b` inverted.
#[inline]
fn add_binary(a: u16, b: u16, carry: bool, wide: bool) -> Sum {
    let (mask, sign) = if wide { (0xffff, 0x8000) } else { (0xff, 0x80) };
    let (a, b) = (u32::from(a) & mask, u32::from(b) & mask);
    let sum = a + b + u32::from(carry);
    Sum {
        value: (sum & mask) as u16,
        carry: sum > mask,
        overflow: (a ^ sum) & (b ^ sum) & sign != 0,
    }
}

/// Runs `operation` on the low bytes, and then, with 16 bits, on the high bytes with the
/// carry of the low ones. C and V are those of the last one (appendix C).
fn by_byte(
    a: u16,
    b: u16,
    carry: bool,
    wide: bool,
    operation: fn(i32, i32, i32) -> (u8, bool, bool),
) -> Sum {
    let [a_low, a_high] = a.to_le_bytes().map(i32::from);
    let [b_low, b_high] = b.to_le_bytes().map(i32::from);
    let (low, carry, overflow) = operation(a_low, b_low, i32::from(carry));
    if !wide {
        return Sum { value: u16::from(low), carry, overflow };
    }
    let (high, carry, overflow) = operation(a_high, b_high, i32::from(carry));
    Sum { value: u16::from_le_bytes([low, high]), carry, overflow }
}

/// Adds two bytes in decimal: the result and C are from sequence 1, and V is from
/// sequence 2. V is the overflow of the signed sum once the low digit is corrected, but
/// before the high one is.
fn add_decimal(a: i32, b: i32, carry: i32) -> (u8, bool, bool) {
    let mut low = (a & 0x0f) + (b & 0x0f) + carry;
    if low >= 0x0a {
        low = ((low + 0x06) & 0x0f) + 0x10;
    }
    let mut sum = (a & 0xf0) + (b & 0xf0) + low;
    let overflow = (a ^ sum) & (b ^ sum) & 0x80 != 0;
    if sum >= 0xa0 {
        sum += 0x60;
    }
    (sum as u8, sum >= 0x100, overflow)
}

/// Subtracts two bytes in decimal: the result is from sequence 3. C and V are those of
/// the binary subtraction.
fn subtract_decimal(a: i32, b: i32, carry: i32) -> (u8, bool, bool) {
    let mut low = (a & 0x0f) - (b & 0x0f) + carry - 1;
    if low < 0 {
        low = ((low - 0x06) & 0x0f) - 0x10;
    }
    let mut sum = (a & 0xf0) - (b & 0xf0) + low;
    if sum < 0 {
        sum -= 0x60;
    }
    let binary = a - b + carry - 1;
    (sum as u8, binary >= 0, (a ^ b) & (a ^ binary) & 0x80 != 0)
}
