//! The multiplier and divider of the main processor's chip ($4202 to $4206, $4214 to $4217).
//!
//! **They count the main processor's cycles,** 8 for a multiplication and 16 for a division,
//! whatever their clocks are (SNESdev Wiki, "Multiplication" and "Division"). Nothing is done in each
//! cycle: what is there is worked out when it is read. These are guesses:
//!
//! - **A multiplication that is not done** has added WRMPYB for the low bits of WRMPYA, one for each
//!   cycle. The documents say only that it is right N cycles sooner when the top N bits are 0.
//! - **A division that is not done** still shows what was there before. What the chip shows is not known.
//! - **A start while one is running** does nothing. The documents say that it does not start
//!   again and spoils the result, but not how.

use forge_state::{StateIo, Stateful, state_struct};

/// Both, with their registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Math {
    factor: u8,
    dividend: u16,
    /// RDDIV and RDMPY when nothing runs.
    quotient: u16,
    product: u16,
    running: Option<Running>,
}
state_struct!(Math { factor, dividend, quotient, product, running });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Running {
    /// The processor's cycle after which it began.
    since: u64,
    work: Work,
}
state_struct!(Running { since, work });

impl Default for Running {
    fn default() -> Self {
        Self { since: 0, work: Work::Multiply(0, 0) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    Multiply(u8, u8),
    Divide(u16, u8),
}

impl Stateful for Work {
    fn state(&mut self, io: &mut StateIo) {
        let (mut divides, mut left, mut right) = match *self {
            Self::Multiply(left, right) => (false, u16::from(left), right),
            Self::Divide(left, right) => (true, left, right),
        };
        divides.state(io);
        left.state(io);
        right.state(io);
        if io.loading() {
            *self = match u8::try_from(left) {
                _ if divides => Self::Divide(left, right),
                Ok(left) => Self::Multiply(left, right),
                Err(_) => return io.fail("a factor is too large"),
            };
        }
    }
}

impl Work {
    const fn cycles(self) -> u64 {
        match self {
            Self::Multiply(..) => 8,
            Self::Divide(..) => 16,
        }
    }

    /// RDDIV and RDMPY when it is done.
    fn result(self) -> (u16, u16) {
        match self {
            Self::Multiply(a, b) => (b.into(), u16::from(a) * u16::from(b)),
            Self::Divide(dividend, 0) => (0xFFFF, dividend),
            Self::Divide(dividend, by) => (dividend / u16::from(by), dividend % u16::from(by)),
        }
    }
}

impl Math {
    /// As they are when the console is turned on (fullsnes, "SNES I/O Map").
    #[must_use]
    pub const fn new() -> Self {
        Self { factor: 0xFF, dividend: 0xFFFF, quotient: 0, product: 0, running: None }
    }

    /// Whether it can be like this after `now` cycles: it was loaded.
    #[must_use]
    pub fn is_sane(&self, now: u64) -> bool {
        self.running.is_none_or(|running| running.since <= now)
    }

    /// Ends what is done after `now` cycles. Reads and writes do this, so it only matters for
    /// comparing states.
    pub fn finish(&mut self, now: u64) {
        if let Some(Running { since, work }) = self.running
            && now - since >= work.cycles()
        {
            (self.quotient, self.product) = work.result();
            self.running = None;
        }
    }

    fn start(&mut self, work: Work, now: u64) {
        self.finish(now);
        if self.running.is_none() {
            self.running = Some(Running { since: now, work });
        }
    }

    /// Writes $4202 to $4206, after `now` cycles.
    pub fn write(&mut self, address: u16, value: u8, now: u64) {
        let [low, high] = self.dividend.to_le_bytes();
        match address {
            0x4202 => self.factor = value,
            0x4203 => self.start(Work::Multiply(self.factor, value), now),
            0x4204 => self.dividend = u16::from_le_bytes([value, high]),
            0x4205 => self.dividend = u16::from_le_bytes([low, value]),
            0x4206 => self.start(Work::Divide(self.dividend, value), now),
            _ => {}
        }
    }

    /// Reads $4214 to $4217, after `now` cycles.
    pub fn read(&mut self, address: u16, now: u64) -> u8 {
        self.finish(now);
        let product = match self.running {
            Some(Running { since, work: Work::Multiply(a, b) }) => {
                let done = (1u16 << (now - since)) - 1;
                (u16::from(a) & done) * u16::from(b)
            }
            _ => self.product,
        };
        let [quotient, product] = [self.quotient, product].map(u16::to_le_bytes);
        [quotient[0], quotient[1], product[0], product[1]][usize::from(address & 3)]
    }
}

#[cfg(test)]
mod tests {
    use super::Math;

    fn results(math: &mut Math, now: u64) -> (u16, u16) {
        let read = [0x4214, 0x4215, 0x4216, 0x4217].map(|address| math.read(address, now));
        (u16::from_le_bytes([read[0], read[1]]), u16::from_le_bytes([read[2], read[3]]))
    }

    #[test]
    fn products_are_there_after_8_cycles_and_sooner_when_the_top_bits_are_0() {
        for (a, b) in (0..=255).flat_map(|a| [(a, 0), (a, 1), (a, 0x9D), (a, 255)]) {
            let mut math = Math::new();
            math.write(0x4202, a, 5);
            math.write(0x4203, b, 10);
            let product = u16::from(a) * u16::from(b);
            for now in 10 + u64::from(8 - a.leading_zeros())..18 {
                assert_eq!(results(&mut math, now).1, product, "{a} * {b} at {now}");
            }
            assert_eq!(results(&mut math, 18), (b.into(), product));
        }
    }

    #[test]
    fn quotients_and_rests_are_there_after_16_cycles() {
        for dividend in (0..=0xFFFF).step_by(251) {
            for by in [0, 1, 2, 3, 0x7F, 0x80, 0xFF] {
                let mut math = Math::new();
                let [low, high] = u16::to_le_bytes(dividend);
                math.write(0x4204, low, 0);
                math.write(0x4205, high, 0);
                math.write(0x4206, by, 100);
                assert_eq!(results(&mut math, 115), (0, 0));
                let expected = match by {
                    0 => (0xFFFF, dividend),
                    _ => (dividend / u16::from(by), dividend % u16::from(by)),
                };
                assert_eq!(results(&mut math, 116), expected);
            }
        }
    }
}
