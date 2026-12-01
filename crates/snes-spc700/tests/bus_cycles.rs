//! What each opcode does on the bus, from Kris Bleakley's table (see the crate's documentation)
//! and not from SingleStepTests' data. It needs no download.
//!
//! A cycle is `kind` and `place`. The places are worked out by hand from the values in
//! [`start`]. "IO" cycles in the table are idle cycles here.

use snes_spc700::{Bus, Spc700};

#[derive(Clone)]
struct Recorder {
    ram: Vec<u8>,
    calls: Vec<(char, u16)>,
}

impl Bus for Recorder {
    fn read(&mut self, addr: u16) -> u8 {
        self.calls.push(('R', addr));
        self.ram[usize::from(addr)]
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.calls.push(('W', addr));
        self.ram[usize::from(addr)] = value;
    }
    fn idle(&mut self) {
        self.calls.push(('-', 0));
    }
}

/// The instruction is `opcode $20 $13` at $0400. X is 5, Y is 7 and SP is $EF. `[$20]` is
/// $3040, and so is `[$25]`. All flags are clear, so the direct page is 0.
fn start(opcode: u8) -> (Spc700, Recorder) {
    let mut cpu = Spc700::new(0x0400);
    (cpu.a, cpu.x, cpu.y, cpu.sp) = (0x11, 0x05, 0x07, 0xEF);
    let mut ram = vec![0; 0x10000];
    ram[0x0400..0x0403].copy_from_slice(&[opcode, 0x20, 0x13]);
    for pointer in [0x20, 0x25] {
        ram[pointer..pointer + 2].copy_from_slice(&[0x40, 0x30]);
    }
    (cpu, Recorder { ram, calls: Vec::new() })
}

/// The cycles after the opcode's, as text: "R0401" reads $0401, and "-" is idle.
fn cycles(opcode: u8) -> String {
    let (mut cpu, mut bus) = start(opcode);
    cpu.cycle(&mut bus);
    assert_eq!(bus.calls, [('R', 0x0400)], "{opcode:02X}");
    bus.calls.clear();
    for count in 1.. {
        assert!(count < 13, "{opcode:02X} does not end");
        cpu.cycle(&mut bus);
        assert_eq!(bus.calls.len(), count, "{opcode:02X}: one call in each cycle");
        if cpu.at_instruction_start() {
            break;
        }
    }
    let text = |&(kind, addr): &(char, u16)| match kind {
        '-' => "-".to_string(),
        _ => format!("{kind}{addr:04X}"),
    };
    bus.calls.iter().map(text).collect::<Vec<_>>().join(" ")
}

#[test]
fn each_opcode_has_the_cycles_of_bleakleys_table() {
    // Rows of the six ALU operations, with the byte that is added for each.
    let alu = |base: u8| (0..6).map(move |row| row * 0x20 + base);
    let mut rows: Vec<(Vec<u8>, &str)> = Vec::new();
    let mut add = |opcodes: &[u8], cycles| rows.push((opcodes.to_vec(), cycles));

    // 1 to 4, absolute.
    let list: Vec<u8> = alu(0x05).chain([0xE5, 0xE9, 0xEC, 0x1E, 0x5E]).collect();
    add(&list, "R0401 R0402 R1320");
    add(&[0xC5, 0xC9, 0xCC], "R0401 R0402 R1320 W1320");
    add(&alu(0x0C).collect::<Vec<_>>(), "R0401 R0402 R1320 W1320");
    add(&[0x3F], "R0401 R0402 - W01EF W01EE - -");
    add(&[0x5F], "R0401 R0402");
    add(&[0x0E, 0x4E], "R0401 R0402 R1320 R1320 W1320");
    add(&[0x1F], "R0401 R0402 - R1325 R1326");
    let list: Vec<u8> = alu(0x15).chain([0xF5]).collect();
    add(&list, "R0401 R0402 - R1325");
    add(&[0xD5], "R0401 R0402 - R1325 W1325");
    let list: Vec<u8> = alu(0x16).chain([0xF6]).collect();
    add(&list, "R0401 R0402 - R1327");
    add(&[0xD6], "R0401 R0402 - R1327 W1327");
    // 5 and 17, accumulator and implied.
    let list: Vec<u8> = alu(0x1C)
        .chain([0x1D, 0x3D, 0xDC, 0xFC, 0x5D, 0x7D, 0x9D, 0xBD, 0xDD, 0xFD])
        .chain([0x00, 0x20, 0x40, 0x60, 0x80, 0xE0])
        .collect();
    add(&list, "R0401");
    add(&[0xA0, 0xC0, 0xED, 0xBE, 0xDF], "R0401 -");
    add(&[0x9F], "R0401 - - -");
    add(&[0xCF], "R0401 - - - - - - -");
    add(&[0x9E], "R0401 - - - - - - - - - -");
    // 6, direct.
    let list: Vec<u8> = alu(0x04).chain([0xE4, 0xF8, 0xEB, 0x3E, 0x7E]).collect();
    add(&list, "R0401 R0020");
    add(&[0xC4, 0xCB, 0xD8], "R0401 R0020 W0020");
    let bits = (0..8).flat_map(|bit| [bit * 0x20 + 0x02, bit * 0x20 + 0x12]);
    add(&alu(0x0B).chain(bits).collect::<Vec<_>>(), "R0401 R0020 W0020");
    add(&[0x5A], "R0401 R0020 R0021");
    add(&[0x7A, 0x9A, 0xBA], "R0401 R0020 - R0021");
    add(&[0xDA], "R0401 R0020 W0020 W0021");
    add(&[0x1A, 0x3A], "R0401 R0020 W0020 R0021 W0021");
    // 7 and 8, two operands.
    add(&[0x09, 0x29, 0x49, 0x89, 0xA9], "R0401 R0020 R0402 R0013 W0013");
    add(&[0x69], "R0401 R0020 R0402 R0013 -");
    add(&[0xFA], "R0401 R0020 R0402 W0013");
    add(&[0x18, 0x38, 0x58, 0x98, 0xB8, 0x8F], "R0401 R0402 R0013 W0013");
    add(&[0x78], "R0401 R0402 R0013 -");
    // 9 and 10, through a pointer.
    let list: Vec<u8> = alu(0x07).chain([0xE7]).collect();
    add(&list, "R0401 - R0025 R0026 R3040");
    add(&[0xC7], "R0401 - R0025 R0026 R3040 W3040");
    let list: Vec<u8> = alu(0x17).chain([0xF7]).collect();
    add(&list, "R0401 R0020 R0021 - R3047");
    add(&[0xD7], "R0401 R0020 R0021 - R3047 W3047");
    // 11 and 12c, a branch after a byte. [$20] is $40, so only bit 6 is set. [$25] is the same.
    let taken = |bit: u8| if bit == 6 { 0x03 } else { 0x13 };
    let list: Vec<u8> = (0..8).map(|bit| bit * 0x20 + taken(bit)).chain([0x2E]).collect();
    add(&list, "R0401 R0020 - R0402 - -");
    let list: Vec<u8> = (0..8).map(|bit| bit * 0x20 + (0x16 - taken(bit))).collect();
    add(&list, "R0401 R0020 - R0402");
    add(&[0x6E], "R0401 R0020 W0020 R0402 - -");
    add(&[0xDE], "R0401 - R0025 - R0402 - -");
    // 12 and 13, direct with an index.
    let list: Vec<u8> = alu(0x14).chain([0xF4, 0xFB]).collect();
    add(&list, "R0401 - R0025");
    add(&[0xD4, 0xDB], "R0401 - R0025 W0025");
    add(&alu(0x1B).collect::<Vec<_>>(), "R0401 - R0025 W0025");
    add(&[0xF9], "R0401 - R0027");
    add(&[0xD9], "R0401 - R0027 W0027");
    // 14 and 15, (X) and (Y).
    let list: Vec<u8> = alu(0x06).chain([0xE6]).collect();
    add(&list, "R0401 R0005");
    add(&[0xC6], "R0401 R0005 W0005");
    add(&[0xAF], "R0401 - W0005");
    add(&[0xBF], "R0401 R0005 -");
    add(&[0x19, 0x39, 0x59, 0x99, 0xB9], "R0401 R0007 R0005 W0005");
    add(&[0x79], "R0401 R0007 R0005 -");
    // 16, immediate.
    let list: Vec<u8> = alu(0x08).chain([0xE8, 0xCD, 0x8D, 0xC8, 0xAD]).collect();
    add(&list, "R0401");
    // 18, a bit. $1320 is bit 0 of $1320.
    add(&[0x4A, 0x6A, 0xAA], "R0401 R0402 R1320");
    add(&[0x0A, 0x2A, 0x8A], "R0401 R0402 R1320 -");
    add(&[0xEA], "R0401 R0402 R1320 W1320");
    add(&[0xCA], "R0401 R0402 R1320 - W1320");
    // 19, branches. All flags are clear.
    add(&[0x2F, 0x10, 0x50, 0x90, 0xD0], "R0401 - -");
    add(&[0x30, 0x70, 0xB0, 0xF0], "R0401");
    add(&[0xFE], "R0401 - R0401 - -");
    // 20, the stack.
    add(&[0x0F], "R0401 W01EF W01EE W01ED - RFFDE RFFDF");
    add(&[0x7F], "R0401 - R01F0 R01F1 R01F2");
    add(&[0x0D, 0x2D, 0x4D, 0x6D], "R0401 W01EF -");
    add(&[0x8E, 0xAE, 0xCE, 0xEE], "R0401 - R01F0");
    add(&[0x4F], "R0401 - W01EF W01EE -");
    add(&[0x6F], "R0401 - R01F0 R01F1");

    let mut rest: Vec<u8> = (0..=255).collect();
    for (opcodes, expected) in &rows {
        for &opcode in opcodes {
            assert_eq!(cycles(opcode), *expected, "opcode {opcode:02X}");
            let at = rest.iter().position(|&other| other == opcode);
            rest.remove(at.unwrap_or_else(|| panic!("{opcode:02X} is there twice")));
        }
    }
    for n in 0..16 {
        let vector = 0xFFDE - 2 * u16::from(n);
        let expected = format!("R0401 - W01EF W01EE - R{vector:04X} R{:04X}", vector + 1);
        let opcode = n << 4 | 1;
        assert_eq!(cycles(opcode), expected, "opcode {opcode:02X}");
        rest.retain(|&other| other != opcode);
    }
    // The table does not have SLEEP and STOP.
    assert_eq!(rest, [0xEF, 0xFF]);
}

#[test]
fn sleep_and_stop_read_and_wait_in_turn_until_a_reset() {
    for opcode in [0xEF, 0xFF] {
        let (mut cpu, mut bus) = start(opcode);
        cpu.cycle(&mut bus);
        // More than 256 pairs, so that the count of steps goes round more than once.
        for _ in 0..600 {
            bus.calls.clear();
            cpu.cycle(&mut bus);
            cpu.cycle(&mut bus);
            assert_eq!(bus.calls, [('R', 0x0401), ('-', 0)]);
            assert!(cpu.is_halted() && !cpu.at_instruction_start());
        }
        cpu.psw = 0xFF;
        cpu.reset(0x1234);
        assert!(cpu.at_instruction_start() && !cpu.is_halted());
        assert_eq!((cpu.pc, cpu.psw), (0x1234, 0xCB));
    }
}
