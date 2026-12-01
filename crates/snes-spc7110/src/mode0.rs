//! Mode 0 of the decompression, and the coder of all modes. **This file is a port of neviksti's `DecompTest.c`,** which he posted on
//! 2008-07-11 at <https://forums.nesdev.org/viewtopic.php?p=34787#p34787>.
//!
//! On 2008-07-14, he was asked for permission to use his decompressor, and which license it has.
//! He answered (<https://forums.nesdev.org/viewtopic.php?p=34882#p34882>):
//!
//! > Oh I don't care about any of that liscence stuff.  If someone can make sense of my code and use
//! > it, great for them.  Do with it as you please.
//!
//! `ATTRIBUTION.md` in this crate says exactly what was ported, and where the file was read.
//!
//! **All of the port is in this file:** [`Coder`], the arithmetic coder, which modes 1 and 2 also use,
//! and [`Mode0`], with the contexts and the prediction of mode 0. Modes 1 and 2 themselves are in
//! `pixels.rs`, and are no port.
//!
//! **The coder** gives one symbol at a time, 0 or 1, for a context. A symbol is what is likely (the
//! MPS) or not (the LPS). Each context has one of 53 states, with how likely the LPS is, and whether it
//! inverts its symbols, so that 1 is the likely one.
//!
//! **In mode 0,** a symbol says whether a bit differs from the one 16 bits earlier. There are 30
//! contexts, 15 for each half of a byte. The symbols of the earlier bits of that half choose one.
//!
//! fullsnes' "SPC7110 Decompression Algorithm" describes the same coder, and has one difference: for
//! an LPS, it takes `top - 1` off the value, where `top` is already lowered, and neviksti's file
//! takes off what is `top + 1` there. Only the latter gives the texts of fullsnes' own examples.

use forge_state::state_struct;

/// A state: how likely the LPS is, the next states after an LPS and an MPS, and whether an LPS changes
/// what the context inverts.
pub(crate) struct State {
    pub prob: u8,
    pub next_lps: u8,
    pub next_mps: u8,
    pub toggle_invert: bool,
}

const fn state(prob: u8, next_lps: u8, next_mps: u8, toggle_invert: u8) -> State {
    State { prob, next_lps, next_mps, toggle_invert: toggle_invert != 0 }
}

/// neviksti's `EvolutionTable`.
#[rustfmt::skip]
pub(crate) const EVOLUTION: [State; 53] = [
    state(0x5a,  1,  1, 1),
    state(0x25,  6,  2, 0),
    state(0x11,  8,  3, 0),
    state(0x08, 10,  4, 0),
    state(0x03, 12,  5, 0),
    state(0x01, 15,  5, 0),

    state(0x5a,  7,  7, 1),
    state(0x3f, 19,  8, 0),
    state(0x2c, 21,  9, 0),
    state(0x20, 22, 10, 0),
    state(0x17, 23, 11, 0),
    state(0x11, 25, 12, 0),
    state(0x0c, 26, 13, 0),
    state(0x09, 28, 14, 0),
    state(0x07, 29, 15, 0),
    state(0x05, 31, 16, 0),
    state(0x04, 32, 17, 0),
    state(0x03, 34, 18, 0),
    state(0x02, 35,  5, 0),

    state(0x5a, 20, 20, 1),
    state(0x48, 39, 21, 0),
    state(0x3a, 40, 22, 0),
    state(0x2e, 42, 23, 0),
    state(0x26, 44, 24, 0),
    state(0x1f, 45, 25, 0),
    state(0x19, 46, 26, 0),
    state(0x15, 25, 27, 0),
    state(0x11, 26, 28, 0),
    state(0x0e, 26, 29, 0),
    state(0x0b, 27, 30, 0),
    state(0x09, 28, 31, 0),
    state(0x08, 29, 32, 0),
    state(0x07, 30, 33, 0),
    state(0x05, 31, 34, 0),
    state(0x04, 33, 35, 0),
    state(0x04, 33, 36, 0),
    state(0x03, 34, 37, 0),
    state(0x02, 35, 38, 0),
    state(0x02, 36,  5, 0),

    state(0x58, 39, 40, 1),
    state(0x4d, 47, 41, 0),
    state(0x43, 48, 42, 0),
    state(0x3b, 49, 43, 0),
    state(0x34, 50, 44, 0),
    state(0x2e, 51, 45, 0),
    state(0x29, 44, 46, 0),
    state(0x25, 45, 24, 0),

    state(0x56, 47, 48, 1),
    state(0x4f, 47, 49, 0),
    state(0x47, 48, 50, 0),
    state(0x41, 49, 51, 0),
    state(0x3c, 50, 52, 0),
    state(0x37, 51, 43, 0),
];

/// `context_state`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Context {
    index: u8,
    invert: bool,
}

/// How many contexts the coder has. Mode 0 uses 30, mode 1 uses 15, and mode 2 all 31.
const CONTEXTS: usize = 31;

/// The arithmetic coder, without the data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Coder {
    contexts: [Context; CONTEXTS],
    top: u8,
    val: u8,
    /// The bits that come next, from bit 15 on, and how many there are. The bits below are 0.
    input: u16,
    in_count: u8,
}

impl Coder {
    /// Starts. `next` reads the next byte of the data, here and in [`Coder::symbol`].
    pub fn start(next: &mut impl FnMut() -> u8) -> Self {
        let (val, input) = (next(), u16::from(next()) << 8);
        Self { top: 0xFF, val, input, in_count: 8, ..Self::default() }
    }

    /// The next symbol, 0 or 1, of a context, 0 to 30.
    #[inline]
    pub fn symbol(&mut self, context: u8, next: &mut impl FnMut() -> u8) -> u8 {
        let context = &mut self.contexts[usize::from(context)];
        let State { prob, next_lps, next_mps, toggle_invert } =
            EVOLUTION[usize::from(context.index)];

        // The symbol. The range is never smaller than the probability, but in a damaged state.
        let split = self.top.wrapping_sub(prob);
        let flag_lps = self.val > split;
        if flag_lps {
            self.val = self.val.wrapping_sub(split).wrapping_sub(1);
            self.top = prob - 1;
        } else {
            self.top = split;
        }
        let symbol = u8::from(context.invert ^ flag_lps);

        // The context's next state. An MPS only changes it if the range is renormalised.
        // "Not 0x80, it's a strange border case" (neviksti).
        let shifts = self.top < 0x7F;
        context.invert ^= flag_lps & toggle_invert;
        if flag_lps {
            context.index = next_lps;
        } else if shifts {
            context.index = next_mps;
        }

        // Renormalise until the top is at least $7F. It gets ones from below.
        if shifts {
            let shift = (self.top + 1).leading_zeros() as u8;
            self.top = ((self.top + 1) << shift) - 1;
            self.shift_in(shift, next);
        }
        symbol
    }

    /// Moves 1 to 7 bits of the data into the value. As in the original, the next byte is read as
    /// soon as no bit is left.
    fn shift_in(&mut self, shift: u8, next: &mut impl FnMut() -> u8) {
        if self.in_count <= shift {
            self.input |= u16::from(next()) << (8 - self.in_count);
            self.in_count += 8;
        }
        self.val = self.val << shift | (self.input >> (16 - shift)) as u8;
        self.input <<= shift;
        self.in_count -= shift;
    }
}

/// What mode 0 keeps besides the coder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mode0 {
    /// The last 16 bits of the output.
    out: u16,
}

impl Mode0 {
    /// Decompresses a byte.
    pub fn byte(&mut self, coder: &mut Coder, next: &mut impl FnMut() -> u8) -> u8 {
        for half in [0, 15] {
            let mut symbols = 0;
            for bit in 0..4 {
                let mask = (1 << bit) - 1;
                let symbol = coder.symbol(half + mask + symbols, next);
                symbols = symbols << 1 | symbol;
                self.out = self.out << 1 | (self.out >> 15 ^ u16::from(symbol));
            }
        }
        self.out as u8
    }
}

state_struct!(Context { index, invert });
state_struct!(Mode0 { out });

impl forge_state::Stateful for Coder {
    fn state(&mut self, io: &mut forge_state::StateIo) {
        let Self { contexts, top, val, input, in_count } = self;
        contexts.state(io);
        top.state(io);
        val.state(io);
        input.state(io);
        in_count.state(io);
        // A damaged state must not be able to stop the program later.
        let wrong = *in_count > 16
            || contexts.iter().any(|context| usize::from(context.index) >= EVOLUTION.len());
        if io.loading() && wrong {
            *self = Self::default();
            io.fail("the SPC7110's decompression cannot be in this state");
        }
    }
}
