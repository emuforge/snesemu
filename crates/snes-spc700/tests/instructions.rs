//! Results and flags worked out by hand, and stopping at each cycle. It needs no download.

use snes_spc700::{Bus, Spc700, Stage, flag};

#[derive(Clone, Debug, PartialEq)]
struct Ram {
    bytes: Vec<u8>,
    /// A number that each read of $00FD changes, as reading a timer's counter does.
    counter: u8,
    calls: u64,
}

impl Ram {
    fn new() -> Self {
        Self { bytes: vec![0; 0x10000], counter: 9, calls: 0 }
    }
}

impl Bus for Ram {
    fn read(&mut self, addr: u16) -> u8 {
        self.calls += 1;
        if addr == 0x00FD {
            return std::mem::take(&mut self.counter);
        }
        self.bytes[usize::from(addr)]
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.calls += 1;
        self.bytes[usize::from(addr)] = value;
    }
    fn idle(&mut self) {
        self.calls += 1;
    }
}

/// Runs one instruction at $0400, which changes nothing before it.
fn run(cpu: &mut Spc700, ram: &mut Ram, program: &[u8]) {
    ram.bytes[0x0400..0x0400 + program.len()].copy_from_slice(program);
    cpu.pc = 0x0400;
    cpu.cycle(ram);
    while !cpu.at_instruction_start() {
        cpu.cycle(ram);
    }
}

fn with(a: u8, x: u8, y: u8, psw: u8) -> Spc700 {
    Spc700 { a, x, y, psw, sp: 0xEF, ..Spc700::new(0x0400) }
}

#[test]
fn mul_takes_its_flags_from_the_high_byte_only() {
    let mut cpu = with(0x10, 0, 0x08, 0);
    run(&mut cpu, &mut Ram::new(), &[0xCF]);
    // 16 * 8 = $0080: the high byte is zero, and the low one's sign does not count.
    assert_eq!((cpu.y, cpu.a, cpu.psw), (0x00, 0x80, flag::Z));
}

#[test]
fn div_gives_the_quotient_and_remainder_when_the_quotient_has_at_most_nine_bits() {
    for x in 1..=255u8 {
        for dividend in (0..u32::from(x) * 512).step_by(7).filter(|&n| n < 0x10000) {
            let [a, y, ..] = dividend.to_le_bytes();
            let mut cpu = with(a, x, y, 0);
            run(&mut cpu, &mut Ram::new(), &[0x9E]);
            let (quotient, remainder) = (dividend / u32::from(x), dividend % u32::from(x));
            let overflow = cpu.psw & flag::V != 0;
            let got = u32::from(cpu.a) | u32::from(overflow) << 8;
            assert_eq!((got, u32::from(cpu.y)), (quotient, remainder), "{dividend} / {x}");
        }
    }
}

#[test]
fn div_by_zero_gives_the_complement_of_y_and_leaves_a_in_y() {
    let mut cpu = with(0xF6, 0, 0x3A, 0);
    run(&mut cpu, &mut Ram::new(), &[0x9E]);
    assert_eq!((cpu.a, cpu.y), (0xC5, 0xF6));
    assert_eq!(cpu.psw, flag::N | flag::V | flag::H);
}

#[test]
fn adding_and_subtracting_bcd_numbers_and_adjusting_gives_bcd_numbers() {
    let bcd = |n: u8| ((n / 10) << 4) | (n % 10);
    for left in 0..100 {
        for right in 0..100 {
            let mut ram = Ram::new();
            let mut cpu = with(bcd(left), 0, 0, 0);
            run(&mut cpu, &mut ram, &[0x88, bcd(right)]);
            run(&mut cpu, &mut ram, &[0xDF]);
            let sum = left + right;
            assert_eq!(cpu.a, bcd(sum % 100), "{left} + {right}");
            assert_eq!(cpu.psw & flag::C != 0, sum > 99, "{left} + {right}");

            let mut cpu = with(bcd(left), 0, 0, flag::C);
            run(&mut cpu, &mut ram, &[0xA8, bcd(right)]);
            run(&mut cpu, &mut ram, &[0xBE]);
            assert_eq!(cpu.a, bcd((100 + left - right) % 100), "{left} - {right}");
            assert_eq!(cpu.psw & flag::C != 0, left >= right, "{left} - {right}");
        }
    }
}

#[test]
fn addw_and_subw_do_not_use_carry_and_take_h_from_bit_11() {
    for carry in [0, flag::C] {
        let mut ram = Ram::new();
        ram.bytes[0x20..0x22].copy_from_slice(&[0x01, 0x00]);
        // $0FFF + 1 = $1000 carries from bit 11 to bit 12.
        let mut cpu = with(0xFF, 0, 0x0F, carry);
        run(&mut cpu, &mut ram, &[0x7A, 0x20]);
        assert_eq!((cpu.y, cpu.a, cpu.psw), (0x10, 0x00, flag::H));
        // $1000 - 1 = $0FFF borrows there, so H is clear. C is set, as nothing else borrows.
        cpu.psw = carry;
        run(&mut cpu, &mut ram, &[0x9A, 0x20]);
        assert_eq!((cpu.y, cpu.a, cpu.psw), (0x0F, 0xFF, flag::C));
        // $0001 - 1 = 0 sets Z, for the whole word.
        let mut cpu = with(0x01, 0, 0x00, carry);
        run(&mut cpu, &mut ram, &[0x9A, 0x20]);
        assert_eq!((cpu.y, cpu.a, cpu.psw), (0, 0, flag::Z | flag::C | flag::H));
        // $7FFF + 1 = $8000 sets V and N.
        let mut cpu = with(0xFF, 0, 0x7F, carry);
        run(&mut cpu, &mut ram, &[0x7A, 0x20]);
        assert_eq!((cpu.y, cpu.a, cpu.psw), (0x80, 0, flag::N | flag::V | flag::H));
    }
}

#[test]
fn bit_operations_have_13_bits_of_address_and_3_for_the_bit() {
    let mut ram = Ram::new();
    // $FFFF is bit 7 of $1FFF.
    run(&mut with(0, 0, 0, 0), &mut ram, &[0xEA, 0xFF, 0xFF]);
    assert_eq!((ram.bytes[0x1FFF], ram.bytes[0xFFFF]), (0x80, 0));
    let mut cpu = with(0, 0, 0, 0);
    run(&mut cpu, &mut ram, &[0xAA, 0xFF, 0xFF]);
    assert_eq!(cpu.psw, flag::C);
    // The carry goes back to bit 6, $DFFF.
    run(&mut cpu, &mut ram, &[0xCA, 0xFF, 0xDF]);
    assert_eq!(ram.bytes[0x1FFF], 0xC0);
    // AND1 C,/mem.bit with a set bit clears it.
    run(&mut cpu, &mut ram, &[0x6A, 0xFF, 0xDF]);
    assert_eq!(cpu.psw, 0);
}

#[test]
fn tset1_and_tclr1_take_their_flags_from_a_minus_memory_and_leave_carry() {
    for (opcode, result) in [(0x0E, 0x13), (0x4E, 0x02)] {
        let mut ram = Ram::new();
        ram.bytes[0x1234] = 0x12;
        let mut cpu = with(0x11, 0, 0, flag::C);
        run(&mut cpu, &mut ram, &[opcode, 0x34, 0x12]);
        // $11 - $12 is negative. A and memory have a bit in common, and Z is clear all the same.
        assert_eq!((ram.bytes[0x1234], cpu.psw), (result, flag::N | flag::C));
        ram.bytes[0x1234] = 0x11;
        run(&mut cpu, &mut ram, &[opcode, 0x34, 0x12]);
        assert_eq!(cpu.psw, flag::Z | flag::C);
    }
}

#[test]
fn the_direct_page_is_the_one_that_p_chooses_and_wraps_in_itself() {
    for (psw, page) in [(0, 0x000), (flag::P, 0x100)] {
        let mut ram = Ram::new();
        ram.bytes[page | 0x0F] = 0x5A;
        let mut cpu = with(0, 0x10, 0, psw);
        // $FF + X.
        run(&mut cpu, &mut ram, &[0xF4, 0xFF]);
        assert_eq!(cpu.a, 0x5A);
        // A word whose high byte is at the start of the page.
        ram.bytes[page | 0xFF] = 0x34;
        ram.bytes[page] = 0x12;
        run(&mut cpu, &mut ram, &[0xBA, 0xFF]);
        assert_eq!((cpu.y, cpu.a), (0x12, 0x34));
        // The same as a pointer, with [dp]+Y and [dp+X].
        ram.bytes[0x1234] = 0x77;
        cpu.y = 0;
        run(&mut cpu, &mut ram, &[0xF7, 0xFF]);
        assert_eq!(cpu.a, 0x77);
        cpu.a = 0;
        run(&mut cpu, &mut ram, &[0xE7, 0xEF]);
        assert_eq!(cpu.a, 0x77);
    }
}

#[test]
fn brk_writes_the_flags_before_it_changes_them_and_reti_gets_them_back() {
    let mut ram = Ram::new();
    ram.bytes[0xFFDE..0xFFE0].copy_from_slice(&[0x00, 0x20]);
    let mut cpu = with(0, 0, 0, flag::I | flag::P);
    run(&mut cpu, &mut ram, &[0x0F]);
    assert_eq!((cpu.pc, cpu.sp, cpu.psw), (0x2000, 0xEC, flag::B | flag::P));
    assert_eq!(ram.bytes[0x1ED..0x1F0], [flag::I | flag::P, 0x01, 0x04]);
    run(&mut cpu, &mut ram, &[0x7F]);
    assert_eq!((cpu.pc, cpu.sp, cpu.psw), (0x0401, 0xEF, flag::I | flag::P));
}

#[test]
fn calls_write_the_address_of_the_next_instruction() {
    for (program, target) in
        [(&[0x3F, 0x00, 0x30][..], 0x3000), (&[0x4F, 0x80], 0xFF80), (&[0x21], 0x5678)]
    {
        let mut ram = Ram::new();
        // TCALL 2 uses $FFDA.
        ram.bytes[0xFFDA..0xFFDC].copy_from_slice(&[0x78, 0x56]);
        let mut cpu = with(0, 0, 0, 0);
        run(&mut cpu, &mut ram, program);
        assert_eq!((cpu.pc, cpu.sp), (target, 0xED));
        run(&mut cpu, &mut ram, &[0x6F]);
        ram.bytes[0x0400] = 0;
        // RET goes to the byte after the call.
        assert_eq!((cpu.pc, cpu.sp), (0x0400 + program.len() as u16, 0xEF));
    }
}

#[test]
fn the_stack_wraps_in_its_page() {
    let mut ram = Ram::new();
    let mut cpu = with(0x42, 0, 0, 0);
    cpu.sp = 0x00;
    run(&mut cpu, &mut ram, &[0x2D]);
    assert_eq!((ram.bytes[0x0100], cpu.sp), (0x42, 0xFF));
    run(&mut cpu, &mut ram, &[0xCE]);
    assert_eq!((cpu.x, cpu.sp), (0x42, 0x00));
}

#[test]
fn only_stores_that_have_a_dummy_read_clear_a_counter() {
    // Each stores to $00FD. (X)+ and dp,dp have no dummy read (fullsnes, "Memory Store").
    let cases: [(&[u8], u8); 5] = [
        (&[0xC4, 0xFD], 0),
        (&[0x8F, 0x00, 0xFD], 0),
        (&[0xC6], 0),
        (&[0xAF], 9),
        (&[0xFA, 0x20, 0xFD], 9),
    ];
    for (program, left) in cases {
        let mut ram = Ram::new();
        run(&mut with(0, 0xFD, 0, 0), &mut ram, program);
        assert_eq!(ram.counter, left, "{program:02X?}");
    }
}

/// A state and memory with many different values, the same in every run.
fn varied(opcode: u8, seed: u32) -> (Spc700, Ram) {
    let mut value = seed.wrapping_mul(0x9E37_79B9) | 1;
    let mut next = || {
        value ^= value << 13;
        value ^= value >> 17;
        value ^= value << 5;
        (value >> 8) as u8
    };
    let mut ram = Ram::new();
    ram.bytes.fill_with(&mut next);
    ram.bytes[0x0400] = opcode;
    let mut cpu = with(next(), next(), next(), next());
    cpu.sp = next();
    (cpu, ram)
}

#[test]
fn a_copy_made_at_any_cycle_goes_on_and_gets_the_same_result() {
    for opcode in 0..=255u8 {
        for seed in 1..=4 {
            let (mut cpu, mut ram) = varied(opcode, u32::from(opcode) << 8 | seed);
            // At least two instructions, so that what is left of the first is there for the second.
            let cycles = 24;
            let mut states = Vec::new();
            for _ in 0..cycles {
                states.push((cpu.clone(), ram.clone()));
                cpu.cycle(&mut ram);
            }
            for (done, (mut copy, mut memory)) in states.iter().cloned().enumerate() {
                for (later, (expected, _)) in states.iter().enumerate().skip(done) {
                    // It is the same at each cycle on the way, and not only at the end.
                    assert_eq!(&copy, expected, "{opcode:02X}, {done}, {later}");
                    copy.cycle(&mut memory);
                    assert_eq!(memory.calls, later as u64 + 1, "{opcode:02X}: one call");
                }
                assert_eq!(copy, cpu, "{opcode:02X} from cycle {done}");
                assert!(memory == ram, "{opcode:02X} from cycle {done}: memory");
            }
        }
    }
}

#[test]
fn a_damaged_state_still_makes_one_call_in_each_cycle() {
    for opcode in 0..=255u8 {
        for stage in [Stage::Fetch, Stage::Address, Stage::Access] {
            for step in 0..=255u8 {
                let mut ram = Ram::new();
                let mut cpu = with(1, 2, 3, 0);
                (cpu.opcode, cpu.stage, cpu.step, cpu.operand) = (opcode, stage, step, 0xFF);
                cpu.cycle(&mut ram);
                cpu.cycle(&mut ram);
                assert_eq!(ram.calls, 2, "{opcode:02X} {stage:?} {step}");
            }
        }
    }
}
