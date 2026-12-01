//! What is where for both processors, the bitmap, and protection.

mod common;

use common::{Machine, Random};

/// A ROM whose bytes are all different from their neighbours, and differ for each 32 KB.
fn rom(size: usize) -> Vec<u8> {
    (0..size).map(|at| (at * 7 + (at >> 15) * 31 + (at >> 8) * 3) as u8).collect()
}

fn ram(size: usize) -> Vec<u8> {
    (0..size).map(|at| (at * 5 + (at >> 13) * 17 + (at >> 9) * 11) as u8).collect()
}

/// Where the documents say that an address is in a ROM of 8 MB: for each 1 MB of banks, the
/// register, and the block if its bit 7 is clear.
fn documented_rom(address: usize, blocks: [u8; 4]) -> Option<usize> {
    let (bank, offset) = (address >> 16, address & 0xFFFF);
    let register = |index: usize| usize::from(blocks[index] & 7);
    match bank {
        0xC0..=0xCF => Some((register(0) << 20) + (bank - 0xC0) * 0x1_0000 + offset),
        0xD0..=0xDF => Some((register(1) << 20) + (bank - 0xD0) * 0x1_0000 + offset),
        0xE0..=0xEF => Some((register(2) << 20) + (bank - 0xE0) * 0x1_0000 + offset),
        0xF0..=0xFF => Some((register(3) << 20) + (bank - 0xF0) * 0x1_0000 + offset),
        0x00..=0x3F | 0x80..=0xBF if offset >= 0x8000 => {
            let (index, first) = match bank {
                0x00..=0x1F => (0, 0x00),
                0x20..=0x3F => (1, 0x20),
                0x80..=0x9F => (2, 0x80),
                _ => (3, 0xA0),
            };
            let block = if blocks[index] & 0x80 != 0 { register(index) } else { index };
            Some((block << 20) + (bank - first) * 0x8000 + (offset - 0x8000))
        }
        _ => None,
    }
}

#[test]
fn both_processors_see_the_rom_in_all_banks_and_blocks() {
    let rom = rom(0x80_0000);
    let mut machine = Machine::bare(rom.clone(), vec![]);
    let mut random = Random(1);
    for round in 0..40 {
        let blocks = match round {
            0 => [0, 1, 2, 3], // As after a reset.
            1 => [0x87, 0x86, 0x85, 0x84],
            2 => [4, 5, 6, 7],
            _ => [(); 4].map(|()| random.byte()),
        };
        if round != 0 {
            for (register, &block) in (0x2220..).zip(&blocks) {
                machine.write(register, block);
            }
        }
        for bank in 0..0x100 {
            for start in [0, 0x1000, 0x7000, 0x8000, 0xE000, 0xFF00] {
                let address = bank << 16 | start | random.below(0x100) as u32;
                let at = documented_rom(address as usize, blocks);
                assert_eq!(machine.chip.rom_address(address, rom.len()), at, "{address:06x}");
                if let Some(at) = at {
                    assert_eq!(machine.read(address), rom[at], "{address:06x}");
                    if round < 3 || bank % 16 == 0 {
                        assert_eq!(machine.own_read(address), rom[at], "{address:06x}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_rest_of_the_banks_is_as_documented_for_each_side() {
    let mut machine = Machine::bare(rom(0x10_0000), ram(0x4_0000));
    machine.write(0x2224, 0x03);
    // The same window, for the SA-1. Then something in all of I-RAM.
    machine.own_write(0x2225, 0x05);
    machine.write(0x2229, 0xFF);
    let mut random = Random(2);
    let i_ram = random.bytes(0x800);
    for (address, &byte) in (0x3000..).zip(&i_ram) {
        machine.write(address, byte);
    }
    let ram = machine.ram.clone();
    for bank in 0..0xC0_u32 {
        for page in 0..0x100 {
            let (low, offset) = (page << 8 | 0x35, 0x35 + (page as usize) * 0x100);
            let address = bank << 16 | low;
            let is_low = matches!(bank, 0x00..=0x3F | 0x80..=0xBF);
            let (main, own) = match low {
                _ if matches!(bank, 0x40..=0x4F) => {
                    let byte = ram[(bank as usize & 3) << 16 | offset];
                    (Some(byte), byte)
                }
                _ if matches!(bank, 0x60..=0x6F) => {
                    // Four bits, and the odd address is the byte's upper half.
                    let dot = (bank as usize & 15) << 16 | offset;
                    (None, ram[(dot / 2) % 0x4_0000] >> 4)
                }
                _ if !is_low => (None, 0),
                0x0000..0x0800 => (None, i_ram[offset]),
                0x3000..0x3800 => (Some(i_ram[offset - 0x3000]), i_ram[offset - 0x3000]),
                0x6000..0x8000 => {
                    (Some(ram[0x6000 + offset - 0x6000]), ram[0xA000 + offset - 0x6000])
                }
                0x8000.. => continue,
                _ => (None, 0),
            };
            assert_eq!(machine.read_open(address), main, "{address:06x}");
            // The program and its result are in these two.
            let in_use = low & 0x7FF < 0x200;
            let is_i_ram = is_low && matches!(low, 0x0000..0x0800 | 0x3000..0x3800);
            let all = matches!(
                bank,
                0x00 | 0x3F | 0x40 | 0x44 | 0x4F | 0x50 | 0x60 | 0x67 | 0x6F | 0x70 | 0xBF
            );
            if (all || page % 64 == bank % 64) && !(is_i_ram && in_use) {
                assert_eq!(machine.own_read(address), own, "{address:06x}");
            }
        }
    }
}

#[test]
fn the_windows_reach_every_block_and_the_sa1s_also_the_bitmap() {
    let ram = ram(0x4_0000);
    let mut machine = Machine::bare(rom(0x8000), ram.clone());
    for value in 0..=255 {
        machine.write(0x2224, value);
        let at = usize::from(value & 0x1F) * 0x2000 + 0x123;
        assert_eq!(machine.read(0x3F_6123), ram[at]);
        machine.own_write(0x2225, value);
        let own = machine.own_read(0x80_6123);
        if value & 0x80 == 0 {
            assert_eq!(own, ram[at]);
        } else {
            let dot = usize::from(value & 0x7F) * 0x2000 + 0x123;
            assert_eq!(own, ram[dot / 2 % 0x4_0000] >> 4);
        }
    }
}

#[test]
fn the_bitmap_has_four_or_two_bits_with_the_lowest_first() {
    let mut random = Random(3);
    for (format, depth) in [(0x00, 4), (0x80, 2)] {
        let ram = random.bytes(0x4_0000);
        let mut machine = Machine::bare(rom(0x8000), ram);
        machine.own_write(0x2227, 0x80);
        machine.own_write(0x223F, format);
        // Also the same through its window, at block $7F: the last 8 KB.
        machine.own_write(0x2225, 0xFF);
        for round in 0..300 {
            let last = round % 3 == 0;
            let dot = random.below(if last { 0x2000 } else { 0x10_0000 }) as u32;
            let (address, dot) = match last {
                true => (0x6000 + dot, 0xF_E000 + dot),
                false => (0x60_0000 + dot, dot),
            };
            let (at, shift) = ((dot * depth / 8) as usize % 0x4_0000, dot * depth % 8);
            let mask = ((1 << depth) - 1) as u8;
            let before = machine.ram.clone();
            assert_eq!(machine.own_read(address), before[at] >> shift & mask);
            let value = random.byte();
            machine.own_write(address, value);
            let mut after = before;
            after[at] = after[at] & !(mask << shift) | (value & mask) << shift;
            assert!(machine.ram == after, "{address:06x}");
        }
    }
}

#[test]
fn both_sides_registers_and_the_protected_area_decide_about_bw_ram() {
    for size in [0x00, 0x03, 0x05, 0xF8, 0x0A, 0xFF] {
        let area = 0x100_u32 << (size & 15);
        for (sbwe, cbwe) in [0x00, 0x7F, 0x80].map(|s| [(s, 0x00), (s, 0x7F), (s, 0x80)]).concat() {
            for own in [false, true] {
                let mut machine = Machine::bare(rom(0x8000), vec![0x11; 0x4_0000]);
                machine.write(0x2228, size);
                machine.write(0x2226, sbwe);
                machine.own_write(0x2227, cbwe);
                for at in [0, 0xFF, area - 1, area, area + 1, 0x3_FFFF] {
                    if at >= 0x4_0000 {
                        continue;
                    }
                    // Another bank for each, as they repeat.
                    let address = (0x40_0000 + at) | (at & 3) << 18;
                    machine.ram[at as usize] = 0x11;
                    if own {
                        machine.own_write(address, 0x22);
                    } else {
                        machine.write(address, 0x22);
                    }
                    let allowed = (sbwe | cbwe) & 0x80 != 0 || at >= area;
                    let expected = if allowed { 0x22 } else { 0x11 };
                    assert_eq!(
                        machine.ram[at as usize], expected,
                        "{at:05x} {area:x} {own} {sbwe:02x} {cbwe:02x}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_window_and_the_bitmap_are_protected_like_the_rest_of_bw_ram() {
    let mut machine = Machine::bare(rom(0x8000), vec![0; 0x4_0000]);
    // 8 KB are protected. The window has the first 8 KB, and then the next.
    machine.write(0x2228, 0x05);
    for (block, expected) in [(0, 0), (1, 0x77)] {
        machine.write(0x2224, block);
        machine.write(0x6000, 0x77);
        assert_eq!(machine.ram[usize::from(block) * 0x2000], expected);
        machine.own_write(0x2225, block);
        machine.own_write(0x6001, 0x77);
        assert_eq!(machine.ram[usize::from(block) * 0x2000 + 1], expected);
    }
    for (dot, expected) in [(0x3FFF, 0x00), (0x4001, 0x70)] {
        machine.ram.fill(0);
        machine.own_write(0x60_0000 + dot, 0x77);
        assert_eq!(machine.ram[dot as usize / 2], expected);
    }
}

#[test]
fn bw_ram_is_only_protected_while_both_processors_have_their_writes_off() {
    for (main, own) in [(0x00, 0x00), (0x80, 0x00), (0x00, 0x80), (0x80, 0x80)] {
        let mut machine = Machine::bare(rom(0x8000), vec![0; 0x4_0000]);
        machine.write(0x2228, 0x05);
        machine.write(0x2226, main);
        machine.own_write(0x2227, own);
        machine.write(0x40_0000, 0x77);
        machine.own_write(0x40_0001, 0x77);
        let expected = if main | own != 0 { 0x77 } else { 0 };
        assert_eq!(machine.ram[..2], [expected; 2], "{main:02X} {own:02X}");
        // After the protected part, it can always be written.
        machine.write(0x40_2000, 0x66);
        machine.own_write(0x40_2001, 0x66);
        assert_eq!(machine.ram[0x2000..0x2002], [0x66; 2]);
    }
}

#[test]
fn each_256_bytes_of_i_ram_have_their_own_bit_on_each_side() {
    let mut random = Random(4);
    for _ in 0..20 {
        let (main, own) = (random.byte(), random.byte());
        let mut machine = Machine::bare(rom(0x8000), vec![]);
        for part in 0..8_u32 {
            // The program itself is in $3100.
            if part != 1 {
                machine.write(0x2229, 0xFF);
                machine.write(0x3042 + part * 0x100, 0);
                machine.write(0x2229, main);
                machine.write(0x3042 + part * 0x100, 0x55);
                let expected = if main >> part & 1 != 0 { 0x55 } else { 0 };
                assert_eq!(machine.read(0x3042 + part * 0x100), expected);
                machine.own_write(0x222A, own);
                // At both of its places.
                for start in [0x0043, 0x3044] {
                    machine.own_write(start + part * 0x100, 0x66);
                    let expected = if own >> part & 1 != 0 { 0x66 } else { 0 };
                    let seen = 0x3000 | start & 0xFF | part << 8;
                    assert_eq!(machine.read(seen), expected);
                }
            }
        }
    }
}

#[test]
fn roms_and_rams_of_any_size_can_be_used() {
    for rom_size in [0, 1, 3, 0x7FFF, 0x8001, 0x18_0000, 0x2F_FFFF, 0x90_0000] {
        for ram_size in [0, 1, 0x7FF, 0x2000, 0x1_8001, 0x4_0000, 0x5_0000] {
            let mut machine = Machine::bare(rom(rom_size), ram(ram_size));
            machine.write(0x2226, 0x80);
            for bank in (0..0x100).step_by(5) {
                for low in [0, 0x7FFF, 0x8000, 0xFFFF] {
                    let address = bank << 16 | low;
                    let area = documented_rom(address as usize, [0, 1, 2, 3]).is_some();
                    let seen = machine.read_open(address);
                    let at = machine.chip.rom_address(address, rom_size);
                    assert_eq!(at.is_some(), area && rom_size != 0);
                    if area {
                        assert_eq!(seen, at.map(|at| machine.rom[at]));
                    }
                    machine.write(address, 0xAB);
                    if matches!(bank, 0x40..0x50) && ram_size != 0 {
                        assert_eq!(machine.read(address), 0xAB);
                    }
                    machine.own_read(address);
                }
            }
        }
    }
}
