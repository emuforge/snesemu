//! Each instruction with its flags, as Overload's table 2.4 has them. Values are worked out by hand.

mod common;

use common::{STOP, run};
use snes_cx4::tables::DATA_ROM;
use snes_cx4::{Cpu, Flags};

/// The flags whose letters are there.
fn flags(set: &str) -> Flags {
    let has = |letter| set.contains(letter);
    Flags { negative: has('N'), zero: has('Z'), carry: has('T'), overflow: has('V') }
}

/// Runs one instruction, with A, R1 and the flags as given, and compares A and the flags after it.
fn check(op: u16, a: u32, r1: u32, before: &str, result: u32, after: &str) {
    let rig = run(&[op], |rig| {
        rig.chip.cpu.a = a;
        rig.chip.cpu.r[1] = r1;
        rig.chip.cpu.flags = flags(before);
    });
    let cpu = &rig.chip.cpu;
    let name = format!("{op:04X} with A {a:06X} and R1 {r1:06X}");
    assert_eq!((cpu.a, cpu.flags), (result, flags(after)), "{name}: A is {:06X}", cpu.a);
    assert_eq!(rig.chip.unknown.count, 0, "{name}");
}

#[test]
fn add_sets_all_flags_and_shifts_the_accumulator_first() {
    check(0x8061, 1, 2, "NZTV", 3, "");
    check(0x8061, 0xFF_FFFF, 1, "", 0, "ZT");
    check(0x8061, 0x7F_FFFF, 1, "", 0x80_0000, "NV");
    check(0x8061, 0x80_0000, 0x80_0000, "", 0, "ZTV");
    check(0x8061, 0x80_0000, 0x7F_FFFF, "", 0xFF_FFFF, "N");
    check(0x84FF, 1, 0, "", 0x100, "");
    check(0x8561, 0x40_0001, 0, "", 0x80_0063, "N");
    check(0x8661, 0x12_3456, 0, "", 0x34_5661, "");
    check(0x8761, 0x12_3456, 0, "", 0x56_0061, "");
    // Only the 24 bits that are left after the shift count.
    check(0x8500, 0x80_0000, 0, "NTV", 0, "Z");
    // Bit 7 of a register's number is not used, and $70 is R0 again.
    check(0x8071, 1, 2, "", 3, "");
    check(0x80E1, 1, 2, "", 3, "");
}

#[test]
fn sub_sets_the_carry_if_nothing_was_borrowed() {
    check(0x9061, 5, 3, "NZV", 2, "T");
    check(0x9061, 3, 5, "T", 0xFF_FFFE, "N");
    check(0x9061, 3, 3, "", 0, "ZT");
    check(0x9061, 0x80_0000, 1, "", 0x7F_FFFF, "TV");
    check(0x9061, 0x7F_FFFF, 0xFF_FFFF, "", 0x80_0000, "NV");
    check(0x9505, 4, 0, "", 3, "T");
    check(0x9601, 0xFF_0001, 0, "", 0x0000FF, "T");
    check(0x9701, 1, 0, "", 0xFFFF, "T");
}

#[test]
fn subr_takes_the_accumulator_from_the_operand() {
    check(0x8861, 3, 5, "", 2, "T");
    check(0x8861, 5, 3, "T", 0xFF_FFFE, "N");
    check(0x8D05, 2, 0, "", 1, "T");
    check(0x8861, 1, 0x80_0000, "", 0x7F_FFFF, "TV");
}

#[test]
fn cmp_and_cmpr_only_set_the_flags() {
    check(0x5061, 5, 3, "", 5, "T");
    check(0x5061, 3, 5, "", 3, "N");
    check(0x5503, 1, 0, "", 1, "N");
    check(0x5501, 1, 0, "", 1, "T");
    check(0x5061, 0x80_0000, 1, "", 0x80_0000, "TV");
    check(0x4861, 5, 3, "", 5, "N");
    check(0x4861, 3, 5, "", 3, "T");
    check(0x4D02, 1, 0, "", 1, "ZT");
    check(0x4C00, 1, 0, "", 1, "N");
}

#[test]
fn logic_changes_only_n_and_z() {
    check(0xB061, 0xF0_F0F0, 0x80_00FF, "TV", 0x80_00F0, "NTV");
    check(0xB40F, 0xF0, 0, "N", 0, "Z");
    check(0xB8E1, 0x00_0001, 0x80_0000, "", 0x80_0001, "N");
    check(0xBD01, 2, 0, "ZTV", 5, "TV");
    check(0xA861, 0xFF_FFFF, 0x7F_FFFF, "", 0x80_0000, "N");
    check(0xAC01, 1, 0, "N", 0, "Z");
    // All bits of the operand are inverted, also those above a low byte.
    check(0xA061, 0x0F_0F0F, 0x0F_0F0F, "", 0xFF_FFFF, "N");
    check(0xA4FF, 0, 0, "", 0xFF_FF00, "N");
    check(0xA400, 0xFF_FFFF, 0, "NTV", 0, "ZTV");
}

#[test]
fn shifts_count_to_24_and_take_more_as_0() {
    check(0xC404, 0x80_0010, 0, "NTV", 0x08_0001, "TV");
    check(0xC418, 0xFF_FFFF, 0, "", 0, "Z");
    check(0xC419, 0x80_0000, 0, "", 0x80_0000, "N");
    check(0xC061, 0x80_0000, 0x24, "", 0x08_0000, "");
    check(0xCC04, 0x80_0010, 0, "", 0xF8_0001, "N");
    check(0xCC18, 0x80_0000, 0, "", 0xFF_FFFF, "N");
    check(0xCC1F, 0x40_0000, 0, "N", 0x40_0000, "");
    check(0xC861, 0x40_0000, 22, "", 1, "");
    check(0xD404, 0x12_345F, 0, "", 0xF1_2345, "N");
    check(0xD418, 0x12_3456, 0, "", 0x12_3456, "");
    check(0xD400, 0, 0, "N", 0, "Z");
    check(0xD061, 0x00_0001, 1, "", 0x80_0000, "N");
    check(0xDC04, 0xF1_2345, 0, "TV", 0x12_3450, "TV");
    check(0xDC18, 0xFF_FFFF, 0, "", 0, "Z");
    check(0xD861, 1, 23, "", 0x80_0000, "N");
}

#[test]
fn a_sign_can_be_extended_from_8_or_16_bits() {
    check(0x5900, 0x12_3480, 0, "TV", 0xFF_FF80, "NTV");
    check(0x5900, 0x12_3400, 0, "N", 0, "Z");
    check(0x5A00, 0x12_8001, 0, "", 0xFF_8001, "N");
    check(0x5A00, 0xFF_7FFF, 0, "N", 0x7FFF, "");
}

#[test]
fn a_product_has_48_bits_with_a_sign_and_sets_no_flag() {
    let cases: [(u16, u32, u32, i64); 6] = [
        (0x9861, 3, 5, 15),
        (0x9861, 0xFF_FFFF, 2, -2),
        (0x9861, 0x80_0000, 0x80_0000, 1 << 46),
        (0x9861, 0x7F_FFFF, 0x80_0000, -0x3FFF_FF80_0000),
        (0x9CFF, 0xFF_FFFE, 0, -510),
        (0x9FFF, 2, 0, 510),
    ];
    for (op, a, r1, product) in cases {
        let rig = run(&[op, 0x0000], |rig| {
            rig.chip.cpu.a = a;
            rig.chip.cpu.r[1] = r1;
            rig.chip.cpu.flags = flags("NV");
        });
        let cpu = &rig.chip.cpu;
        let expected = ((product >> 24) as u32 & 0xFF_FFFF, product as u32 & 0xFF_FFFF);
        assert_eq!((cpu.mach, cpu.macl), expected, "{op:04X} {a:06X} {r1:06X}");
        assert_eq!((cpu.a, cpu.flags), (a, flags("NV")));
    }
}

#[test]
fn a_and_r_can_be_moved_and_swapped_without_flags() {
    check(0x6061, 1, 0x80_0000, "ZT", 0x80_0000, "ZT");
    check(0x64FF, 1, 0, "Z", 0xFF, "Z");
    check(0xF001, 1, 2, "NT", 2, "NT");
    let rig = run(&[0xF0F1, 0xE072], |rig| {
        rig.chip.cpu.a = 0x12_3456;
        rig.chip.cpu.r[1] = 0x65_4321;
    });
    assert_eq!(rig.chip.cpu.r[1..3], [0x12_3456, 0x65_4321]);
}

/// A after moving a register to it, with A as 1 before.
fn value(number: u16, set_up: impl FnOnce(&mut Cpu)) -> u32 {
    run(&[0x6000 | number], |rig| {
        rig.chip.cpu.a = 1;
        set_up(&mut rig.chip.cpu);
    })
    .chip
    .cpu
    .a
}

#[test]
fn special_registers_and_constants_can_be_read_and_all_others_are_0() {
    assert_eq!(value(0x01, |cpu| cpu.mach = 0x12_3456), 0x12_3456);
    assert_eq!(value(0x02, |cpu| cpu.macl = 0x12_3456), 0x12_3456);
    assert_eq!(value(0x03, |cpu| cpu.mbr = 0x98), 0x98);
    assert_eq!(value(0x08, |cpu| cpu.romb = 0x12_3456), 0x12_3456);
    assert_eq!(value(0x0C, |cpu| cpu.ramb = 0x12_3456), 0x12_3456);
    assert_eq!(value(0x13, |cpu| cpu.mar = 0x12_3456), 0x12_3456);
    assert_eq!(value(0x1C, |cpu| cpu.dpr = 0xABC), 0xABC);
    assert_eq!(value(0x28, |cpu| cpu.p = 0x7ABC), 0x7ABC);
    // The instruction after this one.
    assert_eq!(value(0x20, |_| ()), 1);
    let constants = [
        0x000000, 0xFFFFFF, 0x00FF00, 0xFF0000, 0x00FFFF, 0xFFFF00, 0x800000, 0x7FFFFF, 0x008000,
        0x007FFF, 0xFF7FFF, 0xFFFF7F, 0x010000, 0xFEFFFF, 0x000100, 0x00FEFF,
    ];
    for (number, constant) in (0x50..).zip(constants) {
        assert_eq!(value(number, |_| ()), constant);
        assert_eq!(value(number | 0x80, |_| ()), constant);
    }
    let known = [0x01, 0x02, 0x03, 0x08, 0x0C, 0x13, 0x1C, 0x20, 0x28];
    for number in (0x00..0x50).filter(|number| !known.contains(number)) {
        assert_eq!(value(number, |_| ()), 0, "{number:02X}");
    }
}

#[test]
fn only_registers_that_can_be_written_change() {
    for number in 0..0x80u16 {
        let before = run(&[0x0000], |rig| rig.chip.cpu.a = 0xFE_DCBA).chip.cpu;
        let after = run(&[0xE000 | number], |rig| rig.chip.cpu.a = 0xFE_DCBA).chip.cpu;
        let mut expected = before;
        match number {
            0x03 => expected.mbr = 0xBA,
            0x0C => expected.ramb = 0xFE_DCBA,
            0x13 => expected.mar = 0xFE_DCBA,
            0x1C => expected.dpr = 0xCBA,
            0x28 => expected.p = 0x5CBA,
            0x60.. => expected.r[usize::from(number & 15)] = 0xFE_DCBA,
            // IP: see the next test.
            0x20 => continue,
            _ => {}
        }
        assert_eq!(after, expected, "{number:02X}");
    }
}

#[test]
fn writing_ip_jumps_in_the_same_page() {
    let rig = run(&[0x6403, 0xE020, 0x6501, STOP, 0x6502], |_| ());
    assert_eq!(rig.chip.cpu.mbr, 0);
}

#[test]
fn mbr_mar_and_p_can_be_loaded() {
    let cpu = run(&[0x6100 | 0x61, 0x6201, 0x6301], |rig| rig.chip.cpu.r[1] = 0xFE_DCBA).chip.cpu;
    assert_eq!((cpu.mbr, cpu.mar, cpu.p), (0xBA, 0xFE_DCBA, 0x5CBA));
    let cpu = run(&[0x65FF, 0x66FE, 0x67FD], |rig| rig.chip.cpu.p = 0x7000).chip.cpu;
    assert_eq!((cpu.mbr, cpu.mar, cpu.p), (0xFF, 0xFE, 0xFD));
    let cpu = run(&[0x7D81, 0x7C23], |_| ()).chip.cpu;
    assert_eq!(cpu.p, 0x0123);
    let cpu = run(&[0x7CFF], |rig| rig.chip.cpu.p = 0x1234).chip.cpu;
    assert_eq!(cpu.p, 0x12FF);
}

#[test]
fn mbr_moves_only_to_and_from_r() {
    for number in (0x00..0x60).filter(|number| !matches!(number, 0x2E | 0x2F)) {
        let set_up = |rig: &mut common::Rig| {
            rig.chip.cpu.mbr = 0x55;
            rig.chip.cpu.ramb = 0x12_3456;
        };
        let cpu = run(&[0x6100 | number], set_up).chip.cpu;
        assert_eq!(cpu.mbr, 0, "{number:02X}");
        let cpu = run(&[0xE100 | number], set_up).chip.cpu;
        assert_eq!((cpu.mbr, cpu.ramb, cpu.r), (0x55, 0x12_3456, [0; 16]), "{number:02X}");
    }
    let cpu = run(&[0xE161], |rig| {
        rig.chip.cpu.mbr = 0x55;
        rig.chip.cpu.r[1] = 0xFF_FFFF;
    })
    .chip
    .cpu;
    assert_eq!(cpu.r[1], 0x55);
}

#[test]
fn mar_counts_up_in_24_bits() {
    let cpu = run(&[0x4000, 0x4000], |rig| rig.chip.cpu.mar = 0xFF_FFFF).chip.cpu;
    assert_eq!(cpu.mar, 1);
}

#[test]
fn the_data_ram_is_used_one_byte_at_a_time() {
    let rig = run(&[0x6A00, 0x6910, 0x6C02, 0xE801, 0xED10, 0xEE11], |rig| {
        rig.chip.cpu.a = 0xFF_F123;
        rig.chip.cpu.dpr = 0x200;
        rig.chip.ram[0x123] = 0x45;
        rig.chip.ram[0x202] = 0x67;
    });
    assert_eq!(rig.chip.cpu.ramb, 0x45_4567);
    assert_eq!(rig.chip.ram[0x123], 0x67);
    assert_eq!(rig.chip.ram[0x210..0x212], [0x45, 0x45]);
}

#[test]
fn past_the_data_ram_reads_are_0_and_writes_are_lost() {
    let rig = run(&[0x6800, 0x6E00, 0xE900, 0xECFF], |rig| {
        rig.chip.cpu.a = 0xC00;
        rig.chip.cpu.dpr = 0xFFF;
        rig.chip.cpu.ramb = 0xFF_FFFF;
        rig.chip.ram.fill(0x77);
    });
    assert_eq!(rig.chip.cpu.ramb, 0x00_FF00);
    // $FFF + $FF has only its low 12 bits.
    assert_eq!(rig.chip.ram[0x0FE], 0);
    assert_eq!(rig.chip.ram.iter().filter(|&&byte| byte == 0x77).count(), 0xBFF);
}

#[test]
fn the_data_rom_is_read_by_the_accumulator_or_by_10_bits() {
    let romb = |op, a| run(&[op], |rig| rig.chip.cpu.a = a).chip.cpu.romb;
    assert_eq!(romb(0x7000, 0x201), DATA_ROM[0x201]);
    assert_eq!(romb(0x7300, 0xFF_FE01), DATA_ROM[0x201]);
    assert_eq!(romb(0x7612, 0), DATA_ROM[0x212]);
    assert_eq!(romb(0x77FF, 0), DATA_ROM[0x3FF]);
}

#[test]
fn clear_sets_four_registers_to_0_and_no_flag() {
    let cpu = run(&[0xF800], |rig| {
        let cpu = &mut rig.chip.cpu;
        (cpu.a, cpu.dpr, cpu.p, cpu.ramb) = (1, 2, 3, 4);
        (cpu.mar, cpu.romb, cpu.mbr, cpu.r[0]) = (5, 6, 7, 8);
        cpu.flags = flags("N");
    })
    .chip
    .cpu;
    assert_eq!((cpu.a, cpu.dpr, cpu.p, cpu.ramb), (0, 0, 0, 0));
    assert_eq!((cpu.mar, cpu.romb, cpu.mbr, cpu.r[0]), (5, 6, 7, 8));
    assert_eq!(cpu.flags, flags("N"));
}

#[test]
fn each_jump_and_call_has_its_condition() {
    let kinds = [(0x08, ""), (0x0C, "Z"), (0x10, "T"), (0x14, "N"), (0x18, "V")];
    for (high, flag) in kinds {
        for call in [0, 0x20] {
            for set in ["", "Z", "T", "N", "V", "ZTNV"] {
                let op = (high + call) << 8 | 3;
                let cpu = run(&[op, 0x6501, STOP, 0x6502], |rig| {
                    rig.chip.cpu.flags = flags(set);
                })
                .chip
                .cpu;
                let taken = flag.is_empty() || set.contains(flag);
                assert_eq!(cpu.mbr, if taken { 2 } else { 1 }, "{op:04X} with {set}");
                assert_eq!(cpu.depth, u8::from(taken && call != 0), "{op:04X} with {set}");
            }
        }
    }
}

#[test]
fn each_skip_has_its_flag_and_both_ways() {
    for (high, flag) in [(0x24, "V"), (0x25, "T"), (0x26, "Z"), (0x27, "N")] {
        for set in ["", flag] {
            for wanted in [0, 1] {
                let op = high << 8 | wanted;
                let cpu = run(&[op, 0x6501], |rig| rig.chip.cpu.flags = flags(set)).chip.cpu;
                let skipped = (wanted == 1) == (set == flag);
                assert_eq!(cpu.mbr, u8::from(!skipped), "{op:04X} with {set}");
            }
        }
    }
}

#[test]
fn unknown_instructions_do_nothing_and_are_counted() {
    let known = |high: u16| {
        matches!(high,
            0x00..=0x03 | 0x1C..=0x1F | 0x24..=0x27 | 0x3C..=0x43 | 0x48..=0x57 | 0x59 | 0x5A
            | 0x60..=0x6A | 0x6C..=0x6E | 0x70..=0x77 | 0x7C | 0x7D | 0x80..=0xE1
            | 0xE8..=0xEA | 0xEC..=0xEE | 0xF0..=0xF3 | 0xF8..)
            || matches!(high, 0x08..=0x1B | 0x28..=0x3B) && high & 1 == 0
    };
    let nothing = run(&[0x0000], |_| ()).chip;
    for high in (0..=0xFF).filter(|&high| !known(high)) {
        let chip = run(&[high << 8 | 0x61], |_| ()).chip;
        assert_eq!((chip.unknown.count, chip.unknown.last), (1, high << 8 | 0x61));
        assert_eq!((chip.cpu, chip.now), (nothing.cpu.clone(), nothing.now), "{high:02X}");
    }
    for high in (0..=0xFF).filter(|&high| known(high)) {
        let mut page = [STOP; 256];
        page[0] = high << 8;
        let mut rig = common::Rig::new();
        rig.page(0, &page);
        rig.load(0, 0);
        rig.start(0, 0);
        // $08xx and the like jump to themselves here, so it does not have to end.
        rig.wait(1000);
        assert_eq!(rig.chip.unknown.count, 0, "{high:02X}");
    }
}
