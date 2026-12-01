//! The decompression, written from Andreas Naive's description in words,
//! <https://wiki.superfamicom.org/s-dd1>. fullsnes' "S-DD1 Decompression Algorithm" settles what that
//! leaves open, as is said below.
//!
//! The first 4 bits of the data say how the bits of the output are put into bitplanes
//! ([`Planes`]), and which earlier bits of its bitplane choose a bit's context ([`Template`]).
//! The rest is codewords. From the first bit to the last:
//!
//! 1. The next bit's **context** is whether its bitplane is odd, and 3 or 4 earlier bits of it.
//! 2. Each context has the bit that is more likely (the MPS), and one of 33 **states** ([`STATES`]).
//!    The state says which of 8 codes to use.
//! 3. Each code has a **run:** some zeros, and then maybe a one. If it is used up, the next codeword
//!    is read. The order of the codewords is the order in which the runs are needed.
//! 4. The next bit of the run is 0 for the more likely bit and 1 for the other one.
//! 5. After the last bit of a run, the context gets its next state. The bit says which.
//!
//! **From fullsnes,** as Naive does not say them: two bitplanes that go together are decoded one bit
//! of each at a time. All MPS and all earlier bits are 0 at the start. The first bit of a byte is
//! bit 7 in bitplanes, and bit 0 in [`Planes::Bytes`]. Naive calls 4 bitplanes "10", and once "11".
//! fullsnes and the bytes that he names there ($80-$BF) both say "10".

use forge_state::{state_enum, state_struct};

/// One state of a context: the code that it uses, and the states after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// Which code, 0 to 7. Its runs have up to `1 << code` zeros.
    pub code: u8,
    /// The next state if the run ended without a one.
    pub after_zeros: u8,
    /// The next state if the run ended with a one. In states 0 and 1, the MPS also changes.
    pub after_one: u8,
}

const fn step(code: u8, after_zeros: u8, after_one: u8) -> Step {
    Step { code, after_zeros, after_one }
}

/// The states, as Andreas Naive published them ("Probability Estimation Module").
pub const STATES: [Step; 33] = [
    step(0, 25, 25),
    step(0, 2, 1),
    step(0, 3, 1),
    step(0, 4, 2),
    step(0, 5, 3),
    step(1, 6, 4),
    step(1, 7, 5),
    step(1, 8, 6),
    step(1, 9, 7),
    step(2, 10, 8),
    step(2, 11, 9),
    step(2, 12, 10),
    step(2, 13, 11),
    step(3, 14, 12),
    step(3, 15, 13),
    step(3, 16, 14),
    step(3, 17, 15),
    step(4, 18, 16),
    step(4, 19, 17),
    step(5, 20, 18),
    step(5, 21, 19),
    step(6, 22, 20),
    step(6, 23, 21),
    step(7, 24, 22),
    step(7, 24, 23),
    // Only a context that was never used before gets to these.
    step(0, 26, 1),
    step(1, 27, 2),
    step(2, 28, 4),
    step(3, 29, 8),
    step(4, 30, 12),
    step(5, 31, 16),
    step(6, 32, 18),
    step(7, 24, 22),
];

/// How the bits of the output are put into bitplanes: bits 7-6 of the first byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Planes {
    /// 0: two bitplanes, with one byte of each in turn.
    Two,
    /// 1: eight, in pairs. Each pair has 16 bytes, like a tile's.
    Eight,
    /// 2: four, in pairs in the same way.
    Four,
    /// 3: each bit of a byte is in a bitplane of its own.
    Bytes,
}

/// Which earlier bits of its bitplane choose a bit's context: bits 5-4 of the first byte. 1 is the
/// one before it. In a tile, 7, 8 and 9 are above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    /// 0: bits 1, 7, 8 and 9.
    Around,
    /// 1: bits 1, 8 and 9.
    AboveLeft,
    /// 2: bits 1, 7 and 8.
    AboveRight,
    /// 3: bits 1, 2, 8 and 9.
    TwoLeft,
}

impl Planes {
    /// What a first byte says.
    #[must_use]
    pub const fn new(header: u8) -> Self {
        match header >> 6 {
            0 => Self::Two,
            1 => Self::Eight,
            2 => Self::Four,
            _ => Self::Bytes,
        }
    }

    /// How many bitplanes there are.
    #[must_use]
    pub const fn count(self) -> u8 {
        match self {
            Self::Two => 2,
            Self::Four => 4,
            Self::Eight | Self::Bytes => 8,
        }
    }
}

impl Template {
    /// What a first byte says.
    #[must_use]
    pub const fn new(header: u8) -> Self {
        match header >> 4 & 3 {
            0 => Self::Around,
            1 => Self::AboveLeft,
            2 => Self::AboveRight,
            _ => Self::TwoLeft,
        }
    }

    /// The bits that choose the context. Bit 0 is the one before.
    const fn mask(self) -> u16 {
        match self {
            Self::Around => 0b1_1100_0001,
            Self::AboveLeft => 0b1_1000_0001,
            Self::AboveRight => 0b0_1100_0001,
            Self::TwoLeft => 0b1_1000_0011,
        }
    }
}

/// The context of a bitplane's next bit. `earlier` has its earlier bits, with the last one in bit 0.
///
/// How contexts are numbered cannot be seen, as all start the same. Bits 6-8 go to 1-3 here. Bit 1,
/// which is never used together with bit 6, keeps its place. Bit 4 is for odd bitplanes.
const fn context(plane: usize, earlier: u16, mask: u16) -> usize {
    let used = earlier & mask;
    (plane & 1) << 4 | (used >> 5 | used & 3) as usize
}

/// What is left of a code's run: zeros, and then maybe a one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Run {
    zeros: u8,
    one: bool,
}

/// The codewords: the bits after the last one that was used, from bit 15 on. The bits below are 0.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Input {
    bits: u16,
    count: u8,
}

impl Input {
    /// Reads a codeword of a code. `next` reads the next byte of the data.
    ///
    /// A 0 is `1 << code` zeros. A 1 and `code` more bits is a one after up to `(1 << code) - 1`
    /// zeros. Those bits are how many zeros fewer there are, with the **lowest bit first** (Naive's
    /// table for code 4).
    #[inline]
    fn codeword(&mut self, code: u8, next: &mut impl FnMut() -> u8) -> Run {
        // At most 8 bits are used, so one more byte is always enough.
        if self.count < 8 {
            self.bits |= u16::from(next()) << (8 - self.count);
            self.count += 8;
        }
        if self.bits & 0x8000 == 0 {
            self.bits <<= 1;
            self.count -= 1;
            return Run { zeros: 1 << code, one: false };
        }
        // The 7 bits after the 1. Those that are not this codeword's are then put above it.
        let fewer = ((self.bits >> 8) as u8).reverse_bits() >> 1 & ((1 << code) - 1);
        self.bits <<= code + 1;
        self.count -= code + 1;
        Run { zeros: (1 << code) - 1 - fewer, one: true }
    }
}

/// A decompression that can stop after each byte. The data is not part of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoder {
    planes: Planes,
    template: Template,
    input: Input,
    runs: [Run; 8],
    /// The state of each context.
    states: [u8; 32],
    /// The more likely bit of each context.
    likely: u32,
    /// The earlier bits of each bitplane, with the last one in bit 0.
    earlier: [u16; 8],
    /// How many bytes it gave, as far as that says where in a tile it is.
    position: u8,
}

impl Decoder {
    /// Starts. `next` reads the next byte of the data, here and in [`Decoder::byte`].
    pub fn start(next: &mut impl FnMut() -> u8) -> Self {
        let header = next();
        Self {
            planes: Planes::new(header),
            template: Template::new(header),
            input: Input { bits: u16::from(header) << 12, count: 4 },
            runs: [Run::default(); 8],
            states: [0; 32],
            likely: 0,
            earlier: [0; 8],
            position: 0,
        }
    }

    /// Decompresses a byte.
    #[inline]
    pub fn byte(&mut self, next: &mut impl FnMut() -> u8) -> u8 {
        let mask = self.template.mask();
        if self.planes == Planes::Bytes {
            return (0..8).fold(0, |byte, plane| byte | self.bit(plane, mask, next) << plane);
        }
        // 16 bytes for each pair, and in them one of the first bitplane and one of the second.
        let pair = usize::from(self.position >> 4) * 2;
        let second = usize::from(self.position & 1);
        if second == 0 {
            for _ in 0..8 {
                self.bit(pair, mask, next);
                self.bit(pair + 1, mask, next);
            }
        }
        self.position = (self.position + 1) & (self.planes.count() * 8 - 1);
        self.earlier[pair + second] as u8
    }

    /// Decompresses the next bit of a bitplane.
    #[inline]
    fn bit(&mut self, plane: usize, mask: u16, next: &mut impl FnMut() -> u8) -> u8 {
        let context = context(plane, self.earlier[plane], mask);
        let state = self.states[context];
        let Step { code, after_zeros, after_one } = STATES[usize::from(state)];
        let run = &mut self.runs[usize::from(code)];
        if *run == Run::default() {
            *run = self.input.codeword(code, next);
        }
        let mut bit = self.likely >> context & 1;
        if run.zeros == 0 {
            run.one = false;
            bit ^= 1;
            self.states[context] = after_one;
            self.likely ^= u32::from(state < 2) << context;
        } else {
            run.zeros -= 1;
            if *run == Run::default() {
                self.states[context] = after_zeros;
            }
        }
        self.earlier[plane] = self.earlier[plane] << 1 | bit as u16;
        bit as u8
    }
}

impl Default for Decoder {
    /// As if all data was 0.
    fn default() -> Self {
        Self::start(&mut || 0)
    }
}

state_enum!(Planes { Two, Eight, Four, Bytes });
state_enum!(Template { Around, AboveLeft, AboveRight, TwoLeft });
state_struct!(Run { zeros, one });
state_struct!(Input { bits, count });

impl forge_state::Stateful for Decoder {
    fn state(&mut self, io: &mut forge_state::StateIo) {
        let Self { planes, template, input, runs, states, likely, earlier, position } = self;
        planes.state(io);
        template.state(io);
        input.state(io);
        runs.state(io);
        states.state(io);
        likely.state(io);
        earlier.state(io);
        position.state(io);
        // A damaged state must not be able to stop the program later.
        let wrong = input.count > 16
            || states.iter().any(|&state| usize::from(state) >= STATES.len())
            || runs.iter().any(|run| run.zeros > 128)
            || *position >= planes.count() * 8;
        if io.loading() && wrong {
            *self = Self::default();
            io.fail("the S-DD1's decompression cannot be in this state");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_4_codeword_is_the_run_that_naive_s_table_gives() {
        // "Golomb Codes" in his text: the codeword, and how many bits it gives.
        let table = [
            ("10000", 16),
            ("11000", 15),
            ("10100", 14),
            ("11100", 13),
            ("10010", 12),
            ("11010", 11),
            ("10110", 10),
            ("11110", 9),
            ("10001", 8),
            ("11001", 7),
            ("10101", 6),
            ("11101", 5),
            ("10011", 4),
            ("11011", 3),
            ("10111", 2),
            ("11111", 1),
        ];
        let read = |word: &str, code| {
            let bits = word.bytes().fold(0, |bits, bit| bits << 1 | u16::from(bit & 1));
            let mut input = Input { bits: bits << (16 - word.len()), count: 16 };
            let run = input.codeword(code, &mut || unreachable!());
            assert_eq!(usize::from(input.count), 16 - word.len());
            assert_eq!(input.bits, 0);
            run
        };
        for (word, length) in table {
            assert_eq!(read(word, 4), Run { zeros: length - 1, one: true }, "{word}");
        }
        assert_eq!(read("0", 4), Run { zeros: 16, one: false });
        // What he says of the codes 0 and 1.
        assert_eq!(read("0", 0), Run { zeros: 1, one: false });
        assert_eq!(read("1", 0), Run { zeros: 0, one: true });
        assert_eq!(read("0", 1), Run { zeros: 2, one: false });
        assert_eq!(read("10", 1), Run { zeros: 1, one: true });
        assert_eq!(read("11", 1), Run { zeros: 0, one: true });
        assert_eq!(read("10000000", 7), Run { zeros: 127, one: true });
        assert_eq!(read("11111111", 7), Run { zeros: 0, one: true });
    }

    #[test]
    fn states_0_and_25_to_32_are_only_for_contexts_that_were_never_used() {
        // He says so after his table: once a context has left them, it never comes back.
        for (state, step) in STATES.iter().enumerate() {
            for next in [step.after_zeros, step.after_one] {
                assert!(usize::from(next) < STATES.len() && next != 0);
                assert!(next < 25 || state == 0 || state >= 25, "{state} goes to {next}");
            }
        }
    }

    #[test]
    fn contexts_never_share_a_number() {
        for header in 0..4 {
            let mask = Template::new(header << 4).mask();
            let mut numbers = std::collections::HashMap::new();
            for plane in 0..8 {
                for earlier in 0..512 {
                    let number = context(plane, earlier, mask);
                    assert!(number < 32);
                    let what = (plane % 2, earlier & mask);
                    assert_eq!(*numbers.entry(number).or_insert(what), what);
                }
            }
            assert_eq!(numbers.len(), 2 << mask.count_ones());
        }
    }
}
