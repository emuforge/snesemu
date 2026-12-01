//! Each instruction and its flags, with values that were worked out by hand from fullsnes'
//! descriptions, and with prefixes.

mod common;

use common::{C, Cart, FLAGS, S, V, Z};
use snes_gsu::Model;

/// Registers that are set to these values, or have them afterwards.
type Registers<'a> = &'a [(u32, u16)];

/// Whether a branch is taken with these flags.
type Condition = fn(u16) -> bool;

/// Runs a program from the cache, with flags and registers as given. Afterwards, the
/// flags and those registers have to be right, and all others as they were before (but for R15).
fn check(name: &str, program: &[u8], before: u16, set: Registers, after: u16, expect: Registers) {
    let mut cart = Cart::cached(&[]);
    // SFR clears the cache when GO is 0, so it comes first.
    cart.write(0x3030, before as u8);
    let program: Vec<u8> = program.iter().copied().chain([0x00]).collect();
    cart.load_cache(&program);

    let mut values: Vec<u16> = (0..15).map(|n| (0x1111 * (n as u16 + 1)) ^ 0x0808).collect();
    values[15 - 1] = 0x8000; // R14
    for &(n, value) in set {
        values[n as usize] = value;
    }
    for (n, &value) in values.iter().enumerate() {
        cart.set(n as u32, value);
    }
    cart.go(0);

    for &(n, value) in expect {
        if n < 15 {
            values[n as usize] = value;
        } else {
            assert_eq!(cart.get(15), value, "{name}: R15");
        }
    }
    let found: Vec<u16> = (0..15).map(|n| cart.get(n)).collect();
    assert_eq!(found, values, "{name}: registers");
    assert_eq!(cart.flags(), after & FLAGS, "{name}: flags");
}

const ALT1: u8 = 0x3d;
const ALT2: u8 = 0x3e;
const ALT3: u8 = 0x3f;

#[test]
fn moves_and_numbers_go_into_registers() {
    let all = FLAGS;
    check("IBT", &[0xa3, 0x7f], all, &[], all, &[(3, 0x007f)]);
    check("IBT negative", &[0xa3, 0x80], 0, &[], 0, &[(3, 0xff80)]);
    check("IWT", &[0xf7, 0x34, 0x12], 0, &[], 0, &[(7, 0x1234)]);
    check("MOVE R5,R2", &[0x22, 0x15], all, &[(2, 0x8000)], all, &[(5, 0x8000)]);
    check("MOVES R5,R2", &[0x25, 0xb2], C, &[(2, 0x8080)], C | V | S, &[(5, 0x8080)]);
    check("MOVES 0", &[0x25, 0xb2], FLAGS, &[(2, 0)], C | Z, &[(5, 0)]);
    check("MOVES bit 7 only", &[0x25, 0xb2], 0, &[(2, 0x0080)], V, &[(5, 0x80)]);
}

#[test]
fn adding_sets_all_flags() {
    let set = |a, b| [(0, a), (1, b)];
    check("ADD", &[0x51], FLAGS, &set(1, 2), 0, &[(0, 3)]);
    check("ADD carry, zero", &[0x51], 0, &set(0xffff, 1), C | Z, &[(0, 0)]);
    check("ADD overflow", &[0x51], 0, &set(0x7fff, 1), V | S, &[(0, 0x8000)]);
    check("ADD both", &[0x51], 0, &set(0x8000, 0x8000), V | C | Z, &[(0, 0)]);
    check("ADD ignores carry", &[0x51], C, &set(1, 1), 0, &[(0, 2)]);
    check("ADD #15", &[ALT2, 0x5f], C, &set(1, 2), 0, &[(0, 16)]);
    check("ADC", &[ALT1, 0x51], C, &set(1, 2), 0, &[(0, 4)]);
    check("ADC no carry", &[ALT1, 0x51], 0, &set(1, 2), 0, &[(0, 3)]);
    check("ADC wraps", &[ALT1, 0x51], C, &set(0xffff, 0), C | Z, &[(0, 0)]);
    check("ADC overflow", &[ALT1, 0x51], C, &set(0x7fff, 0), V | S, &[(0, 0x8000)]);
    check("ADC #4", &[ALT3, 0x54], C, &set(0xfffa, 0), S, &[(0, 0xffff)]);
}

#[test]
fn subtracting_sets_carry_when_nothing_is_borrowed() {
    let set = |a, b| [(0, a), (1, b)];
    check("SUB", &[0x61], 0, &set(3, 2), C, &[(0, 1)]);
    check("SUB zero", &[0x61], 0, &set(3, 3), C | Z, &[(0, 0)]);
    check("SUB borrow", &[0x61], C, &set(2, 3), S, &[(0, 0xffff)]);
    check("SUB overflow", &[0x61], 0, &set(0x8000, 1), C | V, &[(0, 0x7fff)]);
    check("SUB other overflow", &[0x61], 0, &set(0x7fff, 0xffff), S | V, &[(0, 0x8000)]);
    check("SUB #5", &[ALT2, 0x65], 0, &set(3, 0), S, &[(0, 0xfffe)]);
    check("SBC borrow", &[ALT1, 0x61], 0, &set(3, 2), C | Z, &[(0, 0)]);
    check("SBC no borrow", &[ALT1, 0x61], C, &set(3, 2), C, &[(0, 1)]);
    check("CMP keeps R0", &[ALT3, 0x61], 0, &set(3, 3), C | Z, &[]);
    check("CMP ignores carry", &[ALT3, 0x61], 0, &set(4, 3), C, &[]);
}

#[test]
fn logic_sets_sign_and_zero_only() {
    let set = |a, b| [(0, a), (1, b)];
    let kept = C | V;
    check("AND", &[0x71], kept, &set(0xf0f0, 0x8fff), kept | S, &[(0, 0x80f0)]);
    check("AND zero", &[0x71], 0, &set(0xf0f0, 0x0f0f), Z, &[(0, 0)]);
    check("AND #15", &[ALT2, 0x7f], 0, &set(0x1234, 0), 0, &[(0, 4)]);
    check("BIC", &[ALT1, 0x71], 0, &set(0xffff, 0x00ff), S, &[(0, 0xff00)]);
    check("BIC #15", &[ALT3, 0x7f], 0, &set(0x123f, 0), 0, &[(0, 0x1230)]);
    check("OR", &[0xc1], kept, &set(0x8000, 1), kept | S, &[(0, 0x8001)]);
    check("OR #9", &[ALT2, 0xc9], 0, &set(0x0010, 0), 0, &[(0, 0x19)]);
    check("XOR", &[ALT1, 0xc1], 0, &set(0x55aa, 0x55aa), Z, &[(0, 0)]);
    check("XOR #15", &[ALT3, 0xcf], 0, &set(0xff0f, 0), S, &[(0, 0xff00)]);
    check("NOT", &[0x4f], kept, &[(0, 0xffff)], kept | Z, &[(0, 0)]);
    check("NOT", &[0x4f], 0, &[(0, 0x7fff)], S, &[(0, 0x8000)]);
}

#[test]
fn shifts_move_a_bit_through_carry() {
    check("LSR", &[0x03], S | V, &[(0, 0x8001)], C | V, &[(0, 0x4000)]);
    check("LSR zero", &[0x03], 0, &[(0, 1)], C | Z, &[(0, 0)]);
    check("ASR", &[0x96], V, &[(0, 0x8002)], S | V, &[(0, 0xc001)]);
    check("ASR of -1", &[0x96], 0, &[(0, 0xffff)], S | C, &[(0, 0xffff)]);
    check("DIV2 of -1", &[ALT1, 0x96], 0, &[(0, 0xffff)], Z | C, &[(0, 0)]);
    check("DIV2 of -3", &[ALT1, 0x96], 0, &[(0, 0xfffd)], S | C, &[(0, 0xfffe)]);
    check("ROL", &[0x04], C | V, &[(0, 0x4000)], S | V, &[(0, 0x8001)]);
    check("ROL out", &[0x04], 0, &[(0, 0x8000)], C | Z, &[(0, 0)]);
    check("ROR", &[0x97], C, &[(0, 0x0001)], S | C, &[(0, 0x8000)]);
    check("ROR out", &[0x97], 0, &[(0, 0x0002)], 0, &[(0, 1)]);
}

#[test]
fn counting_sets_sign_and_zero() {
    check("INC", &[0xd4], C | V, &[(4, 0x7fff)], C | V | S, &[(4, 0x8000)]);
    check("INC to 0", &[0xd4], 0, &[(4, 0xffff)], Z, &[(4, 0)]);
    check("DEC", &[0xe4], 0, &[(4, 1)], Z, &[(4, 0)]);
    check("DEC below 0", &[0xe4], 0, &[(4, 0)], S, &[(4, 0xffff)]);
}

#[test]
fn bytes_are_swapped_extended_and_merged() {
    let kept = C | V;
    check("SWAP", &[0x4d], kept, &[(0, 0x1280)], kept | S, &[(0, 0x8012)]);
    check("SEX", &[0x95], kept, &[(0, 0x1280)], kept | S, &[(0, 0xff80)]);
    check("SEX", &[0x95], 0, &[(0, 0xff7f)], 0, &[(0, 0x007f)]);
    check("LOB has bit 7 as its sign", &[0x9e], kept, &[(0, 0x1280)], kept | S, &[(0, 0x80)]);
    check("LOB", &[0x9e], 0, &[(0, 0x1200)], Z, &[(0, 0)]);
    check("HIB has bit 7 as its sign", &[0xc0], kept, &[(0, 0x8012)], kept | S, &[(0, 0x80)]);
    check("HIB", &[0xc0], 0, &[(0, 0x0012)], Z, &[(0, 0)]);

    // Each flag of MERGE tests fewer bits than the next: $8080, $C0C0, $E0E0, $F0F0.
    let merge = |r7, r8, after, result| {
        check("MERGE", &[0x70], FLAGS, &[(7, r7), (8, r8)], after, &[(0, result)]);
    };
    merge(0x0fff, 0x0fff, 0, 0x0f0f);
    merge(0x10ff, 0x00ff, Z, 0x1000);
    merge(0x0000, 0x2000, Z | C, 0x0020);
    merge(0x4012, 0x0034, Z | C | V, 0x4000);
    merge(0x0012, 0x8034, Z | C | V | S, 0x0080);
}

#[test]
fn multiplications_are_signed_or_not() {
    let set = |a, b| [(0, a), (1, b)];
    let kept = C | V;
    check("MULT", &[0x81], kept, &set(0xaa80, 0x5502), kept | S, &[(0, 0xff00)]);
    check("MULT of two negative", &[0x81], 0, &set(0xff, 0xff), 0, &[(0, 1)]);
    check("MULT zero", &[0x81], 0, &set(0x1200, 5), Z, &[(0, 0)]);
    check("MULT #15", &[ALT2, 0x8f], 0, &set(0xff, 0), S, &[(0, 0xfff1)]);
    check("UMULT", &[ALT1, 0x81], 0, &set(0xff, 0xff), S, &[(0, 0xfe01)]);
    check("UMULT #2", &[ALT3, 0x82], 0, &set(0x80, 0), 0, &[(0, 0x100)]);

    let set = |a, b| [(0, a), (6, b)];
    // -2 * $4000 = -$8000 = $FFFF8000
    check("FMULT", &[0x9f], V, &set(0xfffe, 0x4000), V | S | C, &[(0, 0xffff)]);
    // $4000 * $4000 = $10000000
    check("FMULT", &[0x9f], 0, &set(0x4000, 0x4000), 0, &[(0, 0x1000)]);
    check("FMULT zero", &[0x9f], 0, &set(0x100, 0x80), Z | C, &[(0, 0)]);
    check("FMULT leaves R4 as it is", &[0x14, 0x9f], 0, &set(0x4000, 0x4000), 0, &[]);
    // $1234 * $5678 = $06260060
    let expect = [(0, 0x0626), (4, 0x0060)];
    check("LMULT", &[ALT1, 0x9f], 0, &set(0x1234, 0x5678), 0, &expect);
    check("LMULT R4", &[0x14, ALT1, 0x9f], 0, &set(0x1234, 0x5678), 0, &[(4, 0x0626)]);
}

#[test]
fn loads_and_stores_use_the_ram() {
    #[rustfmt::skip]
    let mut cart = Cart::cached(&[
        0x32,                   // STW (R2)
        ALT1, 0x33,             // STB (R3)
        0x15, 0x42,             // TO R5, LDW (R2)
        0x16, ALT1, 0x42,       // TO R6, LDB (R2)
        ALT2, 0xf1, 0x00, 0x40, // SM ($4000),R1
        ALT2, 0xa1, 0xff,       // SMS ($1FE),R1
        ALT1, 0xa8, 0x08,       // LMS R8,($10)
        ALT1, 0xf7, 0x11, 0x00, // LM R7,($0011)
        0xb3, 0x90,             // FROM R3, SBK, to where LM was
        0x00,
    ]);
    cart.ram[0x10] = 0xcd;
    cart.ram[0x11] = 0xab;
    for (n, value) in [(0, 0x1234), (1, 0x9876), (2, 0x200), (3, 0x301)] {
        cart.set(n, value);
    }
    cart.go(0);
    assert_eq!(cart.ram_word(0x200), 0x1234);
    assert_eq!(cart.ram[0x300..0x303], [0, 0x34, 0]);
    assert_eq!((cart.get(5), cart.get(6)), (0x1234, 0x34));
    assert_eq!(cart.ram_word(0x4000), 0x9876);
    assert_eq!(cart.ram_word(0x1fe), 0x9876);
    assert_eq!(cart.get(8), 0xabcd);
    // Both are at an odd address, so the bytes are swapped.
    assert_eq!(cart.get(7), 0xcdab);
    assert_eq!(cart.ram[0x10..0x12], [0x03, 0x01]);
}

#[test]
fn ramb_chooses_the_bank_of_the_ram() {
    // IBT R0,#3, RAMB, STW (R2), IBT R0,#2, RAMB, STW (R2)
    let program = [0xa0, 0x03, ALT2, 0xdf, 0x32, 0xa0, 0x02, ALT2, 0xdf, 0x32, 0x00];
    let mut cart = Cart::cached(&program);
    cart.ram = vec![0; 0x2_0000];
    cart.set(2, 0x8000);
    cart.go(0);
    assert_eq!((cart.ram_word(0x1_8000), cart.ram_word(0x8000)), (3, 2));
    assert_eq!(cart.read(0x303c), Some(0));
}

#[test]
fn the_rom_is_read_through_r14() {
    #[rustfmt::skip]
    let mut cart = Cart::cached(&[
        0xfe, 0x00, 0x90,       // IWT R14,#$9000
        0x11, 0xef,             // TO R1, GETB
        0x22, ALT1, 0xef,       // WITH R2, GETBH
        0x23, ALT2, 0xef,       // WITH R3, GETBL
        0x14, ALT3, 0xef,       // TO R4, GETBS
        0xa0, 0x41,             // IBT R0,#$41
        ALT3, 0xdf,             // ROMB
        0x15, 0xef,             // TO R5, GETB: still from the old bank
        0xde,                   // INC R14
        0x16, 0xef,             // TO R6, GETB: from the new one
        0x00,
    ]);
    cart.rom[0x1000] = 0x9a;
    // $41:9001
    cart.rom[0x1_9001] = 0x5c;
    cart.set(2, 0x1234);
    cart.set(3, 0x1234);
    cart.go(0);
    let found: Vec<u16> = (1..=6).map(|n| cart.get(n)).collect();
    assert_eq!(found, [0x009a, 0x9a34, 0x129a, 0xff9a, 0x009a, 0x005c]);
    assert_eq!(cart.read(0x3036), Some(0x41));
}

#[test]
fn getbh_and_getbl_keep_the_other_byte_of_the_source_register() {
    #[rustfmt::skip]
    let mut cart = Cart::cached(&[
        0xfe, 0x00, 0x90,       // IWT R14,#$9000
        0xb2, 0x13, ALT1, 0xef, // FROM R2, TO R3, GETBH
        0xb2, 0x14, ALT2, 0xef, // FROM R2, TO R4, GETBL
        0x00,
    ]);
    cart.rom[0x1000] = 0x9a;
    cart.set(2, 0x1234);
    cart.set(3, 0x5678);
    cart.set(4, 0x5678);
    cart.go(0);
    assert_eq!([2, 3, 4].map(|n| cart.get(n)), [0x1234, 0x9a34, 0x129a]);
}

#[test]
fn every_way_to_change_r14_reads_the_rom() {
    #[rustfmt::skip]
    let ways: [&[u8]; 7] = [
        &[0xde],                            // INC R14
        &[0xe1, 0xee, 0xde, 0xde],          // DEC R14 and INC R14 twice
        &[0xfe, 0x01, 0x80],                // IWT R14,#$8001
        &[0x1e, 0xb0, 0x51],                // TO R14, FROM R0, ADD R1
        &[0x22, 0x1e],                      // MOVE R14,R2
        &[ALT1, 0xfe, 0x00, 0x00],          // LM R14,($0000)
        &[0xfe, 0x00, 0x00, 0x1e, 0x40],    // IWT R14,#0, TO R14, LDW (R0)
    ];
    for way in ways {
        let program = [way, &[0x17, 0xef, 0x00]].concat(); // TO R7, GETB
        let mut cart = Cart::cached(&program);
        cart.rom[0..2].copy_from_slice(&[0x55, 0x66]);
        cart.ram[0..2].copy_from_slice(&[0x01, 0x80]);
        for (n, value) in [(0, 0), (1, 0x8001), (2, 0x8001), (14, 0x8000)] {
            cart.set(n, value);
        }
        cart.go(0);
        assert_eq!(cart.get(7), 0x66, "{way:02x?}");
    }
}

#[test]
fn the_main_processor_can_set_r14_before_it_starts_the_gsu() {
    let mut cart = Cart::cached(&[0xef, 0x00]);
    cart.rom[0x2345] = 0x77;
    cart.set(14, 0xa345);
    cart.go(0);
    assert_eq!(cart.get(0), 0x77);
}

#[test]
fn color_and_getc_follow_por() {
    // POR, COLR before, and the byte that comes in. COLR shows in 256-colour pixels.
    let cases = [
        (0x00, 0x12, 0xab, 0xab),
        (0x04, 0x12, 0xab, 0xaa),
        (0x08, 0x12, 0xab, 0x1b),
        (0x0c, 0x12, 0xab, 0x1a),
    ];
    for (por, before, value, after) in cases {
        // COLOR with GETC too: once from R3, and once from the ROM.
        for from in [&[0xb3, 0x4e][..], &[0xdf]] {
            // IBT R0,#before, COLOR, IBT R0,#por+1, CMODE, the byte, PLOT, RPIX, STOP
            let start = [0xa0, before, 0x4e, 0xa0, por | 1, ALT1, 0x4e];
            let program = [&start, from, &[0x4c, 0xe1, ALT1, 0x4c, 0x00]].concat();
            let mut cart = Cart::cached(&program);
            cart.write(0x303a, common::BOTH | 3);
            cart.rom[0] = value;
            cart.set(1, 0);
            cart.set(3, value.into());
            cart.set(14, 0x8000);
            cart.go(0);
            assert_eq!(cart.get(0), after, "POR {por:02x}, {from:02x?}");
        }
    }
}

#[test]
fn prefixes_choose_registers() {
    let set = [(0, 1), (1, 2), (2, 4), (3, 8)];
    // Each is followed by ADD R3.
    check("none", &[0x53], 0, &set, 0, &[(0, 9)]);
    check("TO R4", &[0x14, 0x53], 0, &set, 0, &[(4, 9)]);
    check("FROM R2", &[0xb2, 0x53], 0, &set, 0, &[(0, 12)]);
    check("WITH R2", &[0x22, 0x53], 0, &set, 0, &[(2, 12)]);
    check("FROM R2, TO R4", &[0xb2, 0x14, 0x53], 0, &set, 0, &[(4, 12)]);
    check("TO R4, FROM R2", &[0x14, 0xb2, 0x53], 0, &set, 0, &[(4, 12)]);
    check("the last TO counts", &[0x14, 0x15, 0x53], 0, &set, 0, &[(5, 9)]);
    check("TO R4, ALT1, WITH R2", &[0x14, ALT1, 0x22, 0x53], 0, &set, 0, &[(2, 12)]);
}

#[test]
fn prefixes_last_for_one_instruction() {
    let set = [(0, 1), (2, 4), (3, 8)];
    check("after ADD", &[0x22, 0x53, 0x53], 0, &set, 0, &[(2, 12), (0, 9)]);
    check("NOP ends them", &[0x22, ALT2, 0x01, 0x53], 0, &set, 0, &[(0, 9)]);
    // MOVE ends WITH, so the second $14 is TO R4.
    check("MOVE", &[0x22, 0x14, 0x15, 0x53], 0, &set, 0, &[(4, 4), (5, 9)]);
    // As the B flag is kept by ALT1, this is MOVE R4,R2, and the ADD has no prefix.
    check("B is kept", &[0x22, ALT1, 0x14, 0x53], 0, &set, 0, &[(4, 4), (0, 9)]);
    // A LOOP that does not jump, and a JMP, end them as well.
    let mut end = set.to_vec();
    end.push((12, 1));
    check("LOOP", &[0x22, 0x3c, 0x53], 0, &end, 0, &[(12, 0), (0, 9)]);
}

#[test]
fn alt1_and_alt2_add_up_to_alt3() {
    // ALT1, ALT2, then $63 is CMP R3. It sets flags and keeps R0.
    check("ALT1 ALT2", &[ALT1, ALT2, 0x63], 0, &[(0, 8), (3, 8)], C | Z, &[]);
    check("ALT2 ALT1", &[ALT2, ALT1, 0x63], 0, &[(0, 8), (3, 8)], C | Z, &[]);
}

#[test]
fn alt_forms_that_do_not_exist_are_the_nearest_ones() {
    let set = [(0, 0xffff), (3, 0x8000), (6, 0x4000)];
    // ALT3 is ALT1 where only that exists, and otherwise nothing.
    check("ALT3 ASR is DIV2", &[ALT3, 0x96], 0, &set, Z | C, &[(0, 0)]);
    let expect = [(0, 0xffff), (4, 0xc000)];
    check("ALT3 FMULT is LMULT", &[ALT3, 0x9f], 0, &set, S | C, &expect);
    check("ALT2 ASR is ASR", &[ALT2, 0x96], 0, &set, S | C, &[(0, 0xffff)]);
    check("ALT1 NOT is NOT", &[ALT1, 0x4f], 0, &set, Z, &[(0, 0)]);
    check("ALT3 INC is INC", &[ALT3, 0xd3], 0, &set, S, &[(3, 0x8001)]);
    check("ALT2 FMULT is FMULT", &[ALT2, 0x9f], 0, &set, S | C, &[(0, 0xffff)]);

    // STB for ALT3, and STW for ALT2. Then LDB, and LMS.
    for (alt, word) in [(ALT1, 0x00fe), (ALT2, 0xfffe), (ALT3, 0x00fe)] {
        let mut cart = Cart::cached(&[alt, 0x33, 0x00]);
        cart.set(0, 0xfffe);
        cart.go(0);
        assert_eq!(cart.ram_word(0), word, "{alt:02x}");
    }
    for (program, value) in [(&[ALT3, 0x43][..], 0x34), (&[ALT3, 0xa0, 0x00], 0x1234)] {
        let mut cart = Cart::cached(&[program, &[0x00]].concat());
        cart.ram[..2].copy_from_slice(&[0x34, 0x12]);
        cart.go(0);
        assert_eq!(cart.get(0), value, "{program:02x?}");
    }
}

#[test]
fn branches_follow_the_flags_and_keep_prefixes() {
    // For each branch, the flags with which it jumps.
    let jumps: [(u8, Condition); 11] = [
        (0x05, |_| true),
        (0x06, |f| (f & S != 0) == (f & V != 0)),
        (0x07, |f| (f & S != 0) != (f & V != 0)),
        (0x08, |f| f & Z == 0),
        (0x09, |f| f & Z != 0),
        (0x0a, |f| f & S == 0),
        (0x0b, |f| f & S != 0),
        (0x0c, |f| f & C == 0),
        (0x0d, |f| f & C != 0),
        (0x0e, |f| f & V == 0),
        (0x0f, |f| f & V != 0),
    ];
    for (opcode, taken) in jumps {
        for bits in 0..16 {
            let flags = bits << 1;
            // WITH R1, the branch over two INC R2, and a delay slot that is TO R3 or, after
            // WITH, MOVE R3,R1.
            let program = [0x21, opcode, 0x03, 0x13, 0xd2, 0xd2];
            let count = if taken(flags) { 0 } else { 2 };
            let after = if count == 0 { flags } else { flags & (C | V) };
            let name = format!("{opcode:02x} with {flags:02x}");
            let set = [(1, 0x1234), (2, 0)];
            check(&name, &program, flags, &set, after, &[(3, 0x1234), (2, count)]);
        }
    }
}

#[test]
fn a_branch_can_go_back() {
    #[rustfmt::skip]
    let program = [
        0x05, 0x04,             // BRA to the second one
        0x01,
        0xd1,                   // INC R1
        0x00, 0x01,             // STOP
        0x01,
        0x05, 0xfa,             // BRA to INC R1
        0xd2,                   // INC R2 in the delay slot
    ];
    // STOP is at 4, so R15 ends at 6.
    check("back", &program, 0, &[(1, 5), (2, 7)], 0, &[(1, 6), (2, 8), (15, 6)]);
}

#[test]
fn operands_in_a_delay_slot_come_from_where_the_jump_goes() {
    // BRA over 3 bytes. In the delay slot is IWT R1, with its number after the jump.
    let program = [0x05, 0x04, 0xf1, 0xd2, 0xd2, 0xd2, 0x34, 0x12];
    check("IWT", &program, 0, &[], 0, &[(1, 0x1234)]);
}

#[test]
fn a_jump_in_a_delay_slot_runs_one_byte_at_the_first_target() {
    // JMP R8, JMP R9, so R8 has the second one's delay slot.
    #[rustfmt::skip]
    let program = [
        0x98, 0x99, 0x00, 0x00,
        0xd1, 0xd2, 0x00, 0x00,     // 4: INC R1 runs, and INC R2 does not.
        0xd3,                       // 8
    ];
    let set = [(1, 0), (2, 0), (3, 0), (8, 4), (9, 8)];
    check("JMP JMP", &program, 0, &set, 0, &[(1, 1), (3, 1)]);
}

#[test]
fn r15_is_the_address_of_the_next_byte() {
    // NOP, MOVE R1,R15 at 1 and 2, MOVE R2,R15, then TO R3, FROM R15 and ADD R15.
    let program = [0x01, 0x2f, 0x11, 0x2f, 0x12, 0x13, 0xbf, 0x5f];
    check("as a source", &program, 0, &[], 0, &[(1, 3), (2, 5), (3, 16)]);
    for n in 1..=4 {
        let program = [0x01, 0x90 + n];
        check("LINK", &program, FLAGS, &[], FLAGS, &[(11, 2 + u16::from(n))]);
    }
}

#[test]
fn every_way_to_change_r15_jumps_after_the_next_byte() {
    #[rustfmt::skip]
    let ways: [&[u8]; 7] = [
        &[0x98],                            // JMP R8
        &[0xff, 0x20, 0x00],                // IWT R15,#$0020
        &[0xaf, 0x20],                      // IBT R15,#$20
        &[0x28, 0x1f],                      // MOVE R15,R8
        &[0x1f, 0xb8, 0x57],                // TO R15, FROM R8, ADD R7
        &[ALT1, 0xff, 0x00, 0x00],          // LM R15,($0000)
        &[0x1f, 0x47],                      // TO R15, LDW (R7)
    ];
    for way in ways {
        // INC R1 in the delay slot, and then INC R2, which must not run.
        let mut program = [way, &[0xd1, 0xd2, 0x00]].concat();
        program.resize(0x20, 1);
        program.extend([0xd3, 0x00]);
        let mut cart = Cart::cached(&program);
        cart.ram[0] = 0x20;
        cart.set(8, 0x20);
        cart.go(0);
        assert_eq!([1, 2, 3].map(|n| cart.get(n)), [1, 0, 1], "{way:02x?}");
        assert_eq!(cart.get(15), 0x23);
    }
}

#[test]
fn loop_counts_r12_down_to_0_and_jumps_to_r13() {
    // IWT R12,#5, MOVE R13,R15, INC R1, LOOP, INC R2 in the delay slot
    let program = [0xfc, 0x05, 0x00, 0x2f, 0x1d, 0xd1, 0x3c, 0xd2];
    let set = [(1, 0), (2, 0)];
    check("LOOP", &program, C, &set, C, &[(1, 5), (2, 5), (12, 0), (13, 5)]);
}

#[test]
fn ljmp_changes_the_bank_after_the_delay_slot() {
    // IWT R0,#$8123, IBT R8,#2, ALT1, LJMP R8, INC R1
    let mut cart = Cart::with(&[0xf0, 0x23, 0x81, 0xa8, 0x02, ALT1, 0x98, 0xd1, 0xd2]);
    let there = 2 << 15 | 0x123;
    cart.rom[there..there + 2].copy_from_slice(&[0xd3, 0x00]);
    cart.go(0x8000);
    assert_eq!([1, 2, 3].map(|n| cart.get(n)), [1, 0, 1]);
    assert_eq!(cart.read(0x3034), Some(2));
    assert_eq!(cart.read_word(0x303e), 0x8120);
    assert_eq!(cart.get(15), 0x8126);
}

#[test]
fn stop_fetches_one_more_byte_and_asks_for_an_interrupt() {
    let mut cart = Cart::with(&[0x00, 0xd1]);
    cart.go(0x8000);
    assert!(cart.gsu.irq());
    assert_eq!((cart.get(15), cart.get(1)), (0x8002, 0));
    assert_eq!(cart.sfr() & (common::GO | common::IRQ), common::IRQ);
    assert!(!cart.gsu.irq(), "reading SFR clears it");
    assert_eq!(cart.sfr() & common::IRQ, 0);
}

#[test]
fn go_in_sfr_goes_on_after_stop() {
    let mut cart = Cart::with(&[0xd1, 0x00, 0xd2, 0xd3, 0x00]);
    cart.go(0x8000);
    cart.sfr();
    cart.write(0x3030, common::GO as u8);
    cart.finish();
    assert_eq!([1, 2, 3].map(|n| cart.get(n)), [1, 0, 1]);
}

#[test]
fn each_instruction_takes_its_cycles_from_the_cache() {
    // fullsnes' numbers, with prefixes, at 10.7 MHz. Where it has a range without
    // any wait, the second number is for the fast multiplier.
    #[rustfmt::skip]
    let cases: [(&[u8], u64, u64); 32] = [
        (&[0x01], 1, 1),                    // NOP
        (&[0x22, 0x11], 2, 2),              // MOVE
        (&[0x22, 0xb1], 2, 2),              // MOVES
        (&[0xa1, 0x01], 2, 2),              // IBT
        (&[0xf1, 0x01, 0x02], 3, 3),        // IWT
        (&[ALT1, 0x42], 6, 6),              // LDB
        (&[0x42], 7, 7),                    // LDW
        (&[ALT1, 0xf1, 0x10, 0x00], 11, 11),// LM
        (&[ALT1, 0xa1, 0x10], 10, 10),      // LMS
        (&[ALT1, 0x32], 2, 2),              // STB
        (&[0x32], 1, 1),                    // STW
        (&[ALT2, 0xf1, 0x10, 0x00], 4, 4),  // SM
        (&[ALT2, 0xa1, 0x10], 3, 3),        // SMS
        (&[0x90], 1, 1),                    // SBK
        (&[ALT2, 0xdf], 2, 2),              // RAMB
        (&[ALT3, 0xdf], 2, 2),              // ROMB
        (&[0x4e], 1, 1),                    // COLOR
        (&[ALT1, 0x4e], 2, 2),              // CMODE
        (&[0x51], 1, 1),                    // ADD
        (&[ALT3, 0x61], 2, 2),              // CMP
        (&[0x9f], 8, 4),                    // FMULT
        (&[ALT1, 0x9f], 9, 5),              // LMULT
        (&[0x82], 2, 1),                    // MULT
        (&[ALT2, 0x82], 3, 2),              // MULT #
        (&[ALT1, 0x82], 3, 2),              // UMULT
        (&[ALT3, 0x82], 3, 2),              // UMULT #
        (&[0x05, 0x01, 0x01], 3, 3),        // BRA, with its delay slot
        (&[0x3c], 1, 1),                    // LOOP
        (&[0x91], 1, 1),                    // LINK
        (&[0x98, 0x01], 2, 2),              // JMP to 2, with its delay slot
        (&[0x70], 1, 1),                    // MERGE
        (&[0x02], 1, 1),                    // CACHE where the cache is already
    ];
    for (program, slow, fast) in cases {
        for (config, cycles) in [(0x00, slow), (0x20, fast)] {
            let mut cart = Cart::cached(&[program, &[0x00]].concat());
            cart.write(0x3037, config);
            cart.set(8, 2);
            cart.set(12, 1);
            cart.set(2, 0x100);
            assert_eq!(cart.cycles(), cycles, "{program:02x?} with CFGR {config:02x}");
        }
    }
}

#[test]
fn mc1_has_no_fast_multiplier() {
    let mut cart = Cart::new(Model::Mario);
    cart.load_cache(&[0x9f, 0x00]);
    cart.write(0x3037, 0x20);
    assert_eq!(cart.cycles(), 8);
}
