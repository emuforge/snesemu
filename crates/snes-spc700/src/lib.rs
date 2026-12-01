//! The SPC700, the sound processor, which can stop after any cycle.
//!
//! [`Spc700::cycle`] does one cycle of the 1.024 MHz clock and exactly one call to the
//! [`Bus`]. What is between two cycles is in the fields of [`Spc700`]: copy them (with what is
//! behind the bus), and the copy goes on from the same cycle. So the main CPU's side can run
//! the sound side up to an exact cycle and no further.
//!
//! An instruction has up to three [`Stage`]s: its opcode is fetched, its [`Addressing`] finds an
//! address, and its [`Access`] does the rest. [`Spc700::step`] counts the cycles in a stage.
//! The table in [`decode`] says which addressing and access each opcode has.
//! [`Spc700::instruction`] does a whole instruction, with the same code and the same calls to the bus.
//!
//! This is the processor alone. The timers, the ports, the control registers and the memory are
//! behind the bus.
//!
//! # Sources
//!
//! The comments name them in short:
//!
//! - **Bleakley:** Kris Bleakley, "SPC700 Commands", table 1-1 (2014), what is on the bus in each
//!   cycle: <http://www.crazysmart.net.au/kindred/files/spc700_inst_op.pdf>
//! - **fullsnes:** Martin Korth, "fullsnes", the four sections "SNES APU SPC700 CPU ...":
//!   <https://problemkaputt.de/fullsnes.htm>
//! - **Wiki:** SNESdev Wiki, "SPC-700 instruction set":
//!   <https://snes.nesdev.org/wiki/SPC-700_instruction_set>
//! - **The tests:** SingleStepTests/spc700, commit `67d15f4` (MIT): 1,000 cases of each opcode,
//!   with each cycle. `tests/single_step.rs` runs them. GitHub's description of them says that
//!   they are based on JSMoo, which is an emulator. So they are no measurement of a chip, and
//!   what rests only on them is not known to be what the chip does.
//!
//! # Cycles without an access
//!
//! Bleakley gives an address for the cycles that he calls "IO", and says that memory is accessed
//! in every cycle. The tests call these cycles "wait" and give no address. Here they are
//! [`Bus::idle`], as in the tests, so they read nothing. The one whose address could matter most
//! is in `MOV (X)+,A`, which fullsnes says has no dummy read.
#![forbid(unsafe_code)]

mod access;
mod address;
mod alu;
pub mod decode;
mod state;
mod whole;

pub use decode::{Access, Addressing};

/// What the processor is connected to. Each cycle makes exactly one of these calls.
pub trait Bus {
    /// Reads a byte. This can be a dummy read, whose value is not used, and which still has
    /// the effects of a read, such as clearing a timer's counter.
    fn read(&mut self, addr: u16) -> u8;
    /// Writes a byte.
    fn write(&mut self, addr: u16, value: u8);
    /// A cycle in which the processor works without the bus.
    fn idle(&mut self);
}

/// The bits of [`Spc700::psw`] (fullsnes, "CPU Overview").
pub mod flag {
    /// Carry, or no borrow.
    pub const C: u8 = 0x01;
    /// Zero.
    pub const Z: u8 = 0x02;
    /// Interrupts are on. Nothing in the SNES's sound side makes one.
    pub const I: u8 = 0x04;
    /// Carry from bit 3 to bit 4, or no borrow.
    pub const H: u8 = 0x08;
    /// `BRK` was done.
    pub const B: u8 = 0x10;
    /// The direct page is $0100-$01FF, and not $0000-$00FF.
    pub const P: u8 = 0x20;
    /// Overflow.
    pub const V: u8 = 0x40;
    /// Negative.
    pub const N: u8 = 0x80;
}

/// What the next cycle belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// It fetches an opcode.
    #[default]
    Fetch,
    /// It is part of finding the address, by the opcode's [`Addressing`].
    Address,
    /// It is part of the opcode's [`Access`].
    Access,
}

/// The processor's whole state, as plain data.
///
/// All fields are public so that a state can be saved and loaded at any cycle. Any values are
/// safe: a `step` past the end of its stage does what the last one does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spc700 {
    /// The accumulator, and the low byte of YA.
    pub a: u8,
    /// An index register.
    pub x: u8,
    /// An index register, and the high byte of YA.
    pub y: u8,
    /// The stack pointer, for $0100-$01FF.
    pub sp: u8,
    /// The flags ([`flag`]).
    pub psw: u8,
    /// The program counter: the next byte of the program that will be fetched.
    pub pc: u16,
    /// The opcode that is being done, or was done last.
    pub opcode: u8,
    /// What the next cycle belongs to.
    pub stage: Stage,
    /// How many cycles of the stage were done. In `SLEEP` and `STOP` it goes round.
    pub step: u8,
    /// Temporary: the address that the instruction uses, or that it jumps to.
    pub addr: u16,
    /// Temporary: a byte of the program, the second operand, the number of a bit, or the low byte
    /// of a word.
    pub operand: u8,
    /// Temporary: a byte that was read.
    pub data: u8,
}

impl Spc700 {
    /// A processor with zero in every register, at the start of an instruction at `pc`.
    ///
    /// What A, X, Y and SP are after power-on is a guess: the sources do not say.
    pub fn new(pc: u16) -> Self {
        Self { pc, ..Self::default() }
    }

    /// Resets the processor. The next cycle fetches the opcode at `pc`.
    ///
    /// The vector is at $FFFE, and P, B and I become 0 (fullsnes, "/RESET"). The caller reads
    /// the vector. How many cycles a reset takes is in none of the sources, so it takes none here.
    /// That the other registers and flags keep their values is a guess.
    pub fn reset(&mut self, pc: u16) {
        self.psw &= !(flag::P | flag::B | flag::I);
        self.pc = pc;
        self.stage = Stage::Fetch;
        self.step = 0;
    }

    /// Whether the next cycle fetches an opcode. It is never so again after `SLEEP` or `STOP`,
    /// until a reset.
    #[inline]
    pub fn at_instruction_start(&self) -> bool {
        self.stage == Stage::Fetch
    }

    /// Whether the processor is in `SLEEP` or `STOP`. Only a reset gets it out, as the sound side
    /// has no interrupts (fullsnes, "Wait/Delay/Control"). It still has to be given its cycles.
    #[inline]
    pub fn is_halted(&self) -> bool {
        self.stage == Stage::Access && decode::TABLE[self.opcode as usize].1 == Access::Halt
    }

    /// Does one cycle, with one call to the bus.
    #[inline]
    pub fn cycle(&mut self, bus: &mut impl Bus) {
        match self.stage {
            Stage::Fetch => {
                self.opcode = self.fetch(bus);
                self.step = 0;
                self.stage = match decode::TABLE[self.opcode as usize].0 {
                    Addressing::None => Stage::Access,
                    Addressing::Immediate => {
                        self.addr = self.pc;
                        self.pc = self.pc.wrapping_add(1);
                        Stage::Access
                    }
                    _ => Stage::Address,
                };
            }
            Stage::Address => {
                if self.address_cycle(bus, decode::TABLE[self.opcode as usize].0) {
                    self.stage = Stage::Access;
                    self.step = 0;
                } else {
                    self.step = self.step.wrapping_add(1);
                }
            }
            Stage::Access => {
                if self.access_cycle(bus, decode::TABLE[self.opcode as usize].1) {
                    self.stage = Stage::Fetch;
                    self.step = 0;
                } else {
                    self.step = self.step.wrapping_add(1);
                }
            }
        }
    }

    /// Reads the next byte of the program.
    #[inline]
    fn fetch(&mut self, bus: &mut impl Bus) -> u8 {
        let value = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        value
    }

    /// Reads the byte after a one-byte instruction, without using it: cycle 2 of those
    /// (Bleakley, 5, 14, 15, 17, 19b and 20).
    #[inline]
    fn dummy_fetch(&mut self, bus: &mut impl Bus) {
        bus.read(self.pc);
    }

    /// An address in the direct page. It never leaves the page (fullsnes, "Addressing Modes").
    #[inline]
    fn direct(&self, offset: u8) -> u16 {
        u16::from(self.psw & flag::P) << 3 | u16::from(offset)
    }

    /// Writes a byte to the stack, at $0100-$01FF, and then moves SP down.
    #[inline]
    fn push(&mut self, bus: &mut impl Bus, value: u8) {
        bus.write(0x100 | u16::from(self.sp), value);
        self.sp = self.sp.wrapping_sub(1);
    }

    /// Moves SP up, and then reads a byte from the stack.
    #[inline]
    fn pop(&mut self, bus: &mut impl Bus) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        bus.read(0x100 | u16::from(self.sp))
    }
}
