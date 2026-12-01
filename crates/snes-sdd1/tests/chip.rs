//! The registers, the map, and how a DMA gets its bytes.

mod common;

use common::{KINDS, Random, compress};
use forge_state::{StateIo, Stateful};
use snes_sdd1::{Place, Sdd1, mirror};

const ROM: usize = 0x60_0000;

/// A ROM in which each 32 KB can be told apart.
fn rom(size: usize) -> Vec<u8> {
    (0..size).map(|at| (at >> 15) as u8 ^ (at as u8).wrapping_mul(7)).collect()
}

/// Sets a channel up as the main processor does: control, address and count.
fn set_up(chip: &mut Sdd1, channel: u16, control: u8, source: u32, count: u16) {
    let at = 0x4300 | channel << 4;
    let [low, high, bank, _] = source.to_le_bytes();
    let [count_low, count_high] = count.to_le_bytes();
    for (register, value) in
        [(0, control), (1, 0x18), (2, low), (3, high), (4, bank), (5, count_low), (6, count_high)]
    {
        chip.watch(at | register, value);
    }
}

/// Lets channels decompress in the next DMA.
fn arm(chip: &mut Sdd1, channels: u8) {
    chip.write(0x00_4800, channels, &mut []);
    chip.write(0x00_4801, channels, &mut []);
}

fn armed(chip: &Sdd1) -> u8 {
    chip.read(0x00_4801, &[], &[]).unwrap()
}

/// Reads up to a number of bytes, or fewer if the chip stops to give them.
fn take(chip: &mut Sdd1, channel: usize, source: u32, count: usize, rom: &[u8]) -> Vec<u8> {
    (0..count).map_while(|_| chip.dma_read(channel, source, rom)).collect()
}

#[test]
fn a_dma_gets_the_decompressed_bytes_and_then_its_bit_is_cleared() {
    let mut random = Random(1);
    let mut rom = rom(ROM);
    for round in 0..200 {
        let kind = random.below(KINDS);
        let length = 1 + random.below(3000);
        let data = random.data(kind, length);
        let compressed = compress((round as u8) << 4, &data);
        let at = random.below(0x40_0000 - 0x2000);
        rom[at..at + compressed.len()].copy_from_slice(&compressed);
        let source = 0xC0_0000 + at as u32;
        let channel = round % 8;

        let mut chip = Sdd1::new();
        set_up(&mut chip, channel as u16, 0x09, source, length as u16);
        assert_eq!(chip.dma_read(channel, source, &rom), None, "it is off");
        arm(&mut chip, 1 << channel);
        assert_eq!(take(&mut chip, channel, source, 70_000, &rom), data);
        assert_eq!(armed(&chip), 0);
        assert_eq!(chip.read(0x00_4800, &rom, &[]), Some(1 << channel), "it stays");
    }
}

#[test]
fn a_count_of_0_is_65536_bytes() {
    let mut random = Random(2);
    let data = random.data(7, 0x1_0000);
    let mut rom = compress(0xB0, &data);
    rom.resize(0x10_0000, 0);
    let mut chip = Sdd1::new();
    set_up(&mut chip, 5, 0x08, 0xC0_0000, 0);
    arm(&mut chip, 0xFF);
    assert_eq!(take(&mut chip, 5, 0xC0_0000, 70_000, &rom), data);
    assert_eq!(armed(&chip), !(1 << 5));
}

#[test]
fn only_a_channel_that_is_set_up_for_it_decompresses() {
    let rom = rom(ROM);
    let source = 0xC1_2345;
    let ready = || {
        let mut chip = Sdd1::new();
        set_up(&mut chip, 3, 0x09, source, 100);
        arm(&mut chip, 0x08);
        chip
    };
    assert!(ready().dma_read(3, source, &rom).is_some());
    let refuses = |chip: &mut Sdd1, channel, address, why: &str| {
        let before = chip.clone();
        assert_eq!(chip.dma_read(channel, address, &rom), None, "{why}");
        assert_eq!(*chip, before, "nothing changes: {why}");
    };
    refuses(&mut ready(), 2, source, "another channel");
    refuses(&mut ready(), 3, source + 1, "another address");
    for (register, value) in [(0x4800, 0xF7), (0x4801, 0xF7)] {
        let mut chip = ready();
        chip.write(register, value, &mut []);
        refuses(&mut chip, 3, source, "one of its bits is 0");
    }
    for control in [0x00, 0x01, 0x10, 0x11, 0x89, 0x80] {
        let mut chip = ready();
        chip.watch(0x4330, control);
        refuses(&mut chip, 3, source, "its address moves, or it goes the other way");
    }
    for source in [0x7E_2000, 0x00_2000, 0x40_0000, 0x70_0000, 0x00_6000] {
        let mut chip = Sdd1::new();
        set_up(&mut chip, 3, 0x09, source, 100);
        arm(&mut chip, 0x08);
        refuses(&mut chip, 3, source, "there is no ROM");
    }
}

#[test]
fn anything_else_that_is_read_between_two_bytes_changes_nothing() {
    // HDMA reads its tables and data without asking for decompressed bytes. Another channel of a
    // DMA that is not for the chip asks, and gets nothing.
    let mut random = Random(3);
    let data = random.data(4, 2000);
    let mut rom = compress(0x80, &data);
    rom.resize(0x20_0000, 0x5A);
    let mut chip = Sdd1::new();
    set_up(&mut chip, 0, 0x09, 0xC0_0000, data.len() as u16);
    set_up(&mut chip, 1, 0x00, 0xC1_0000, 64);
    arm(&mut chip, 0x01);
    for want in &data {
        assert_eq!(chip.read(0xC0_0000, &rom, &[]), Some(rom[0]));
        assert_eq!(chip.read(0x80_8000, &rom, &[]), Some(rom[0]));
        assert_eq!(chip.dma_read(1, 0xC1_0000, &rom), None);
        assert_eq!(chip.dma_read(0, 0xC0_0000, &rom), Some(*want));
    }
}

#[test]
fn each_channel_has_its_own_run_in_one_dma() {
    let mut random = Random(4);
    let (first, second) = (random.data(4, 700), random.data(5, 901));
    let mut rom = compress(0x80, &first);
    let at = rom.len() as u32;
    rom.extend(compress(0xF0, &second));
    rom.resize(0x10_0000, 0);
    let mut chip = Sdd1::new();
    set_up(&mut chip, 2, 0x09, 0xC0_0000, 700);
    set_up(&mut chip, 6, 0x08, 0xC0_0000 + at, 901);
    arm(&mut chip, 0x44);
    assert_eq!(take(&mut chip, 2, 0xC0_0000, 9999, &rom), first);
    assert_eq!(armed(&chip), 0x40);
    assert_eq!(take(&mut chip, 6, 0xC0_0000 + at, 9999, &rom), second);
    assert_eq!(armed(&chip), 0);
}

#[test]
fn a_run_that_was_not_read_to_its_end_starts_again_after_a_write_to_its_registers() {
    let mut random = Random(5);
    let data = random.data(0, 500);
    let mut rom = compress(0x10, &data);
    rom.resize(0x10_0000, 0);
    for (register, value) in
        [(0x4800, 1), (0x4801, 1), (0x4300, 0x09), (0x4302, 0), (0x4304, 0xC0), (0x4306, 0x01)]
    {
        let mut chip = Sdd1::new();
        set_up(&mut chip, 0, 0x09, 0xC0_0000, 500);
        arm(&mut chip, 0x01);
        assert_eq!(take(&mut chip, 0, 0xC0_0000, 99, &rom), data[..99]);
        // Another channel's registers, and those that have nothing to do with it, change nothing.
        for other in [0x4301, 0x4307, 0x430A, 0x4312, 0x4375, 0x4380, 0x42FF] {
            chip.watch(other, 0x55);
        }
        assert_eq!(take(&mut chip, 0, 0xC0_0000, 1, &rom), data[99..100]);
        if register < 0x4400 {
            chip.watch(register, value);
        } else {
            chip.write(register.into(), value, &mut []);
        }
        assert_eq!(take(&mut chip, 0, 0xC0_0000, 50, &rom), data[..50], "{register:04X}");
    }
}

#[test]
fn a_run_goes_on_in_the_next_block_and_in_the_next_upper_half() {
    let mut random = Random(6);
    let data = random.data(0, 1000);
    let compressed = compress(0x90, &data);
    let split = 300;
    // Block 3 is at $D0 and block 1 at $E0. Banks $05 and $06 follow each other.
    for (source, first, second) in [
        (0xE0_0000 - split as u32, 0x40_0000 - split, 0x10_0000),
        (0x06_0000 - split as u32, 0x03_0000 - split, 0x03_0000),
    ] {
        let mut rom = rom(0x40_0000);
        rom[first..first + split].copy_from_slice(&compressed[..split]);
        rom[second..second + compressed.len() - split].copy_from_slice(&compressed[split..]);
        let mut chip = Sdd1::new();
        chip.write(0x4805, 3, &mut []);
        chip.write(0x4806, 1, &mut []);
        set_up(&mut chip, 0, 0x09, source, 1000);
        arm(&mut chip, 1);
        assert_eq!(take(&mut chip, 0, source, 1000, &rom), data);
    }
    // After $FF:$FFFF comes $C0:$0000.
    let mut rom = rom(0x40_0000);
    rom[0x3F_FFFF] = compressed[0];
    rom[..compressed.len() - 1].copy_from_slice(&compressed[1..]);
    let mut chip = Sdd1::new();
    set_up(&mut chip, 0, 0x09, 0xFF_FFFF, 1000);
    arm(&mut chip, 1);
    assert_eq!(take(&mut chip, 0, 0xFF_FFFF, 1000, &rom), data);
}

#[test]
fn the_map_is_what_near_measured() {
    let mut chip = Sdd1::new();
    let place = |chip: &Sdd1, address| chip.place(address);
    for bank in (0x00..0x40).chain(0x80..0xC0) {
        let at = |low: u32| bank << 16 | low;
        assert_eq!(place(&chip, at(0x6000)), Place::Ram(0));
        assert_eq!(place(&chip, at(0x7FFF)), Place::Ram(0x1FFF));
        assert_eq!(place(&chip, at(0x4800)), Place::Registers);
        assert_eq!(place(&chip, at(0x480F)), Place::Registers);
        for nothing in [0x2200, 0x47FF, 0x4810, 0x5FFF] {
            assert_eq!(place(&chip, at(nothing)), Place::Nothing);
        }
        let block = (bank as usize & 0x3F) * 0x8000;
        assert_eq!(place(&chip, at(0x8000)), Place::Rom(block));
        assert_eq!(place(&chip, at(0xFFFF)), Place::Rom(block + 0x7FFF));
    }
    for bank in 0x40..0x80 {
        let want = |low: usize| match bank {
            0x70..0x74 => Place::Ram((bank as usize - 0x70) << 16 | low),
            _ => Place::Nothing,
        };
        assert_eq!(place(&chip, bank << 16 | 0x1234), want(0x1234));
        assert_eq!(place(&chip, bank << 16 | 0xFFFF), want(0xFFFF));
    }
    assert_eq!(place(&chip, 0xD2_3456), Place::Rom(0x12_3456));

    // All bits can be written but bits 4-6.
    for (index, value) in [0x05, 0x83, 0x7F, 0xFF].into_iter().enumerate() {
        let register = 0x80_4804 + index as u32;
        chip.write(register, value, &mut []);
        assert_eq!(chip.read(register, &[], &[]), Some(value & 0x8F));
        let blocks = 0xC0_0000 + index as u32 * 0x10_0000;
        let want = usize::from(value & 0x0F) << 20 | 0xF_EDCB;
        assert_eq!(place(&chip, blocks | 0xF_EDCB), Place::Rom(want));
    }
    // Bit 7 of $4805 and $4807 is set now, and of $4804 and $4806 not.
    assert_eq!(place(&chip, 0x00_8000), Place::Rom(0));
    assert_eq!(place(&chip, 0x3F_8000), Place::Rom(0x1F * 0x8000));
    assert_eq!(place(&chip, 0xBF_8000), Place::Rom(0x1F * 0x8000));
    for (index, low, high) in [(0, 0x3F, 0x3F), (1, 0x1F, 0x3F), (2, 0x3F, 0x3F), (3, 0x3F, 0x1F)] {
        let mut chip = Sdd1::new();
        chip.write(0x4804 + index, 0x80, &mut []);
        assert_eq!(place(&chip, 0x3F_8000), Place::Rom(low * 0x8000));
        assert_eq!(place(&chip, 0xBF_8000), Place::Rom(high * 0x8000));
        assert_eq!(place(&chip, 0x1F_8000), Place::Rom(0x1F * 0x8000));
        assert_eq!(place(&chip, 0x9F_8000), Place::Rom(0x1F * 0x8000));
    }
}

#[test]
fn registers_that_cannot_be_read_are_the_rom_at_that_address() {
    let rom = rom(0x1_0000);
    let mut chip = Sdd1::new();
    for register in [0x4802, 0x4803].into_iter().chain(0x4808..0x4810) {
        chip.write(register, 0x99, &mut []);
        assert_eq!(chip.read(register, &rom, &[]), Some(rom[register as usize]));
    }
    assert_eq!(chip, Sdd1::new());
}

#[test]
fn the_ram_can_be_read_and_written_and_the_rom_only_read() {
    let mut chip = Sdd1::new();
    let rom = rom(0x8000);
    let mut ram = vec![0; 0x2000];
    chip.write(0x3F_6123, 0x42, &mut ram);
    assert_eq!(ram[0x123], 0x42);
    for address in [0x00_6123, 0xBF_6123, 0x70_0123, 0x73_E123] {
        assert_eq!(chip.read(address, &rom, &ram), Some(0x42));
    }
    chip.write(0xC0_0000, 0x42, &mut ram);
    assert_eq!(chip.read(0xC0_0000, &rom, &ram), Some(rom[0]));
    assert_eq!(chip.read(0x70_0000, &rom, &[]), None);
    assert_eq!(chip.read(0xC0_0000, &[], &ram), None);
    assert_eq!(chip.read(0x41_0000, &rom, &ram), None);
}

#[test]
fn memory_of_any_size_repeats() {
    assert_eq!(mirror(5, 0), None);
    assert_eq!(mirror(0xFF_FFFF, 1), Some(0));
    for size in [0x2000, 0x8000, 0x40_0000] {
        assert_eq!(mirror(size + 3, size), Some(3));
    }
    // 4 MB and 2 MB: blocks 6 and 7 are 4 and 5, and block 8 is 0.
    for (block, want) in [(0, 0), (3, 3), (4, 4), (5, 5), (6, 4), (7, 5), (8, 0), (15, 5)] {
        assert_eq!(mirror(block << 20 | 9, ROM), Some(want << 20 | 9), "block {block}");
    }
    let mut random = Random(8);
    for _ in 0..20_000 {
        let size = 1 + random.below(0x1000);
        let at = random.below(0x100_0000);
        let got = mirror(at, size).unwrap();
        assert!(got < size && (at >= size || got == at), "{at:X} in {size:X}");
    }
}

#[test]
fn nothing_stops_the_program_whatever_is_read_and_written() {
    let mut random = Random(9);
    for size in [0, 1, 3, 0x8001, 0x12_3456] {
        let (rom, mut ram) = (rom(size), vec![0; size.min(0x2001)]);
        let mut chip = Sdd1::new();
        for _ in 0..30_000 {
            let value = random.next() as u8;
            match random.below(5) {
                0 => chip.write(random.next() as u32, value, &mut ram),
                1 => chip.write(0x4800 | u32::from(value & 0xF), random.next() as u8, &mut ram),
                2 => chip.watch(0x4300 | u16::from(value & 0x7F), random.next() as u8),
                3 => {
                    let _ = chip.read(random.next() as u32, &rom, &ram);
                }
                _ => {
                    set_up(&mut chip, 1, 0x08, 0xC0_0000 | random.next() as u32 & 0x3F_FFFF, 9);
                    arm(&mut chip, 2);
                    let source = random.next() as u32;
                    let _ = chip.dma_read(random.below(99), source, &rom);
                }
            }
        }
    }
}

fn save(chip: &mut Sdd1) -> Vec<u8> {
    let mut io = StateIo::save();
    chip.state(&mut io);
    io.into_bytes()
}

#[test]
fn a_state_in_the_middle_of_a_run_goes_on_with_the_same_bytes() {
    let mut random = Random(10);
    for round in 0..64u8 {
        let data = random.data(7, 400);
        let mut rom = compress(round << 4, &data);
        rom.resize(0x1_0000, 0);
        let mut chip = Sdd1::new();
        set_up(&mut chip, 4, 0x09, 0xC0_0000, 400);
        arm(&mut chip, 0x10);
        let done = 1 + random.below(398);
        assert_eq!(take(&mut chip, 4, 0xC0_0000, done, &rom), data[..done]);
        let bytes = save(&mut chip);

        let mut loaded = Sdd1::new();
        arm(&mut loaded, 0xFF);
        let mut io = StateIo::load(bytes.clone());
        loaded.state(&mut io);
        assert_eq!(io.failed(), None);
        assert_eq!(loaded, chip);
        assert_eq!(save(&mut loaded), bytes);
        assert_eq!(take(&mut loaded, 4, 0xC0_0000, 999, &rom), data[done..]);
    }
}

#[test]
fn a_damaged_state_fails_or_can_still_be_run() {
    let mut random = Random(11);
    let rom = rom(0x8000);
    let mut chip = Sdd1::new();
    set_up(&mut chip, 0, 0x09, 0xC0_0000, 0);
    arm(&mut chip, 1);
    take(&mut chip, 0, 0xC0_0000, 77, &rom);
    let bytes = save(&mut chip);
    for _ in 0..3000 {
        let mut damaged = bytes.clone();
        for _ in 0..1 + random.below(4) {
            // After the section's tag, version and length.
            let at = 16 + random.below(bytes.len() - 16);
            damaged[at] = random.next() as u8;
        }
        let mut loaded = Sdd1::new();
        loaded.state(&mut StateIo::load(damaged));
        set_up(&mut loaded, 0, 0x09, 0xC0_0000, 0);
        for _ in 0..40 {
            let _ = loaded.dma_read(0, 0xC0_0000, &rom);
        }
    }
    for length in 0..bytes.len() {
        let mut io = StateIo::load(bytes[..length].to_vec());
        Sdd1::new().state(&mut io);
        assert!(io.failed().is_some());
    }
}

#[test]
fn the_layout_of_a_saved_state_is_the_recorded_one() {
    // If this changes, the section needs a new version, and the old one still has to be read.
    let mut io = StateIo::probe();
    Sdd1::new().state(&mut io);
    assert_eq!(io.shape_hash(), 15_235_029_661_321_651_554, "{}", io.shape());
}

#[test]
fn a_reset_keeps_only_what_is_known_of_the_dma_s_registers() {
    let rom = rom(0x8000);
    let mut chip = Sdd1::new();
    set_up(&mut chip, 7, 0x09, 0xC0_0000, 20);
    let mut want = chip.clone();
    chip.write(0x4806, 9, &mut []);
    arm(&mut chip, 0x80);
    chip.reset();
    assert_eq!(chip, want);
    arm(&mut chip, 0x80);
    arm(&mut want, 0x80);
    let bytes = take(&mut chip, 7, 0xC0_0000, 99, &rom);
    assert_eq!((bytes.len(), &bytes), (20, &take(&mut want, 7, 0xC0_0000, 99, &rom)));
}
