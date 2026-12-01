//! Tests that need no downloads: what SingleStepTests' set leaves out (interrupts, the
//! reset, WAI and STP), the examples of wrapping and decimal mode that the documents give,
//! and the number of cycles of each opcode. The sources are those of the crate's page.

use std::collections::HashMap;
use std::mem::offset_of;

use snes_65816::{Bus, Cpu, Interrupts, Next, flag};

/// One cycle, with the address of all that are not internal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cycle {
    Read(u32),
    Vector(u32),
    Write(u32, u8),
    Idle,
}
use Cycle::{Idle, Read, Vector, Write};

/// 16 MiB of memory, and interrupt inputs that change at a chosen cycle.
#[derive(Default)]
struct Machine {
    memory: HashMap<u32, u8>,
    log: Vec<Cycle>,
    /// How many cycles have run, also before [`Machine::clear`].
    time: usize,
    /// The inputs change once this many cycles have run.
    nmi_edges: Vec<usize>,
    irq_changes: Vec<(usize, bool)>,
    inputs: Interrupts,
    acknowledged: usize,
}

impl Machine {
    fn new(pieces: &[(u32, &[u8])]) -> Self {
        let mut machine = Self::default();
        for &(start, bytes) in pieces {
            for (address, &byte) in (start..).zip(bytes) {
                machine.memory.insert(address, byte);
            }
        }
        machine.change_inputs();
        machine
    }

    /// Adds NMI edges, each once this many cycles have run from now.
    fn nmi_after(&mut self, cycles: usize) {
        self.nmi_edges.push(self.time + cycles);
        self.change_inputs();
    }

    /// Changes the IRQ input once this many cycles have run from now.
    fn irq_after(&mut self, cycles: usize, active: bool) {
        self.irq_changes.push((self.time + cycles, active));
        self.change_inputs();
    }

    fn change_inputs(&mut self) {
        if self.nmi_edges.contains(&self.time) {
            self.inputs.nmi = true;
        }
        for &(time, active) in &self.irq_changes {
            if time == self.time {
                self.inputs.irq = active;
            }
        }
    }

    fn cycle(&mut self, cycle: Cycle) {
        self.log.push(cycle);
        self.time += 1;
        self.change_inputs();
    }

    fn byte(&self, address: u32) -> u8 {
        self.memory.get(&address).copied().unwrap_or(0)
    }

    /// Runs a step and returns its cycles.
    fn step(&mut self, cpu: &mut Cpu) -> Vec<Cycle> {
        self.log.clear();
        cpu.step(self);
        std::mem::take(&mut self.log)
    }
}

impl Bus for Machine {
    fn read(&mut self, address: u32) -> u8 {
        assert!(address <= 0xff_ffff, "{address:x} has 24 bits");
        self.cycle(Read(address));
        self.byte(address)
    }

    fn read_vector(&mut self, address: u32) -> u8 {
        self.cycle(Vector(address));
        self.byte(address)
    }

    fn write(&mut self, address: u32, value: u8) {
        assert!(address <= 0xff_ffff, "{address:x} has 24 bits");
        self.cycle(Write(address, value));
        self.memory.insert(address, value);
    }

    fn idle(&mut self) {
        self.cycle(Idle);
    }

    fn interrupts(&mut self) -> Interrupts {
        self.inputs
    }

    fn acknowledge_nmi(&mut self) {
        assert!(self.inputs.nmi, "only an NMI that the bus gave is acknowledged");
        self.inputs.nmi = false;
        self.acknowledged += 1;
    }
}

/// A CPU in native mode, about to run the instruction at $128000. A, X and Y have 8 bits
/// and I is set.
fn native() -> Cpu {
    Cpu {
        a: 0,
        x: 0,
        y: 0,
        s: 0x1fff,
        d: 0,
        pc: 0x8000,
        pbr: 0x12,
        dbr: 0x34,
        p: flag::M | flag::X | flag::I,
        e: false,
        next: Next::Instruction,
    }
}

/// The same in emulation mode, with S at $01FF.
fn emulation() -> Cpu {
    let mut cpu = native();
    cpu.e = true;
    cpu.s = 0x01ff;
    cpu
}

/// A machine with a program at $128000, and every vector at its own handler: the low byte
/// of the vector's address, times 256. So that of $00FFEA is at $EA00.
fn machine(program: &[u8]) -> Machine {
    let mut machine = Machine::new(&[(0x12_8000, program)]);
    for vector in (0xffe0..0x1_0000).step_by(2) {
        machine.memory.insert(vector + 1, vector as u8);
    }
    machine
}

// The reset.

#[test]
fn a_reset_reads_the_stack_three_times_and_then_its_vector() {
    let mut machine = Machine::new(&[(0xfffc, &[0x34, 0x12])]);
    let mut cpu = Cpu::new();
    assert_eq!(cpu.next, Next::Reset);
    assert_eq!(
        machine.step(&mut cpu),
        [Idle, Idle, Read(0x100), Read(0x1ff), Read(0x1fe), Vector(0xfffc), Vector(0xfffd)]
    );
    assert_eq!((cpu.pc, cpu.pbr, cpu.s, cpu.next), (0x1234, 0, 0x1fd, Next::Instruction));
}

#[test]
fn a_reset_changes_what_the_data_sheet_says_and_nothing_else() {
    let mut cpu = Cpu {
        a: 0x1234,
        x: 0x5678,
        y: 0x9abc,
        s: 0xdef0,
        d: 0x1111,
        pc: 0x2222,
        pbr: 0x33,
        dbr: 0x44,
        p: flag::N | flag::V | flag::D | flag::Z | flag::C,
        e: false,
        next: Next::Stopped,
    };
    cpu.reset();
    let expected = Cpu {
        a: 0x1234,
        x: 0x0078,
        y: 0x00bc,
        s: 0x01f0,
        d: 0,
        pc: 0x2222,
        pbr: 0,
        dbr: 0,
        p: flag::N | flag::V | flag::M | flag::X | flag::I | flag::Z | flag::C,
        e: true,
        next: Next::Reset,
    };
    assert_eq!(cpu, expected);
}

// Interrupts.

#[test]
fn a_native_interrupt_fetches_an_opcode_and_pushes_four_bytes() {
    for (is_nmi, vector) in [(true, 0xffea), (false, 0xffee)] {
        let mut machine = machine(&[0xea]);
        let mut cpu = native();
        cpu.p = flag::D | flag::C;
        if is_nmi {
            machine.nmi_after(0);
        } else {
            machine.irq_after(0, true);
        }
        assert_eq!(machine.step(&mut cpu), [Read(0x12_8000), Idle]);
        assert_eq!(
            machine.step(&mut cpu),
            [
                Read(0x12_8001),
                Idle,
                Write(0x1fff, 0x12),
                Write(0x1ffe, 0x80),
                Write(0x1ffd, 0x01),
                Write(0x1ffc, flag::D | flag::C),
                Vector(vector),
                Vector(vector + 1),
            ]
        );
        assert_eq!((cpu.pbr, cpu.pc), (0, (vector as u8 as u16) << 8));
        assert_eq!((cpu.s, cpu.dbr), (0x1ffb, 0x34));
        assert_eq!(cpu.p, flag::I | flag::C, "I is set, and D is cleared");
    }
}

#[test]
fn an_emulation_interrupt_pushes_three_bytes_with_b_clear_and_wraps_in_page_1() {
    for (is_nmi, vector) in [(true, 0xfffa), (false, 0xfffe)] {
        let mut machine = machine(&[0xea]);
        let mut cpu = emulation();
        cpu.s = 0x0101;
        cpu.p = flag::M | flag::X | flag::V;
        if is_nmi {
            machine.nmi_after(0);
        } else {
            machine.irq_after(0, true);
        }
        machine.step(&mut cpu);
        assert_eq!(
            machine.step(&mut cpu),
            [
                Read(0x12_8001),
                Idle,
                Write(0x0101, 0x80),
                Write(0x0100, 0x01),
                Write(0x01ff, flag::M | flag::V),
                Vector(vector),
                Vector(vector + 1),
            ]
        );
        assert_eq!((cpu.pbr, cpu.s), (0, 0x01fe));
        assert_eq!(cpu.p, flag::M | flag::X | flag::V | flag::I);
    }
}

#[test]
fn brk_and_cop_push_the_address_after_their_second_byte() {
    for (opcode, native_vector, emulation_vector) in
        [(0x00, 0xffe6, 0xfffe), (0x02, 0xffe4, 0xfff4)]
    {
        let mut cpu = native();
        cpu.p |= flag::D;
        assert_eq!(
            machine(&[opcode, 0x55]).step(&mut cpu),
            [
                Read(0x12_8000),
                Read(0x12_8001),
                Write(0x1fff, 0x12),
                Write(0x1ffe, 0x80),
                Write(0x1ffd, 0x02),
                Write(0x1ffc, flag::M | flag::X | flag::D | flag::I),
                Vector(native_vector),
                Vector(native_vector + 1),
            ]
        );
        assert_eq!((cpu.pbr, cpu.p), (0, flag::M | flag::X | flag::I));

        let mut cpu = emulation();
        cpu.p = flag::M | flag::X;
        assert_eq!(
            machine(&[opcode, 0x55]).step(&mut cpu),
            [
                Read(0x12_8000),
                Read(0x12_8001),
                Write(0x01ff, 0x80),
                Write(0x01fe, 0x02),
                Write(0x01fd, flag::M | flag::X),
                Vector(emulation_vector),
                Vector(emulation_vector + 1),
            ]
        );
        assert_eq!(cpu.pbr, 0);
    }
}

#[test]
fn an_input_counts_if_it_is_active_before_the_last_cycle() {
    // LDA $1234 in 16 bits has 5 cycles, so it counts once 4 of them have run.
    for (cycles, next) in [(3, Next::Nmi), (4, Next::Nmi), (5, Next::Instruction)] {
        let mut machine = machine(&[0xad, 0x34, 0x12, 0xea]);
        let mut cpu = native();
        cpu.p = flag::I;
        machine.nmi_after(cycles);
        assert_eq!(machine.step(&mut cpu).len(), 5);
        assert_eq!(cpu.next, next, "with the edge after {cycles} cycles");
        machine.step(&mut cpu);
        if next == Next::Instruction {
            assert_eq!((cpu.pc, cpu.next), (0x8004, Next::Nmi), "one instruction later");
        } else {
            assert_eq!(cpu.pc, 0xea00);
        }
    }
}

#[test]
fn an_irq_that_ends_before_it_is_sampled_is_not_entered() {
    // NOP has 2 cycles, so the sample is after the first.
    for (end, next) in [(1, Next::Instruction), (2, Next::Irq)] {
        let mut machine = machine(&[0xea]);
        let mut cpu = native();
        cpu.p &= !flag::I;
        machine.irq_after(0, true);
        machine.irq_after(end, false);
        machine.step(&mut cpu);
        assert_eq!(cpu.next, next);
    }
}

#[test]
fn every_branch_samples_before_its_own_last_cycle() {
    // BNE: not taken, taken, and taken to another page in emulation mode.
    for (zero, offset, e, cycles) in [
        (true, 0x10, false, 2),
        (false, 0x10, false, 3),
        (false, 0xf0, false, 3),
        (false, 0x10, true, 3),
        (false, 0xf0, true, 4),
    ] {
        for (edge, next) in [(cycles - 1, Next::Nmi), (cycles, Next::Instruction)] {
            let mut machine = machine(&[0xd0, offset]);
            let mut cpu = if e { emulation() } else { native() };
            if zero {
                cpu.p |= flag::Z;
            }
            machine.nmi_after(edge);
            assert_eq!(machine.step(&mut cpu).len(), cycles);
            assert_eq!(cpu.next, next, "{cycles} cycles, with the edge after {edge}");
        }
    }
}

#[test]
fn an_nmi_comes_before_an_irq_and_the_irq_waits_for_i_to_be_clear() {
    let mut machine = machine(&[0xea, 0xea]);
    machine.memory.insert(0xea00, 0x40); // RTI
    let mut cpu = native();
    cpu.p &= !flag::I;
    machine.nmi_after(0);
    machine.irq_after(0, true);
    machine.step(&mut cpu);
    assert_eq!(cpu.next, Next::Nmi);
    machine.step(&mut cpu);
    assert_eq!((cpu.pc, cpu.next), (0xea00, Next::Instruction), "I is set now");
    machine.step(&mut cpu);
    assert_eq!((cpu.pbr, cpu.pc, cpu.next), (0x12, 0x8001, Next::Irq));
}

#[test]
fn an_nmi_is_acknowledged_once_and_only_when_it_is_entered() {
    let mut machine = machine(&[0xea, 0xea]);
    let mut cpu = native();
    machine.nmi_after(0);
    machine.step(&mut cpu);
    assert_eq!((machine.acknowledged, cpu.next), (0, Next::Nmi));
    machine.step(&mut cpu);
    assert_eq!((machine.acknowledged, cpu.next), (1, Next::Instruction));
    for _ in 0..5 {
        machine.step(&mut cpu);
    }
    assert_eq!((machine.acknowledged, machine.inputs.nmi), (1, false));
}

#[test]
fn an_nmi_during_another_interrupt_is_entered_after_its_sequence() {
    // The second edge is in the 8 cycles of the first NMI.
    let mut machine = machine(&[0xea]);
    let mut cpu = native();
    machine.nmi_after(0);
    machine.nmi_after(5);
    machine.step(&mut cpu);
    machine.step(&mut cpu);
    assert_eq!((cpu.pc, cpu.next), (0xea00, Next::Nmi));
    machine.step(&mut cpu);
    assert_eq!(machine.acknowledged, 2);
    assert_eq!((machine.byte(0x1ffa), machine.byte(0x1ff9)), (0xea, 0x00));
}

#[test]
fn an_irq_whose_source_stays_active_is_entered_again_after_rti() {
    let mut machine = machine(&[0xea]);
    machine.memory.insert(0xee00, 0x40); // RTI
    let mut cpu = native();
    cpu.p &= !flag::I;
    machine.irq_after(0, true);
    for _ in 0..3 {
        machine.step(&mut cpu);
        assert_eq!(cpu.next, Next::Irq);
        machine.step(&mut cpu);
        assert_eq!((cpu.pc, cpu.next), (0xee00, Next::Instruction));
        assert_eq!(cpu.s, 0x1ffb);
    }
    assert_eq!(machine.byte(0x1ffc) & flag::I, 0);
}

/// Runs until STP, for anomie's examples. The IRQ input is active the whole time, and its
/// handler is `STA $00` and then `RTI`.
fn run_example(program: &[u8], mut cpu: Cpu) -> (Cpu, Machine) {
    let mut machine = machine(program);
    for (address, byte) in (0xee00..).zip([0x85, 0x00, 0x78, 0xdb]) {
        machine.memory.insert(address, byte); // STA $00, SEI, STP
    }
    machine.irq_after(0, true);
    for _ in 0..20 {
        if cpu.next == Next::Stopped {
            return (cpu, machine);
        }
        machine.step(&mut cpu);
    }
    panic!("it did not reach STP");
}

#[test]
fn after_cli_one_more_instruction_runs_before_an_irq() {
    // anomie's first example: SEI, WAI, STZ $00, LDA #$01, CLI, LDA #$42, STP.
    let program = [0x78, 0xcb, 0x64, 0x00, 0xa9, 0x01, 0x58, 0xa9, 0x42, 0xdb];
    let (_, machine) = run_example(&program, native());
    assert_eq!(machine.byte(0), 0x42);
}

#[test]
fn after_cli_and_sei_the_irq_comes_after_sei_and_pushes_i_set() {
    // anomie's second example: SEI, WAI, CLI, SEI. Then LDA #$42, STP.
    let program = [0x78, 0xcb, 0x58, 0x78, 0xa9, 0x42, 0xdb];
    let (_, machine) = run_example(&program, native());
    assert_eq!(machine.byte(0x1ffd), 0x04, "it returns to the LDA after SEI");
    assert_eq!(machine.byte(0x1ffc) & flag::I, flag::I);
}

#[test]
fn an_rti_that_sets_i_lets_no_irq_in_after_cli() {
    // anomie's third example: SEI, WAI, CLI, RTI. RTI goes to STP at $12:9000.
    let mut cpu = native();
    cpu.s = 0x1000;
    let mut machine = machine(&[0x78, 0xcb, 0x58, 0x40]);
    for (address, byte) in (0x1001..).zip([flag::M | flag::X | flag::I, 0x00, 0x90, 0x12]) {
        machine.memory.insert(address, byte);
    }
    machine.memory.insert(0x12_9000, 0xdb);
    machine.irq_after(0, true);
    for _ in 0..5 {
        machine.step(&mut cpu);
    }
    assert_eq!((cpu.next, cpu.pc, cpu.s), (Next::Stopped, 0x9001, 0x1004));
}

#[test]
fn an_rti_that_clears_i_lets_an_irq_in_at_once() {
    // anomie's fourth example: SEI, WAI, STZ $00, LDA #$01, RTI, which returns to
    // LDA #$42, STP.
    let mut cpu = native();
    cpu.s = 0x1000;
    let mut machine = machine(&[0x78, 0xcb, 0x64, 0x00, 0xa9, 0x01, 0x40, 0xa9, 0x42, 0xdb]);
    for (address, byte) in (0x1001..).zip([flag::M | flag::X, 0x07, 0x80, 0x12]) {
        machine.memory.insert(address, byte);
    }
    for (address, byte) in (0xee00..).zip([0x85, 0x00, 0xdb]) {
        machine.memory.insert(address, byte); // STA $00, STP
    }
    machine.irq_after(0, true);
    while cpu.next != Next::Stopped {
        machine.step(&mut cpu);
    }
    assert_eq!(machine.byte(0), 1);
}

#[test]
fn plp_rep_and_sep_change_i_after_the_sample_like_cli_and_sei() {
    let set = flag::M | flag::X | flag::I;
    for program in [&[0x28][..], &[0xc2, 0x04], &[0x58]] {
        let mut machine = machine(program);
        let mut cpu = native();
        machine.memory.insert(0x2000, set & !flag::I);
        machine.irq_after(0, true);
        machine.step(&mut cpu);
        assert_eq!(cpu.p & flag::I, 0, "{program:x?}");
        assert_eq!(cpu.next, Next::Instruction, "{program:x?} clears I too late for an IRQ");
        machine.memory.insert(0x12_0000 | u32::from(cpu.pc), 0xea);
        machine.step(&mut cpu);
        assert_eq!(cpu.next, Next::Irq, "{program:x?}");
    }
    for program in [&[0x28][..], &[0xe2, 0x04], &[0x78]] {
        let mut machine = machine(program);
        let mut cpu = native();
        cpu.p &= !flag::I;
        machine.memory.insert(0x2000, set);
        machine.irq_after(0, true);
        machine.step(&mut cpu);
        assert_eq!(cpu.p & flag::I, flag::I, "{program:x?}");
        assert_eq!(cpu.next, Next::Irq, "{program:x?} sets I too late to stop an IRQ");
    }
}

#[test]
fn brk_and_cop_set_i_before_the_sample_but_let_an_nmi_in() {
    for opcode in [0x00, 0x02] {
        for mut cpu in [native(), emulation()] {
            cpu.p &= !flag::I;
            let mut machine = machine(&[opcode]);
            machine.irq_after(0, true);
            machine.step(&mut cpu);
            assert_eq!(cpu.next, Next::Instruction);
        }
        let mut machine = machine(&[opcode]);
        let mut cpu = native();
        machine.nmi_after(0);
        machine.step(&mut cpu);
        assert_eq!(cpu.next, Next::Nmi);
    }
}

#[test]
fn rti_puts_back_everything_that_an_interrupt_pushed() {
    for before in [native(), emulation()] {
        let mut machine = machine(&[0xea]);
        for handler in [0xea00, 0xfa00] {
            machine.memory.insert(handler, 0x40);
        }
        let mut cpu = before;
        cpu.p |= flag::D | flag::V;
        let mut expected = cpu;
        expected.pc += 1;
        if cpu.e {
            // PBR is not pushed in emulation mode, so it stays 0.
            expected.pbr = 0;
        }
        machine.nmi_after(0);
        for _ in 0..3 {
            machine.step(&mut cpu);
        }
        assert_eq!(cpu, expected);
    }
}

#[test]
fn rti_in_native_mode_can_make_x_and_y_8_bits() {
    let mut machine = machine(&[0x40]);
    let mut cpu = native();
    cpu.p = 0;
    (cpu.x, cpu.y) = (0x1234, 0x5678);
    machine.memory.insert(0x2000, flag::X);
    machine.step(&mut cpu);
    assert_eq!((cpu.x, cpu.y, cpu.p), (0x34, 0x78, flag::X));
}

// WAI and STP.

#[test]
fn wai_takes_three_cycles_when_an_input_is_already_active() {
    let mut machine = machine(&[0xcb]);
    let mut cpu = native();
    machine.nmi_after(0);
    assert_eq!(machine.step(&mut cpu), [Read(0x12_8000), Idle, Idle]);
    assert_eq!((cpu.pc, cpu.next), (0x8001, Next::Nmi));
}

#[test]
fn wai_ends_two_internal_cycles_after_an_input_becomes_active() {
    for edge in 1..12 {
        let mut machine = machine(&[0xcb]);
        let mut cpu = native();
        machine.nmi_after(edge);
        assert_eq!(machine.step(&mut cpu), [Read(0x12_8000), Idle, Idle]);
        while cpu.next != Next::Nmi {
            assert!(matches!(cpu.next, Next::Wait | Next::WaitEnds), "{:?}", cpu.next);
            assert_eq!(machine.step(&mut cpu), [Idle], "one internal cycle at a time");
        }
        assert_eq!(machine.time, edge + 2, "with the edge after {edge} cycles");
        machine.step(&mut cpu);
        assert_eq!((cpu.pc, machine.byte(0x1ffd)), (0xea00, 0x01), "it returns after WAI");
    }
}

#[test]
fn with_i_set_an_irq_ends_wai_and_the_next_instruction_follows() {
    let mut machine = machine(&[0xcb, 0xa9, 0x42]);
    let mut cpu = native();
    for _ in 0..4 {
        machine.step(&mut cpu);
    }
    assert_eq!(cpu.next, Next::Wait);
    machine.irq_after(0, true);
    machine.step(&mut cpu);
    assert_eq!(cpu.next, Next::WaitEnds);
    machine.step(&mut cpu);
    assert_eq!(cpu.next, Next::Instruction);
    machine.step(&mut cpu);
    assert_eq!((cpu.a, cpu.pc, cpu.s), (0x42, 0x8003, 0x1fff));
}

#[test]
fn with_i_clear_an_irq_ends_wai_and_is_entered() {
    let mut machine = machine(&[0xcb]);
    let mut cpu = native();
    cpu.p &= !flag::I;
    machine.irq_after(5, true);
    while cpu.next != Next::Irq {
        machine.step(&mut cpu);
    }
    assert_eq!(machine.time, 7);
}

#[test]
fn only_a_reset_ends_stp() {
    let mut machine = machine(&[0xdb]);
    let mut cpu = native();
    cpu.p &= !flag::I;
    assert_eq!(machine.step(&mut cpu), [Read(0x12_8000), Idle, Idle]);
    machine.nmi_after(0);
    machine.irq_after(0, true);
    for _ in 0..10 {
        assert_eq!(machine.step(&mut cpu), [Idle]);
        assert_eq!(cpu.next, Next::Stopped);
    }
    cpu.reset();
    machine.step(&mut cpu);
    assert_eq!((cpu.pc, machine.acknowledged), (0xfc00, 0));
}

// Block moves.

#[test]
fn an_interrupt_comes_between_two_bytes_of_mvn_and_rti_goes_on_with_it() {
    // MVN from bank $56 to bank $34, 3 bytes.
    let mut machine = machine(&[0x54, 0x34, 0x56]);
    machine.memory.insert(0xea00, 0x40); // RTI
    for (address, byte) in (0x56_fffe..0x57_0000).chain([0x56_0000]).zip([1, 2, 3]) {
        machine.memory.insert(address, byte);
    }
    let mut cpu = native();
    cpu.p = flag::I | flag::M;
    (cpu.a, cpu.x, cpu.y, cpu.dbr) = (2, 0xfffe, 0x1000, 0);
    machine.nmi_after(3);

    assert_eq!(
        machine.step(&mut cpu),
        [
            Read(0x12_8000),
            Read(0x12_8001),
            Read(0x12_8002),
            Read(0x56_fffe),
            Write(0x34_1000, 1),
            Idle,
            Idle,
        ]
    );
    assert_eq!((cpu.a, cpu.x, cpu.y, cpu.dbr), (1, 0xffff, 0x1001, 0x34));
    assert_eq!((cpu.pc, cpu.next), (0x8000, Next::Nmi));
    machine.step(&mut cpu);
    assert_eq!((machine.byte(0x1ffe), machine.byte(0x1ffd)), (0x80, 0x00));
    machine.step(&mut cpu);
    assert_eq!(cpu.pc, 0x8000);
    assert_eq!(machine.step(&mut cpu).len(), 7);
    assert_eq!(machine.step(&mut cpu)[3], Read(0x56_0000), "X stays in its bank");
    assert_eq!((cpu.a, cpu.x, cpu.y, cpu.pc), (0xffff, 0x0001, 0x1003, 0x8003));
    assert_eq!((0x34_1000..0x34_1003).map(|at| machine.byte(at)).collect::<Vec<_>>(), [1, 2, 3]);
}

#[test]
fn mvp_counts_down_and_8_bit_indexes_stay_in_page_0() {
    let mut machine = machine(&[0x44, 0x34, 0x56]);
    let mut cpu = native();
    (cpu.a, cpu.x, cpu.y) = (0x100, 0, 1);
    assert_eq!(machine.step(&mut cpu)[3..5], [Read(0x56_0000), Write(0x34_0001, 0)]);
    assert_eq!((cpu.a, cpu.x, cpu.y, cpu.pc), (0xff, 0xff, 0, 0x8000), "A counts 16 bits");
    machine.step(&mut cpu);
    assert_eq!((cpu.x, cpu.y), (0xfe, 0xff));
}

// Wrapping.

#[test]
fn old_instructions_stay_in_page_1_in_emulation_mode_and_new_ones_do_not() {
    // anomie's examples: PEA with S at $0100, and PLD and PLY with S at $01FF. Clark's:
    // PLB. The others are in the data sheet's list (7.1).
    let pushes: [(&[u8], &[u32], u16); 7] = [
        (&[0xf4, 0, 0], &[0x100, 0xff], 0x1fe),          // PEA
        (&[0xd4, 0], &[0x100, 0xff], 0x1fe),             // PEI
        (&[0x62, 0, 0], &[0x100, 0xff], 0x1fe),          // PER
        (&[0x0b], &[0x100, 0xff], 0x1fe),                // PHD
        (&[0xfc, 0, 0], &[0x100, 0xff], 0x1fe),          // JSR (a,x)
        (&[0x22, 0, 0, 0], &[0x100, 0xff, 0xfe], 0x1fd), // JSL
        (&[0x20, 0, 0], &[0x100, 0x1ff], 0x1fe),         // JSR a
    ];
    for (program, expected, s) in pushes {
        let mut cpu = emulation();
        cpu.s = 0x0100;
        let cycles = machine(program).step(&mut cpu);
        let written = cycles.iter().filter_map(|cycle| match cycle {
            Write(address, _) => Some(*address),
            _ => None,
        });
        assert_eq!(written.collect::<Vec<_>>(), expected, "{program:x?}");
        assert_eq!(cpu.s, s, "{program:x?}");
    }
    let pulls: [(u8, &[u32], u16); 6] = [
        (0x2b, &[0x200, 0x201], 0x101),        // PLD
        (0xab, &[0x200], 0x100),               // PLB
        (0x6b, &[0x200, 0x201, 0x202], 0x102), // RTL
        (0x7a, &[0x100], 0x100),               // PLY
        (0x60, &[0x100, 0x101], 0x101),        // RTS
        (0x40, &[0x100, 0x101, 0x102], 0x102), // RTI
    ];
    for (opcode, expected, s) in pulls {
        let mut cpu = emulation();
        let cycles = machine(&[opcode]).step(&mut cpu);
        let read = cycles.iter().skip(1).filter_map(|cycle| match cycle {
            Read(address) => Some(*address),
            _ => None,
        });
        assert_eq!(read.collect::<Vec<_>>(), expected, "{opcode:x}");
        assert_eq!(cpu.s, s, "{opcode:x}");
    }
}

/// Runs LDA or PEI with these bytes, and returns the addresses that it reads after its own.
fn data_reads(cpu: &Cpu, program: &[u8], memory: &[(u32, u8)]) -> Vec<u32> {
    let mut machine = machine(program);
    machine.memory.extend(memory.iter().copied());
    let cycles = machine.step(&mut { *cpu });
    let reads = cycles.iter().filter_map(|cycle| match cycle {
        Read(address) if address >> 16 != 0x12 || *address < 0x12_8000 => Some(*address),
        _ => None,
    });
    reads.collect()
}

#[test]
fn the_direct_page_wraps_only_for_old_modes_in_emulation_mode_with_dl_0() {
    let mut cpu = emulation();
    (cpu.d, cpu.x, cpu.y, cpu.dbr) = (0xff00, 0x0a, 0x0a, 0x34);
    // Clark's examples (5.8, 5.9, 5.11, and his appendix for PEI). Each pointer is 0.
    assert_eq!(data_reads(&cpu, &[0xb5, 0xfe], &[]), [0xff08]);
    assert_eq!(data_reads(&cpu, &[0xb2, 0xff], &[(0xffff, 1)]), [0xffff, 0xff00, 0x34_0001]);
    assert_eq!(data_reads(&cpu, &[0xa1, 0xfe], &[])[..2], [0xff08, 0xff09]);
    assert_eq!(data_reads(&cpu, &[0xa1, 0xf5], &[])[..2], [0xffff, 0xff00]);
    assert_eq!(data_reads(&cpu, &[0xa7, 0xfe], &[])[..3], [0xfffe, 0xffff, 0]);
    assert_eq!(data_reads(&cpu, &[0xd4, 0xff], &[]), [0xffff, 0]);
    cpu.d = 0x0000;
    assert_eq!(data_reads(&cpu, &[0xd4, 0xff], &[]), [0xff, 0x100]);

    // With DL at 1, nothing wraps in the page. For the second one, sources differ: see
    // `direct_pointer`.
    cpu.d = 0x0201;
    assert_eq!(data_reads(&cpu, &[0xb5, 0xfe], &[]), [0x0309]);
    assert_eq!(data_reads(&cpu, &[0xa1, 0xf4], &[])[..2], [0x02ff, 0x0300]);
    assert_eq!(data_reads(&cpu, &[0xb2, 0xfe], &[])[..2], [0x02ff, 0x0300]);

    // Nor in native mode.
    cpu.e = false;
    cpu.d = 0xff00;
    assert_eq!(data_reads(&cpu, &[0xb5, 0xfe], &[]), [0x0008]);
    assert_eq!(data_reads(&cpu, &[0xb2, 0xff], &[])[..2], [0xffff, 0x0000]);
    assert_eq!(data_reads(&cpu, &[0xa1, 0xfe], &[])[..2], [0x0008, 0x0009]);
}

#[test]
fn direct_and_stack_addresses_stay_in_bank_0_and_others_reach_the_next_bank() {
    let mut cpu = native();
    cpu.p = 0;
    cpu.x = 0xfffe;
    cpu.d = 0x8001;
    assert_eq!(data_reads(&cpu, &[0xb5, 0x01], &[])[0], 0x8000, "anomie's example");
    (cpu.d, cpu.s, cpu.x) = (0xff00, 0xff10, 0x0a);
    assert_eq!(data_reads(&cpu, &[0xa5, 0xff], &[]), [0xffff, 0x0000]);
    assert_eq!(data_reads(&cpu, &[0xa3, 0xfa], &[]), [0x000a, 0x000b], "Clark, 5.20");
    // Clark, 5.2, 5.3, 5.16 and 5.17. And past the last bank, there is bank 0.
    assert_eq!(data_reads(&cpu, &[0xad, 0xff, 0xff], &[]), [0x34_ffff, 0x35_0000]);
    assert_eq!(data_reads(&cpu, &[0xbd, 0xfe, 0xff], &[]), [0x35_0008, 0x35_0009]);
    assert_eq!(data_reads(&cpu, &[0xaf, 0xff, 0xff, 0x56], &[]), [0x56_ffff, 0x57_0000]);
    assert_eq!(data_reads(&cpu, &[0xbf, 0xfe, 0xff, 0xff], &[]), [0x0008, 0x0009]);
}

#[test]
fn the_program_counter_and_jump_pointers_stay_in_their_bank() {
    // LDA #$1234 over the end of bank $12.
    let mut machine = Machine::new(&[(0x12_fffe, &[0xa9, 0x34]), (0x12_0000, &[0x12])]);
    let mut cpu = native();
    (cpu.p, cpu.pc) = (0, 0xfffe);
    assert_eq!(machine.step(&mut cpu), [Read(0x12_fffe), Read(0x12_ffff), Read(0x12_0000)]);
    assert_eq!((cpu.a, cpu.pc, cpu.pbr), (0x1234, 1, 0x12));

    // JMP ($FFFE,X) with X at $000A reads from the program bank (Clark, 5.5), and
    // JMP ($FFFF) from bank 0 (5.4).
    let mut cpu = native();
    cpu.x = 0x0a;
    let cycles = self::machine(&[0x7c, 0xfe, 0xff]).step(&mut cpu);
    assert_eq!(cycles[3..], [Idle, Read(0x12_0008), Read(0x12_0009)]);
    let cycles = self::machine(&[0x6c, 0xff, 0xff]).step(&mut native());
    assert_eq!(cycles[3..], [Read(0xffff), Read(0x0000)]);
}

// Decimal mode.

/// Runs ADC or SBC with an immediate operand in decimal mode, and returns A and P.
fn decimal(opcode: u8, a: u16, operand: u16, carry: bool, wide: bool) -> (u16, u8) {
    let [low, high] = operand.to_le_bytes();
    let mut cpu = native();
    cpu.a = a;
    cpu.p = flag::D | if wide { 0 } else { flag::M } | if carry { flag::C } else { 0 };
    let flags = flag::N | flag::V | flag::Z | flag::C;
    machine(&[opcode, low, high]).step(&mut cpu);
    (cpu.a, cpu.p & flags)
}

#[test]
fn decimal_sums_are_right_for_all_valid_numbers() {
    let bcd = |value: u16| ((value / 10) << 4) | (value % 10);
    for a in 0..100 {
        for b in 0..100 {
            for carry in [false, true] {
                let sum = a + b + u16::from(carry);
                let (result, flags) = decimal(0x69, bcd(a), bcd(b), carry, false);
                assert_eq!(result, bcd(sum % 100), "{a} + {b} + {carry}");
                assert_eq!(flags & flag::C != 0, sum > 99);
                assert_eq!(flags & flag::Z != 0, sum % 100 == 0);
                assert_eq!(flags & flag::N != 0, result >= 0x80);

                let difference = 100 + a - b - u16::from(!carry);
                let (result, flags) = decimal(0xe9, bcd(a), bcd(b), carry, false);
                assert_eq!(result, bcd(difference % 100), "{a} - {b} - !{carry}");
                assert_eq!(flags & flag::C != 0, difference > 99);
                assert_eq!(flags & flag::Z != 0, difference % 100 == 0);
            }
        }
    }
}

#[test]
fn decimal_sums_of_16_bits_carry_from_the_low_byte_to_the_high_one() {
    assert_eq!(decimal(0x69, 0x1999, 0x0001, false, true), (0x2000, 0));
    assert_eq!(decimal(0x69, 0x9999, 0x0000, true, true), (0x0000, flag::Z | flag::C));
    assert_eq!(decimal(0xe9, 0x2000, 0x0001, true, true), (0x1999, flag::C));
    assert_eq!(decimal(0xe9, 0x0000, 0x0001, true, true), (0x9999, flag::N));
}

#[test]
fn digits_above_9_follow_clarks_sequences() {
    // Worked out by hand from sequences 1 to 3. Low digit $F + $F = $1E, which becomes
    // $14. $F0 + $F0 + $14 = $1F4, and + $60 = $254. As signed numbers, -16 - 16 + 20
    // = -12, so V is clear.
    assert_eq!(decimal(0x69, 0xff, 0xff, false, false), (0x54, flag::C));
    // $A becomes $10, and $70 + $10 = $80, which is 128 as signed numbers, so V is set.
    assert_eq!(decimal(0x69, 0x0a, 0x70, false, false), (0x80, flag::N | flag::V));
    // $0 - $F = -$F, which becomes ((-$15) & $F) - $10 = -$5. Then -$5 - $60 = -$65,
    // which is $9B.
    assert_eq!(decimal(0xe9, 0x00, 0x0f, true, false), (0x9b, flag::N));
    // The accumulator's high byte stays as it is in 8 bits.
    assert_eq!(decimal(0x69, 0x120a, 0x70, false, false).0, 0x1280);
}

// Cycles.

/// The cycles of each opcode, from the data sheet's table 5-4, with 8-bit registers, DL at
/// 0, no page crossed and no branch taken. BRK and COP are in emulation mode, and RTI in
/// native mode. Two are from table 5-7, as 5-4 says 2 for them: STA [d] ($87) has 6 (row
/// 15), and BRA ($80), which is always taken, has 3 (row 20).
#[rustfmt::skip]
const CYCLES: [usize; 256] = [
    7, 6, 7, 4, 5, 3, 5, 6, 3, 2, 2, 4, 6, 4, 6, 5,
    2, 5, 5, 7, 5, 4, 6, 6, 2, 4, 2, 2, 6, 4, 7, 5,
    6, 6, 8, 4, 3, 3, 5, 6, 4, 2, 2, 5, 4, 4, 6, 5,
    2, 5, 5, 7, 4, 4, 6, 6, 2, 4, 2, 2, 4, 4, 7, 5,
    7, 6, 2, 4, 7, 3, 5, 6, 3, 2, 2, 3, 3, 4, 6, 5,
    2, 5, 5, 7, 7, 4, 6, 6, 2, 4, 3, 2, 4, 4, 7, 5,
    6, 6, 6, 4, 3, 3, 5, 6, 4, 2, 2, 6, 5, 4, 6, 5,
    2, 5, 5, 7, 4, 4, 6, 6, 2, 4, 4, 2, 6, 4, 7, 5,
    3, 6, 4, 4, 3, 3, 3, 6, 2, 2, 2, 3, 4, 4, 4, 5,
    2, 6, 5, 7, 4, 4, 4, 6, 2, 5, 2, 2, 4, 5, 5, 5,
    2, 6, 2, 4, 3, 3, 3, 6, 2, 2, 2, 4, 4, 4, 4, 5,
    2, 5, 5, 7, 4, 4, 4, 6, 2, 4, 2, 2, 4, 4, 4, 5,
    2, 6, 3, 4, 3, 3, 5, 6, 2, 2, 2, 3, 4, 4, 6, 5,
    2, 5, 5, 7, 6, 4, 6, 6, 2, 4, 3, 3, 6, 4, 7, 5,
    2, 6, 3, 4, 3, 3, 5, 6, 2, 2, 2, 3, 4, 4, 6, 5,
    2, 5, 5, 7, 5, 4, 6, 6, 2, 4, 4, 2, 8, 4, 7, 5,
];

/// A CPU that takes no branch, except BRA. With 8-bit registers, D, X and Y are 0.
fn without_branch(opcode: u8) -> Cpu {
    let mut cpu = if matches!(opcode, 0x00 | 0x02) { emulation() } else { native() };
    // Each is taken if a flag has one value. BPL, BVC, BCC and BNE need theirs set.
    if matches!(opcode, 0x10 | 0x50 | 0x90 | 0xd0) {
        cpu.p |= flag::N | flag::V | flag::C | flag::Z;
    }
    cpu
}

#[test]
fn every_opcode_has_as_many_cycles_as_in_the_data_sheet() {
    for opcode in 0..=255 {
        let cycles = machine(&[opcode]).step(&mut without_branch(opcode)).len();
        assert_eq!(cycles, CYCLES[usize::from(opcode)], "{opcode:02x}");
    }
}

#[test]
fn every_opcode_lets_an_nmi_in_if_it_comes_before_the_last_cycle() {
    for opcode in 0..=255 {
        let length = CYCLES[usize::from(opcode)];
        // WAI and STP have tests of their own.
        if matches!(opcode, 0xcb | 0xdb) {
            continue;
        }
        for (edge, next) in [(length - 1, Next::Nmi), (length, Next::Instruction)] {
            let mut machine = machine(&[opcode]);
            let mut cpu = without_branch(opcode);
            machine.nmi_after(edge);
            machine.step(&mut cpu);
            assert_eq!(cpu.next, next, "{opcode:02x}, with the edge after {edge} cycles");
        }
    }
}

#[test]
fn wider_registers_and_dl_add_cycles() {
    let cycles = |cpu: &Cpu, program: &[u8]| machine(program).step(&mut { *cpu }).len();
    let narrow = native();
    let mut wide = native();
    wide.p = 0;
    let mut dl = native();
    dl.d = 1;
    // Note 1: 1 more for LDA and PHA, and 2 for ASL on memory. Note 2: 1 more for DL.
    assert_eq!([&narrow, &wide, &dl].map(|cpu| cycles(cpu, &[0xa5, 0])), [3, 4, 4]);
    assert_eq!([&narrow, &wide, &dl].map(|cpu| cycles(cpu, &[0x06, 0])), [5, 7, 6]);
    assert_eq!([&narrow, &wide, &dl].map(|cpu| cycles(cpu, &[0xd4, 0])), [6, 6, 7]);
    assert_eq!([&narrow, &wide, &dl].map(|cpu| cycles(cpu, &[0x48])), [3, 4, 3]);

    // Note 4, for LDA a,x and LDA (d),y: 1 more across a page, or with 16-bit indexes.
    let mut indexed = native();
    (indexed.x, indexed.y) = (1, 1);
    let mut wide_index = indexed;
    wide_index.p &= !flag::X;
    for (cpu, offset, expected) in
        [(&indexed, 0xfe, 4), (&indexed, 0xff, 5), (&wide_index, 0xfe, 5), (&wide_index, 0xff, 5)]
    {
        assert_eq!(cycles(cpu, &[0xbd, offset, 0]), expected);
        // A write always has it.
        assert_eq!(cycles(cpu, &[0x9d, offset, 0]), 5);
    }
}

// Registers.

#[test]
fn xce_into_emulation_mode_forces_m_x_and_the_high_bytes() {
    let mut cpu = native();
    (cpu.a, cpu.x, cpu.y, cpu.s, cpu.p) = (0x1234, 0x5678, 0x9abc, 0xdef0, flag::C);
    let mut machine = machine(&[0xfb, 0xfb]);
    machine.step(&mut cpu);
    assert_eq!((cpu.a, cpu.x, cpu.y, cpu.s), (0x1234, 0x78, 0xbc, 0x01f0));
    assert_eq!((cpu.e, cpu.p), (true, flag::M | flag::X));
    machine.step(&mut cpu);
    assert_eq!((cpu.e, cpu.p), (false, flag::M | flag::X | flag::C));
}

#[test]
fn rep_and_plp_cannot_clear_m_and_x_in_emulation_mode() {
    for program in [&[0xc2, 0xff][..], &[0x28]] {
        let mut cpu = emulation();
        machine(program).step(&mut cpu);
        assert_eq!(cpu.p, flag::M | flag::X, "{program:x?}");
    }
}

#[test]
fn a_data_read_of_a_vector_is_not_a_vector_read() {
    let mut cpu = native();
    let cycles = machine(&[0xaf, 0xea, 0xff, 0x00]).step(&mut cpu);
    assert_eq!(cycles[4], Read(0xffea));
}

// What the core needs to pass loops that wait.

#[test]
fn a_cpu_is_small_and_can_be_copied() {
    fn is_copy<T: Copy + PartialEq>() {}
    is_copy::<Cpu>();
    assert!(size_of::<Cpu>() <= 24, "it has {} bytes", size_of::<Cpu>());
}

#[test]
fn p_and_next_do_not_share_four_aligned_bytes_with_pbr() {
    // Why is with the fields of `Cpu`.
    let block = offset_of!(Cpu, pbr) / 4;
    assert_ne!(offset_of!(Cpu, next) / 4, block);
    assert_ne!(offset_of!(Cpu, p) / 4, block);
}

/// Runs a step, and says whether it was an instruction that went back, as the page of
/// [`Cpu`] describes.
fn went_back(machine: &mut Machine, cpu: &mut Cpu) -> bool {
    let before = *cpu;
    machine.step(cpu);
    before.next == Next::Instruction && cpu.location() <= before.location()
}

#[test]
fn a_loop_that_waits_is_equal_each_time_it_goes_back() {
    // LDA $4212, BPL to the LDA.
    let mut machine = machine(&[0xad, 0x12, 0x42, 0x10, 0xfb]);
    let mut cpu = native();
    let mut copies = Vec::new();
    for _ in 0..10 {
        if went_back(&mut machine, &mut cpu) {
            copies.push(cpu);
        }
    }
    assert_eq!(copies.len(), 5);
    assert_eq!(copies[0].location(), 0x12_8000);
    assert!(copies.iter().all(|copy| *copy == copies[0]));

    // It is not when a register counts. DEX, BNE to the DEX.
    let mut machine = self::machine(&[0xca, 0xd0, 0xfd]);
    let mut cpu = native();
    cpu.x = 5;
    let mut copies = Vec::new();
    for _ in 0..6 {
        if went_back(&mut machine, &mut cpu) {
            copies.push(cpu);
        }
    }
    assert_eq!(copies.iter().map(|copy| copy.x).collect::<Vec<_>>(), [4, 3, 2]);
}

#[test]
fn an_interrupt_that_was_sampled_makes_a_cpu_different() {
    // BRA to itself, with an NMI that comes in the last turn.
    let mut machine = machine(&[0x80, 0xfe]);
    let mut cpu = native();
    assert!(went_back(&mut machine, &mut cpu));
    let copy = cpu;
    assert!(went_back(&mut machine, &mut cpu));
    assert_eq!(cpu, copy);
    machine.nmi_after(1);
    assert!(went_back(&mut machine, &mut cpu));
    assert_ne!(cpu, copy);
    assert_eq!(Cpu { next: copy.next, ..cpu }, copy, "only `next` differs");
    // Entering the NMI goes to a lower address, but is not an instruction.
    assert!(!went_back(&mut machine, &mut cpu));
    assert!(cpu.location() < copy.location());
}

#[test]
fn loops_with_calls_and_over_banks_go_back_by_the_whole_address() {
    // JSR to a higher address, where RTS is, and BRA to the JSR.
    let mut machine = machine(&[0x20, 0x00, 0x90, 0x80, 0xfb]);
    machine.memory.insert(0x12_9000, 0x60);
    let mut cpu = native();
    let back: Vec<bool> = (0..6).map(|_| went_back(&mut machine, &mut cpu)).collect();
    assert_eq!(back, [false, true, true, false, true, true], "RTS goes back too");

    // JML $137000, and there JML $128000. Within one bank, it never goes back.
    let mut machine = self::machine(&[0x5c, 0x00, 0x70, 0x13]);
    for (address, byte) in (0x13_7000..).zip([0x5c, 0x00, 0x80, 0x12]) {
        machine.memory.insert(address, byte);
    }
    let mut cpu = native();
    let back: Vec<bool> = (0..4).map(|_| went_back(&mut machine, &mut cpu)).collect();
    assert_eq!(back, [false, true, false, true]);
}

#[test]
fn wai_stays_equal_until_an_input_is_active_and_stp_stays_equal() {
    for (opcode, next) in [(0xcb, Next::Wait), (0xdb, Next::Stopped)] {
        let mut machine = machine(&[opcode]);
        let mut cpu = native();
        machine.step(&mut cpu);
        let copy = cpu;
        assert_eq!(copy.next, next);
        for _ in 0..5 {
            machine.step(&mut cpu);
            assert_eq!(cpu, copy);
        }
        machine.nmi_after(0);
        machine.step(&mut cpu);
        assert_eq!(cpu == copy, next == Next::Stopped);
    }
}

#[test]
fn every_byte_of_an_instruction_is_read_in_order_in_its_own_cycle() {
    // JSL pushes PBR before it reads its last byte, and JSR (a,x) pushes PC before it. With
    // the stack in the program, they read what they just pushed.
    let mut program = Machine::new(&[(0x8000, &[0x22, 0x34, 0x12, 0x56])]);
    let mut cpu = native();
    (cpu.pbr, cpu.s) = (0x00, 0x8003);
    program.step(&mut cpu);
    assert_eq!((cpu.pbr, cpu.pc), (0x00, 0x1234), "it reads the 0 that it pushed, not $56");

    let mut program = Machine::new(&[(0x8000, &[0xfc, 0x10, 0x90])]);
    let mut cpu = native();
    (cpu.pbr, cpu.s) = (0x00, 0x8002);
    let cycles = program.step(&mut cpu);
    // It pushes $80 over the $90.
    assert_eq!(cycles[2], Write(0x8002, 0x80));
    assert_eq!(cycles[4], Read(0x8002));
    assert_eq!(cycles[6..], [Read(0x8010), Read(0x8011)]);
}
