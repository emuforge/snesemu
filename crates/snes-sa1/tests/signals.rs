//! Control, messages, interrupts and vectors.

mod common;

use common::{Machine, copy_all, store_all};
use snes_65816::Next;
use snes_sa1::LONGEST_STEP;

#[test]
fn the_processor_does_nothing_until_it_leaves_its_reset() {
    let mut machine = Machine::writing(&[(0x3000, 0x12)]);
    machine.run(1_000_000);
    assert_eq!(machine.read(0x3000), 0);
    assert_eq!(machine.chip.processor().next, Next::Reset);
    machine.start();
    machine.run_to_stop();
    assert_eq!(machine.read(0x3000), 0x12);
}

#[test]
fn the_reset_vector_comes_from_its_register_also_after_a_second_reset() {
    let mut machine = Machine::new(&store_all(&[(0x3000, 1)]), &[], &[]);
    let other = [&[0xA9, 0xFF, 0x8D, 0x2A, 0x22][..], &store_all(&[(0x3001, 2)])].concat();
    machine.rom[0x3000..0x3000 + other.len()].copy_from_slice(&other);
    machine.start();
    machine.run_to_stop();
    // $B000. It stops in the reset, and only starts when the bit is cleared.
    machine.write_all(&[(0x2203, 0x00), (0x2204, 0xB0), (0x2200, 0x20)]);
    machine.run(1000);
    assert_eq!(machine.read(0x3001), 0);
    machine.write(0x2200, 0x00);
    machine.run_to_stop();
    assert_eq!((machine.read(0x3000), machine.read(0x3001)), (1, 2));
}

#[test]
fn the_wait_bit_stops_the_processor_and_lets_it_go_on() {
    // loop: INC $3000, BRA loop
    let mut machine = Machine::new(&[0xEE, 0x00, 0x30, 0x80, 0xFB], &[], &[]);
    machine.start();
    machine.run(1000);
    machine.write(0x2200, 0x40);
    machine.run(LONGEST_STEP);
    let (count, stopped) = (machine.read(0x3000), *machine.chip.processor());
    assert_ne!(count, 0);
    machine.run(100_000);
    assert_eq!((machine.read(0x3000), *machine.chip.processor()), (count, stopped));
    machine.write(0x2200, 0x00);
    // Each pass has 6 + 3 cycles.
    machine.run(18 * 5);
    assert!((4..=6).contains(&machine.read(0x3000).wrapping_sub(count)));
}

#[test]
fn messages_go_both_ways() {
    // loop: LDA $2301, AND #$0F, EOR #$0F, STA $2209, BRA loop
    let program = [0xAD, 0x01, 0x23, 0x29, 0x0F, 0x49, 0x0F, 0x8D, 0x09, 0x22, 0x80, 0xF4];
    let mut machine = Machine::new(&program, &[], &[]);
    machine.start();
    for message in (0..16).chain([3, 3, 12]) {
        machine.write(0x2200, message);
        machine.run(200);
        assert_eq!(machine.read(0x2300), message ^ 0x0F);
    }
}

#[test]
fn the_main_processor_gets_an_irq_and_clears_it() {
    let mut machine = Machine::writing(&[(0x2209, 0x85)]);
    machine.start();
    machine.run_to_stop();
    // It is off, and its flag is set all the same.
    assert!(!machine.chip.irq());
    assert_eq!(machine.read(0x2300), 0x85);
    machine.write(0x2201, 0x80);
    assert!(machine.chip.irq());
    machine.write(0x2202, 0x20);
    assert!(machine.chip.irq());
    machine.write(0x2202, 0x80);
    assert!(!machine.chip.irq());
    assert_eq!(machine.read(0x2300), 0x05);
}

#[test]
fn a_zero_in_the_bits_that_raise_interrupts_changes_nothing() {
    let mut machine = Machine::writing(&[(0x2209, 0x80), (0x2209, 0x03)]);
    machine.start();
    machine.run_to_stop();
    assert_eq!(machine.read(0x2300), 0x83);
}

#[test]
fn the_sa1_gets_an_irq_with_its_own_vector_and_clears_it() {
    // LDA #$80, STA $220A, CLI, loop: BRA loop
    let program = [0xA9, 0x80, 0x8D, 0x0A, 0x22, 0x58, 0x80, 0xFE];
    // LDA $2301, STA $3001, LDA #$80, STA $220B, LDA $2301, STA $3002, INC $3000, RTI
    let irq = [
        0xAD, 0x01, 0x23, 0x8D, 0x01, 0x30, 0xA9, 0x80, 0x8D, 0x0B, 0x22, //
        0xAD, 0x01, 0x23, 0x8D, 0x02, 0x30, 0xEE, 0x00, 0x30, 0x40,
    ];
    let mut machine = Machine::new(&program, &[], &irq);
    machine.start();
    machine.run(1000);
    assert_eq!(machine.read(0x3000), 0);
    for count in 1..5 {
        machine.write(0x2200, 0x80 | count);
        machine.run(1000);
        let seen = [0x3000, 0x3001, 0x3002].map(|address| machine.read(address));
        assert_eq!(seen, [count, 0x80 | count, count]);
    }
}

#[test]
fn an_interrupt_that_is_off_only_sets_its_flag_and_comes_when_it_is_turned_on() {
    // CLI, wait: LDA $2301, AND #$01, BEQ wait, LDA #$80, STA $220A, loop: BRA loop
    let program =
        [0x58, 0xAD, 0x01, 0x23, 0x29, 0x01, 0xF0, 0xF9, 0xA9, 0x80, 0x8D, 0x0A, 0x22, 0x80, 0xFE];
    // LDA #$80, STA $220B, INC $3000, RTI
    let irq = [0xA9, 0x80, 0x8D, 0x0B, 0x22, 0xEE, 0x00, 0x30, 0x40];
    let mut machine = Machine::new(&program, &[], &irq);
    machine.start();
    machine.write(0x2200, 0x80);
    machine.run(1000);
    assert_eq!(machine.read(0x3000), 0);
    machine.write(0x2200, 0x01);
    machine.run(1000);
    assert_eq!(machine.read(0x3000), 1);
}

#[test]
fn the_sa1_gets_one_nmi_for_each_time_its_flag_is_set() {
    // LDA #$10, STA $220A, loop: BRA loop
    let program = [0xA9, 0x10, 0x8D, 0x0A, 0x22, 0x80, 0xFE];
    // INC $3000, RTI
    let nmi = [0xEE, 0x00, 0x30, 0x40];
    let mut machine = Machine::new(&program, &nmi, &[]);
    machine.start();
    machine.run(1000);
    for _ in 0..3 {
        // Its flag stays set after the first one.
        machine.write(0x2200, 0x10);
        machine.run(1000);
        assert_eq!(machine.read(0x3000), 1);
    }
}

#[test]
fn a_handled_nmi_comes_again_each_time() {
    let program = [0xA9, 0x10, 0x8D, 0x0A, 0x22, 0x80, 0xFE];
    // LDA #$10, STA $220B, INC $3000, RTI
    let nmi = [0xA9, 0x10, 0x8D, 0x0B, 0x22, 0xEE, 0x00, 0x30, 0x40];
    let mut machine = Machine::new(&program, &nmi, &[]);
    machine.start();
    machine.run(1000);
    for count in 1..9 {
        machine.write(0x2200, 0x10);
        machine.run(500);
        assert_eq!(machine.read(0x3000), count);
    }
}

#[test]
fn brk_and_cop_have_their_vectors_in_the_rom() {
    for (opcode, vector) in [(0x00, 0x7FE6), (0x02, 0x7FE4)] {
        let mut machine = Machine::new(&[opcode, 0x00], &[], &[]);
        machine.rom[vector..vector + 2].copy_from_slice(&[0x00, 0xB0]);
        let handler = store_all(&[(0x3000, 0x77)]);
        machine.rom[0x3000..0x3000 + handler.len()].copy_from_slice(&handler);
        machine.start();
        machine.run_to_stop();
        assert_eq!(machine.read(0x3000), 0x77);
    }
}

#[test]
fn the_sa1s_vectors_are_not_where_it_reads_data() {
    // LDA $FFEA, STA $3000, LDA $FFFC, STA $3001
    let program = copy_all(&[(0xFFEA, 0x3000), (0xFFFC, 0x3001)]);
    let mut machine = Machine::new(&program, &[], &[]);
    (machine.rom[0x7FEA], machine.rom[0x7FFC]) = (0x55, 0x66);
    machine.start();
    machine.run_to_stop();
    assert_eq!((machine.read(0x3000), machine.read(0x3001)), (0x55, 0x66));
}

#[test]
fn the_main_processors_native_vectors_are_replaced_by_their_bits() {
    let vectors = [(0x220C, 0x11), (0x220D, 0x22), (0x220E, 0x33), (0x220F, 0x44)];
    for (control, nmi, irq) in [
        (0x00, None, None),
        (0x10, Some([0x11, 0x22]), None),
        (0x40, None, Some([0x33, 0x44])),
        (0x50, Some([0x11, 0x22]), Some([0x33, 0x44])),
    ] {
        let mut machine = Machine::writing(&[&vectors[..], &[(0x2209, control)]].concat());
        for (at, byte) in machine.rom[0x7FE0..0x8000].iter_mut().enumerate() {
            *byte = at as u8;
        }
        machine.start();
        machine.run_to_stop();
        assert_eq!(machine.read(0x2300), control);
        for address in 0xFFE0..0x1_0000 {
            let new = match address {
                0xFFEA | 0xFFEB => nmi.map(|nmi| nmi[address & 1]),
                0xFFEE | 0xFFEF => irq.map(|irq| irq[address & 1]),
                _ => None,
            };
            let address = address as u32;
            assert_eq!(machine.vector(address), new, "{address:04x}");
            // Data reads cannot be told apart. Only bank 0 is replaced.
            let rom = (address & 0x1F) as u8;
            assert_eq!(machine.read(address), new.unwrap_or(rom));
            assert_eq!(machine.read(0xC0_0000 | address & 0x7FFF), rom);
        }
    }
}

#[test]
fn a_wait_ends_with_an_interrupt_and_costs_no_steps() {
    // loop: WAI, LDA #$80, STA $220B, INC $3000, BRA loop. IRQs are enabled, but I is set.
    let program = [
        0xA9, 0x80, 0x8D, 0x0A, 0x22, //
        0xCB, 0xA9, 0x80, 0x8D, 0x0B, 0x22, 0xEE, 0x00, 0x30, 0x80, 0xF5,
    ];
    let mut machine = Machine::new(&program, &[], &[]);
    machine.start();
    machine.run(1000);
    for count in 1..5 {
        assert_eq!(machine.chip.processor().next, Next::Wait);
        // This would take hours if it did not pass the wait at once.
        machine.run(1 << 50);
        assert_eq!(machine.read(0x3000), count - 1);
        machine.write(0x2200, 0x80);
        machine.run(1000);
        assert_eq!(machine.read(0x3000), count);
    }
}

#[test]
fn registers_only_work_for_their_side() {
    // The SA-1 changes none of the main processor's: control and flags, blocks of ROM, its window
    // and what it can write.
    let own = [0x2200, 0x2201, 0x2220, 0x2223, 0x2224, 0x2228, 0x2229];
    let writes: Vec<_> = own.iter().map(|&register| (register, 0x81)).collect();
    let mut machine = Machine::writing(&writes);
    machine.start();
    machine.run_to_stop();
    machine.write_all(&[(0x6000, 0x41), (0x30FF, 0x42), (0x37FF, 0x43)]);
    let seen = [0x40_0000, 0x30FF, 0x37FF, 0x2300, 0xC0_0000].map(|address| machine.read(address));
    assert_eq!(seen, [0x41, 0x42, 0x43, 0x00, 0x18]);
    assert_eq!(machine.chip.rom_address(0xF0_0000, 0x80_0000), Some(0x30_0000));

    // And the main processor has none on the SA-1's.
    let mut machine = Machine::new(&[], &[], &[]);
    let own = (0x2209..=0x2215).chain([0x2225, 0x2227, 0x222A, 0x2230, 0x2238, 0x2239, 0x223F]);
    let own = own.chain(0x2240..=0x2254).chain(0x2258..=0x225B).chain(0x2300..=0x23FF);
    let before = machine.chip.clone();
    for register in own {
        machine.write(register, 0xFF);
    }
    let clock = machine.clock;
    let mut before = Machine { chip: before, ..machine.clone() };
    before.chip.run_to(clock, &before.rom, &mut before.ram);
    assert_eq!(machine, before);

    // Only these can be read, by each side.
    let readable: Vec<_> =
        (0x2200..0x2400).filter(|&register| machine.read_open(register).is_some()).collect();
    assert_eq!(readable, [0x2300, 0x230E]);
}

#[test]
fn a_reset_of_the_console_keeps_memory_and_stops_the_processor() {
    let mut machine = Machine::writing(&[(0x3000, 0x12), (0x2209, 0xD5), (0x6000, 0x34)]);
    machine.write(0x2201, 0x80);
    machine.start();
    machine.run_to_stop();
    assert!(machine.chip.irq());
    machine.chip.reset(machine.clock);
    assert!(!machine.chip.irq());
    assert_eq!(machine.read(0x2300), 0);
    assert_eq!(machine.vector(0xFFEA), None);
    assert_eq!((machine.read(0x3000), machine.read(0x40_0000)), (0x12, 0x34));
    machine.write(0x40_0000, 0x99);
    machine.write(0x3000, 0x99);
    assert_eq!((machine.read(0x3000), machine.read(0x40_0000)), (0x12, 0x34), "protected again");
    machine.run(10_000);
    assert_eq!(machine.read(0x2300), 0);
    machine.start();
    machine.run_to_stop();
    assert_eq!(machine.read(0x2300), 0xD5);
}
