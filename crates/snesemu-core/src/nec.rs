//! Chips of NEC's kind in cartridges, from another crate.
//!
//! The DSP-1 to DSP-4 and the ST010 run a program of their maker's, which is never used or needed here. The core
//! has a [DSP-1](snes_dsp1) of its own, with the commands that are described in public. **Another
//! crate can have more of them, and give them to [`Console::load_with`](crate::Console::load_with).** It
//! depends on this one, and nothing here names it. So it can have another license.
//!
//! **The core knows the cartridge:** which chip is in it, where the chip is connected ([`Port`]), and what its
//! battery keeps. **The other crate is only the chip.** It is asked first, also for a DSP-1.
//!
//! # What such a chip has to do
//!
//! - **Times** are master clocks since power-on, and never go back, except that a loaded state can be
//!   from another time. Each call says when it is. A chip does its work in these calls, up to that time
//!   and never past it.
//! - **The same calls always give the same results.** It has no clock, files, threads or random numbers.
//! - It can be left alone for as long as one likes, and [`NecChip::run_to`] changes nothing that a game can
//!   see. So one moment always has the same state, whoever asked for it and however often.
//! - It has no interrupt.

use std::fmt::Debug;

use forge_state::StateIo;

use crate::cartridge::Video;

/// Which chip it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nec {
    /// Mathematics for three dimensions, in the most games. Its versions 1, 1A and 1B are not told apart.
    Dsp1,
    /// In Dungeon Master.
    Dsp2,
    /// In SD Gundam GX.
    Dsp3,
    /// In Top Gear 3000.
    Dsp4,
    /// In Exhaust Heat II. It has memory with a battery.
    St010,
}

impl Nec {
    /// What it is called.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dsp1 => "DSP-1",
            Self::Dsp2 => "DSP-2",
            Self::Dsp3 => "DSP-3",
            Self::Dsp4 => "DSP-4",
            Self::St010 => "ST010",
        }
    }
}

/// What the main processor uses of the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    /// DR: commands, what they need, and what they give.
    Data,
    /// SR: the status. Writes are also passed on.
    Status,
    /// The ST010's own memory, a byte at 0 to $FFF.
    Memory(u16),
}

/// A chip from another crate. All of its state is its own, and [`NecChip::state`] has all of it.
pub trait NecChip: Debug + Send + Sync {
    /// Who made it and which version it is, such as `"crate-name 1"`. A state has its first 32 bytes, and
    /// goes only into a chip with the same ones. **It changes whenever the same calls could give another
    /// result,** or the layout of the state changes.
    fn id(&self) -> &'static str;

    /// The same chip again.
    fn copy(&self) -> Box<dyn NecChip>;

    /// Reads a byte.
    fn read(&mut self, port: Port, clock: u64) -> u8;

    /// Writes a byte.
    fn write(&mut self, port: Port, value: u8, clock: u64);

    /// Goes on up to a time.
    fn run_to(&mut self, clock: u64);

    /// The reset button. Memory with a battery stays.
    fn reset(&mut self, clock: u64);

    /// Saves or loads all of it, inside of the core's section. **No data may stop the program, then or later:**
    /// what cannot be is put right, or fails with [`StateIo::fail`].
    fn state(&mut self, io: &mut StateIo);

    /// Whether a chip that was loaded can be like this at a time. It was saved then, after
    /// [`NecChip::run_to`]. If not, it could be busy for any time.
    fn fits(&self, clock: u64) -> bool;

    /// The memory that a battery keeps, if it has one. Its size never changes.
    fn battery(&self) -> Option<&[u8]> {
        None
    }

    /// Puts that back. It only gets data of the same size.
    fn load_battery(&mut self, _kept: &[u8]) {}

    /// What a game used that is not known, for tests and tools.
    fn unknown(&self) -> Option<String> {
        None
    }
}

/// Makes a chip as it is when a console is turned on, at master clock 0, or nothing when this crate does not
/// have that one.
pub type NecChips = fn(Nec, Video) -> Option<Box<dyn NecChip>>;

/// A chip from another crate, in the core.
#[derive(Debug)]
pub(crate) struct Added(pub Box<dyn NecChip>);

impl Clone for Added {
    fn clone(&self) -> Self {
        Self(self.0.copy())
    }
}

impl PartialEq for Added {
    /// They have the same state.
    fn eq(&self, other: &Self) -> bool {
        let state = |chip: &Self| {
            let mut io = StateIo::save();
            forge_state::Stateful::state(&mut chip.clone(), &mut io);
            io.into_bytes()
        };
        state(self) == state(other)
    }
}

impl forge_state::Stateful for Added {
    /// The section `NEC `: whose chip it is, and then all that it saves.
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"NEC ", 1, |io, _| {
            let mut own = [0u8; 32];
            own.iter_mut().zip(self.0.id().bytes()).for_each(|(to, from)| *to = from);
            let mut id = own;
            id.state(io);
            if id == own {
                self.0.state(io);
            } else {
                io.fail("this state is from another version of the cartridge's chip");
            }
        });
    }
}

#[cfg(test)]
pub(crate) mod tests;
