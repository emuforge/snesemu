//! The data ROM: 1024 values of 24 bits, worked out from formulas when this is compiled.
//!
//! fullsnes ("Capcom CX4", "CX4ROM") gives a formula for each of six tables, and its first and last
//! value. **Nothing here comes from a dump of the chip, and nothing was compared with one.**
//!
//! | Index | Formula |
//! |---|---|
//! | 000-0FF | $800000 / n, and $FFFFFF for 0 |
//! | 100-1FF | $100000 × √n |
//! | 200-27F | $1000000 × sin(n × 90° / 128) |
//! | 280-2FF | $800000 × asin(n / 128) / 90° |
//! | 300-37F | $10000 × tan(n × 90° / 128) |
//! | 380-3FF | $1000000 × cos(n × 90° / 128), and $FFFFFF for 0 |
//!
//! **What is not confirmed:**
//!
//! - **That each value is truncated.** With truncation, the twelve values that fullsnes shows are
//!   right. Rounding to the nearest would make the last ones of four tables one higher, so these four
//!   are truncated. No source says so for any other value, so another value can be one off.
//! - The steps of the angles and of the arcsine. fullsnes writes "0..89'" and "0..0.99". Its text
//!   has $80 steps in 90°, and steps of 90°/128 and 1/128 give its last values.
//!
//! # How they are exact
//!
//! There are only integers here, so that each machine has the same values. Numbers have 60 bits
//! after the point. An angle is a fraction of 90° with 23 bits. The sine and cosine of 90°, 45°,
//! 22.5° and so on come from the half-angle formulas, which need only square roots and divisions.
//! Adding the angles of the bits that are set gives any other angle, without π. The arcsine finds
//! its bits from the highest down: each stays if the sine is then not too large. This truncates it.
//!
//! The errors are far below `MARGIN`, and a test shows that no value is so near
//! a whole number that this could matter, but for tan 45°, which is exactly 1.

/// 1, with 60 bits after the point.
const ONE: u64 = 1 << 60;
/// The bits in a fraction of 90°.
const ANGLE_BITS: usize = 23;
/// Added before a sine, tangent or cosine is truncated, in units of its last bit, with 60 bits
/// after the point. It is 2^-20, and keeps tan 45° from becoming one too small.
const MARGIN: u128 = 1 << 40;

/// The data ROM.
pub static DATA_ROM: [u32; 1024] = data_rom();

/// The sine and cosine of an angle from 0° to 90°.
#[derive(Clone, Copy)]
struct Angle {
    sin: u64,
    cos: u64,
}

const fn times(a: u64, b: u64) -> u64 {
    ((a as u128 * b as u128) >> 60) as u64
}

impl Angle {
    const ZERO: Self = Self { sin: 0, cos: ONE };

    /// The sum of two angles, which is below 90°.
    const fn plus(self, other: Self) -> Self {
        Self {
            sin: times(self.sin, other.cos) + times(self.cos, other.sin),
            cos: times(self.cos, other.cos).saturating_sub(times(self.sin, other.sin)),
        }
    }

    /// 45°, 22.5° and so on: the angle of each bit, from the highest.
    const fn of_bits() -> [Self; ANGLE_BITS] {
        let mut all = [Self::ZERO; ANGLE_BITS];
        let mut last = Self { sin: ONE, cos: 0 };
        let mut bit = 0;
        while bit < ANGLE_BITS {
            let cos = ((((ONE + last.cos) / 2) as u128) << 60).isqrt() as u64;
            let sin = (((last.sin as u128) << 59) / cos as u128) as u64;
            last = Self { sin, cos };
            all[bit] = last;
            bit += 1;
        }
        all
    }

    /// The angle `n` × 90° / 128.
    const fn step(n: u64, bits: &[Self; ANGLE_BITS]) -> Self {
        let mut angle = Self::ZERO;
        let mut bit = 0;
        while bit < 7 {
            if n & (0x40 >> bit) != 0 {
                angle = angle.plus(bits[bit]);
            }
            bit += 1;
        }
        angle
    }
}

/// A value times 2^24 or less, truncated and at most $FFFFFF.
const fn truncated(value: u128) -> u32 {
    let whole = (value + MARGIN) >> 60;
    if whole > 0xFF_FFFF { 0xFF_FFFF } else { whole as u32 }
}

const fn sine(n: u64, bits: &[Angle; ANGLE_BITS]) -> u128 {
    (Angle::step(n, bits).sin as u128) << 24
}

const fn cosine(n: u64, bits: &[Angle; ANGLE_BITS]) -> u128 {
    (Angle::step(n, bits).cos as u128) << 24
}

/// The quotient has 60 bits after the point, and so has the result after the factor of 2^16.
const fn tangent(n: u64, bits: &[Angle; ANGLE_BITS]) -> u128 {
    let angle = Angle::step(n, bits);
    (((angle.sin as u128) << 60) / angle.cos as u128) << 16
}

const fn arcsine(n: u64, bits: &[Angle; ANGLE_BITS]) -> u32 {
    let wanted = n << 53;
    let (mut angle, mut found, mut bit) = (Angle::ZERO, 0, 0);
    while bit < ANGLE_BITS {
        let next = angle.plus(bits[bit]);
        found <<= 1;
        if next.sin <= wanted {
            angle = next;
            found |= 1;
        }
        bit += 1;
    }
    found
}

const fn data_rom() -> [u32; 1024] {
    let bits = Angle::of_bits();
    let mut rom = [0; 1024];
    let mut n = 0;
    while n < 256 {
        rom[n] = if n == 0 { 0xFF_FFFF } else { 0x80_0000 / n as u32 };
        rom[0x100 + n] = ((n as u64) << 40).isqrt() as u32;
        n += 1;
    }
    let mut n = 0;
    while n < 128 {
        rom[0x200 + n] = truncated(sine(n as u64, &bits));
        rom[0x280 + n] = arcsine(n as u64, &bits);
        rom[0x300 + n] = truncated(tangent(n as u64, &bits));
        rom[0x380 + n] = truncated(cosine(n as u64, &bits));
        n += 1;
    }
    rom
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    #[test]
    fn the_first_and_last_value_of_each_table_are_those_in_fullsnes() {
        let shown = [
            (0x000, 0xFF_FFFF, 0x0FF, 0x00_8080),
            (0x100, 0x00_0000, 0x1FF, 0xFF_7FDF),
            (0x200, 0x00_0000, 0x27F, 0xFF_FB10),
            (0x280, 0x00_0000, 0x2FF, 0x75_CEB4),
            (0x300, 0x00_0000, 0x37F, 0x51_7BB5),
            (0x380, 0xFF_FFFF, 0x3FF, 0x03_243A),
        ];
        for (first, a, last, b) in shown {
            assert_eq!((DATA_ROM[first], DATA_ROM[last]), (a, b), "{first:03X} to {last:03X}");
        }
    }

    #[test]
    fn each_table_only_rises_or_only_falls() {
        assert!(DATA_ROM[..0x100].windows(2).all(|two| two[0] > two[1]));
        for table in [0x100..0x200, 0x200..0x280, 0x280..0x300, 0x300..0x380] {
            assert!(DATA_ROM[table].windows(2).all(|two| two[0] < two[1]));
        }
        assert!(DATA_ROM[0x380..].windows(2).all(|two| two[0] > two[1]));
        assert!(DATA_ROM.iter().all(|&value| value <= 0xFF_FFFF));
    }

    #[test]
    fn each_value_is_at_most_one_from_the_same_formula_in_floating_point() {
        let near = |index: usize, value: f64| {
            let difference = f64::from(DATA_ROM[index]) - value.min(16_777_215.0).floor();
            assert!(difference.abs() <= 1.0, "{index:03X}: {difference}");
        };
        for n in 0..256 {
            near(n, 8_388_608.0 / n as f64);
            near(0x100 + n, 1_048_576.0 * (n as f64).sqrt());
        }
        for n in 0..128 {
            let part = n as f64 / 128.0;
            near(0x200 + n, 16_777_216.0 * (part * FRAC_PI_2).sin());
            near(0x280 + n, 8_388_608.0 * part.asin() / FRAC_PI_2);
            near(0x300 + n, 65_536.0 * (part * FRAC_PI_2).tan());
            near(0x380 + n, 16_777_216.0 * (part * FRAC_PI_2).cos());
        }
    }

    #[test]
    fn no_value_is_so_near_a_whole_number_that_truncating_it_is_in_doubt() {
        // Twice the margin on both sides, which is far more than the errors.
        let clear = |value: u128| {
            let rest = value & (u128::from(ONE) - 1);
            rest > 2 * MARGIN && rest < u128::from(ONE) - 2 * MARGIN
        };
        let bits = Angle::of_bits();
        for n in 1..128 {
            assert!(clear(sine(n, &bits)), "sine {n}");
            assert!(clear(cosine(n, &bits)), "cosine {n}");
            assert!(n == 64 || clear(tangent(n, &bits)), "tangent {n}");
        }
        assert_eq!(DATA_ROM[0x340], 0x1_0000, "tan 45° is 1");
    }

    #[test]
    fn the_sine_and_cosine_of_each_angle_have_errors_far_below_the_margin() {
        // The squares have to add up to 1. 2^12 is 2^-48, and the margin is 2^-44 of the value.
        let bits = Angle::of_bits();
        for angle in (0..128).map(|n| Angle::step(n, &bits)).chain(bits) {
            let sum = times(angle.sin, angle.sin) + times(angle.cos, angle.cos);
            assert!(sum.abs_diff(ONE) < 1 << 12, "{}", sum.abs_diff(ONE));
        }
    }

    #[test]
    fn an_arcsine_is_the_last_angle_whose_sine_is_not_too_large() {
        let bits = Angle::of_bits();
        let sine = |angle: u32| {
            let set = (0..ANGLE_BITS).filter(|bit| angle & (1 << (ANGLE_BITS - 1 - bit)) != 0);
            set.fold(Angle::ZERO, |sum, bit| sum.plus(bits[bit])).sin
        };
        // asin 0 is exactly 0, and the others have to be clear of the errors on both sides.
        for n in 1..128u64 {
            let found = DATA_ROM[0x280 + n as usize];
            assert!(sine(found) + (1 << 12) < n << 53, "{n}");
            assert!(sine(found + 1) > (n << 53) + (1 << 12), "{n}");
        }
    }
}
