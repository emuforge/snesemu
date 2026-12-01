//! Whole instructions, for when nothing has to stop in the middle of one.
//!
//! **There is no second copy of what an instruction does.** Each opcode has a function of its own, which
//! calls the same code as [`Spc700::cycle`] until the instruction ends. As the opcode is fixed
//! there, the compiler finds out which cycles there are, and leaves out all of the choices.

use crate::{Access, Addressing, Bus, Spc700, Stage, decode};

/// Calls the function of each opcode.
macro_rules! dispatch {
    ($cpu:ident, $bus:ident, $opcode:ident: $($high:literal)*) => {
        match $opcode >> 4 {
            $($high => dispatch!($cpu, $bus, $opcode, $high * 16;
                0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15),)*
            _ => unreachable!("it has four bits"),
        }
    };
    ($cpu:ident, $bus:ident, $opcode:ident, $row:expr; $($low:literal)*) => {
        match $opcode & 15 {
            $($low => $cpu.rest_of::<{ $row + $low }, _>($bus),)*
            _ => unreachable!("it has four bits"),
        }
    };
}

impl Spc700 {
    /// The cycles of the longest instruction, which is `DIV`. `SLEEP` and `STOP` never end, but
    /// [`Spc700::instruction`] does only a few of their cycles.
    pub const MOST_CYCLES: u32 = 12;

    /// Does a whole instruction. It is the same as calling [`Spc700::cycle`] until the next one
    /// fetches an opcode, with the same calls to the bus. Of `SLEEP` and `STOP`, it only does
    /// the opcode's own cycle. The processor has to be [at the start of an
    /// instruction](Spc700::at_instruction_start).
    #[inline]
    pub fn instruction<B: Bus>(&mut self, bus: &mut B) {
        debug_assert!(self.at_instruction_start());
        let opcode = self.fetch(bus);
        dispatch!(self, bus, opcode: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
    }

    /// Does an instruction after its opcode was fetched.
    #[inline]
    fn rest_of<const OPCODE: u8, B: Bus>(&mut self, bus: &mut B) {
        let (addressing, access) = const { decode::TABLE[OPCODE as usize] };
        self.opcode = OPCODE;
        self.step = 0;
        match addressing {
            Addressing::None => {}
            Addressing::Immediate => {
                self.addr = self.pc;
                self.pc = self.pc.wrapping_add(1);
            }
            _ => {
                while !self.address_cycle(bus, addressing) {
                    self.step += 1;
                }
                self.step = 0;
            }
        }
        if matches!(access, Access::Halt) {
            self.stage = Stage::Access;
            return;
        }
        while !self.access_cycle(bus, access) {
            self.step += 1;
        }
        self.step = 0;
    }
}
