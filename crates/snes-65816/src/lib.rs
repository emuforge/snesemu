//! The 65C816, as in the 5A22 and the SA-1, one bus cycle at a time.
//!
//! [`Cpu`] is all of its state, as plain data. [`Cpu::step`] runs one instruction, or the
//! sequence that enters an interrupt, and calls the [`Bus`] once for each CPU cycle, in
//! the chip's order. The bus runs the rest of the machine during each of these calls, so
//! it decides how long a cycle takes.
//!
//! ```
//! use snes_65816::{Bus, Cpu, Interrupts};
//!
//! struct Machine {
//!     memory: Vec<u8>,
//!     cycles: u64,
//! }
//!
//! impl Bus for Machine {
//!     fn read(&mut self, address: u32) -> u8 {
//!         self.cycles += 1;
//!         self.memory[address as usize & 0xffff]
//!     }
//!     fn write(&mut self, address: u32, value: u8) {
//!         self.cycles += 1;
//!         self.memory[address as usize & 0xffff] = value;
//!     }
//!     fn idle(&mut self) {
//!         self.cycles += 1;
//!     }
//!     fn interrupts(&mut self) -> Interrupts {
//!         Interrupts::default()
//!     }
//!     fn acknowledge_nmi(&mut self) {}
//! }
//!
//! let mut machine = Machine { memory: vec![0; 0x10000], cycles: 0 };
//! machine.memory[0xfffc..=0xfffd].copy_from_slice(&[0x00, 0x80]); // The reset vector.
//! machine.memory[0x8000..=0x8001].copy_from_slice(&[0xa9, 0x42]); // LDA #$42
//! let mut cpu = Cpu::new();
//! cpu.step(&mut machine); // The reset sequence.
//! assert_eq!((cpu.pc, machine.cycles), (0x8000, 7));
//! cpu.step(&mut machine);
//! assert_eq!((cpu.a, machine.cycles), (0x42, 9));
//! ```
//!
//! # What it rests on
//!
//! - **WDC's W65C816S data sheet** (March 13, 2024,
//!   <https://www.westerndesigncenter.com/wdc/documentation/w65c816s.pdf>): the order and
//!   kind of every cycle (table 5-7), the vectors (tables 5-2 and 5-3), the reset
//!   (2.25), and the caveats in chapter 7. Comments call it "the data sheet".
//! - **anomie's timing document**, as on <https://wiki.superfamicom.org/timing>: when
//!   interrupts are sampled, the first cycle of an interrupt, and WAI.
//! - **anomie's "Instruction Wrapping"**,
//!   <https://wiki.superfamicom.org/instruction-wrapping>: which addresses wrap, and
//!   which of those were seen on a console.
//! - **Bruce Clark's "65C816 Opcodes"**, <http://www.6502.org/tutorials/65c816opcodes.html>:
//!   the same, with examples. And his "Decimal Mode" (see `alu.rs`).
//! - **SingleStepTests' 65816 set** at 307c63f (MIT), which `tests/single_step.rs` runs.
#![forbid(unsafe_code)]

mod address;
mod alu;
mod execute;
mod state;

/// The interrupt inputs, as [`Bus::interrupts`] gives them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Interrupts {
    /// The NMI input went low, and [`Bus::acknowledge_nmi`] was not called since. NMI is
    /// an edge (data sheet, 2.21), so the bus latches it.
    pub nmi: bool,
    /// The IRQ input is low now. IRQ is a level (data sheet, 2.18), so this is true for
    /// as long as anything asks for an interrupt. The CPU applies the I flag itself.
    pub irq: bool,
}

/// What the CPU is connected to.
///
/// Each call of [`read`](Bus::read), [`read_vector`](Bus::read_vector),
/// [`write`](Bus::write) and [`idle`](Bus::idle) is exactly one CPU cycle. The others take
/// no time. Addresses have 24 bits, with the bank in bits 16 to 23.
pub trait Bus {
    /// A cycle that reads a byte: an opcode, the rest of an instruction, or data. (VDA or
    /// VPA is high, and RWB is high.)
    fn read(&mut self, address: u32) -> u8;

    /// A cycle that reads a byte of a vector, for an interrupt, the reset, BRK or COP.
    /// (VPB is low.) Data can be read from the same addresses with [`read`](Bus::read),
    /// so the address alone does not tell them apart. Unless it is replaced, this is a
    /// normal read.
    #[inline]
    fn read_vector(&mut self, address: u32) -> u8 {
        self.read(address)
    }

    /// A cycle that writes a byte. (VDA is high, and RWB is low.)
    fn write(&mut self, address: u32, value: u8);

    /// An internal cycle, which uses no address. (VDA and VPA are low.)
    fn idle(&mut self);

    /// The interrupt inputs now. The CPU samples them just before the last cycle of each
    /// instruction and of each interrupt sequence, once the cycle before it is over. In
    /// WAI, it does so before each cycle.
    fn interrupts(&mut self) -> Interrupts;

    /// The CPU starts to enter the NMI that it sampled: clear the latch behind
    /// [`Interrupts::nmi`]. This is called before the first cycle of the sequence, so an
    /// edge during the sequence is another NMI (data sheet, 2.21). On which cycle the chip
    /// clears its own latch is not documented, so this one is a guess.
    fn acknowledge_nmi(&mut self);
}

/// The bits of [`Cpu::p`], the status register.
pub mod flag {
    /// Carry. After a subtraction or a comparison, it is clear when there was a borrow.
    pub const C: u8 = 0x01;
    /// Zero.
    pub const Z: u8 = 0x02;
    /// IRQs are off.
    pub const I: u8 = 0x04;
    /// ADC and SBC are decimal.
    pub const D: u8 = 0x08;
    /// X and Y have 8 bits. Always set in emulation mode, where this bit of a pushed P is
    /// B: clear for an IRQ or NMI, and otherwise set.
    pub const X: u8 = 0x10;
    /// The accumulator and memory have 8 bits. Always set in emulation mode.
    pub const M: u8 = 0x20;
    /// Overflow.
    pub const V: u8 = 0x40;
    /// Negative.
    pub const N: u8 = 0x80;
}

/// What the next [`Cpu::step`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// It runs the instruction at PC.
    Instruction,
    /// It enters the NMI that was sampled.
    Nmi,
    /// It enters the IRQ that was sampled. If the IRQ input is high again by then, this
    /// still happens.
    Irq,
    /// It runs the reset sequence.
    Reset,
    /// WAI has stopped the CPU, and no interrupt input was active when they were last
    /// sampled. It is an internal cycle.
    Wait,
    /// WAI has stopped the CPU, and an interrupt input was active. It is the internal
    /// cycle that ends the instruction.
    WaitEnds,
    /// STP has stopped the CPU, until [`Cpu::reset`]. It is an internal cycle.
    Stopped,
}

/// A 65C816: its registers, and what it does next. **That is all of its state between two
/// steps,** and nothing is kept elsewhere. So two CPUs that are equal do the same next,
/// as long as the bus gives them the same. It is small and cheap to copy and to compare.
/// An interrupt that was sampled, WAI and STP are in [`next`](Cpu::next), so they count
/// in a comparison. Only the NMI latch is the bus's ([`Interrupts::nmi`]). It is not in
/// here, and has to be compared and saved with the bus.
///
/// # Passing loops that wait
///
/// A program can only loop if a step goes to the same address or a lower one. Compare
/// [`location`](Cpu::location) and [`next`](Cpu::next) from before and after the step:
/// no more is needed, and the step itself does nothing for it.
///
/// - **It was an instruction** if `next` was [`Next::Instruction`] before the step. With
///   [`Next::Nmi`] or [`Next::Irq`], it entered that interrupt.
/// - **It went back** if it was an instruction, and `location` is not higher than before.
///   Use the address with its bank. A loop over several banks may go back only where it
///   changes the bank, and not within one.
///
/// This finds every loop, but not all that it finds are loops. Returns, calls and BRK can
/// go back too, and so does PC when it wraps at the end of its bank. MVN and MVP stay at
/// their address for each byte, but A differs each time. So this only says when to
/// compare. A loop can be passed when the whole CPU is equal to a copy from the last time
/// at that `location`, and the core knows that nothing else changed in between (no
/// interrupt, no write, and no read that can give something else).
///
/// [`Next::Wait`] and [`Next::Stopped`] are waits too. Each step is one internal cycle.
/// Until an input becomes active, only time passes in [`Next::Wait`], and it can be
/// passed up to there. STP ends only with a reset.
///
/// # Registers that depend on others
///
/// Some bits are fixed by others: in emulation mode, M and X are set and the high byte of S
/// is 1. While X is set, the high bytes of X and Y are 0. Every step keeps this so. After
/// a change from outside, [`Cpu::settle`] does. Loading a state refuses any other values.
// The order is for speed, and so it is fixed. Nearly every instruction writes `next` as one
// byte, and many write `p`. When either shared four aligned bytes with `pbr`, the compiler
// read all four at once to get `pbr`, right after that write. The examples' mixed program
// was about a quarter slower then (`examples/speed.rs`). The likely cause is that a CPU
// cannot pass on a byte that was just written to a wider read. That was not counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Cpu {
    /// The status register, with the bits in [`flag`].
    pub p: u8,
    /// What the next step does.
    pub next: Next,
    /// The accumulator, C: A is its low byte, and B its high byte, also in 8-bit mode.
    pub a: u16,
    /// The X index register.
    pub x: u16,
    /// The Y index register.
    pub y: u16,
    /// The stack pointer.
    pub s: u16,
    /// The direct register, which is where the direct page starts.
    pub d: u16,
    /// The program counter. It stays in its bank.
    pub pc: u16,
    /// The program bank, also called K.
    pub pbr: u8,
    /// The data bank, also called B.
    pub dbr: u8,
    /// Emulation mode, which is on after a reset.
    pub e: bool,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

/// The addresses of one vector, in both modes.
#[derive(Clone, Copy)]
struct Vector {
    native: u16,
    emulation: u16,
}

// Data sheet, tables 5-2 and 5-3. There is no native reset, as a reset always turns on
// emulation mode.
const COP: Vector = Vector { native: 0xffe4, emulation: 0xfff4 };
const BRK: Vector = Vector { native: 0xffe6, emulation: 0xfffe };
const NMI: Vector = Vector { native: 0xffea, emulation: 0xfffa };
const IRQ: Vector = Vector { native: 0xffee, emulation: 0xfffe };
const RESET: u16 = 0xfffc;

impl Cpu {
    /// A CPU that was just turned on: the next step runs the reset sequence. What the chip
    /// does not initialize is 0 here, so that it is always the same.
    #[must_use]
    pub fn new() -> Self {
        let mut cpu = Self {
            a: 0,
            x: 0,
            y: 0,
            s: 0,
            d: 0,
            pc: 0,
            pbr: 0,
            dbr: 0,
            p: 0,
            e: true,
            next: Next::Reset,
        };
        cpu.reset();
        cpu
    }

    /// Resets the CPU, which also ends WAI and STP. This takes no time. The next
    /// [`step`](Cpu::step) runs the sequence that reads the reset vector, so do not call
    /// it while the reset input is held low. The bus clears its own NMI latch.
    ///
    /// A, the low bytes of X, Y and S, and N, V, Z and C stay as they are (data sheet,
    /// 2.25). The data sheet says nothing about PC, which the sequence replaces.
    pub fn reset(&mut self) {
        self.d = 0;
        self.dbr = 0;
        self.pbr = 0;
        self.e = true;
        self.p = (self.p | flag::I) & !flag::D;
        self.settle();
        self.next = Next::Reset;
    }

    /// Applies what E and X force on other registers (data sheet, 7.10): in emulation mode,
    /// M and X are set and the high byte of S is 1. While X is set, the high bytes of X
    /// and Y are 0. Call this after changing a register from outside.
    #[inline]
    pub fn settle(&mut self) {
        if self.e {
            self.p |= flag::M | flag::X;
            self.settle_stack();
        }
        if self.p & flag::X != 0 {
            self.x &= 0x00ff;
            self.y &= 0x00ff;
        }
    }

    /// The address of the next instruction, with its bank in bits 16 to 23. See
    /// [`Cpu`] for how to find loops with it.
    #[inline]
    #[must_use]
    pub fn location(&self) -> u32 {
        self.program_address(self.pc)
    }

    /// Runs one instruction or one sequence that enters an interrupt. For MVN and MVP, this
    /// is one byte of the move. While WAI or STP has stopped the CPU, it is one internal
    /// cycle.
    #[inline]
    pub fn step<B: Bus>(&mut self, bus: &mut B) {
        if self.next == Next::Instruction {
            let opcode = self.fetch(bus);
            self.execute(bus, opcode);
        } else {
            self.step_other(bus);
        }
    }

    /// Every step that is not an instruction.
    fn step_other<B: Bus>(&mut self, bus: &mut B) {
        match self.next {
            Next::Instruction => unreachable!("step runs the instructions"),
            Next::Nmi => {
                bus.acknowledge_nmi();
                self.enter_hardware_interrupt(bus, NMI);
            }
            Next::Irq => self.enter_hardware_interrupt(bus, IRQ),
            Next::Reset => self.enter_reset(bus),
            Next::Wait => {
                let woken = self.sample(bus);
                bus.idle();
                self.next = if woken { Next::WaitEnds } else { Next::Wait };
            }
            Next::WaitEnds => {
                self.sample(bus);
                bus.idle();
            }
            Next::Stopped => bus.idle(),
        }
    }

    /// Samples the interrupt inputs and decides what comes next. Call it just before the
    /// last cycle of everything that can be followed by an interrupt ("The actual check
    /// occurs just before the final CPU cycle", anomie's timing document, "Interrupts").
    ///
    /// This uses the I flag as it is at that time. CLI, SEI, PLP, REP and SEP change I in
    /// their last cycle, so the old I counts. RTI, BRK and COP change it before that, so
    /// the new one does (the same section). NMI comes before IRQ (data sheet, 7.19).
    ///
    /// Returns whether any input is active, whatever I is: this is what ends WAI.
    #[inline]
    fn sample<B: Bus>(&mut self, bus: &mut B) -> bool {
        let inputs = bus.interrupts();
        self.next = if inputs.nmi {
            Next::Nmi
        } else if inputs.irq && self.p & flag::I == 0 {
            Next::Irq
        } else {
            Next::Instruction
        };
        inputs.nmi || inputs.irq
    }

    /// WAI. It ends 2 internal cycles after an interrupt input becomes active, and only
    /// then can the handler start (anomie's timing document, "Instructions"; data sheet,
    /// note 9 of table 5-7). With one already active, WAI takes 3 cycles with its opcode,
    /// which is also the number in table 5-4. With I set, an IRQ ends WAI and the next
    /// instruction follows (data sheet, 7.13).
    ///
    /// So every internal cycle samples the inputs first, and the one after a cycle that
    /// found an active input is the last. This models the rules above. It is not a
    /// measurement of each cycle. Clark (6.9) says that there is no more delay after the
    /// third cycle. anomie's 12 master cycles are for the SNES, so they win here.
    ///
    /// Waking needs an NMI that is still in the latch, and so an edge. anomie's text says
    /// "when either the /NMI or /IRQ line is low", while the data sheet (2.21) says that
    /// NMI is an edge. No source that was found says what WAI does when NMI is still low
    /// from an NMI that was already entered. That it goes on waiting is a guess.
    fn wait<B: Bus>(&mut self, bus: &mut B) {
        let first = self.sample(bus);
        bus.idle();
        let second = self.sample(bus);
        bus.idle();
        if !first {
            self.next = if second { Next::WaitEnds } else { Next::Wait };
        }
    }

    /// STP (data sheet, table 5-7, 19c, and 7.14). Only a reset ends it.
    fn stop<B: Bus>(&mut self, bus: &mut B) {
        bus.idle();
        bus.idle();
        self.next = Next::Stopped;
    }

    /// Enters an NMI or IRQ (data sheet, table 5-7, 22a). The first cycle is an opcode
    /// fetch whose result is not used, and not the internal cycle of the data sheet
    /// (anomie's timing document, "Interrupts"). That the second one is internal, as in
    /// the data sheet, is not contradicted there.
    ///
    /// The P that is pushed in emulation mode has B (bit 4) clear.
    fn enter_hardware_interrupt<B: Bus>(&mut self, bus: &mut B, vector: Vector) {
        bus.read(self.program_address(self.pc));
        bus.idle();
        let pushed = if self.e { self.p & !flag::X } else { self.p };
        self.enter_interrupt(bus, vector, pushed);
    }

    /// The cycles that all interrupts, BRK and COP share: PBR is pushed (only in native
    /// mode), then PC and P. I is set and D is cleared, and PBR becomes 0 (data sheet, 7.11
    /// and 7.12). Then the vector is read.
    ///
    /// The inputs are sampled before the last cycle here too, with I already set. For BRK
    /// and COP, that is anomie's rule. For NMI and IRQ, it is a guess, and so is that an
    /// NMI during the sequence cannot change which vector is read. An NMI during it is
    /// entered right after, before the first instruction of the handler, if its edge came
    /// before the sample.
    fn enter_interrupt<B: Bus>(&mut self, bus: &mut B, vector: Vector, pushed: u8) {
        if !self.e {
            self.push(bus, self.pbr);
        }
        let [low, high] = self.pc.to_le_bytes();
        self.push(bus, high);
        self.push(bus, low);
        self.push(bus, pushed);
        self.p = (self.p | flag::I) & !flag::D;
        self.pbr = 0;
        self.read_vector(bus, if self.e { vector.emulation } else { vector.native });
    }

    /// The reset sequence: the one of an interrupt in emulation mode, but it reads where
    /// that one writes (data sheet, 2.25, and note 10 of table 5-7). Its first cycle is
    /// internal, as in the data sheet: anomie's correction is about NMI and IRQ. That S
    /// goes down by 3, as in an interrupt, follows from the addresses in the table, and
    /// no source that was found measured it.
    fn enter_reset<B: Bus>(&mut self, bus: &mut B) {
        bus.idle();
        bus.idle();
        for _ in 0..3 {
            bus.read(u32::from(self.s));
            self.s = self.s.wrapping_sub(1);
            self.settle_stack();
        }
        self.read_vector(bus, RESET);
    }

    /// Reads PC from a vector, in the last two cycles of a sequence.
    fn read_vector<B: Bus>(&mut self, bus: &mut B, vector: u16) {
        let low = bus.read_vector(u32::from(vector));
        self.sample(bus);
        let high = bus.read_vector(u32::from(vector) + 1);
        self.pc = u16::from_le_bytes([low, high]);
    }

    /// An address in the program bank.
    #[inline]
    fn program_address(&self, offset: u16) -> u32 {
        u32::from(self.pbr) << 16 | u32::from(offset)
    }

    /// Reads the next byte of the instruction. PC stays in its bank (data sheet, 3.4).
    ///
    /// **Every byte of an instruction is read here,** each in its own cycle, with its
    /// opcode first. Only the opcode that an interrupt fetches and does not use is read
    /// elsewhere.
    ///
    /// If a bus can give several bytes at once, this is where they would be used. A step
    /// would ask for up to 4 bytes before its opcode, and keep them in a local value that
    /// it passes on to here, and never in [`Cpu`]. Then this would tell the bus which byte
    /// it took, in that byte's cycle. The bus would do all that a read does (the time,
    /// what else runs, and the value that stays on the open bus), but would not look for
    /// the byte. That is only right if nothing can change the bytes before they are
    /// read, and only if reading them has no other effect:
    ///
    /// - They have to be in memory that the program or DMA cannot write, such as ROM.
    ///   **JSL and `JSR (a,x)` write to the stack before their last byte,** and other parts
    ///   can write during any cycle. A cartridge chip that can change what is there has to
    ///   be ruled out too.
    /// - Bytes after the end of the bank are at its start, as PC wraps, and those past the
    ///   end of the memory's own page or block need another lookup.
    /// - In all other cases, each byte is read as it is now.
    #[inline]
    fn fetch<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let value = bus.read(self.program_address(self.pc));
        self.pc = self.pc.wrapping_add(1);
        value
    }

    /// Reads the next two bytes of the instruction, neither of which is its last cycle.
    #[inline]
    fn fetch_word<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let low = self.fetch(bus);
        let high = self.fetch(bus);
        u16::from_le_bytes([low, high])
    }

    /// Puts S back in page 1 in emulation mode.
    #[inline]
    fn settle_stack(&mut self) {
        if self.e {
            self.s = 0x0100 | (self.s & 0x00ff);
        }
    }

    /// Pushes a byte. In emulation mode, this stays in page 1.
    #[inline]
    fn push<B: Bus>(&mut self, bus: &mut B, value: u8) {
        self.push_linear(bus, value);
        self.settle_stack();
    }

    /// Pulls a byte. In emulation mode, this stays in page 1.
    #[inline]
    fn pull<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.s = self.s.wrapping_add(1);
        self.settle_stack();
        bus.read(u32::from(self.s))
    }

    /// Pushes a byte, for the instructions that the 65816 added. They use all 16 bits of S
    /// in emulation mode too, so they can leave page 1. The instruction calls
    /// [`settle_stack`](Cpu::settle_stack) once it has pushed everything, so that S ends
    /// in page 1. (Data sheet, 7.1. anomie's "Instruction Wrapping", "Stack Ops",
    /// confirmed it for PEA and PLD.)
    #[inline]
    fn push_linear<B: Bus>(&mut self, bus: &mut B, value: u8) {
        bus.write(u32::from(self.s), value);
        self.s = self.s.wrapping_sub(1);
    }

    /// Pulls a byte like [`push_linear`](Cpu::push_linear) pushes one.
    #[inline]
    fn pull_linear<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.s = self.s.wrapping_add(1);
        bus.read(u32::from(self.s))
    }
}
