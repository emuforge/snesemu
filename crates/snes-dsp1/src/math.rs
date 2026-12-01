//! The arithmetic of the commands: integers only, and tables that are made by formulas.
//!
//! Nothing here comes from the chip's data ROM. π is made with Machin's formula, and sines and
//! cosines with their power series, all while compiling. How the chip itself gets its results is
//! not known, so each function gives what the equation says, rounded once, at the end:
//!
//! - A result whose format is the **high word** of a double value is that word, so it is rounded
//!   down. That is what the format's name says.
//! - Any other result is rounded to the nearest value, and halves up. This is a guess.
//! - A result that does not fit is limited to the nearest value that does. This is a guess.

/// Fraction bits of the numbers that the tables are made from.
const SERIES_BITS: u32 = 60;
/// Fraction bits of the tables and of [`sin_cos`]: 1.0 is `1 << 30`.
pub(crate) const TRIG_BITS: u32 = 30;
/// Fraction bits that coordinates have between the steps of a rotation.
const GUARD_BITS: u32 = 12;

/// arctan(1/n) with 100 fraction bits: 1/n - 1/(3n³) + 1/(5n⁵) - ...
const fn arctan_of_inverse(n: i128) -> i128 {
    let mut power = (1i128 << 100) / n;
    let mut sum = 0;
    let mut k = 0;
    while power != 0 {
        let term = power / (2 * k + 1);
        sum = if k % 2 == 0 { sum + term } else { sum - term };
        power /= n * n;
        k += 1;
    }
    sum
}

/// π with [`SERIES_BITS`] fraction bits, by Machin's formula: π = 16 arctan(1/5) - 4 arctan(1/239).
const PI: i128 = (16 * arctan_of_inverse(5) - 4 * arctan_of_inverse(239)) >> (100 - SERIES_BITS);

/// Sine and cosine of `x` radians (at most π, with [`SERIES_BITS`] fraction bits), with
/// [`TRIG_BITS`] fraction bits, from the power series xⁿ/n!. With |x| ≤ π no term is larger than
/// 5.2, so each product has at most 125 bits.
const fn series(x: i128) -> (i32, i32) {
    let (mut sin, mut cos) = (0i128, 0i128);
    let mut term = 1i128 << SERIES_BITS;
    let mut n = 0;
    while term != 0 && n < 64 {
        match n % 4 {
            0 => cos += term,
            1 => sin += term,
            2 => cos -= term,
            _ => sin -= term,
        }
        n += 1;
        term = ((term * x) >> SERIES_BITS) / n;
    }
    let drop = SERIES_BITS - TRIG_BITS;
    let half = 1i128 << (drop - 1);
    (((sin + half) >> drop) as i32, ((cos + half) >> drop) as i32)
}

/// Sine and cosine of `first + i` steps, where half a turn has `half_turn` steps.
const fn table(first: i128, half_turn: i128) -> [(i32, i32); 256] {
    let mut out = [(0, 0); 256];
    let mut i = 0;
    while i < 256 {
        out[i] = series(PI * (first + i as i128) / half_turn);
        i += 1;
    }
    out
}

/// For the angle's high byte, with the sign bit inverted: -180° to 178.6°.
static COARSE: [(i32, i32); 256] = table(-128, 128);
/// For the angle's low byte: 0° to 1.4°.
static FINE: [(i32, i32); 256] = table(0, 32768);

/// `value / 2^bits`, rounded to the nearest, and halves up.
const fn round_shift(value: i64, bits: u32) -> i64 {
    (value + (1 << (bits - 1))) >> bits
}

/// The nearest value that fits in 16 bits.
fn saturate(value: i64) -> i16 {
    value.clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

/// Sine and cosine of an angle in 1/65536 of a turn, with [`TRIG_BITS`] fraction bits.
///
/// The angle is the sum of its two bytes, h + l, so
/// sin(h + l) = sin h cos l + cos h sin l, and cos(h + l) = cos h cos l - sin h sin l.
pub(crate) fn sin_cos(angle: i16) -> (i64, i64) {
    let angle = angle as u16;
    let (sh, ch) = COARSE[usize::from(angle >> 8) ^ 0x80];
    let (sl, cl) = FINE[usize::from(angle & 0xFF)];
    let (sh, ch, sl, cl) = (i64::from(sh), i64::from(ch), i64::from(sl), i64::from(cl));
    (round_shift(sh * cl + ch * sl, TRIG_BITS), round_shift(ch * cl - sh * sl, TRIG_BITS))
}

/// The high word of the product with one fraction bit: `a * b / 2^15`, rounded down.
pub(crate) fn multiply(a: i16, b: i16) -> i16 {
    saturate((i64::from(a) * i64::from(b)) >> 15)
}

/// 1 / (`coefficient` / 2^15 * 2^`exponent`), as a coefficient and an exponent.
///
/// The input is first written as ±N / 2^15 * 2^E, with N from $4000 to $7FFF (0.5 to below 1).
/// Its inverse is ±2^15 / N * 2^-E, and 2^15 / N is above 1 and at most 2. So half of it is the
/// coefficient, 2^14 / N, and the exponent is 1 - E. For N = $4000 that would be 1.0, which does
/// not fit, so it is 0.5 and 2 - E, without any error. The size of the coefficient is therefore
/// always from 0.5 to below 1. That the chip does this for negative numbers too is a guess.
///
/// There is no inverse of 0. It gives the largest coefficient with the largest exponent that any
/// other coefficient could give with this exponent. This is a guess.
pub(crate) fn inverse(coefficient: i16, exponent: i16) -> (i16, i16) {
    let exponent = i64::from(exponent);
    let size = u32::from(coefficient.unsigned_abs());
    if size == 0 {
        return (i16::MAX, saturate(16 - exponent));
    }
    // How far the size has to move left to have 15 bits: -1 for $8000, which is even.
    let shift = size.leading_zeros() as i32 - 17;
    let n = if shift < 0 { size >> 1 } else { size << shift };
    let e = exponent - i64::from(shift);
    let (result, e) = if n == 0x4000 { (0x4000, 2 - e) } else { (((1 << 29) + n / 2) / n, 1 - e) };
    let result = result as i16;
    (if coefficient < 0 { -result } else { result }, saturate(e))
}

/// `radius` times the sine, and times the cosine, of `angle`.
pub(crate) fn triangle(angle: i16, radius: i16) -> (i16, i16) {
    let (sin, cos) = sin_cos(angle);
    let times = |factor| saturate(round_shift(i64::from(radius) * factor, TRIG_BITS));
    (times(sin), times(cos))
}

/// x² + y² + z²: at most 3 * 2^30.
fn sum_of_squares(v: [i16; 3]) -> i64 {
    v.iter().map(|&n| i64::from(n) * i64::from(n)).sum()
}

/// x² + y² + z² with one fraction bit, in 32 bits.
pub(crate) fn radius(v: [i16; 3]) -> i32 {
    (2 * sum_of_squares(v)).min(i32::MAX.into()) as i32
}

/// The high word of x² + y² + z² - `range`² with one fraction bit, rounded down.
pub(crate) fn range(v: [i16; 3], range: i16) -> i16 {
    saturate((sum_of_squares(v) - i64::from(range) * i64::from(range)) >> 15)
}

/// The square root of x² + y² + z².
pub(crate) fn distance(v: [i16; 3]) -> i16 {
    let sum = sum_of_squares(v) as u64;
    let root = sum.isqrt();
    // (root + 1/2)² = root² + root + 1/4, so it is rounded up when the rest is above root.
    saturate((root + u64::from(sum - root * root > root)) as i64)
}

/// The row (`x`, `y`) times the matrix with the rows (cos, -sin) and (sin, cos).
fn turn(angle: i16, x: i64, y: i64) -> (i64, i64) {
    let (sin, cos) = sin_cos(angle);
    (round_shift(x * cos + y * sin, TRIG_BITS), round_shift(y * cos - x * sin, TRIG_BITS))
}

fn widen(value: i16) -> i64 {
    i64::from(value) << GUARD_BITS
}

fn narrow(value: i64) -> i16 {
    saturate(round_shift(value, GUARD_BITS))
}

/// Rotates (`x`, `y`) by `angle`. See [`turn`]: where y goes down, as on the screen, that is
/// counterclockwise.
pub(crate) fn rotate(angle: i16, x: i16, y: i16) -> (i16, i16) {
    let (x, y) = turn(angle, widen(x), widen(y));
    (narrow(x), narrow(y))
}

/// Rotates `v` around three axes: y by `angles[2]`, then x by `angles[1]`, then z by `angles[0]`.
///
/// This is a row times the wiki's three matrices, from left to right:
///
/// - y: x' = x cos - z sin and z' = x sin + z cos, which is [`turn`] with z first and x second;
/// - x: y' = y cos + z sin and z' = z cos - y sin;
/// - z: x' = x cos + y sin and y' = y cos - x sin.
///
/// No value gets longer than √3 * 2^15, which is below 2^28 with the guard bits, so each sum of
/// two products is below 2^59.
pub(crate) fn polar(angles: [i16; 3], v: [i16; 3]) -> [i16; 3] {
    let [x, y, z] = v.map(widen);
    let (z, x) = turn(angles[2], z, x);
    let (y, z) = turn(angles[1], y, z);
    let (x, y) = turn(angles[0], x, y);
    [narrow(x), narrow(y), narrow(z)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pi_is_right_to_the_last_bit_of_an_f64() {
        assert_eq!(PI as f64 / (1u64 << SERIES_BITS) as f64, std::f64::consts::PI);
    }

    #[test]
    fn every_sine_and_cosine_is_within_two_units_of_its_last_bit() {
        let one = f64::from(1 << TRIG_BITS);
        for angle in i16::MIN..=i16::MAX {
            let (sin, cos) = sin_cos(angle);
            let (s, c) = (f64::from(angle) * std::f64::consts::PI / 32768.0).sin_cos();
            assert!((sin as f64 - s * one).abs() <= 2.0, "sine of {angle}");
            assert!((cos as f64 - c * one).abs() <= 2.0, "cosine of {angle}");
        }
    }

    #[test]
    fn quarter_turns_are_exact() {
        let one = 1 << TRIG_BITS;
        assert_eq!(sin_cos(0), (0, one));
        assert_eq!(sin_cos(0x4000), (one, 0));
        assert_eq!(sin_cos(i16::MIN), (0, -one));
        assert_eq!(sin_cos(-0x4000), (-one, 0));
    }
}
