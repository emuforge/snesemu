//! The decompressor as the rest of the chip uses it: what starts it, and the next byte.
//!
//! Mode 0 and the coder are the port in `mode0.rs`. Modes 1 and 2 are our own, in `pixels.rs`. **No
//! source has another mode.** With one, the bytes are 0 (a guess), and [`Missing`] counts it, so that
//! the core can say so.

use forge_state::{state_enum, state_struct};

use crate::map::data_byte;
use crate::mode0::{Coder, Mode0};
use crate::pixels::{Depth, Pixels};

/// How often a game used a mode that does not exist, and the last one. They are 3 and above.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Missing {
    /// How often one was started. It stays at the most that it can be.
    pub count: u32,
    /// The mode that the directory had.
    pub mode: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Running {
    /// Nothing was started, or a mode that does not exist.
    #[default]
    Nothing,
    Mode0,
    Mode1,
    Mode2,
}

/// The decompressor, without the data ROM.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Decompressor {
    running: Running,
    /// Where the next byte of the compressed data is, from the start of the data ROM.
    at: u32,
    coder: Coder,
    /// What mode 0 needs.
    mode0: Mode0,
    /// What modes 1 and 2 need.
    pixels: Pixels,
    pub missing: Missing,
}

/// Reads the data ROM one byte after another. After $FF:$FFFF comes 0 (a guess).
fn reader<'a>(at: &'a mut u32, rom: &'a [u8]) -> impl FnMut() -> u8 + 'a {
    move || {
        let byte = data_byte(*at, rom);
        *at = at.wrapping_add(1) & 0xFF_FFFF;
        byte
    }
}

impl Decompressor {
    /// Starts a mode at an address of the data ROM.
    pub fn start(&mut self, mode: u8, at: u32, rom: &[u8]) {
        let mut missing = self.missing;
        let running = match mode {
            0 => Running::Mode0,
            1 => Running::Mode1,
            2 => Running::Mode2,
            _ => {
                missing = Missing { count: missing.count.saturating_add(1), mode };
                Running::Nothing
            }
        };
        *self = Self { running, at, missing, ..Self::default() };
        if running != Running::Nothing {
            self.coder = Coder::start(&mut reader(&mut self.at, rom));
        }
    }

    /// The next byte. It never ends by itself. Before the first start, it is 0: bank $50 is all
    /// zeros then (neviksti, 2008-06-20).
    pub fn byte(&mut self, rom: &[u8]) -> u8 {
        let Self { running, at, coder, mode0, pixels, missing: _ } = self;
        let next = &mut reader(at, rom);
        match running {
            Running::Nothing => 0,
            Running::Mode0 => mode0.byte(coder, next),
            Running::Mode1 => pixels.byte(Depth::Two, coder, next),
            Running::Mode2 => pixels.byte(Depth::Four, coder, next),
        }
    }
}

state_enum!(Running { Nothing, Mode0, Mode1, Mode2 });
state_struct!(Missing { count, mode });
state_struct!(Decompressor { running, at, coder, mode0, pixels, missing });
