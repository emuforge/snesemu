//! The controllers: two pads, read bit by bit by the program ($4016 and $4017), or 16 bits at once by
//! the console ($4218 to $421F).
//!
//! The order of the bits and what comes after them are in fullsnes ("SNES Controllers") and on
//! the Super Famicom Development Wiki ("Registers"). The multitap, mouse and light guns are not
//! there yet.

use forge_state::state_struct;

/// The buttons of a pad, as bits of what [`Pads::set`] takes. These are also the bits of $4218 and $4219.
pub mod button {
    /// The lower button on the right.
    pub const B: u16 = 1 << 15;
    /// The left button on the right.
    pub const Y: u16 = 1 << 14;
    /// Select.
    pub const SELECT: u16 = 1 << 13;
    /// Start.
    pub const START: u16 = 1 << 12;
    /// Up.
    pub const UP: u16 = 1 << 11;
    /// Down.
    pub const DOWN: u16 = 1 << 10;
    /// Left.
    pub const LEFT: u16 = 1 << 9;
    /// Right.
    pub const RIGHT: u16 = 1 << 8;
    /// The right button on the right.
    pub const A: u16 = 1 << 7;
    /// The upper button on the right.
    pub const X: u16 = 1 << 6;
    /// The left shoulder button.
    pub const L: u16 = 1 << 5;
    /// The right shoulder button.
    pub const R: u16 = 1 << 4;
    /// All of them. The other four bits say which device it is, and are 0 for a pad.
    pub const ALL: u16 = 0xFFF0;
}

/// Both pads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pads {
    held: [u16; 2],
    /// What was held when the pads were last latched, and how many bits were read since.
    latched: [u16; 2],
    read: [u8; 2],
    /// $4016 bit 0: while it is set, the pads are latched all the time.
    strobe: bool,
}
state_struct!(Pads { held, latched, read, strobe });

impl Pads {
    /// Whether they can be like this: they were loaded.
    pub(crate) fn is_sane(&self) -> bool {
        self.held.iter().chain(&self.latched).all(|pad| pad & !button::ALL == 0)
            && self.read.iter().all(|&read| read <= 16)
    }

    /// Says what is held from now on.
    pub fn set(&mut self, held: [u16; 2]) {
        self.held = held.map(|held| held & button::ALL);
        self.latch_while_strobed();
    }

    fn latch_while_strobed(&mut self) {
        if self.strobe {
            self.latch();
        }
    }

    fn latch(&mut self) {
        (self.latched, self.read) = (self.held, [0; 2]);
    }

    /// Writes bit 0 of $4016.
    pub fn write_strobe(&mut self, strobe: bool) {
        // They keep what was held when it ends.
        self.latch_while_strobed();
        self.strobe = strobe;
        self.latch_while_strobed();
    }

    /// Reads the next bit of a port.
    pub fn read(&mut self, port: usize) -> u8 {
        let position = self.read[port];
        if self.strobe {
            return (self.held[port] >> 15) as u8;
        }
        self.read[port] = (position + 1).min(16);
        if position < 16 { (self.latched[port] >> (15 - position)) as u8 & 1 } else { 1 }
    }

    /// The console's reading begins: the pads are latched.
    pub fn start_automatic(&mut self) {
        self.latch();
    }

    /// It ends: these are the 16 bits of both ports. The program's next read is the one after them.
    pub fn finish_automatic(&mut self) -> [u16; 2] {
        std::array::from_fn(|port| {
            (0..16).fold(0, |bits, _| bits << 1 | u16::from(self.read(port)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Pads, button};

    #[test]
    fn the_bits_come_in_order_and_then_there_are_ones() {
        let mut pads = Pads::default();
        pads.set([button::B | button::START | button::R, button::Y]);
        pads.write_strobe(true);
        assert_eq!([pads.read(0), pads.read(0), pads.read(1)], [1, 1, 0]);
        pads.write_strobe(false);
        // What is held later is not seen.
        pads.set([0; 2]);
        let bits: Vec<u8> = (0..20).map(|_| pads.read(0)).collect();
        assert_eq!(bits, [1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 1, 1, 1]);
        assert_eq!([pads.read(1), pads.read(1), pads.read(1)], [0, 1, 0]);
    }

    #[test]
    fn the_console_reads_the_same_bits_and_the_program_goes_on_after_them() {
        let mut pads = Pads::default();
        pads.set([button::A | button::LEFT, button::ALL]);
        pads.start_automatic();
        pads.set([0; 2]);
        assert_eq!(pads.finish_automatic(), [button::A | button::LEFT, button::ALL]);
        assert_eq!([pads.read(0), pads.read(1)], [1, 1]);
    }
}
