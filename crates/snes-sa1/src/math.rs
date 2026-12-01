//! The arithmetic unit: $2250 to $2254, and $2306 to $230B. From fullsnes, "SA-1 Arithmetic Maths".
//!
//! Documented: multiplication and division take 5 cycles, and the sum takes 6. Multiplication is
//! signed. Division has a signed dividend and an unsigned divisor, and its remainder is never
//! negative, so its quotient is rounded down. Divided by 0, both are 0. (It mentions that others
//! claim other values.) The sum has 40 bits. It starts at 0 when bit 1 of MCNT is written as 1. A
//! multiplication uses up parameter B, and a division uses up both.
//!
//! These are guesses, as it does not say:
//!
//! - Until an operation is done, its result is the one before.
//! - One that is started while another still runs comes after it, and only the new one has to be
//!   waited for.
//! - A parameter that was used up is 0, and the sum uses up B as a multiplication does.
//! - **The overflow flag** stays until the sum is set to 0. The sum goes on with its lower 40 bits.
//! - Mode 3 is the same as mode 2, as bit 1 is the sum's.
//! - Bits 32 to 39 are 0 after a multiplication or a division. The other bits of $230B are 0.

use forge_state::state_struct;

use crate::timing::CYCLE;

/// The most clocks that an operation takes.
const LONGEST: u64 = 6 * CYCLE;
/// The sum's bits.
const SUM: u64 = 0xFF_FFFF_FFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Answer {
    /// The 40 bits of MR.
    bits: u64,
    overflow: bool,
}
state_struct!(Answer { bits, overflow });

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Math {
    /// MCNT.
    mode: u8,
    /// MA and MB.
    a: u16,
    b: u16,
    /// What is read until the last operation is done, its own answer, and when it is done.
    before: Answer,
    answer: Answer,
    done: u64,
}
state_struct!(Math { mode, a, b, before, answer, done });

impl Math {
    pub(crate) const POWER_ON: Self = {
        let answer = Answer { bits: 0, overflow: false };
        Self { mode: 0, a: 0, b: 0, before: answer, answer, done: 0 }
    };

    /// Whether it can be like this at a time: it was loaded.
    pub(crate) fn is_sane(&self, now: u64) -> bool {
        self.before.bits <= SUM && self.answer.bits <= SUM && self.done <= now + LONGEST
    }

    /// The console's reset. Only MCNT has a documented value, and the rest stays.
    pub(crate) fn reset(&mut self) {
        self.mode = 0;
    }

    /// Writes $2250 to $2254.
    pub(crate) fn write(&mut self, register: u16, value: u8, clock: u64) {
        let low = |word: u16| word & 0xFF00 | u16::from(value);
        let high = |word: u16| word & 0x00FF | u16::from(value) << 8;
        match register {
            0x2250 => {
                self.mode = value;
                if value & 2 != 0 {
                    *self = Self { mode: value, a: self.a, b: self.b, ..Self::POWER_ON };
                }
            }
            0x2251 => self.a = low(self.a),
            0x2252 => self.a = high(self.a),
            0x2253 => self.b = low(self.b),
            0x2254 => {
                self.b = high(self.b);
                self.start(clock);
            }
            _ => {}
        }
    }

    fn start(&mut self, clock: u64) {
        let (a, b) = (self.a as i16, self.b as i16);
        let product = i32::from(a) * i32::from(b);
        self.before = self.answer;
        let cycles = match self.mode & 3 {
            0 => {
                self.answer.bits = u64::from(product as u32);
                5
            }
            1 => {
                let (dividend, divisor) = (i32::from(a), i32::from(self.b));
                let quotient = dividend.checked_div_euclid(divisor).unwrap_or(0) as u16;
                let remainder = dividend.checked_rem_euclid(divisor).unwrap_or(0) as u16;
                self.answer.bits = u64::from(remainder) << 16 | u64::from(quotient);
                self.a = 0;
                5
            }
            _ => {
                // The sum's sign is moved to the top and back.
                let sum = ((self.answer.bits << 24) as i64 >> 24) + i64::from(product);
                self.answer.bits = sum as u64 & SUM;
                self.answer.overflow |= !(-1 << 39..1 << 39).contains(&sum);
                6
            }
        };
        self.b = 0;
        self.done = clock + cycles * CYCLE;
    }

    /// Reads $2306 to $230B.
    pub(crate) fn read(&self, register: u16, clock: u64) -> u8 {
        let answer = if clock >= self.done { self.answer } else { self.before };
        match register {
            0x230B => u8::from(answer.overflow) << 7,
            _ => answer.bits.to_le_bytes()[usize::from(register - 0x2306) % 8],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDGES: [u16; 12] =
        [0, 1, 2, 3, 0x7F, 0xFF, 0x100, 0x7FFE, 0x7FFF, 0x8000, 0x8001, 0xFFFF];

    /// All pairs of the edges, and many others.
    fn pairs() -> impl Iterator<Item = (u16, u16)> {
        let mut seed = 5_u32;
        let others = std::iter::repeat_with(move || {
            seed = seed.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
            let word = seed ^ seed >> 15;
            (word as u16, (word >> 16) as u16)
        });
        let edges = EDGES.into_iter().flat_map(|a| EDGES.map(|b| (a, b)));
        edges.chain(others.take(1_000_000))
    }

    fn write_a(math: &mut Math, a: u16) {
        let [low, high] = a.to_le_bytes();
        math.write(0x2251, low, 0);
        math.write(0x2252, high, 0);
    }

    fn write_b(math: &mut Math, b: u16, clock: u64) {
        let [low, high] = b.to_le_bytes();
        math.write(0x2253, low, clock);
        math.write(0x2254, high, clock);
    }

    /// MR as 40 bits, and the overflow flag.
    fn read(math: &Math, clock: u64) -> (u64, bool) {
        let bytes = (0x2306..0x230B).rev().map(|register| u64::from(math.read(register, clock)));
        let overflow = match math.read(0x230B, clock) {
            0x00 => false,
            0x80 => true,
            other => panic!("{other:02x}"),
        };
        (bytes.fold(0, |all, byte| all << 8 | byte), overflow)
    }

    fn of(mode: u8) -> Math {
        let mut math = Math::POWER_ON;
        math.write(0x2250, mode, 0);
        math
    }

    #[test]
    fn products_are_exact() {
        let mut math = of(0);
        for (a, b) in pairs() {
            write_a(&mut math, a);
            write_b(&mut math, b, 0);
            let product = i64::from(a as i16) * i64::from(b as i16);
            assert_eq!(read(&math, 10), (product as u64 & 0xFFFF_FFFF, false), "{a:04x} {b:04x}");
        }
    }

    #[test]
    fn quotients_are_rounded_down_and_remainders_are_never_negative() {
        let mut math = of(1);
        for (a, b) in pairs() {
            write_a(&mut math, a);
            write_b(&mut math, b, 0);
            let (result, overflow) = read(&math, 10);
            let (quotient, remainder) = (result as u16 as i16, (result >> 16) as u16);
            assert!(result < 1 << 32 && !overflow);
            if b == 0 {
                assert_eq!((quotient, remainder), (0, 0));
            } else {
                let back = i64::from(quotient) * i64::from(b) + i64::from(remainder);
                assert_eq!(back, i64::from(a as i16), "{a:04x} {b:04x}");
                assert!(remainder < b, "{a:04x} {b:04x}");
            }
        }
    }

    #[test]
    fn sums_are_exact_in_40_bits_and_say_when_they_do_not_fit() {
        for mode in [2, 3] {
            let mut math = of(mode);
            // As a wide number, and as what is left of it in 40 bits.
            let (mut sum, mut overflow) = (0_i128, false);
            for (index, (a, b)) in pairs().enumerate() {
                // Parts of it have only large numbers of one sign.
                let (a, b) = match index / 2000 % 4 {
                    1 => (0x8000, 0x8000),
                    2 => (0x7FFF, 0x8000),
                    _ => (a, b),
                };
                if index % 50_000 == 49_999 {
                    math.write(0x2250, mode, 0);
                    (sum, overflow) = (0, false);
                    assert_eq!(read(&math, 0), (0, false));
                }
                write_a(&mut math, a);
                write_b(&mut math, b, 0);
                sum += i128::from(a as i16) * i128::from(b as i16);
                if !(-(1_i128 << 39)..1_i128 << 39).contains(&sum) {
                    overflow = true;
                    sum = (sum + (1 << 39)).rem_euclid(1 << 40) - (1 << 39);
                }
                assert_eq!(read(&math, 12), (sum as u64 & SUM, overflow), "{index}");
            }
        }
    }

    #[test]
    fn the_first_sum_that_can_overflow_is_the_512th() {
        let mut math = of(2);
        for count in 1..=512 {
            write_a(&mut math, 0x8000);
            write_b(&mut math, 0x8000, 0);
            assert_eq!(read(&math, 12).1, count == 512);
        }
    }

    #[test]
    fn results_come_after_five_cycles_and_sums_after_six() {
        for (mode, cycles) in [(0, 5), (1, 5), (2, 6)] {
            let mut math = of(mode);
            write_a(&mut math, 100);
            write_b(&mut math, 7, 1000);
            let first = read(&math, 2000);
            write_a(&mut math, 50);
            write_b(&mut math, 3, 3000);
            assert_eq!(read(&math, 3000), first);
            assert_eq!(read(&math, 3000 + cycles * 2 - 1), first);
            assert_ne!(read(&math, 3000 + cycles * 2), first);
        }
    }

    #[test]
    fn a_is_kept_by_products_and_sums_and_b_by_nothing() {
        for (mode, kept) in [(0, true), (1, false), (2, true)] {
            let mut math = of(mode);
            write_a(&mut math, 0x1234);
            write_b(&mut math, 0x0056, 0);
            assert_eq!((math.a == 0x1234, math.b), (kept, 0));
        }
    }

    #[test]
    fn sums_that_start_before_the_last_one_is_done_all_count() {
        let mut math = of(2);
        for clock in 0..10 {
            write_a(&mut math, 3);
            write_b(&mut math, 5, clock);
        }
        assert_eq!(read(&math, 30), (150, false));
    }
}
