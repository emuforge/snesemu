//! Time, the cache, the stack, the cartridge, DMA, and what the main processor sees.

mod common;

use common::{BASE, Rig, STOP};
use snes_cx4::{Cx4, Rate, Work, status};

const NOP: u16 = 0x0000;
const READ_ROM: u16 = 0x612E;
const READ_RAM: u16 = 0x612F;
const WRITE_RAM: u16 = 0xE12F;
const NEXT: u16 = 0x4000;
const WAIT: u16 = 0x1C00;

/// The cycles that a page of instructions takes, with the stop and from the start to the end.
fn cycles(words: &[u16], waitstates: u8) -> u64 {
    let mut rig = Rig::new();
    rig.page(0, words);
    rig.load(0, 0);
    rig.write(0x7F50, waitstates << 4 | waitstates);
    // So that nothing is still under way from loading.
    rig.wait(100);
    rig.start(0, 0);
    rig.finish()
}

/// A group of instructions as often as it fits in a page, and then a stop.
fn filled(group: &[u16]) -> Vec<u16> {
    let mut words: Vec<u16> =
        group.iter().copied().cycle().take(255 / group.len() * group.len()).collect();
    words.push(STOP);
    words
}

#[test]
fn programs_take_as_long_as_ikari_01_measured() {
    // ikari_01's notes, "scribble / internal notes from testing": microseconds with one digit.
    // The stop is in his times. How far they may be off is our own choice.
    let measured = |group: &[u16], waitstates, time: f64| {
        let cycles = cycles(&filled(group), waitstates);
        let ours = cycles as f64 / 20.0;
        assert!((ours - time).abs() <= 0.21, "{group:04X?}, {waitstates}: {ours} and not {time}");
    };
    measured(&[NOP], 4, 12.8);
    measured(&[0xE060], 4, 12.8);
    measured(&[READ_ROM, WAIT], 4, 32.0);
    measured(&[READ_ROM, WAIT], 2, 19.2);
    measured(&[READ_ROM, WAIT], 1, 12.8);
    measured(&[READ_ROM, WAIT], 0, 12.8);
    measured(&[READ_ROM, NEXT, WAIT], 4, 21.4);
    measured(&[WRITE_RAM, NEXT, WAIT], 4, 21.4);
    // 255 jumps, each to the next instruction.
    let mut jumps: Vec<u16> = (1..=255).map(|to| 0x0800 | to).collect();
    jumps.push(STOP);
    let ours = cycles(&jumps, 4) as f64 / 20.0;
    assert!((ours - 38.4).abs() <= 0.11, "{ours}");
}

#[test]
fn jumps_returns_and_skips_take_as_long_as_ikari_01_says() {
    assert_eq!(cycles(&[STOP], 4), 1);
    // Not taken, and taken.
    assert_eq!(cycles(&[0x0C01, STOP], 4), 1 + 1);
    assert_eq!(cycles(&[0x0801, STOP], 4), 3 + 1);
    // A call and a return.
    assert_eq!(cycles(&[0x2802, STOP, 0x3C00], 4), 3 + 3 + 1);
    // All flags are clear: not skipped, and skipped.
    assert_eq!(cycles(&[0x2501, NOP, STOP], 4), 1 + 1 + 1);
    assert_eq!(cycles(&[0x2500, 0x0800, STOP], 4), 1 + 1 + 1);
}

#[test]
fn a_page_takes_a_byte_at_a_time_with_the_waitstates_of_its_memory() {
    for (value, rom, ram) in [(0x00, 1, 1), (0x44, 5, 5), (0x73, 8, 4), (0x07, 1, 8)] {
        for (base, each) in [(BASE, rom), (0x70_0000, ram)] {
            let mut rig = Rig::new();
            rig.write(0x7F50, value);
            rig.set_long(0x7F49, base);
            rig.write(0x7F48, 0);
            assert_eq!(rig.finish(), 512 * each, "{value:02X} at {base:06X}");
        }
    }
}

#[test]
fn dma_takes_one_access_for_each_byte_and_two_on_the_same_bus() {
    for (from, to, each) in [
        (BASE, 0x6000, 8),
        (0x70_0000, 0x6000, 3),
        (0x6000, 0x70_0000, 3),
        (BASE, 0x70_0000, 8 + 3),
    ] {
        let mut rig = Rig::new();
        rig.write(0x7F50, 0x72);
        rig.dma(from, to, 100);
        assert_eq!(rig.finish(), 100 * each, "{from:06X} to {to:06X}");
    }
}

#[test]
fn a_read_arrives_after_its_waitstates_and_uses_the_address_it_began_with() {
    // It takes 5 cycles. A gets MBR in each of the next ones.
    let mut words = vec![READ_ROM, NEXT];
    for register in 0x61..0x67 {
        words.extend([0x6003, 0xE000 | register]);
    }
    words.push(STOP);
    let mut rig = Rig::new();
    rig.page(0, &words);
    rig.load(0, 0);
    rig.chip.cpu.mbr = 0x55;
    rig.chip.cpu.mar = 0x81_9234;
    rig.start(0, 0);
    rig.finish();
    let byte = u32::from(rig.rom[0x9234]);
    assert_ne!(byte, 0x55);
    // MBR is read in cycles 2, 4, 6 and so on.
    assert_eq!(rig.chip.cpu.r[1..5], [0x55, 0x55, byte, byte]);
    assert_eq!(rig.chip.cpu.mar, 0x81_9235);
}

#[test]
fn the_program_reads_and_writes_the_cartridges_ram() {
    let mut rig = Rig::new();
    rig.page(0, &[READ_RAM, NEXT, WAIT, WRITE_RAM, NEXT, WAIT, STOP]);
    rig.load(0, 0);
    rig.ram[0x1234] = 0x99;
    rig.chip.cpu.mar = 0x70_1234;
    rig.start(0, 0);
    rig.finish();
    assert_eq!((rig.ram[0x1235], rig.chip.cpu.mar), (0x99, 0x70_1236));
}

#[test]
fn an_access_without_a_wait_waits_for_the_one_before_it() {
    let mut rig = Rig::new();
    rig.page(0, &[READ_RAM, NEXT, WRITE_RAM, STOP]);
    rig.load(0, 0);
    rig.ram[0x10] = 0x99;
    rig.chip.cpu.mar = 0x70_0010;
    rig.start(0, 0);
    rig.finish();
    // The access is done after the program has stopped.
    assert_eq!(rig.ram[0x11], 0x99);
}

#[test]
fn what_is_not_the_cartridge_reads_0_for_the_program() {
    for address in [0x00_6000, 0x00_7F50, 0x40_8000, 0x70_8000, 0x7E_0000, 0xC0_8000, 0xFF_FFFF] {
        for op in [READ_ROM, READ_RAM] {
            let mut rig = Rig::new();
            rig.page(0, &[op, WAIT, WRITE_RAM, WAIT, STOP]);
            rig.load(0, 0);
            rig.chip.ram.fill(0x77);
            rig.chip.cpu.mbr = 0x55;
            rig.chip.cpu.mar = address;
            rig.start(0, 0);
            rig.finish();
            assert_eq!(rig.chip.cpu.mbr, 0, "{address:06X}");
            assert!(rig.ram.iter().all(|&byte| byte == 0), "{address:06X}");
        }
    }
}

#[test]
fn calls_nest_8_deep_and_more_overwrite_the_first() {
    for depth in 1..=12u8 {
        let mut words = vec![NOP; 64];
        for at in 0..depth {
            // Calls at 0, 2, 4 and so on, each to the next one. Returning to 1, 3, 5 and so on adds 1.
            words[usize::from(at) * 2] = 0x2800 | (u16::from(at) * 2 + 2);
        }
        words[usize::from(depth) * 2] = 0x3C00;
        for at in 0..depth {
            words[usize::from(at) * 2 + 1] = 0x0820;
        }
        // Each return adds 1 to A, and goes back until the program is done.
        words[0x20] = 0x8401;
        words[0x21] = 0x5400 | u16::from(depth.min(8));
        words[0x22] = 0x2601;
        words[0x23] = 0x3C00;
        words[0x24] = STOP;
        let mut rig = Rig::new();
        rig.page(0, &words);
        rig.load(0, 0);
        rig.chip.cpu.a = 0;
        rig.start(0, 0);
        rig.finish();
        assert_eq!(rig.chip.cpu.a, depth.min(8).into(), "{depth}");
        // Only 8 returns can be told apart. The last call's entry is where it was pushed.
        assert_eq!(rig.chip.cpu.depth, (depth - depth.min(8)) & 7, "{depth}");
        let last = rig.chip.cpu.stack[usize::from((depth - 1) & 7)];
        assert_eq!(last, u32::from(depth) * 2 - 1, "{depth}");
    }
}

#[test]
fn an_entry_of_the_stack_has_the_page_and_the_next_instruction() {
    let mut rig = Rig::new();
    rig.page(0x21, &[NOP, 0x2805, NOP, NOP, NOP, STOP]);
    rig.load(0, 0x21);
    rig.start(0x21, 0);
    rig.finish();
    assert_eq!((rig.chip.cpu.stack[0], rig.chip.cpu.depth), (0x2102, 1));
}

/// A program that calls page 1, which calls page 2, and what each page does after that.
fn three_pages() -> Rig {
    let mut rig = Rig::new();
    rig.page(0, &[0x7C01, 0x2A00, 0x8401, STOP]);
    rig.page(1, &[0x7C02, 0x2A00, 0x8410, 0x3C00]);
    rig.page(2, &[0x8440, 0x3C00]);
    rig.chip.cpu.p = 0;
    rig.chip.cpu.a = 0;
    rig
}

fn pages(chip: &Cx4) -> [Option<u32>; 2] {
    chip.cache.map(|half| half.from.map(|from| (from - BASE) / 0x200))
}

const LOAD: u64 = 512 * 5;

#[test]
fn a_page_is_loaded_into_the_other_half_unless_one_has_it() {
    let mut rig = three_pages();
    rig.load(0, 0);
    rig.start(0, 0);
    // Page 1 goes to half 1, page 2 to half 0, page 1 is still there, and page 0 goes to half 0.
    let instructions = (1 + 3) + (1 + 3) + (1 + 3) + (1 + 3) + (1 + 1);
    assert_eq!(rig.finish(), 3 * LOAD + instructions);
    assert_eq!(rig.chip.cpu.a, 0x51);
    assert_eq!((pages(&rig.chip), rig.chip.cpu.half), ([Some(0), Some(1)], 0));
}

#[test]
fn a_page_that_a_half_has_is_not_loaded_again() {
    let mut rig = three_pages();
    rig.page(1, &[0x8410, 0x3C00]);
    rig.load(0, 0);
    rig.load(1, 1);
    rig.start(0, 0);
    assert_eq!(rig.finish(), 1 + 3 + 1 + 3 + 1 + 1);
    assert_eq!((rig.chip.cpu.a, pages(&rig.chip)), (0x11, [Some(0), Some(1)]));
}

#[test]
fn with_one_half_locked_the_program_loads_over_its_own_page() {
    let mut rig = three_pages();
    rig.page(9, &[STOP]);
    rig.load(1, 9);
    rig.write(0x7F4C, 0x02);
    rig.load(0, 0);
    rig.start(0, 0);
    // Pages 1 and 2, and both again after the returns.
    let instructions = (1 + 3) + (1 + 3) + (1 + 3) + (1 + 3) + (1 + 1);
    assert_eq!(rig.finish(), 4 * LOAD + instructions);
    assert_eq!(rig.chip.cpu.a, 0x51);
    assert_eq!((pages(&rig.chip), rig.chip.cpu.half), ([Some(0), Some(9)], 0));
}

#[test]
fn with_both_halves_locked_only_their_pages_run() {
    let mut rig = three_pages();
    rig.load(0, 0);
    rig.load(1, 1);
    rig.write(0x7F4C, 0x03);
    rig.start(0, 0);
    assert_eq!(rig.finish(), (1 + 3) + (1 + 3), "it stops instead of going to page 2");
    assert_eq!((rig.chip.cpu.a, pages(&rig.chip)), (0, [Some(0), Some(1)]));
    // A page that is in neither half does not start, and the interrupt says so.
    rig.write(0x7F51, 0);
    rig.start(2, 0);
    assert!(rig.chip.is_quiet() && rig.chip.irq());
    // $7F48 can still load.
    rig.load(1, 2);
    assert_eq!(pages(&rig.chip), [Some(0), Some(2)]);
    rig.start(2, 0);
    assert!(!rig.chip.is_quiet());
}

#[test]
fn a_start_loads_its_page_if_no_half_has_it() {
    for (locks, half) in [(0, 0), (1, 1), (2, 0)] {
        let mut rig = Rig::new();
        rig.page(5, &[NOP, STOP]);
        rig.write(0x7F4C, locks);
        rig.start(5, 1);
        assert_eq!(rig.status() & 0xC0, status::BUSY | status::CARTRIDGE);
        assert_eq!(rig.finish(), LOAD + 1);
        assert_eq!(rig.chip.cache[half].from, Some(BASE + 5 * 0x200), "{locks}");
        assert_eq!(rig.chip.cache[1 - half].from, None, "{locks}");
    }
}

#[test]
fn half_0_goes_on_in_half_1_with_the_page_in_p_and_half_1_stops_at_its_end() {
    let mut rig = Rig::new();
    rig.page(0, &[0x7D00, 0x7C07]);
    rig.page(7, &[0x8401]);
    rig.chip.cpu.a = 0;
    rig.load(0, 0);
    rig.start(0, 0);
    assert_eq!(rig.finish(), 256 + LOAD + 256);
    assert_eq!((rig.chip.cpu.a, pages(&rig.chip)), (1, [Some(0), Some(7)]));
    // It is there now.
    rig.start(0, 0);
    assert_eq!(rig.finish(), 512);
    // If half 1 is locked with another page, the program stops.
    rig.page(0, &[0x7C08]);
    rig.load(0, 0);
    rig.write(0x7F4C, 0x02);
    rig.start(0, 0);
    assert_eq!(rig.finish(), 256);
}

#[test]
fn a_skip_at_the_end_of_half_0_skips_the_first_instruction_of_half_1() {
    for (at, a) in [(0xFD, 3), (0xFE, 3), (0xFF, 2)] {
        let mut words = vec![NOP; 256];
        words[0] = 0x7D00;
        words[1] = 0x7C01;
        words[at] = 0x2500;
        if at < 0xFF {
            words[at + 1] = STOP;
        }
        let mut rig = Rig::new();
        rig.page(0, &words);
        rig.page(1, &[0x8401, 0x8402, STOP]);
        rig.chip.cpu.a = 0;
        rig.load(0, 0);
        rig.start(0, 0);
        rig.finish();
        assert_eq!(rig.chip.cpu.a, a, "{at:02X}");
    }
}

#[test]
fn a_call_at_the_end_of_a_page_returns_to_its_start() {
    let mut words = vec![NOP; 256];
    words[0] = 0x2601;
    words[1] = 0x08FF;
    words[2] = STOP;
    words[0x80] = 0xB400;
    words[0x81] = 0x3C00;
    words[0xFF] = 0x2880;
    let mut rig = Rig::new();
    rig.page(0, &words);
    rig.load(0, 0);
    rig.start(0, 0);
    assert_eq!(rig.finish(), 1 + 3 + 3 + 1 + 3 + 2 + 1);
}

#[test]
fn loading_always_reads_again_and_a_stopped_load_leaves_no_page() {
    let mut rig = Rig::new();
    rig.set_long(0x7F49, 0x70_0000);
    rig.load(0, 0);
    assert_eq!(rig.chip.cache[0].words[0], 0);
    rig.ram[..2].copy_from_slice(&[0x34, 0x12]);
    rig.load(0, 0);
    assert_eq!((rig.chip.cache[0].words[0], rig.chip.cache[0].from), (0x1234, Some(0x70_0000)));
    rig.write(0x7F48, 0);
    rig.wait(100);
    rig.write(0x7F53, 0);
    assert_eq!((rig.status(), rig.chip.cache[0].from), (0, None));
}

#[test]
fn pages_count_from_the_base_and_wrap_in_24_bits() {
    let mut rig = Rig::new();
    rig.set_long(0x7F49, 0x02_8100);
    rig.load(1, 0x22);
    assert_eq!(rig.chip.cache[1].from, Some(0x02_C500));
    let expected = [rig.rom[0x1_4500], rig.rom[0x1_4501]];
    assert_eq!(rig.chip.cache[1].words[0].to_le_bytes(), expected);
    // Page $8000 is page 0, and where there is nothing, a page is 0.
    rig.set_long(0x7F49, 0xFF_FF00);
    rig.load(1, 0x8001);
    assert_eq!(rig.chip.cache[1].from, Some(0x00_0100));
    assert_eq!(rig.chip.cache[1].words, [0; 256]);
}

#[test]
fn dma_copies_between_rom_ram_and_the_chips_ram() {
    let mut rig = Rig::new();
    rig.dma(0x81_8010, 0x00_6100, 0x300);
    rig.finish();
    assert_eq!(rig.chip.ram[0x100..0x400], rig.rom[0x8010..0x8310]);
    assert_eq!((rig.chip.ram[0xFF], rig.chip.ram[0x400]), (0, 0));
    rig.dma(0xBF_7120, 0x70_0005, 0x10);
    rig.finish();
    assert_eq!(rig.ram[5..0x15], rig.rom[0x8030..0x8040]);
    rig.dma(0x70_0005, 0x00_6000, 2);
    rig.finish();
    assert_eq!(rig.chip.ram[..2], rig.rom[0x8030..0x8032]);
    rig.dma(0x00_8000, 0x77_7FFF, 1);
    rig.finish();
    assert_eq!(rig.ram[0x1FFF], rig.rom[0]);
    // The registers stay as they were written, and a length of 0 copies nothing.
    assert_eq!(rig.read(0x7F43), Some(1));
    let before = rig.chip.ram;
    rig.dma(0x00_8000, 0x00_6000, 0);
    rig.finish();
    assert_eq!(rig.chip.ram, before);
}

#[test]
fn dma_that_is_not_allowed_is_stuck_until_7f53_is_written() {
    let wrong = [
        (0x00_8000, 0x01_8000),
        (0x70_0000, 0x70_1000),
        (0x00_6000, 0x00_6100),
        (0x00_6000, 0x00_8000),
        (0x40_8000, 0x00_6000),
        (0x00_8000, 0x7E_0000),
        (0x00_8000, 0x00_7F60),
        (0x00_8000, 0xC0_0000),
    ];
    for (from, to) in wrong {
        let mut rig = Rig::new();
        rig.write(0x7F51, 0);
        rig.dma(from, to, 10);
        rig.wait(100_000);
        assert_eq!(rig.status(), status::BUSY | status::CARTRIDGE, "{from:06X} to {to:06X}");
        assert_eq!((rig.chip.next_event(), rig.chip.irq()), (None, false));
        rig.write(0x7F53, 0);
        assert_eq!((rig.status(), rig.chip.irq()), (0, false));
        assert!(rig.chip.is_quiet());
    }
    // It is found at the byte where it happens.
    let mut rig = Rig::new();
    rig.dma(0x00_FFFE, 0x00_6000, 3);
    rig.wait(10_000);
    assert_eq!(rig.chip.work, Work::Stuck);
    assert_eq!(rig.chip.ram[..3], [rig.rom[0x7FFE], rig.rom[0x7FFF], 0]);
}

#[test]
fn the_registers_keep_the_bits_that_are_used() {
    let mut rig = Rig::new();
    // Suspended, so that nothing starts.
    rig.write(0x7F55, 0);
    let kept = [
        0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, 0xFF, 0xFF, 0xFF, 0x03, 0xFF, 0x7F,
        0xFF, 0x77, 0x01, 0x01,
    ];
    for (address, kept) in (0x7F40..).zip(kept) {
        rig.write(0x3F_0000 | address, 0xFF);
        assert_eq!(rig.read(0xBF_0000 | address), Some(kept), "{address:04X}");
        rig.write(address, 0);
        assert_eq!(rig.read(address), Some(0), "{address:04X}");
    }
    for address in 0x7F60..0x7F80 {
        rig.write(address, address as u8);
        assert_eq!(rig.read(address), Some(address as u8));
    }
}

#[test]
fn r0_to_r15_and_the_ram_are_there_twice() {
    let mut rig = Rig::new();
    for address in 0x7F80..0x7FB0 {
        rig.write(address, address as u8);
    }
    assert_eq!((rig.chip.cpu.r[0], rig.chip.cpu.r[15]), (0x82_8180, 0xAF_AEAD));
    rig.write(0x7FC4, 0x55);
    assert_eq!(rig.chip.cpu.r[1], 0x85_5583);
    for address in 0x7F80..0x7FB0 {
        assert_eq!(rig.read(address), rig.read(address + 0x40));
    }
    for address in (0x7FB0..0x7FC0).chain(0x7FF0..0x8000) {
        rig.write(address, 0xFF);
        assert_eq!(rig.read(address), Some(0));
    }
    rig.write(0x80_6001, 1);
    rig.write(0x00_7BFF, 2);
    assert_eq!((rig.chip.ram[1], rig.chip.ram[0xBFF]), (1, 2));
    assert_eq!((rig.read(0x7001), rig.read(0x6BFF)), (Some(1), Some(2)));
    for address in [0x6C00, 0x6FFF, 0x7C00, 0x7F3F] {
        rig.write(address, 0xFF);
        assert_eq!(rig.read(address), Some(0));
    }
}

#[test]
fn only_its_own_addresses_are_not_open_bus() {
    let mut rig = Rig::new();
    rig.ram[0x10] = 0x99;
    assert_eq!(rig.read(0x00_8000), Some(rig.rom[0]));
    assert_eq!(rig.read(0x3F_FFFF), Some(rig.rom[0x1F_FFFF]));
    assert_eq!(rig.read(0xBF_FFFF), Some(rig.rom[0x1F_FFFF]));
    assert_eq!(rig.read(0x70_2010), Some(0x99));
    rig.write(0x77_0011, 0x98);
    assert_eq!(rig.ram[0x11], 0x98);
    for address in [0x00_5FFF, 0x40_6000, 0x40_7F50, 0x6F_FFFF, 0x70_8000, 0x78_0000, 0xC0_8000] {
        rig.write(address, 0xFF);
        assert_eq!(rig.read(address), None, "{address:06X}");
    }
}

#[test]
fn while_the_program_runs_its_ram_and_registers_are_hidden_and_vectors_come_from_the_chip() {
    let mut rig = Rig::new();
    // A jump to itself.
    rig.page(0, &[0x0800]);
    rig.load(0, 0);
    rig.write(0x7F6A, 0x34);
    rig.set_long(0x7F80, 0x12_3456);
    rig.set_long(0x7F83, 0x65_4321);
    rig.write(0x6000, 0x99);
    assert_eq!(rig.read(0x00_FFEA), Some(rig.rom[0x7FEA]));
    rig.start(0, 0);
    rig.wait(100);
    assert_eq!(rig.status(), status::BUSY);
    assert_eq!(rig.read(0x00_FFEA), Some(0x34));
    assert_eq!(rig.read(0x00_FFD0), Some(0x44), "$7F50");
    assert_eq!(rig.read(0x00_FFBF), Some(rig.rom[0x7FBF]));
    assert_eq!(rig.read(0x80_FFEA), Some(rig.rom[0x7FEA]), "only bank 0");
    for address in [0x6000, 0x6C00, 0x7000, 0x7F3F] {
        rig.write(address, 0x55);
        assert_eq!(rig.read(address), Some(0xFF), "{address:04X}");
    }
    rig.write(0x7F83, 0x77);
    assert_eq!((rig.read(0x7F83), rig.read(0x7F84)), (Some(0x56), Some(0x34)));
    rig.write(0x7F53, 0);
    assert_eq!((rig.read(0x7F83), rig.read(0x6000)), (Some(0x21), Some(0x99)));
    assert_eq!(rig.read(0x00_FFEA), Some(rig.rom[0x7FEA]));
}

#[test]
fn the_cartridge_reads_0_only_while_the_chip_uses_it() {
    let mut rig = Rig::new();
    rig.page(0, &[NOP, NOP, READ_ROM, WAIT, NOP, NOP, STOP]);
    rig.rom[0x9000] = 0x77;
    rig.ram[0] = 0x66;
    rig.write(0x7F48, 0);
    rig.wait(50);
    assert_eq!(rig.status(), status::BUSY | status::CARTRIDGE);
    assert_eq!((rig.read(0x01_9000), rig.read(0x70_0000)), (Some(0), Some(0)));
    rig.write(0x70_0000, 0x55);
    assert_eq!(rig.ram[0], 0x66);
    // The program does not run, so the chip's RAM can be used.
    rig.write(0x6000, 0x44);
    assert_eq!(rig.read(0x6000), Some(0x44));
    rig.finish();
    rig.wait(100);
    rig.start(0, 0);
    let start = rig.chip.now;
    for cycle in 1..=9 {
        rig.run_to_cycle(start + cycle);
        // The access begins in cycle 2, so it is seen from the start of cycle 3, and is there in
        // cycle 7.
        let taken = (3..=7).contains(&cycle);
        assert_eq!(rig.status(), if taken { 0xC0 } else { 0x40 }, "{cycle}");
        assert_eq!(rig.read(0x01_9000), Some(if taken { 0 } else { 0x77 }), "{cycle}");
    }
}

#[test]
fn dma_hides_the_chips_ram_only_if_it_uses_it_and_never_r0_to_r15() {
    let mut rig = Rig::new();
    rig.set_long(0x7F83, 0x12_3456);
    rig.dma(BASE, 0x6000, 1000);
    rig.wait(100);
    assert_eq!((rig.read(0x6BFF), rig.read(0x7F83)), (Some(0xFF), Some(0x56)));
    rig.finish();
    rig.dma(BASE, 0x70_0000, 1000);
    rig.wait(100);
    assert_eq!(rig.read(0x6BFF), Some(0));
}

#[test]
fn a_busy_chip_keeps_what_is_written_and_starts_nothing() {
    let mut rig = Rig::new();
    rig.page(0, &[0x0800]);
    rig.load(0, 0);
    rig.start(0, 0);
    rig.wait(100);
    rig.dma(BASE, 0x6000, 8);
    rig.write(0x7F48, 1);
    rig.start(3, 4);
    assert_eq!(rig.chip.work, Work::Run);
    assert_eq!((rig.read(0x7F4D), rig.read(0x7F4F)), (Some(3), Some(4)));
    rig.write(0x7F53, 0);
    rig.wait(10_000);
    assert!(rig.chip.is_quiet() && rig.chip.ram == [0; 0xC00], "nothing starts afterwards");
}

#[test]
fn each_kind_of_work_ends_with_an_interrupt_that_can_be_acknowledged() {
    let begin: [fn(&mut Rig); 3] =
        [|rig| rig.write(0x7F48, 0), |rig| rig.dma(BASE, 0x6000, 9), |rig| rig.start(0, 0)];
    for begin in begin {
        let mut rig = Rig::new();
        rig.page(0, &[STOP]);
        begin(&mut rig);
        rig.finish();
        assert_eq!((rig.chip.irq(), rig.status()), (false, 0), "off");
        rig.write(0x7F51, 0);
        begin(&mut rig);
        assert!(rig.chip.next_event().is_some());
        rig.finish();
        assert_eq!((rig.chip.irq(), rig.status()), (true, status::IRQ));
        rig.write(0x7F5E, 0);
        assert_eq!((rig.chip.irq(), rig.status()), (true, 0), "the line stays");
        rig.write(0x7F51, 1);
        assert_eq!((rig.chip.irq(), rig.status()), (false, 0));
        assert_eq!(rig.chip.next_event(), None);
    }
}

#[test]
fn being_suspended_makes_everything_later_and_gives_the_cartridge_back() {
    for (address, cycles) in (0x7F56..=0x7F5C).zip((1..=7).map(|count| count * 32)) {
        let mut rig = Rig::new();
        rig.rom[0x9000] = 0x77;
        rig.write(0x7F48, 0);
        rig.wait(1000);
        rig.write(address, 0);
        let status = status::BUSY | status::CARTRIDGE | status::SUSPENDED;
        assert_eq!((rig.status(), rig.read(0x01_9000)), (status, Some(0x77)), "{address:04X}");
        let before = rig.chip.rate.cycle(rig.clock);
        rig.run_to_cycle(before + cycles);
        assert_eq!(rig.status(), status);
        rig.run_to_cycle(before + cycles + 1);
        assert_eq!(rig.status(), status & !status::SUSPENDED);
        rig.finish();
        let start = rig.chip.rate.cycle(1000);
        assert_eq!(rig.chip.now - start, LOAD + cycles, "{address:04X}");
    }
}

#[test]
fn a_chip_that_is_suspended_for_good_waits_for_7f5d() {
    let mut rig = Rig::new();
    rig.write(0x7F51, 0);
    rig.write(0x7F48, 0);
    let start = rig.chip.now;
    rig.wait(1000);
    rig.write(0x7F55, 0);
    let (since, before) = (rig.chip.rate.cycle(rig.clock), rig.chip.clone());
    assert_eq!(rig.chip.next_event(), None);
    rig.wait(1_000_000);
    assert_eq!(rig.chip, before);
    let late = rig.chip.rate.cycle(rig.clock) - since;
    rig.write(0x7F5D, 0);
    rig.finish();
    assert_eq!(rig.chip.now - start, LOAD + late);
    // Nothing starts while it is suspended, or afterwards.
    rig.write(0x7F55, 0);
    rig.write(0x7F48, 0);
    rig.write(0x7F5D, 0);
    assert!(rig.chip.is_quiet());
}

#[test]
fn a_reset_keeps_only_the_ram_and_ends_everything() {
    let mut rig = Rig::new();
    rig.write(0x6000, 0x99);
    rig.write(0x7F51, 0);
    rig.load(0, 0);
    rig.write(0x7F55, 0);
    assert!(rig.chip.irq());
    rig.chip.reset(rig.clock);
    let mut expected = Cx4::new(Rate::NTSC);
    expected.ram[0] = 0x99;
    expected.now = rig.chip.rate.cycle(rig.clock);
    assert_eq!(rig.chip, expected);
    assert_eq!(rig.read(0x7F50), Some(0x33));
}

#[test]
fn roms_and_rams_of_any_size_repeat() {
    let rom: Vec<u8> = (0..0x18_0000u32).map(|at| (at >> 15) as u8).collect();
    let mut chip = Cx4::new(Rate::NTSC);
    let mut read = |bank: u32, rom: &[u8]| chip.read(bank << 16 | 0x8000, 0, rom, &mut []);
    // 1 MB and 512 KB, of which the second is there twice.
    assert_eq!((read(0x1F, &rom), read(0x20, &rom)), (Some(0x1F), Some(0x20)));
    assert_eq!((read(0x2F, &rom), read(0x30, &rom)), (Some(0x2F), Some(0x20)));
    assert_eq!(read(0xBF, &rom), Some(0x2F));
    for size in [0, 1, 3, 0x7FFF, 0x8001] {
        read(0x3F, &rom[..size]);
    }
    assert_eq!(chip.read(0x70_0000, 0, &[], &mut []), Some(0));
    chip.write(0x70_0000, 1, 0, &[], &mut []);
    let mut ram = [0; 3];
    chip.write(0x70_0004, 1, 0, &[], &mut ram);
    assert_eq!(ram, [0, 1, 0]);
}

#[test]
fn a_cycle_is_before_a_time_if_it_starts_before_it() {
    for rate in [Rate::NTSC, Rate::PAL] {
        assert_eq!((rate.cycle(0), rate.cycle(1)), (0, 1));
        let first = (0..5000).chain(1 << 40..(1 << 40) + 500).chain(1 << 62..(1 << 62) + 500);
        for cycle in first {
            let after = rate.after(cycle);
            assert!(rate.cycle(after) > cycle && rate.cycle(after - 1) <= cycle, "{cycle}");
        }
        assert!(rate.cycle(u64::MAX) < u64::MAX && rate.after(u64::MAX) == u64::MAX);
    }
    // One second.
    assert_eq!(Rate::NTSC.cycle(945_000_000), 880_000_000);
    assert_eq!(Rate::PAL.cycle(21_281_370), 20_000_000);
}
