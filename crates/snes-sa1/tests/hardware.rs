//! Arithmetic, bit reading, DMA and character conversion, with programs.

mod common;

use common::{Machine, Random, copy_all, store_all};
use snes_sa1::{LONGEST_STEP, Uses};

fn words(writes: &[(u16, u16)]) -> Vec<u8> {
    let bytes = writes.iter().flat_map(|&(register, word)| {
        let [low, high] = word.to_le_bytes();
        [(register, low), (register + 1, high)]
    });
    store_all(&bytes.collect::<Vec<_>>())
}

#[test]
fn a_program_multiplies_divides_and_adds_up() {
    let results: [(u16, u16); 6] = std::array::from_fn(|at| (0x2306 + at as u16, at as u16));
    for (mode, a, b, count, expected) in [
        (0, -1234_i16, 567_u16, 1, (-1234_i64 * 567) as u32 as u64),
        (1, -7, 3, 1, 2 << 16 | 0xFFFD), // -3, and 2 are left.
        (1, 7, 0, 1, 0),
        (1, -32768, 0xFFFF, 1, 0x7FFF << 16 | 0xFFFF),
        (2, -300, 200, 3, (-180_000_i64) as u64 & 0xFF_FFFF_FFFF),
    ] {
        let mut program = store_all(&[(0x2250, mode)]);
        for _ in 0..count {
            program.extend(words(&[(0x2251, a as u16), (0x2253, b)]));
        }
        program.extend([0xEA; 3]); // Three NOPs: 6 cycles.
        program.extend(copy_all(&results.map(|(from, to)| (from, 0x3000 + to))));
        let mut machine = Machine::new(&program, &[], &[]);
        machine.start();
        machine.run_to_stop();
        let seen = (0x3000..0x3005).rev().fold(0, |all, at| all << 8 | u64::from(machine.read(at)));
        assert_eq!((seen, machine.read(0x3005)), (expected, 0), "{mode} {a} {b}");
    }
}

#[test]
fn a_program_that_reads_a_product_too_soon_gets_the_one_before() {
    for (nops, done) in [(0, false), (1, true)] {
        let mut program = words(&[(0x2251, 10), (0x2253, 7)]);
        program.extend(store_all(&[(0x2253, 9)]));
        // LDA #0, STA $2254, NOPs, LDA $2306: the read is 4 cycles after the write, and more with
        // NOPs.
        program.extend(store_all(&[(0x2254, 0)]));
        program.extend(vec![0xEA; nops]);
        program.extend(copy_all(&[(0x2306, 0x3000)]));
        let mut machine = Machine::new(&program, &[], &[]);
        machine.start();
        machine.run_to_stop();
        assert_eq!(machine.read(0x3000), if done { 90 } else { 70 });
    }
}

#[test]
fn a_program_reads_bits_in_both_modes() {
    let bytes = Random(8).bytes(64);
    let stream = |place: usize| {
        let word = u32::from_le_bytes(bytes[place / 8..place / 8 + 4].try_into().unwrap());
        (word >> (place % 8)) as u8
    };
    for mode in [0x00, 0x80] {
        // $012340 in the ROM, whatever the blocks are.
        let mut program =
            store_all(&[(0x2258, mode | 5), (0x2259, 0x40), (0x225A, 0x23), (0x225B, 0x01)]);
        let mut expected = Vec::new();
        let mut place = 0;
        for index in 0..30 {
            expected.push(stream(place));
            program.extend(copy_all(&[(0x230C, 0x3000 + index), (0x230D, 0x3100)]));
            if mode == 0 {
                let length = index as u8 % 16;
                program.extend(store_all(&[(0x2258, length)]));
                place += if length == 0 { 16 } else { usize::from(length) };
            } else {
                place += 5;
            }
        }
        let mut machine = Machine::new(&program, &[], &[]);
        machine.rom[0x1_2340..0x1_2380].copy_from_slice(&bytes);
        machine.write_all(&[(0x2221, 7), (0x2222, 5)]);
        machine.start();
        machine.run_to_stop();
        let seen: Vec<_> = (0x3000..0x301E).map(|address| machine.read(address)).collect();
        assert_eq!(seen, expected);
    }
}

/// Where a byte of a DMA is in its memory.
fn at(memory: u8, start: u32, index: u32) -> usize {
    match memory {
        0 => (start + index) as usize,
        1 => ((start + index) & 0x3_FFFF) as usize,
        _ => ((start + index) & 0x7FF) as usize,
    }
}

#[test]
fn normal_dma_moves_every_byte_at_its_speed_and_then_sets_its_flag() {
    // Sources: 0 ROM, 1 BW-RAM, 2 I-RAM. The bit of the destination is for BW-RAM.
    for (source, to_bw_ram, clocks) in [(0, 0, 2), (0, 4, 4), (1, 0, 4), (2, 4, 4)] {
        for (round, length) in [1_u32, 2, 77, 300, 900].into_iter().enumerate() {
            let mut machine = Machine::new(&[0xCB, 0x80, 0xFD], &[], &[]);
            let mut random = Random(u64::from(length) + 10);
            for byte in &mut machine.rom[0x8000..] {
                *byte = random.byte();
            }
            machine.ram = random.bytes(0x4_0000);
            let from: u32 = match source {
                0 => 0x1_2345,
                1 => 0x3_FFF0, // It goes over the end.
                _ => 0x123,
            };
            let to: u32 = if to_bw_ram != 0 { 0x3_FE80 } else { 0x600 };
            let in_rom = [0xC0_0000 | from, 0x02_8000 | from & 0x7FFF][round % 2];
            let address = if source == 0 { in_rom } else { from };
            let [s0, s1, s2, _] = address.to_le_bytes();
            let [d0, d1, d2, _] = to.to_le_bytes();
            let [l0, l1, ..] = length.to_le_bytes();
            let control = 0x80 | to_bw_ram | source;
            let mut program = store_all(&[
                (0x220A, 0x20),
                (0x2230, control),
                (0x2232, s0),
                (0x2233, s1),
                (0x2234, s2),
                (0x2238, l0),
                (0x2239, l1),
                (0x2235, d0),
                (0x2236, d1),
            ]);
            if to_bw_ram != 0 {
                program.extend(store_all(&[(0x2237, d2)]));
            }
            // WAI, LDA $2301, LDA #$20, STA $220B, STP. The handler is never called, as I is set.
            program.extend([0xCB, 0xAD, 0x01, 0x23, 0xA9, 0x20, 0x8D, 0x0B, 0x22, 0xDB]);
            machine.rom[20..20 + program.len()].copy_from_slice(&program);
            for (address, byte) in (0x3100..0x3500).zip(random.bytes(0x400)) {
                machine.write(address, byte);
            }
            let before = machine.clone();
            let byte = |index| match source {
                0 => before.rom[at(0, from, index)],
                1 => before.ram[at(1, from, index)],
                _ => before.chip.i_ram()[at(2, from, index)],
            };
            let seen = |machine: &Machine, index| {
                if to_bw_ram != 0 {
                    machine.ram[at(1, to, index)]
                } else {
                    machine.chip.i_ram()[at(2, to, index)]
                }
            };
            machine.start();
            // Only bytes that change can be timed.
            let changes = |index| byte(index) != seen(&before, index);
            let first = (0..length).find(|&index| changes(index)).expect("a byte differs");
            let end = (0..length).rev().find(|&index| changes(index)).expect("a byte differs");
            let start = machine.run_until(|machine| seen(machine, first) == byte(first));
            let stop = match first == end {
                true => start,
                false => machine.run_until(|machine| seen(machine, end) == byte(end)),
            };
            assert_eq!(stop - start, u64::from(end - first) * clocks, "{source} {to_bw_ram}");
            machine.run_to_stop();
            for index in 0..length {
                assert_eq!(seen(&machine, index), byte(index), "{source} {to_bw_ram} {index}");
            }
            // It woke the program, and A still has $20 from clearing the flag.
            assert_eq!(machine.chip.processor().a & 0xFF, 0x20);
            // Nothing else has changed.
            let mut others = before.ram.clone();
            if to_bw_ram != 0 {
                (0..length).for_each(|index| others[at(1, to, index)] = byte(index));
            }
            assert!(machine.ram == others);
        }
    }
}

#[test]
fn dma_gives_the_sa1_an_interrupt_at_its_end() {
    let mut program = store_all(&[
        (0x220A, 0x20),
        // From BW-RAM. The processor stops for a DMA from the ROM.
        (0x2230, 0x81),
        (0x2234, 0x00),
        (0x2238, 0x00),
        (0x2239, 0x01),
        (0x2235, 0x00),
        (0x2236, 0x06),
    ]);
    program.extend([0x58, 0xEE, 0x00, 0x30, 0x80, 0xFB]); // CLI, loop: INC $3000, BRA loop
    // LDA $2301, STA $3001, LDA $36FF, STA $3002, STP
    let irq = [0xAD, 0x01, 0x23, 0x8D, 0x01, 0x30, 0xAD, 0xFF, 0x36, 0x8D, 0x02, 0x30, 0xDB];
    let mut machine = Machine::new(&program, &[], &irq);
    machine.ram = vec![0; 0x4_0000];
    machine.ram[0xFF] = 0x5A;
    machine.start();
    machine.run_to_stop();
    assert_eq!(machine.read(0x3001), 0x20);
    assert_eq!(machine.read(0x3002), 0x5A);
    // 256 bytes take 1,024 clocks, and each pass 18. So the program ran on.
    assert!((50..60).contains(&machine.read(0x3000)), "{}", machine.read(0x3000));
}

/// What starts a DMA.
fn start_dma(control: u8, from: u32, to: u32, length: u16) -> Vec<u8> {
    let ([s0, s1, s2, _], [d0, d1, d2, _]) = (from.to_le_bytes(), to.to_le_bytes());
    let [l0, l1] = length.to_le_bytes();
    let mut program = store_all(&[(0x2230, control), (0x2232, s0), (0x2233, s1), (0x2234, s2)]);
    program.extend(store_all(&[(0x2238, l0), (0x2239, l1), (0x2235, d0), (0x2236, d1)]));
    program.extend(store_all(&[(0x2237, d2)]));
    program
}

/// Jumpin' Derby starts one DMA after another, and turns DMA off right after each start.
#[test]
fn the_processor_stops_for_a_dma_from_the_rom_so_that_all_of_its_bytes_move() {
    let parts =
        [(0xC1_2345, 0x40_0100, 576), (0x02_A000, 0x40_1000, 320), (0xC1_0000, 0x40_2000, 16)];
    let mut program = Vec::new();
    for (from, to, length) in parts {
        program.extend(start_dma(0x84, from, to, length));
        program.extend(store_all(&[(0x2230, 0x00)]));
    }
    let mut machine = Machine::new(&program, &[], &[]);
    let mut random = Random(9);
    for byte in &mut machine.rom[0x8000..] {
        *byte = random.byte() | 1;
    }
    machine.ram = vec![0; 0x4_0000];
    machine.start();
    machine.run_to_stop();
    let mut expected = vec![0; 0x4_0000];
    for ((_, to, length), from) in parts.into_iter().zip([0x1_2345, 0x1_2000, 0x1_0000]) {
        let (to, length) = (to as usize & 0x3_FFFF, usize::from(length));
        expected[to..][..length].copy_from_slice(&machine.rom[from..][..length]);
    }
    assert!(machine.ram == expected);
}

#[test]
fn the_processor_goes_on_during_a_dma_between_the_memories() {
    for (control, from, to, stops) in
        [(0x84, 0xC1_2345, 0x40_0100, true), (0x86, 0x100, 0x40_0100, false)]
    {
        let mut program = start_dma(control, from, to, 200);
        program.extend(store_all(&[(0x3000, 0x77)]));
        let mut machine = Machine::new(&program, &[], &[]);
        machine.rom[0x8000..].fill(0x11);
        machine.ram = vec![0; 0x4_0000];
        for address in 0x3100..0x3200 {
            machine.write(address, 0x11);
        }
        machine.start();
        let mark = machine.run_until(|machine| machine.chip.i_ram()[0] == 0x77);
        let last = machine.ram[0x100 + 199] == 0x11;
        assert_eq!(last, stops, "{control:02x} at {mark}");
        machine.run_to_stop();
    }
}

#[test]
fn dma_that_cannot_be_moves_nothing() {
    for (control, length, flag) in [
        (0x00, 5, 0x00), // It is off.
        (0x83, 5, 0x00), // A reserved source.
        (0x82, 5, 0x00), // I-RAM to itself.
        (0x80, 0, 0x20), // No bytes.
    ] {
        let mut program = store_all(&[(0x2230, control), (0x2238, length)]);
        program.extend(store_all(&[(0x2235, 0x00), (0x2236, 0x06), (0x2237, 0x00)]));
        program.extend([0xEA; 50]);
        program.extend(copy_all(&[(0x2301, 0x3000)]));
        let mut machine = Machine::new(&program, &[], &[]);
        machine.start();
        machine.run_to_stop();
        assert_eq!(machine.read(0x3000), flag, "{control:02x}");
        assert!(machine.chip.i_ram()[0x600..0x610].iter().all(|&byte| byte == 0));
    }
}

/// A tile, as the SNESdev Wiki's "Tiles" has it: in each 16 bytes, a row has one byte of each of
/// two planes.
fn tile(dot: impl Fn(usize, usize) -> u8, depth: usize) -> Vec<u8> {
    let mut bytes = vec![0; depth * 8];
    for y in 0..8 {
        for x in 0..8 {
            for plane in 0..depth {
                let bit = dot(x, y) >> plane & 1;
                bytes[plane / 2 * 16 + y * 2 + plane % 2] |= bit << (7 - x);
            }
        }
    }
    bytes
}

#[test]
fn type_1_gives_the_main_processors_dma_the_bitmap_as_tiles() {
    let mut random = Random(21);
    for (colours, depth) in [(0, 8_usize), (1, 4), (2, 2)] {
        for width in 0..6_u8 {
            let columns = 1 << width;
            let size = depth * 8;
            let row = columns * size;
            // A row of the bitmap that is not the first.
            let start = row * (random.below((0x4_0000 / row) as u64 / 2) as usize);
            let buffer = 0x300 & !(size * 2 - 1);
            let mut machine = Machine::writing(&[(0x2230, 0x30)]);
            machine.ram = random.bytes(0x4_0000);
            let ram = machine.ram.clone();
            let dot = |x: usize, y: usize| {
                let bit = start * 8 + (y * columns * 8 + x) * depth;
                (u16::from(ram[bit / 8]) >> (bit % 8)) as u8 & ((1_u16 << depth) - 1) as u8
            };
            machine.write(0x2201, 0x20);
            machine.start();
            machine.run_to_stop();
            let [s0, s1, s2, _] = (start as u32).to_le_bytes();
            let [d0, d1, ..] = (buffer as u32).to_le_bytes();
            machine.write_all(&[
                (0x2232, s0),
                (0x2233, s1),
                (0x2234, s2),
                (0x2231, width << 2 | colours),
                (0x2235, d0),
            ]);
            assert_eq!(machine.read(0x40_0000 + start as u32), ram[start]);
            machine.write(0x2236, d1);
            let written = machine.clock;
            let ready = written + size as u64 * 4;
            assert!(!machine.chip.irq());
            assert_eq!(machine.chip.next_event(), Some(ready));
            assert_eq!(machine.run_until(|machine| machine.chip.irq()), ready);
            assert_eq!(machine.read(0x2300), 0x20);
            // The first tile is there, also without a read.
            let first = tile(dot, depth);
            assert_eq!(machine.chip.i_ram()[buffer..buffer + size], first);
            machine.write(0x2202, 0x20);
            assert!(!machine.chip.irq());

            // The DMA reads several rows of tiles at once, from the bitmap's own address.
            let count = (columns * 3).min((0x4_0000 - start) / size);
            for index in 0..count {
                let (column, line) = (index % columns, index / columns);
                let expected = tile(|x, y| dot(column * 8 + x, line * 8 + y), depth);
                for (byte, &expected) in expected.iter().enumerate() {
                    let address = 0x40_0000 + start + index * size + byte;
                    assert_eq!(machine.read(address as u32), expected, "{depth} {columns} {index}");
                }
                let half = buffer + index % 2 * size;
                assert_eq!(machine.chip.i_ram()[half..half + size], expected);
            }
            // They can be read in any order.
            for _ in 0..50 {
                let (column, line) = (random.below(columns as u64) as usize, 1);
                let expected = tile(|x, y| dot(column * 8 + x, line * 8 + y), depth);
                let byte = random.below(size as u64) as usize;
                let address = 0x40_0000 + start + (line * columns + column) * size + byte;
                assert_eq!(machine.read(address as u32), expected[byte]);
            }
            // The window is not converted, and nothing is after the end.
            machine.write(0x2224, (start >> 13) as u8);
            assert_eq!(machine.read(0x6000 + (start as u32 & 0x1FFF)), ram[start]);
            machine.write(0x2231, 0x80);
            assert_eq!(machine.read(0x40_0000 + start as u32), ram[start]);
            assert!(machine.ram == ram);
        }
    }
}

#[test]
fn type_2_makes_rows_of_tiles_from_dots() {
    let mut random = Random(22);
    for (colours, depth) in [(0, 8_usize), (1, 4), (2, 2)] {
        let size = depth * 8;
        let buffer = 0x400;
        let mut program =
            store_all(&[(0x2230, 0xA0), (0x2231, colours), (0x2235, 0x00), (0x2236, 0x04)]);
        // Three tiles. The third one is in the first one's place.
        let mut tiles = Vec::new();
        for number in 0..3 {
            let dots = random.bytes(64);
            let mask = ((1_u16 << depth) - 1) as u8;
            for y in 0..8 {
                for x in 0..8 {
                    let register = 0x2240 + x + (y & 1) * 8;
                    program.extend(store_all(&[(register, dots[usize::from(y * 8 + x)])]));
                }
            }
            tiles.push(tile(|x, y| dots[y * 8 + x] & mask, depth));
            // INC $3700, wait: LDA $2301, AND #$0F, CMP #number + 1, BNE wait
            program.extend([0xEE, 0x00, 0x37, 0xAD, 0x01, 0x23, 0x29, 0x0F]);
            program.extend([0xC9, number + 1, 0xD0, 0xF7]);
        }
        // When it is off, dots do nothing.
        program.extend(store_all(&[(0x2230, 0x20), (0x2247, 0xFF), (0x224F, 0xFF)]));
        let mut machine = Machine::new(&program, &[], &[]);
        machine.start();
        for number in 0..3 {
            machine.run_until(|machine| machine.chip.i_ram()[0x700] == number + 1);
            // The main processor's DMA reads this half from I-RAM.
            let half = 0x3000 + buffer + u32::from(number % 2) * size as u32;
            let seen: Vec<_> = (half..half + size as u32).map(|at| machine.read(at)).collect();
            assert_eq!(seen, tiles[usize::from(number)], "{depth} {number}");
            machine.write(0x2200, number + 1);
        }
        machine.run_to_stop();
        let buffer = buffer as usize;
        assert_eq!(machine.chip.i_ram()[buffer..buffer + size], tiles[2]);
        assert_eq!(machine.chip.i_ram()[buffer + size..buffer + size * 2], tiles[1]);
        assert_eq!(machine.read(0x2300) & 0x20, 0);
    }
}

/// How many clocks the passes of a loop take: the program is at an address, and reads another.
fn pass(address: u32, data: u16, uses: Uses) -> u64 {
    let [low, high] = data.to_le_bytes();
    let mut machine = Machine::new(&[0x5C, 0, 0, 0], &[], &[]); // JML to the loop
    let [a0, a1, a2, _] = address.to_le_bytes();
    machine.rom[21..24].copy_from_slice(&[a0, a1, a2]);
    let code = [0xAD, low, high, 0xEA, 0x80, 0xFA]; // loop: LDA data, NOP, BRA loop
    machine.rom[0x4000..0x4006].copy_from_slice(&code);
    machine.ram[0x4000..0x4006].copy_from_slice(&code);
    for (address, byte) in (0x3400..).zip(code) {
        machine.write(address, byte);
    }
    let (rom, clock) = (machine.rom.clone(), machine.clock);
    machine.chip.set_main_uses(uses, clock, &rom, &mut machine.ram);
    machine.start();
    let at = u32::from(address as u16);
    machine.run_until(|machine| machine.chip.processor().location() & 0xFFFF == at);
    let start = machine.chip.processor_time();
    machine.run(1);
    for _ in 0..10 {
        machine.run_until(|machine| machine.chip.processor().location() & 0xFFFF != at);
        machine.run_until(|machine| machine.chip.processor().location() & 0xFFFF == at);
    }
    (machine.chip.processor_time() - start) / 10
}

#[test]
fn accesses_take_what_the_rule_says() {
    let (rom, bw_ram, i_ram) = (0x00_C000, 0x40_4000, 0x00_3400);
    let none = Uses::default();
    // It has 6 accesses to its code, 1 to its data, and 2 internal cycles.
    assert_eq!(pass(rom, 0x8000, none), 18);
    assert_eq!(pass(rom, 0x3000, none), 18);
    assert_eq!(pass(rom, 0x2301, none), 18);
    assert_eq!(pass(rom, 0x6000, none), 20);
    assert_eq!(pass(bw_ram, 0x8000, none), 18 + 6 * 2);
    assert_eq!(pass(i_ram, 0x6000, none), 20);
    // Each access to a memory that is shared takes 2 clocks more.
    assert_eq!(pass(rom, 0x3000, Uses { rom: true, ..none }), 18 + 6 * 2);
    assert_eq!(pass(rom, 0x3000, Uses { i_ram: true, ..none }), 18 + 2);
    assert_eq!(pass(rom, 0x6000, Uses { bw_ram: true, ..none }), 20 + 2);
    assert_eq!(pass(i_ram, 0x8000, Uses { i_ram: true, ..none }), 18 + 6 * 2);
    assert_eq!(pass(rom, 0x2301, Uses { bw_ram: true, i_ram: true, ..none }), 18);
}

#[test]
fn the_longest_step_is_as_long_as_it_says() {
    // JML $404000, and there INC $4001,X with 16 bits, from REP #$20.
    let mut machine = Machine::new(&[0xC2, 0x20, 0x5C, 0x00, 0x40, 0x40], &[], &[]);
    machine.ram[0x4000..0x4005].copy_from_slice(&[0xFE, 0x00, 0x60, 0xDB, 0xDB]);
    // DB is 0, so that the data is in the window.
    let uses = Uses { rom: true, bw_ram: true, i_ram: true };
    let (rom, clock) = (machine.rom.clone(), machine.clock);
    machine.chip.set_main_uses(uses, clock, &rom, &mut machine.ram);
    machine.start();
    machine.run_until(|machine| machine.chip.processor().location() == 0x40_4000);
    let start = machine.chip.processor_time();
    let clock = machine.clock;
    machine.run(start - clock + 1);
    assert_eq!(machine.chip.processor_time() - start, LONGEST_STEP);
    // It was started at the last possible time, and it is ahead by one clock less.
    assert_eq!(machine.chip.processor_time() - machine.clock, LONGEST_STEP - 1);
}
