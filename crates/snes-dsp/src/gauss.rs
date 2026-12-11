//! The interpolation, and the one place where its table is made.
//!
//! # The table is an approximation
//!
//! **[`TABLE`] does not have the chip's values.** The chip has 512 entries, and no
//! description was used that gives them all, so they are a gap. In their place is our own
//! smooth window with the same use and scale: the cubic B-spline, whose four weights are
//!
//! ```text
//! (1 - t)^3 / 6,  (3t^3 - 6t^2 + 4) / 6,  (-3t^3 + 3t^2 + 3t + 1) / 6,  t^3 / 6
//! ```
//!
//! It is shaped like a Gaussian curve, spans four samples, and always adds up to 1. **It has no
//! constant that could be fitted to the chip, and it was not compared with a table of the
//! chip's values.** Position `x` of 256 is at `t = (x + 0.5) / 256`, so that the table is the
//! same from both sides. Each entry is its weight times $800, rounded to the nearest.
//!
//! The difference can be heard in principle: in how much of the high frequencies is left.
//! Voices that are not noise differ from the chip's in their samples, and so do VxOUTX,
//! what pitch modulation does, and what the echo writes to RAM. fullsnes says that the
//! chip's table overflows for three samples of -$4000. The arithmetic here has that overflow,
//! but this table reaches it at other positions than the chip's, or at none.
//! **To replace the table, only `make` has to change.**
//!
//! It is made with whole numbers when this is compiled, so every machine has the same one.

/// Makes the table. See above: it is an approximation.
const fn make() -> [i16; 512] {
    let mut table = [0; 512];
    let mut x = 0;
    while x < 256 {
        // t is u / 512, so that what is divided by 6 * 512^3 is a whole number.
        let (u, one) = (2 * x as i64 + 1, 512);
        let divisor = 6 * one * one * one;
        let outer = u * u * u;
        let inner = -3 * u * u * u + 3 * u * u * one + 3 * u * one * one + one * one * one;
        table[x] = ((outer * 0x800 * 2 + divisor) / (divisor * 2)) as i16;
        table[256 + x] = ((inner * 0x800 * 2 + divisor) / (divisor * 2)) as i16;
        x += 1;
    }
    table
}

/// The 512 entries.
#[cfg(test)]
pub(crate) static TABLE: [i16; 512] = make();

/// The four weights for each fraction `0..256`, packed contiguously for one 64-bit load.
static WEIGHTS: [[i16; 4]; 256] = {
    let table = make();
    let mut packed = [[0; 4]; 256];
    let mut f = 0;
    while f < 256 {
        packed[f] = [table[255 - f], table[511 - f], table[256 + f], table[f]];
        f += 1;
    }
    packed
};

/// Sample interpolation mode for S-DSP BRR voices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Interpolation {
    /// Hardware 4-point Gaussian interpolation (default).
    #[default]
    Gaussian,
    /// 2-point linear interpolation between adjacent decoded samples.
    Linear,
    /// 4-point Catmull-Rom cubic interpolation for sharper high frequencies.
    Cubic,
    /// Nearest-neighbor sample hold (no interpolation).
    None,
}

/// Interpolates a 15-bit voice sample using `mode`.
///
/// For [`Interpolation::Gaussian`], calls the exact hardware [`interpolate`] path.
#[inline(always)]
pub(crate) fn interpolate_with(mode: Interpolation, samples: [i16; 4], fraction: usize) -> i32 {
    match mode {
        Interpolation::Gaussian => interpolate(samples, fraction),
        Interpolation::Linear => {
            let a = i32::from(samples[1]);
            let b = i32::from(samples[2]);
            let f = (fraction & 0xFF) as i32;
            (a + (((b - a) * f) >> 8)).clamp(-0x4000, 0x3FFF)
        }
        Interpolation::Cubic => {
            let y0 = i32::from(samples[0]);
            let y1 = i32::from(samples[1]);
            let y2 = i32::from(samples[2]);
            let y3 = i32::from(samples[3]);
            let t = (fraction & 0xFF) as i64;
            let t2 = (t * t) >> 8;
            let t3 = (t2 * t) >> 8;
            let a0 = i64::from(-y0 + 3 * y1 - 3 * y2 + y3);
            let a1 = i64::from(2 * y0 - 5 * y1 + 4 * y2 - y3);
            let a2 = i64::from(-y0 + y2);
            let a3 = i64::from(2 * y1);
            let out = ((a0 * t3 + a1 * t2 + a2 * t) >> 9) + (a3 >> 1);
            (out as i32).clamp(-0x4000, 0x3FFF)
        }
        Interpolation::None => i32::from(samples[1]),
    }
}

/// Makes one 15-bit sample from four, with the oldest first. `fraction` is how far it is from
/// the second to the third, in 1/256.
///
/// The widths are those of fullsnes, "4-Point Gaussian Interpolation": 16-bit products and
/// sums, where the sum of the first three wraps, the last addition is clamped, and then the
/// lowest bit is dropped. anomie's S-DSP document has the same wrap and clamp, but shifts
/// each product to 15 bits. That can give another lowest bit. fullsnes gives the width of
/// each step, and the FIR filter, where the two agree, also drops its lowest bit
/// at the end.
#[inline(always)]
pub(crate) fn interpolate(samples: [i16; 4], fraction: usize) -> i32 {
    let [w0, w1, w2, w3] = WEIGHTS[fraction & 0xFF];
    let sum = ((i32::from(w0) * i32::from(samples[0])) >> 10)
        + ((i32::from(w1) * i32::from(samples[1])) >> 10)
        + ((i32::from(w2) * i32::from(samples[2])) >> 10);
    let last = (i32::from(w3) * i32::from(samples[3])) >> 10;
    crate::clamp16(i32::from(sum as i16) + last) >> 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_rises_and_each_four_entries_add_up_to_about_800() {
        assert!(TABLE.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(TABLE[0] >= 0);
        for x in 0..256 {
            let sum = TABLE[x] + TABLE[255 - x] + TABLE[256 + x] + TABLE[511 - x];
            assert!((0x7FE..=0x802).contains(&sum), "{x} has {sum:03X}");
        }
    }

    #[test]
    fn the_sum_of_three_wraps_and_the_last_addition_is_clamped() {
        let mut clamped = 0;
        for fraction in 0..256 {
            let three = TABLE[255 - fraction] + TABLE[511 - fraction] + TABLE[256 + fraction];
            let all = three + TABLE[fraction];
            // With the lowest sample, each product is -16 times its entry.
            let expected = if three > 0x800 {
                0x3FF8
            } else if all > 0x800 {
                clamped += 1;
                -0x4000
            } else {
                -8 * i32::from(all)
            };
            assert_eq!(interpolate([-0x4000; 4], fraction), expected, "position {fraction}");
        }
        assert!(clamped > 0);
    }

    #[test]
    fn interpolation_takes_the_entries_in_the_documented_order() {
        for fraction in 0..256 {
            for (place, entry) in
                [255 - fraction, 511 - fraction, 256 + fraction, fraction].into_iter().enumerate()
            {
                let mut samples = [0; 4];
                samples[place] = 0x400;
                assert_eq!(interpolate(samples, fraction), i32::from(TABLE[entry]) >> 1);
            }
        }
    }
}
