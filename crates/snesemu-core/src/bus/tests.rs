//! Times are from the documents that `bus.rs` and `dma.rs` name, and not from what the code does.

use snes_65816::Bus as _;

use super::*;
use crate::cartridge::{Map, tests::rom};

const LINE: u64 = 1364;

/// A bus for a game, without chips from another crate.
fn bus_of(file: &[u8], video: Video) -> Bus {
    let cartridge = Cartridge::load(file).expect("a game");
    let (map, size) = (cartridge.map(), cartridge.rom_size());
    let chip = cartridge
        .chip()
        .map(|kind| Chip::new(kind, video, map, size, 0, |_, _| None).expect("a chip"));
    Bus::new(cartridge, video, 0, chip)
}

/// A bus with a ROM that starts with this data, at $00:8000 and, for DMA, $01:8000.
fn bus_with(data: &[u8], video: Video) -> Bus {
    let mut file = rom(0x1_0000, Map::LoRom, 0, 0);
    file[0x8000..0x8000 + data.len()].copy_from_slice(data);
    bus_of(&file, video)
}

fn bus() -> Bus {
    bus_with(&[], Video::Ntsc)
}

/// Writes a register, without the time that it takes.
fn set(bus: &mut Bus, address: u32, value: u8) {
    bus.store(address, value);
}

fn set_channel(bus: &mut Bus, channel: u32, values: &[u8]) {
    for (at, &value) in values.iter().enumerate() {
        set(bus, 0x4300 + channel * 0x10 + at as u32, value);
    }
}

/// Nothing else happens from here on.
fn stop_time(bus: &mut Bus) {
    (bus.line_end, bus.nmi_at, bus.irq_at, bus.pads_at) = (NEVER, NEVER, NEVER, NEVER);
    (bus.refresh_at, bus.hdma_at) = (NEVER, NEVER);
    bus.arm();
}

/// Goes on clock by clock with only events, until something holds, and says when.
fn when(bus: &mut Bus, limit: u64, mut holds: impl FnMut(&mut Bus) -> bool) -> Option<u64> {
    let end = bus.clock + limit;
    while bus.clock < end {
        bus.clock += 1;
        bus.sync();
        if holds(bus) {
            return Some(bus.clock);
        }
    }
    None
}

#[test]
fn accesses_take_6_8_or_12_clocks() {
    let mut bus = bus();
    for (address, slow, fast) in [
        (0x00_0000, 8, 8),
        (0x3F_1FFF, 8, 8),
        (0x00_2100, 6, 6),
        (0x80_3FFF, 6, 6),
        (0x00_4000, 12, 12),
        (0x80_41FF, 12, 12),
        (0x00_4200, 6, 6),
        (0x3F_5FFF, 6, 6),
        (0x00_6000, 8, 8),
        (0x00_8000, 8, 8),
        (0x40_0000, 8, 8),
        (0x7E_0000, 8, 8),
        (0x80_6000, 8, 8),
        (0x80_8000, 8, 6),
        (0xBF_FFFF, 8, 6),
        (0xC0_0000, 8, 6),
        (0xFF_FFFF, 8, 6),
    ] {
        for (memsel, clocks) in [(0, slow), (1, fast)] {
            set(&mut bus, 0x00_420D, memsel);
            assert_eq!(bus.clocks(address), clocks, "{address:06X} with {memsel}");
        }
    }
    stop_time(&mut bus);
    let before = bus.clock;
    bus.idle();
    assert_eq!(bus.clock - before, 6);
}

#[test]
fn a_dma_takes_as_long_as_in_the_four_documented_examples() {
    // One channel, 3 bytes, and a next cycle of 6 clocks.
    for (wait, total) in [(2, 48), (4, 48), (6, 48), (8, 54)] {
        let mut bus = bus();
        stop_time(&mut bus);
        bus.clock = 8008 - wait;
        set_channel(&mut bus, 0, &[0x00, 0x18, 0x00, 0x80, 0x01, 3, 0]);
        bus.dma.start(0x01);
        let before = bus.clock;
        bus.run_dma(6);
        assert_eq!(bus.clock - before, total, "with a wait of {wait}");
    }
}

#[test]
fn the_processor_does_one_more_cycle_before_a_dma() {
    let mut bus = bus();
    stop_time(&mut bus);
    set_channel(&mut bus, 0, &[0x00, 0x80, 0x00, 0x80, 0x01, 1, 0]);
    bus.write(0x00_420B, 1);
    let before = bus.clock;
    bus.read(0x00_8000);
    assert_eq!((bus.clock - before, bus.dma.started), (8, 1));
    bus.read(0x00_8000);
    assert!(bus.clock - before > 8 + 8 + 24, "{}", bus.clock - before);
    assert_eq!(bus.dma.started, 0);
}

#[test]
fn a_dma_leaves_its_registers_as_documented() {
    let data: Vec<u8> = (1..=16).collect();
    for (step, address) in [(0x00, 0x800A), (0x08, 0x8005), (0x10, 0x8000), (0x18, 0x8005)] {
        let mut bus = bus_with(&data, Video::Ntsc);
        stop_time(&mut bus);
        set_channel(&mut bus, 3, &[step, 0x80, 0x05, 0x80, 0x01, 5, 0]);
        bus.dma.start(0x08);
        bus.run_dma(6);
        let expected: Vec<u8> = (0..5u8)
            .map(|byte| match step {
                0x00 => 6 + byte,
                0x10 => 6 - byte,
                _ => 6,
            })
            .collect();
        assert_eq!(bus.main[..5], expected);
        let registers: Vec<u8> = (2..7).map(|at| bus.dma.read(0x4330 + at).unwrap()).collect();
        let [low, high] = u16::to_le_bytes(address);
        assert_eq!(registers, [low, high, 1, 0, 0], "{step:02X}");
    }
}

#[test]
fn a_count_of_0_is_65536_bytes() {
    let mut bus = bus();
    stop_time(&mut bus);
    // It clears the first half of main memory from one byte of ROM.
    bus.main.fill(0xAA);
    set_channel(&mut bus, 0, &[0x08, 0x80, 0xFF, 0xFF, 0x01, 0, 0]);
    let value = bus.load(0x01_FFFF);
    assert_ne!(value, 0xAA);
    bus.dma.start(1);
    bus.run_dma(8);
    assert!(bus.main[..0x1_0000].iter().all(|&byte| byte == value));
    assert_eq!(bus.main[0x1_0000], 0xAA);
}

#[test]
fn main_memory_cannot_be_at_both_ends() {
    for control in [0x00, 0x80] {
        let mut bus = bus();
        stop_time(&mut bus);
        bus.main[..0x200].fill(0x11);
        (bus.open_bus, bus.main_address) = (0x77, 0x1000);
        set_channel(&mut bus, 0, &[control, 0x80, 0x00, 0x01, 0x7E, 4, 0]);
        bus.dma.start(1);
        bus.run_dma(8);
        let written = if control == 0 { 0x11 } else { 0x77 };
        assert_eq!(bus.main[0x100..0x104], [written; 4]);
        assert_eq!((bus.main[0x1000], bus.main_address), (0, 0x1000));
    }
}

#[test]
fn the_a_bus_does_not_reach_the_b_bus_or_dmas_registers() {
    for address in [0x00_2100, 0x3F_21FF, 0x80_4016, 0x00_420B, 0xBF_4300, 0x00_437F] {
        assert!(!Bus::a_bus_reaches(address), "{address:06X}");
    }
    for address in [0x00_2000, 0x00_2200, 0x00_4210, 0x00_4380, 0x40_2100, 0xC0_4300] {
        assert!(Bus::a_bus_reaches(address), "{address:06X}");
    }
}

/// What HDMA writes to $2180 in each line.
fn hdma_lines(bus: &mut Bus, lines: usize) -> Vec<Vec<u8>> {
    bus.set_up_hdma();
    (0..lines)
        .map(|_| {
            let before = bus.main_address as usize;
            bus.run_hdma();
            bus.main[before..bus.main_address as usize].to_vec()
        })
        .collect()
}

#[test]
fn hdma_follows_its_table() {
    // Two lines with one transfer, two with one in each, and the end.
    let table = [0x02, 0xA1, 0x82, 0xB1, 0xB2, 0x00, 0xEE];
    let mut bus = bus_with(&table, Video::Ntsc);
    stop_time(&mut bus);
    set_channel(&mut bus, 2, &[0x00, 0x80, 0x00, 0x80, 0x01]);
    set(&mut bus, 0x420C, 0x04);
    let expected: [&[u8]; 6] = [&[0xA1], &[], &[0xB1], &[0xB2], &[], &[]];
    assert_eq!(hdma_lines(&mut bus, 6), expected);
    // It starts again in the next frame.
    bus.main_address = 0x100;
    assert_eq!(hdma_lines(&mut bus, 6), expected);
}

#[test]
fn indirect_hdma_takes_its_data_from_the_addresses_in_its_table() {
    let mut table = vec![0x01, 0x10, 0x80, 0x82, 0x20, 0x80, 0x00, 0x34, 0x12];
    table.resize(0x30, 0);
    table[0x10..0x12].copy_from_slice(&[0xC1, 0xC2]);
    table[0x20..0x24].copy_from_slice(&[0xD1, 0xD2, 0xD3, 0xD4]);
    // The unit has two bytes for the same address. When the last channel ends, only one byte
    // is read, as the high one.
    for (other, count) in [(0x00, 0x3400), (0x02, 0x1234)] {
        let mut bus = bus_with(&table, Video::Ntsc);
        stop_time(&mut bus);
        set_channel(&mut bus, 0, &[0x42, 0x80, 0x00, 0x80, 0x01, 0, 0, 0x01]);
        // This one is later, sends to nothing, and goes on.
        set_channel(&mut bus, 1, &[0x00, 0xFF, 0x23, 0x80, 0x01]);
        bus.store(0x420C, 0x01 | other);
        let lines = hdma_lines(&mut bus, 3);
        assert_eq!(lines, [[0xC1, 0xC2], [0xD1, 0xD2], [0xD3, 0xD4]]);
        let bytes = [0x4305, 0x4306].map(|address| bus.dma.read(address).unwrap());
        assert_eq!(u16::from_le_bytes(bytes), count);
    }
}

#[test]
fn hdma_takes_at_most_466_clocks_and_none_when_it_is_off() {
    let table: Vec<u8> = [0x01, 0x00, 0x90].repeat(20);
    let mut bus = bus_with(&table, Video::Ntsc);
    stop_time(&mut bus);
    let before = bus.clock;
    bus.set_up_hdma();
    bus.run_hdma();
    assert_eq!(bus.clock, before);
    for channel in 0..8 {
        set_channel(&mut bus, channel, &[0x44, 0xF0, 0x00, 0x80, 0x01, 0, 0, 0x01]);
    }
    bus.store(0x420C, 0xFF);
    bus.set_up_hdma();
    assert_eq!(bus.clock - before, 18 + 8 * 24);
    let before = bus.clock;
    bus.run_hdma();
    assert_eq!(bus.clock - before, 466);
}

#[test]
fn enabling_hdma_on_the_cycle_crossing_hdma_at_still_runs_that_line() {
    // Table: 2 lines sending 0x5A, 0xA5 to $2180 (WRAM port), then end.
    let setup = |write_offset: i64| {
        let mut bus = bus_with(&[0x82, 0x5A, 0xA5, 0x00], Video::Ntsc);
        set_channel(&mut bus, 0, &[0x00, 0x80, 0x00, 0x80, 0x01, 0, 0, 0]);
        bus.main_address = 0x10;
        bus.main[0x10] = 0x00;
        // Enable HDMA for line 0 setup, then disable it before line 0's HDMA transfer.
        bus.write(0x420C, 0x01);
        while bus.clock < at::HDMA_SETUP + 64 {
            bus.idle();
        }
        bus.write(0x420C, 0x00);
        // Advance into line 1 right to `at::HDMA + write_offset`.
        let target = (bus.line_end + at::HDMA).checked_add_signed(write_offset).unwrap();
        while bus.clock < target {
            bus.idle();
        }
        bus.clock = target;
        bus.arm();
        // Enable HDMA on a 6-clock cycle starting at `target`, then run one more cycle.
        bus.write(0x420C, 0x01);
        bus.idle();
        bus.main[0x10]
    };

    // Starting 4 clocks before `at::HDMA` ends 2 clocks after it: HDMA runs on line 1.
    assert_eq!(setup(-4), 0x5A);
    // Starting at `at::HDMA` means the idle HDMA slot passed before the write: no transfer.
    assert_eq!(setup(0), 0x00);
}

#[test]
fn hdma_ends_a_dma_on_its_channel_and_only_pauses_the_others() {
    for (hdma, sent) in [(0x01, false), (0x02, true)] {
        let mut bus = bus_with(&[0x7F, 0x00, 0x00], Video::Ntsc);
        stop_time(&mut bus);
        set_channel(&mut bus, 0, &[0x08, 0x80, 0x40, 0x80, 0x01, 0x00, 0x01]);
        for channel in [1, 0].into_iter().filter(|channel| hdma & 1 << channel != 0) {
            // HDMA sends to nothing. On channel 0, it uses the DMA's own registers.
            if channel == 1 {
                set_channel(&mut bus, channel, &[0x00, 0xFF, 0x00, 0x80, 0x01]);
            }
        }
        bus.store(0x420C, hdma);
        bus.set_up_hdma();
        bus.main_address = 0;
        // It comes in the middle of the DMA.
        bus.hdma_at = bus.clock + 400;
        bus.arm();
        bus.dma.start(1);
        bus.run_dma(8);
        let count =
            bus.dma.read(0x4306).unwrap() as u16 * 256 + bus.dma.read(0x4305).unwrap() as u16;
        assert_eq!(count == 0, sent, "{count}");
        assert!(bus.main_address >= 30, "{}", bus.main_address);
    }
}

#[test]
fn ntsc_frames_have_262_lines_and_every_second_one_is_4_clocks_shorter() {
    for (video, lengths) in [
        (Video::Ntsc, [262 * LINE - 4, 262 * LINE, 262 * LINE - 4, 262 * LINE]),
        (Video::Pal, [312 * LINE; 4]),
    ] {
        let mut bus = bus_with(&[], video);
        let mut starts = Vec::new();
        for frame in 1..=5 {
            let limit = 400 * LINE;
            starts.push(when(&mut bus, limit, |bus| bus.frames == frame).expect("a frame"));
        }
        assert_eq!(starts[0], 225 * LINE);
        let mut found: Vec<u64> = starts.windows(2).map(|pair| pair[1] - pair[0]).collect();
        // V-blank begins before line 240, so a short line is in the time after it.
        if found[0] != lengths[0] {
            found.rotate_left(1);
        }
        assert_eq!(found, lengths);
    }
}

#[test]
fn refresh_is_at_538_and_534_in_turn() {
    let mut bus = bus();
    let mut times = Vec::new();
    while times.len() < 6 {
        let last = bus.last_refresh;
        bus.idle();
        if bus.last_refresh != last {
            times.push(bus.last_refresh - bus.line.start);
        }
    }
    assert_eq!(times, [538, 534, 538, 534, 538, 534]);
}

#[test]
fn refresh_stops_the_processor_for_40_clocks_in_each_line() {
    let mut bus = bus();
    let (clock, cycles) = (bus.clock, bus.cycles);
    while bus.line.number < 100 {
        bus.idle();
    }
    let took = bus.clock - clock - 6 * (bus.cycles - cycles);
    assert_eq!(took, 100 * 40);
}

#[test]
fn the_nmi_flag_is_set_2_clocks_into_v_blank_until_line_0() {
    let mut bus = bus();
    let set_at = when(&mut bus, 300 * LINE, |bus| bus.nmi_flag);
    assert_eq!(set_at, Some(225 * LINE + 2));
    assert_eq!(bus.load(0x4212) & 0x80, 0x80);
    // Nothing enabled it.
    assert!(!bus.interrupts().nmi);
    assert_eq!(when(&mut bus, 300 * LINE, |bus| !bus.nmi_flag), Some(262 * LINE));
    assert_eq!(bus.load(0x4212) & 0x80, 0);
}

#[test]
fn enabling_the_nmi_in_v_blank_gives_one_unless_its_flag_was_read() {
    let mut bus = bus();
    when(&mut bus, 300 * LINE, |bus| bus.nmi_flag);
    set(&mut bus, 0x4200, 0x80);
    assert!(bus.interrupts().nmi);
    bus.acknowledge_nmi();
    assert!(!bus.interrupts().nmi);
    set(&mut bus, 0x4200, 0x00);
    set(&mut bus, 0x4200, 0x80);
    assert!(bus.interrupts().nmi);
    bus.acknowledge_nmi();
    set(&mut bus, 0x4200, 0x00);
    bus.open_bus = 0xFF;
    assert_eq!([bus.load(0x4210), bus.load(0x4210)], [0xF2, 0x72]);
    set(&mut bus, 0x4200, 0x80);
    assert!(!bus.interrupts().nmi);
}

/// When IRQs come in the next clocks. Each one is acknowledged 20 clocks later.
fn irqs(bus: &mut Bus, clocks: u64) -> Vec<u64> {
    let end = bus.clock + clocks;
    let mut times = Vec::new();
    while let Some(time) = when(bus, end.saturating_sub(bus.clock), |bus| bus.irq_flag) {
        times.push(time);
        bus.clock += 20;
        bus.sync();
        assert_eq!(bus.load(0x4211) & 0x80, 0x80);
        assert!(!bus.irq_flag);
    }
    times
}

fn set_times(bus: &mut Bus, enabled: u8, h: u16, v: u16) {
    for (address, time) in [(0x4207, h), (0x4209, v)] {
        set(bus, address, time as u8);
        set(bus, address + 1, (time >> 8) as u8);
    }
    set(bus, 0x4200, enabled);
}

#[test]
fn irqs_by_h_come_once_in_each_line() {
    for h in [1, 100, 200, 338, 339] {
        let mut bus = bus();
        set_times(&mut bus, 0x10, h, 0);
        let expected: Vec<u64> = (0..5).map(|line| line * LINE + 14 + 4 * u64::from(h)).collect();
        assert_eq!(irqs(&mut bus, 5 * LINE + 8), expected, "{h}");
    }
    // With 0, it is 1374 clocks after the start of the line before.
    let mut bus = bus();
    set_times(&mut bus, 0x10, 0, 0);
    when(&mut bus, 100, |bus| bus.clock == 50);
    bus.irq_flag = false;
    assert_eq!(irqs(&mut bus, 3 * LINE), [1374, 1374 + LINE, 1374 + 2 * LINE]);
}

#[test]
fn irqs_by_v_come_once_in_a_frame() {
    for (enabled, h, offset) in [(0x20, 77, 10), (0x30, 0, 10), (0x30, 50, 214), (0x30, 339, 1370)]
    {
        let mut bus = bus();
        set_times(&mut bus, enabled, h, 120);
        let first = 120 * LINE + offset;
        assert_eq!(irqs(&mut bus, 262 * LINE), [first], "{enabled:02X} at {h}");
    }
}

#[test]
fn times_that_do_not_come_give_no_irq() {
    for (enabled, h, v) in [(0x10, 340, 0), (0x20, 0, 262), (0x30, 10, 300), (0x00, 10, 10)] {
        let mut bus = bus();
        set_times(&mut bus, enabled, h, v);
        assert_eq!(irqs(&mut bus, 263 * LINE), [], "{enabled:02X} {h} {v}");
    }
}

#[test]
fn turning_irqs_off_clears_the_flag_and_a_read_right_after_it_is_set_does_not() {
    let mut bus = bus();
    set_times(&mut bus, 0x10, 100, 0);
    when(&mut bus, LINE, |bus| bus.irq_flag);
    assert_eq!((bus.load(0x4211) & 0x80, bus.interrupts().irq), (0x80, true));
    set(&mut bus, 0x4200, 0x00);
    assert!(!bus.interrupts().irq);
}

#[test]
fn the_pads_are_read_for_4224_clocks_at_a_multiple_of_256_after_the_last_time() {
    let mut bus = bus();
    set(&mut bus, 0x4200, 0x01);
    bus.pads.set([0x9010, 0x0FF0]);
    let mut last = 225 * LINE + 298;
    for frame in 0..6 {
        let start = when(&mut bus, 300 * LINE, |bus| bus.pads_busy).expect("a start");
        if frame == 0 {
            assert_eq!(start, last);
        }
        let offset = start - bus.line.start;
        assert!((130..=385).contains(&offset) && bus.line.number == 225, "{offset}");
        assert_eq!((start - last) % 256, 0);
        assert_eq!(bus.load(0x4212) & 1, 1);
        last = start;
        assert_eq!(when(&mut bus, 5000, |bus| !bus.pads_busy), Some(start + 4224));
        let read = [0x4218, 0x4219, 0x421A, 0x421B, 0x421C].map(|address| bus.load(address));
        assert_eq!(read, [0x10, 0x90, 0xF0, 0x0F, 0]);
    }
    // Not when it is off.
    set(&mut bus, 0x4200, 0x00);
    assert_eq!(when(&mut bus, 263 * LINE, |bus| bus.pads_busy), None);
}

#[test]
fn h_blank_is_from_dot_274_to_dot_1() {
    let mut bus = bus();
    when(&mut bus, 3 * LINE, |bus| bus.clock == 2 * LINE);
    let mut changes = Vec::new();
    let mut last = bus.load(0x4212) & 0x40;
    for clock in 0..LINE {
        let now = bus.load(0x4212) & 0x40;
        if now != last {
            changes.push((clock, now));
        }
        last = now;
        bus.clock += 1;
        bus.sync();
    }
    assert_eq!((last, changes), (0x40, vec![(4, 0), (1096, 0x40)]));
}

#[test]
fn what_nothing_answers_is_the_last_byte_on_the_bus() {
    let mut bus = bus();
    stop_time(&mut bus);
    bus.write(0x7E_0000, 0x5A);
    assert_eq!(bus.read(0x00_5000), 0x5A);
    assert_eq!(bus.read(0x00_2200), 0x5A);
    assert_eq!(bus.read(0x00_6000), 0x5A);
    assert_eq!(bus.read(0x00_4016) & 0xFC, 0x58);
    bus.open_bus = 0xFF;
    assert_eq!(bus.read(0x00_4017) & 0xFC, 0xFC);
    bus.open_bus = 0x00;
    assert_eq!(bus.read(0x00_4017) & 0xFC, 0x1C);
}

#[test]
fn the_port_for_main_memory_goes_through_all_of_it() {
    let mut bus = bus();
    stop_time(&mut bus);
    for (address, value) in [(0x2181, 0xFF), (0x2182, 0xFF), (0x2183, 0xFF)] {
        set(&mut bus, address, value);
    }
    set(&mut bus, 0x2180, 0x12);
    set(&mut bus, 0x2180, 0x34);
    assert_eq!((bus.load(0x7F_FFFF), bus.load(0x00_0000)), (0x12, 0x34));
}

#[test]
fn the_sound_ports_repeat_up_to_217f_and_are_apart_for_each_side() {
    let mut bus = bus();
    let ready = when(&mut bus, 100 * LINE, |bus| bus.load(0x2140) == 0xAA);
    assert!(ready.is_some());
    when(&mut bus, LINE, |_| false);
    assert_eq!([bus.load(0x217D), bus.load(0x2141)], [0xBB, 0xBB]);
    set(&mut bus, 0x2141, 0x01);
    assert_eq!(bus.load(0x2141), 0xBB);
}

#[test]
fn a_reset_starts_a_new_frame_and_keeps_main_memory() {
    let mut bus = bus();
    bus.main[5] = 0x42;
    set_times(&mut bus, 0xB1, 10, 10);
    when(&mut bus, 230 * LINE, |_| false);
    bus.reset();
    let start = bus.clock;
    assert_eq!((bus.line.number, bus.main[5], bus.load(0x4212) & 0x81), (0, 0x42, 0));
    assert!(!bus.interrupts().nmi && !bus.interrupts().irq);
    assert_eq!(when(&mut bus, 300 * LINE, |bus| bus.nmi_flag), Some(start + 225 * LINE + 2));
    assert!(!bus.interrupts().nmi && !bus.interrupts().irq);
}

#[test]
fn a_reset_comes_after_what_the_picture_chips_had_still_to_do() {
    // All 128 objects are in the first lines, which is too many.
    let mut bus = bus();
    set(&mut bus, 0x2100, 0x0F);
    when(&mut bus, 10 * LINE, |_| false);
    let mut other = bus.clone();
    assert_eq!(other.load(0x213E) & 0x40, 0x40);
    for bus in [&mut bus, &mut other] {
        bus.reset();
        assert_eq!(bus.load(0x213E) & 0x40, 0x40);
    }
    assert_eq!(bus.ppu.hardware(), other.ppu.hardware());
}

#[test]
fn the_counters_can_be_latched_after_a_reset_whatever_wrio_had() {
    let mut bus = bus();
    set(&mut bus, 0x4201, 0x00);
    when(&mut bus, 10 * LINE, |_| false);
    bus.reset();
    when(&mut bus, 3 * LINE, |bus| bus.line.number == 2);
    assert_eq!(bus.load(0x4213), 0xFF);
    // The write that latched them is over, and this clears its flag.
    bus.load(0x213F);
    assert_eq!(bus.load(0x213F) & 0x40, 0);
    bus.load(0x2137);
    assert_eq!(bus.load(0x213D), 2);
    assert_eq!(bus.load(0x213F) & 0x40, 0x40);
}

fn bus_with_cx4() -> (Bus, Vec<u8>) {
    let mut file = rom(0x10_0000, Map::LoRom, 0xF3, 0);
    file[0x7FBF] = 0x10;
    (bus_of(&file, Video::Ntsc), file)
}

#[test]
fn a_chip_answers_in_its_places_and_gives_the_rom_while_it_is_quiet() {
    let (mut bus, file) = bus_with_cx4();
    stop_time(&mut bus);
    bus.write(0x00_6000, 0x12);
    bus.write(0x80_6BFF, 0x34);
    assert_eq!([bus.read(0x80_6000), bus.read(0x3F_6BFF)], [0x12, 0x34]);
    for (address, at) in [(0x00_8000, 0), (0x01_8123, 0x8123), (0x9F_FFFF, 0xF_FFFF)] {
        assert_eq!(bus.read(address), file[at], "{address:06X}");
    }
    // The console's own places stay its own.
    bus.write(0x7E_6000, 0x56);
    assert_eq!([bus.read(0x7E_6000), bus.read(0x00_6000)], [0x56, 0x12]);
    bus.open_bus = 0x78;
    assert_eq!(bus.read(0xC0_0000), 0x78);
}

#[test]
fn a_chips_interrupt_comes_by_itself_and_timeup_shows_only_the_consoles_timer() {
    let (mut bus, _) = bus_with_cx4();
    // It copies 16 bytes of ROM into its RAM, and then asks for an interrupt.
    for (address, value) in [
        (0x7F51, 0x00),
        (0x7F40, 0x00),
        (0x7F41, 0x80),
        (0x7F42, 0x00),
        (0x7F43, 16),
        (0x7F44, 0x00),
        (0x7F45, 0x00),
        (0x7F46, 0x60),
        (0x7F47, 0x00),
    ] {
        bus.store(address, value);
    }
    assert!(!bus.interrupts().irq);
    // Nobody looks at the chip until then.
    let start = bus.clock;
    let came = when(&mut bus, LINE, |bus| bus.chip_irq).expect("an interrupt");
    assert!(came > start);
    assert!(bus.interrupts().irq);
    assert_eq!(bus.load(0x4211) & 0x80, 0);
    // The console's own timer can come at the same time, and reading clears only that.
    bus.irq_flag = true;
    assert_eq!([bus.load(0x4211) & 0x80, bus.load(0x4211) & 0x80], [0x80, 0]);
    assert!(bus.interrupts().irq);
    bus.store(0x7F51, 0x01);
    assert!(!bus.interrupts().irq);
}

#[test]
fn only_the_chip_gives_the_ram_that_it_can_still_have_to_write_to() {
    // A GSU-1 has no difference between banks $70 and $F0.
    for (kind, mask, banks) in [(0x15, 0x7F, 0x70..=0x71), (0x35, 0xFF, 0x40..=0x4F)] {
        let file = rom(0x10_0000, Map::LoRom, kind, 5);
        let mut bus = bus_of(&file, Video::Ntsc);
        assert!(bus.places_vec().iter().all(|place| !matches!(place, Place::Ram(_))));
        stop_time(&mut bus);
        set(&mut bus, 0x2226, 0x80);
        for bank in 0x40..=0xFF {
            bus.cartridge.ram_mut()[5] = 0x11;
            bus.store(bank << 16 | 5, 0x22);
            let written = bus.cartridge.ram_mut()[5] == 0x22;
            assert_eq!(written, banks.contains(&(bank & mask)), "{kind:02X} {bank:02X}");
        }
    }
}

/// A bus with a chip in its cartridge, and the ROM. Each byte of the ROM is another one.
fn with_chip(map: Map, kind: u8, size: usize, ram: u8) -> (Bus, Vec<u8>) {
    let mut file = rom(size, map, kind, ram);
    let header = if map == Map::LoRom { 0x7FB0 } else { 0xFFB0 };
    for (at, byte) in
        file.iter_mut().enumerate().filter(|(at, _)| !(header..header + 80).contains(at))
    {
        *byte = (at ^ at >> 8 ^ at >> 16).wrapping_mul(0x9D) as u8;
    }
    file[header + 15] = 0;
    (bus_of(&file, Video::Ntsc), file)
}

#[test]
fn a_dsp1_has_its_two_registers_and_leaves_the_rest_of_the_cartridge() {
    for (map, kind, size, ram, data, status) in [
        (Map::LoRom, 0x03, 0x10_0000, 0, 0x30_8000, 0x3F_FFFF),
        (Map::LoRom, 0x05, 0x18_0000, 3, 0xE0_0000, 0xE0_4000),
        (Map::HiRom, 0x05, 0x10_0000, 3, 0x00_6000, 0x1F_7FFF),
    ] {
        let (mut bus, _) = with_chip(map, kind, size, ram);
        let mut plain = with_chip(map, if ram == 0 { 0 } else { 2 }, size, ram).0;
        stop_time(&mut bus);
        for (page, (place, plain)) in bus.places_vec().iter().zip(plain.places_vec()).enumerate() {
            let address = (page << PAGE_BITS) as u32;
            let bank = address >> 16 & 0x7F;
            let is_its = match map {
                Map::LoRom if size > 0x10_0000 => bank == 0x60 && address & 0x8000 == 0,
                Map::LoRom => (0x30..0x40).contains(&bank) && address & 0x8000 != 0,
                _ => bank < 0x20 && address & 0xE000 == 0x6000,
            };
            assert_eq!(*place, if is_its { Place::Chip } else { plain }, "{address:06X}");
        }
        // $4000 * $2000 / 2^15, with a wait before each transfer.
        for value in [0x00, 0x00, 0x40, 0x00, 0x20] {
            bus.clock += 100;
            assert_eq!(bus.load(status) & 0x80, 0x80);
            bus.store(data, value);
        }
        bus.clock += 100;
        assert_eq!([bus.load(data), bus.load(data)], [0x00, 0x10]);
        assert_eq!(bus.chip.as_ref().and_then(Chip::unknown), None);
        bus.clock += 100;
        bus.store(data, 0x02);
        let unknown = bus.chip.as_ref().and_then(Chip::unknown).expect("a missing command");
        assert!(unknown.starts_with("first missing command 02, not answered: 02"), "{unknown}");
        let _ = plain.load(0);
    }
}

#[test]
fn a_dma_gets_what_the_sdd1_decompresses_and_an_hdma_does_not() {
    let (mut bus, file) = with_chip(Map::LoRom, 0x43, 0x10_0000, 0);
    stop_time(&mut bus);
    // What the chip itself gives for the same writes, which its own tests check.
    let mut chip = snes_sdd1::Sdd1::new();
    let channel = [0x08, 0x80, 0x10, 0x00, 0xC1, 0x40, 0x00];
    for (at, value) in (0x4310..).zip(channel) {
        chip.watch(at, value);
    }
    chip.write(0x4800, 0x02, &mut []);
    chip.write(0x4801, 0x02, &mut []);
    let expected: Vec<u8> =
        (0..0x40).map(|_| chip.dma_read(1, 0xC1_0010, &file).expect("a byte")).collect();

    let run = |bus: &mut Bus, armed| {
        set_channel(bus, 1, &channel);
        set(bus, 0x4800, 0x02);
        set(bus, 0x4801, armed);
        for (at, value) in [(0x2181, 0x00), (0x2182, 0x10), (0x2183, 0x00)] {
            set(bus, at, value);
        }
        bus.dma.start(0x02);
        bus.run_dma(8);
        bus.main_memory_mut()[0x1000..0x1040].to_vec()
    };
    let start = bus.clock;
    assert_eq!(run(&mut bus, 0x02), expected);
    let time = bus.clock - start;
    assert_eq!(bus.load(0x4801), 0, "it is done");
    // Without it, the address stays, and it takes the same time.
    bus.clock = start;
    assert_eq!(run(&mut bus, 0x00), [file[0x1_0010]; 0x40]);
    assert_eq!(bus.clock - start, time);
    // A read by the processor is never decompressed.
    set(&mut bus, 0x4801, 0x02);
    assert_eq!(bus.load(0xC1_0010), file[0x1_0010]);
    assert_eq!(bus.load(0x00_8123), file[0x0123]);
}

#[test]
fn an_spc7110_has_its_registers_rom_and_ram() {
    let (mut bus, file) = with_chip(Map::HiRom, 0xF5, 0x20_0000, 3);
    stop_time(&mut bus);
    assert_eq!(bus.load(0x00_8123), file[0x8123]);
    assert_eq!(bus.load(0xC1_2345), file[0x1_2345]);
    assert_eq!(bus.load(0xD1_2345), file[0x11_2345]);
    assert_eq!(bus.load(0x40_0000), bus.open_bus);
    // The RAM has to be turned on.
    bus.store(0x6000, 0x12);
    bus.store(0x4830, 0x80);
    let before = bus.load(0x6000);
    bus.store(0x6000, 0x34);
    assert_eq!((before, bus.load(0x6000)), (0xFF, 0x34));
    // $1234 * $0056
    for (at, value) in (0x4820..).zip([0x34, 0x12]) {
        bus.store(at, value);
    }
    bus.store(0x4824, 0x56);
    bus.store(0x4825, 0x00);
    let product = [0x4828, 0x4829, 0x482A, 0x482B].map(|at| bus.load(at));
    assert_eq!(u32::from_le_bytes(product), 0x1234 * 0x56);
    // Only a cartridge with the clock has that.
    assert!(bus.chip.as_mut().is_some_and(|chip| chip.kept(0).is_none()));
    let (mut bus, _) = with_chip(Map::HiRom, 0xF9, 0x20_0000, 3);
    assert!(bus.chip.as_mut().is_some_and(|chip| chip.kept(0).is_some()));
}

#[test]
fn an_obc1_has_the_ram_at_6000_and_leaves_the_rom() {
    let (mut bus, file) = with_chip(Map::LoRom, 0x25, 0x10_0000, 3);
    stop_time(&mut bus);
    let plain = with_chip(Map::LoRom, 0, 0x10_0000, 0).0;
    for (page, (place, plain)) in bus.places_vec().iter().zip(plain.places_vec()).enumerate() {
        let address = (page << PAGE_BITS) as u32;
        let is_its = address & 0x40_E000 == 0x6000;
        assert_eq!(*place, if is_its { Place::Chip } else { plain }, "{address:06X}");
    }
    assert_eq!(bus.load(0x81_8123), file[0x8123]);
    // Sprite 5 has bits 2 and 3 of the second byte.
    for (register, value) in [(0x7FF5, 1), (0x7FF6, 5), (0x7FF2, 0x42), (0x7FF4, 0x02)] {
        bus.store(0x80_0000 | register, value);
    }
    assert_eq!([bus.load(0x3F_7816), bus.load(0x7A01)], [0x42, 0xF0 | 0x0B]);
    assert_eq!(bus.cartridge.battery().map(|ram| ram[0x1816]), Some(0x42));
}

#[test]
fn an_s_rtc_has_two_registers_and_leaves_the_rest_of_the_cartridge() {
    let (mut bus, _) = with_chip(Map::HiRom, 0x55, 0x10_0000, 3);
    stop_time(&mut bus);
    let plain = with_chip(Map::HiRom, 2, 0x10_0000, 3).0;
    assert_eq!(bus.places_vec(), plain.places_vec());
    for value in [0xE, 4, 0xD, 0xE, 0, 5, 4, 3, 2, 1, 2, 1, 1, 8, 5, 9, 9, 0xD] {
        bus.store(0x2801, value);
    }
    let read: [u8; 14] = std::array::from_fn(|_| bus.load(0x80_2800));
    assert_eq!(read, [0xF, 5, 4, 3, 2, 1, 2, 1, 1, 8, 5, 9, 9, 5]);
    assert_eq!(bus.load(0x2801), bus.open_bus);
    assert!(bus.clock_written);
}

#[test]
fn a_chip_that_has_the_cartridge_leaves_nothing_to_the_plain_map() {
    for (kind, sub, size) in [
        (0xF3, 0x10, 0x10_0000),
        (0x15, 0, 0x10_0000),
        (0x15, 0, 0x20_0000),
        (0x35, 0, 0x10_0000),
        (0x45, 0, 0x10_0000),
        (0xF5, 0, 0x20_0000),
    ] {
        let mut file = rom(size, Map::LoRom, kind, 5);
        file[0x7FBF] = sub;
        let bus = bus_of(&file, Video::Ntsc);
        let places = bus.places_vec();
        for (page, place) in places.iter().enumerate() {
            let address = page << PAGE_BITS;
            assert!(!matches!(place, Place::Rom(_) | Place::Ram(_)), "{kind:02X}: {address:06X}");
        }
        let is_chips =
            |place: &Place| matches!(place, Place::Chip | Place::ChipRom(_) | Place::ChipRam(_));
        assert!(places.iter().any(is_chips));
        // The Cx4 has all of the cartridge's addresses, and says itself where nothing is.
        assert_eq!(places.contains(&Place::Open), kind != 0xF3, "{kind:02X}");
    }
}

#[test]
fn a_game_without_a_chip_has_no_time_for_one() {
    let bus = bus();
    assert!(bus.chip.is_none() && bus.chip_at == NEVER);
    let is_chips =
        |place: &Place| matches!(place, Place::Chip | Place::ChipRom(_) | Place::ChipRam(_));
    assert!(!bus.places_vec().iter().any(is_chips));
}

/// The kinds of cartridges whose chip has everything: the kind, the kind below it, the size, registers
/// that are written with any value, and others that start something.
type Kind = (u8, u8, usize, std::ops::Range<u32>, &'static [u32]);

const BEHIND_CHIPS: [Kind; 6] = [
    (0xF3, 0x10, 0x10_0000, 0x7F40..0x7F60, &[0x7F47, 0x7F48, 0x7F4F, 0x7F53]),
    (0x15, 0, 0x10_0000, 0x3000..0x3040, &[0x303A, 0x303A, 0x301F, 0x301F, 0x3030]),
    (0x15, 0, 0x18_0000, 0x3000..0x3040, &[0x303A, 0x303A, 0x301F, 0x301F, 0x3030]),
    (0x35, 0, 0x18_0000, 0x2200..0x2240, &[0x2220, 0x2221, 0x2222, 0x2223]),
    (0x45, 0, 0x18_0000, 0x4800..0x4808, &[0x4804, 0x4805, 0x4806, 0x4807]),
    (0xF5, 0, 0x30_0000, 0x4830..0x4834, &[0x4830, 0x4831, 0x4832, 0x4833]),
];

/// Numbers that look random, below a limit.
fn numbers(mut seed: u32) -> impl FnMut(u32) -> u32 {
    move |below| {
        seed = seed.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
        (seed >> 8) % below
    }
}

#[test]
fn what_is_read_and_written_without_the_chip_is_what_the_chip_gives() {
    for (kind, sub, size, registers, starts) in BEHIND_CHIPS {
        let mut file = rom(size, Map::LoRom, kind, 5);
        file[0x7FBF] = sub;
        let mut random = numbers(size as u32 + u32::from(kind));
        // Code, so that the chips do something for longer.
        file[0x1_0000..0x9_0000].fill_with(|| random(256) as u8 | 1);
        let mut bus = bus_of(&file, Video::Ntsc);
        // How often the chip was not asked, and how often it was asked for the same kind of place.
        let mut direct = [0; 2];
        let mut asked = [0; 2];
        let mut found = 0;
        for _ in 0..6000 {
            match random(4) {
                0 => set(
                    &mut bus,
                    registers.start + random(registers.len() as u32),
                    random(256) as u8,
                ),
                1 => set(&mut bus, starts[random(starts.len() as u32) as usize], random(256) as u8),
                _ => {}
            }
            bus.clock += u64::from(random(60));
            bus.pause_dma();
            for _ in 0..4 {
                let page = random(PAGES as u32);
                let address = page << PAGE_BITS | random(1 << PAGE_BITS);
                if bus.place_at(page as usize) == Place::ChipNew {
                    bus.load(page << PAGE_BITS);
                    found += 1;
                }
                let (which, plain) = match bus.place_at(page as usize) {
                    Place::ChipRom(_) => (0, bus.chip_left.rom),
                    Place::ChipRam(_) => (1, bus.chip_left.ram),
                    _ => continue,
                };
                let counts = if plain { &mut direct } else { &mut asked };
                counts[which] += 1;
                let mut chip = bus.chip.clone().unwrap();
                let mut ram = bus.cartridge.ram_mut().to_vec();
                let (clock, writes) = (bus.clock, random(2) != 0);
                if writes {
                    chip.write(address, 0x5A, clock, &file, &mut ram);
                    bus.store(address, 0x5A);
                }
                let given = chip.read(address, clock, &file, &mut ram).unwrap_or(bus.open_bus);
                assert_eq!(bus.load(address), given, "{kind:02X}: {address:06X}");
                // Nothing else is different either.
                chip.run_to(clock, &file, &mut ram);
                bus.run_chip();
                assert!(bus.chip.as_ref() == Some(&chip), "{kind:02X}: {address:06X}");
                assert!(bus.cartridge.ram_mut() == ram, "{kind:02X}: {address:06X}");
            }
        }
        assert!(direct[0] > 1000, "{kind:02X}: {direct:?}");
        assert!(found > 1000 || matches!(kind, 0xF3 | 0x15), "{kind:02X}: {found}");
        // These can take the ROM or the RAM, and have something to write to.
        assert!(!matches!(kind, 0xF3 | 0x15) || asked[0] > 100, "{kind:02X}: {asked:?}");
        assert!(kind != 0x15 || direct[1] > 100 && asked[1] > 100, "{direct:?}, {asked:?}");
    }
}

#[test]
fn a_chip_that_is_left_alone_gives_the_same_as_one_that_runs_before_each_access() {
    for (kind, sub, size, registers, starts) in BEHIND_CHIPS {
        let mut random = numbers(size as u32 + 7 * u32::from(kind));
        let mut file = rom(size, Map::LoRom, kind, 5);
        file[0x7FBF] = sub;
        let code = &mut file[..0x7F00];
        if kind == 0x35 {
            // It waits for the main processor, then counts and tells it, and so on.
            let wait = [0xAD, 0, 0x30, 0xF0, 0xFB, 0xEE, 1, 0x30, 0xA9, 0x81, 0x8D, 0x09, 0x22];
            code[..4].copy_from_slice(&[0xA9, 0xFF, 0x8D, 0x2A]);
            code[4..7].copy_from_slice(&[0x22, 0x80, 0x00]);
            code[7..20].copy_from_slice(&wait);
            code[20..22].copy_from_slice(&[0x80, 0xF1]);
        } else {
            // No STOP at first, so that a Super FX runs for long.
            code.fill_with(|| random(255) as u8 + 1);
            code.iter_mut().step_by(301).for_each(|byte| *byte = 0);
        }
        let mut exact = bus_of(&file, Video::Ntsc);
        for (address, value) in [
            (0x2203, 0x00),
            (0x2204, 0x80),
            (0x2229, 0xFF),
            (0x2226, 0x80),
            (0x2201, 0xA0),
            (0x2200, 0x00),
        ] {
            if kind == 0x35 {
                set(&mut exact, address, value);
            }
        }
        let mut other = exact.clone();
        let (mut interrupts, mut late) = (0, 0);
        for _ in 0..8000 {
            let clocks = [1, 8, 60, 3000][random(4) as usize];
            let clocks = u64::from(1 + random(clocks));
            let (address, value) = match (random(32), kind) {
                (0, 0x35) => (0x2202, Some(0x80)),
                (1, 0x35) => (0x3000, Some(random(2) as u8)),
                (0, 0x15) => {
                    (registers.start + random(registers.len() as u32), Some(random(256) as u8))
                }
                // It has the ROM and the RAM, without any prefixes that were left.
                (1, 0x15) => (0x303A, Some(random(256) as u8 | 0x18)),
                (2 | 3, 0x15) => (0x301F, Some(0x80 + random(0x7F) as u8)),
                (0, _) => (starts[random(starts.len() as u32) as usize], Some(random(256) as u8)),
                (4..=12, 0x15) => (0x3030, None),
                (13, 0x15) => (0x3031, None),
                (14, 0x15) => (0x3037, Some(random(2) as u8 * 0x20)),
                (4..=12, 0x35) => ([0x2300, 0x3001, 0x6000, 0xFFEE][random(4) as usize], None),
                _ => (random(1 << 22) | 0x8000, None),
            };
            let does = |bus: &mut Bus| {
                let read = match value {
                    Some(value) => {
                        bus.store(address, value);
                        None
                    }
                    None => Some(bus.load(address)),
                };
                bus.sync();
                (read, bus.clock)
            };
            for bus in [&mut exact, &mut other] {
                bus.clock += clocks;
                bus.pause_dma();
            }
            exact.run_chip();
            assert_eq!(exact.interrupts(), other.interrupts(), "{kind:02X}: {}", exact.clock);
            late += u32::from(exact.chip != other.chip);
            assert_eq!(does(&mut exact), does(&mut other), "{kind:02X}: {address:06X} {value:?}");
            interrupts += u32::from(exact.chip_irq);
            if random(20) == 0 {
                other.run_chip();
                assert!(exact.chip == other.chip, "{kind:02X}: {}", exact.clock);
                assert!(exact.cartridge.ram_mut() == other.cartridge.ram_mut());
            }
        }
        println!("{kind:02X}: {interrupts} with an interrupt, {late} late or ahead");
        assert!(
            !matches!(kind, 0x15 | 0x35) || interrupts > 100 && late > 1000,
            "{interrupts} {late}"
        );
    }
}

#[test]
fn two_bytes_of_the_program_are_read_as_one_after_the_other_also_when_something_is_due() {
    let data: Vec<u8> = (0..0x8000_u32).map(|at| ((at * 0x9D) >> 3) as u8).collect();
    let mut bus = bus_with(&data, Video::Ntsc);
    // Each line, an HDMA from the ROM changes main memory where a program can be.
    set_channel(&mut bus, 7, &[0x00, 0x80, 0x00, 0x80, 0x01]);
    set(&mut bus, 0x420C, 0x80);
    set(&mut bus, 0x4207, 0x50);
    set(&mut bus, 0x4200, 0xB0);
    let (mut seed, mut changed, mut at_once) = (1_u32, 0, 0);
    let mut random = |below: u32| {
        seed = seed.wrapping_mul(0x915F_77F5).wrapping_add(0x3C6E_F35F);
        (seed >> 12) % below
    };
    for _ in 0..12_000 {
        if random(8) == 0 {
            set(&mut bus, 0x420D, random(2) as u8);
        }
        if random(50) == 0 {
            // A DMA to main memory, which starts after one more cycle.
            set_channel(&mut bus, 0, &[0x00, 0x80, random(256) as u8, 0x80, 0x01, 8, 0]);
            set(&mut bus, 0x420B, 0x01);
        }
        // Where both can change it, the start of memory, the ROM, all else, and the ends of pages.
        let port = bus.main_address;
        let address = match random(6) {
            0 | 1 => 0x7E_0000 + port.saturating_sub(random(3)) % 0xFFFF,
            2 => random(0x2000),
            3 => [0x00_8000, 0x80_8000][random(2) as usize] + random(0x8000),
            4 => random(0x800) << 13 | 0x1FFF,
            _ => [0x00_4016, 0x00_4210, 0x00_5000, 0x7F_FFFE][random(4) as usize],
        };
        let high = address & 0xFF_0000 | (address + 1) & 0xFFFF;
        let mut one = bus.clone();
        let in_memory = (address >> 16 == 0x7E).then_some(address as usize & 0xFFFF);
        let was = in_memory.map(|at| [bus.main[at], bus.main[at + 1]]);
        let is_plain =
            matches!(bus.place_at((address >> PAGE_BITS) as usize), Place::Main(_) | Place::Rom(_));
        let quiet = bus.clock + bus.clocks(address) < bus.next;
        at_once += u32::from(is_plain && quiet && address & OFFSET != OFFSET);
        let bytes = [one.read(address), one.read(high)];
        changed += u32::from(was.is_some_and(|was| was != bytes));
        assert_eq!(bus.read_program(address, high).to_le_bytes(), bytes, "{address:06X}");
        assert_eq!((bus.clock, bus.cycles, bus.open_bus), (one.clock, one.cycles, one.open_bus));
        assert_eq!((bus.next, bus.event, bus.frames), (one.next, one.event, one.frames));
        assert_eq!((bus.nmi_flag, bus.irq_flag), (one.nmi_flag, one.irq_flag));
        assert_eq!((&bus.dma, bus.main_address), (&one.dma, one.main_address));
        assert!(bus.main == one.main, "{address:06X}");
        (0..random(6)).for_each(|_| bus.idle());
    }
    // There were many of both kinds, and some bytes changed before they were read.
    assert!(changed > 20 && at_once > 3000, "{changed} {at_once}");
}
