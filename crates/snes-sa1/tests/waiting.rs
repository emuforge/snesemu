//! When each processor sees what the other one does.

mod common;

use common::{Machine, Random, store_all};
use snes_sa1::LONGEST_STEP;

/// A program that waits for message 1, and then runs an instruction. This runs it until that
/// instruction can start, and gives the time at which it does.
fn before(instruction: &[u8]) -> (Machine, u64) {
    // REP #$20, LDA #$8381, then NOPs before the instruction, so that it is easy to find.
    let mut program = vec![0xC2, 0x20, 0xA9, 0x81, 0x83, 0xEA, 0xEA];
    let at = 0x8000 + 20 + program.len() as u32;
    program.extend(instruction);
    let mut machine = Machine::new(&program, &[], &[]);
    machine.write(0x2201, 0x80);
    machine.start();
    machine.run_until(|machine| machine.chip.processor().location() == at);
    let start = machine.chip.processor_time();
    assert!(start >= machine.clock);
    (machine, start)
}

#[test]
fn a_write_is_seen_at_the_end_of_its_cycle_and_never_before() {
    // STA $3010 with 16 bits has its writes in cycles 4 and 5. INC $3010 has them in 7 (the high
    // byte) and 8.
    for (code, low, high, total, value) in
        [([0x8D, 0x10, 0x30], 8, 10, 10, 0x8381_u16), ([0xEE, 0x10, 0x30], 16, 14, 16, 1)]
    {
        for first in 1..=total + 10 {
            let (mut machine, start) = before(&code);
            let clock = machine.clock;
            // The first look can be at any time after it started.
            machine.run(start + first - clock);
            assert!(machine.chip.processor_time() >= start + total);
            for now in start + first..start + total + 20 {
                machine.run(now - machine.clock);
                let [low_byte, high_byte] = value.to_le_bytes();
                let seen = (machine.chip.i_ram()[0x10], machine.chip.i_ram()[0x11]);
                let expected = (
                    if now >= start + low { low_byte } else { 0 },
                    if now >= start + high { high_byte } else { 0 },
                );
                assert_eq!(seen, expected, "{} clocks", now - start);
            }
        }
    }
}

#[test]
fn an_interrupt_is_raised_at_its_clock_and_an_earlier_clear_does_not_lose_it() {
    // STA $2209 with 16 bits: $81 goes there in its fourth cycle.
    for clear in 1..20 {
        let (mut machine, start) = before(&[0x8D, 0x09, 0x22]);
        let clock = machine.clock;
        // The instruction has started, and the program is ahead.
        machine.run(start + 1 - clock);
        assert!(machine.chip.processor_time() > machine.clock);
        for now in start + 1..start + 20 {
            machine.run(now - machine.clock);
            if now == start + clear {
                let (rom, ram) = (&machine.rom, &mut machine.ram);
                machine.chip.write(0x2202, 0x80, now, rom, ram);
            }
            let is_raised = now >= start + 8 && !(clear >= 8 && now >= start + clear);
            assert_eq!(machine.chip.irq(), is_raised, "{} {clear}", now - start);
        }
    }
}

#[test]
fn the_sa1_sees_a_write_after_the_step_that_had_started() {
    // LDA $3010, with 16 bits, takes 5 cycles. Then XBA and more.
    for delay in 0..12 {
        let (mut machine, start) = before(&[0xAD, 0x10, 0x30, 0x8D, 0x20, 0x30]);
        let (rom, ram) = (&machine.rom, &mut machine.ram);
        machine.chip.write(0x3010, 0x77, start + delay, rom, ram);
        machine.clock = start + delay;
        machine.run_to_stop();
        // At the clock at which the step starts, it is still in time.
        let expected = if delay == 0 { 0x77 } else { 0x00 };
        assert_eq!(machine.read(0x3020), expected, "{delay}");
    }
}

#[test]
fn a_program_that_waits_for_the_main_processor_goes_on_soon() {
    // loop: LDA $3010, BEQ loop, STA $3011. Its 7 cycles, and the rest of 3 steps, are the longest
    // way.
    for delay in 0..40 {
        let mut machine = Machine::new(&[0xAD, 0x10, 0x30, 0xF0, 0xFB, 0x8D, 0x11, 0x30], &[], &[]);
        machine.start();
        machine.run(1000 + delay);
        machine.write(0x3010, 0x55);
        let written = machine.clock;
        let seen = machine.run_until(|machine| machine.chip.i_ram()[0x11] == 0x55);
        // LDA can just have started (4 cycles). Then come BEQ (3), LDA (4), BEQ (2) and STA (4).
        assert!((seen - written) <= (4 + 3 + 4 + 2 + 4) * 2, "{delay} {}", seen - written);
        assert!((seen - written) < 5 * LONGEST_STEP);
    }
}

#[test]
fn questions_and_answers_always_match() {
    // wait: LDA $2301, AND #$80, BEQ wait, LDA #$80, STA $220B, LDA $3010, EOR #$5A, STA $3011, LDA
    // $6000, INC A, STA $6001, LDA #$80, STA $2209, BRA wait
    let program = [
        0xAD, 0x01, 0x23, 0x29, 0x80, 0xF0, 0xF9, 0xA9, 0x80, 0x8D, 0x0B, 0x22, //
        0xAD, 0x10, 0x30, 0x49, 0x5A, 0x8D, 0x11, 0x30, 0xAD, 0x00, 0x60, 0x1A, //
        0x8D, 0x01, 0x60, 0xA9, 0x80, 0x8D, 0x09, 0x22, 0x80, 0xDE,
    ];
    let mut random = Random(31);
    let mut machine = Machine::new(&program, &[], &[]);
    machine.write(0x2201, 0x80);
    machine.start();
    for round in 0..20_000 {
        let [first, second] = [random.byte(), random.byte()];
        machine.write(0x3010, first);
        machine.clock += random.below(20);
        machine.write(0x6000, second);
        machine.clock += random.below(20);
        machine.write(0x2200, 0x80);
        // It looks at the flag, or for the IRQ, at any times.
        let mut looks = 0;
        loop {
            machine.clock += random.below(30);
            let answered = match round % 2 {
                0 => machine.read(0x2300) & 0x80 != 0,
                _ => {
                    machine.run(1);
                    machine.chip.irq()
                }
            };
            if answered {
                break;
            }
            looks += 1;
            assert!(looks < 1000, "there is no answer");
        }
        // Both answers were written before the flag.
        assert_eq!(machine.read(0x3011), first ^ 0x5A);
        assert_eq!(machine.read(0x6001), second.wrapping_add(1));
        machine.write(0x2202, 0x80);
    }
}

#[test]
fn two_programs_that_exclude_each_other_never_meet() {
    // Peterson's algorithm, which fails if each program can miss what the other one wrote. Both add
    // 1 to $3020, 200 times, with a read, a pause and a write. $3010 is the SA-1's flag, $3011 the
    // main processor's, and $3012 says whose turn it is (1: the main processor's).
    let program = store_all(&[(0x3010, 1)]);
    let program = [
        &program[..],
        &[
            0x8D, 0x12, 0x30, // STA $3012
            0xAD, 0x11, 0x30, 0xF0, 0x07, // wait: LDA $3011, BEQ enter
            0xAD, 0x12, 0x30, 0xC9, 0x01, 0xF0, 0xF4, // LDA $3012, CMP #1, BEQ wait
            0xAD, 0x20, 0x30, 0xEA, 0xEA, 0x1A, // enter: LDA $3020, NOP, NOP, INC A
            0x8D, 0x20, 0x30, 0x9C, 0x10, 0x30, // STA $3020, STZ $3010
            0xEE, 0x21, 0x30, 0xAD, 0x21, 0x30, // INC $3021, LDA $3021
            0xC9, 0xC8, 0xD0, 0xD6, // CMP #200, BNE to the start
        ],
    ]
    .concat();
    let mut waits = 0;
    for seed in 1..200 {
        let mut random = Random(seed * 0x1234_5677);
        let mut machine = Machine::new(&program, &[], &[]);
        machine.start();
        let longest = random.pick(&[1, 10, 100]);
        machine.run(60);
        for _ in 0..200 {
            let mut pause = |machine: &mut Machine| machine.clock += random.below(longest);
            machine.write(0x3011, 1);
            pause(&mut machine);
            machine.write(0x3012, 0);
            for tries in 0.. {
                assert!(tries < 10_000, "it waits forever");
                pause(&mut machine);
                if machine.read(0x3010) == 0 {
                    break;
                }
                pause(&mut machine);
                if machine.read(0x3012) != 0 {
                    break;
                }
                waits += 1;
            }
            pause(&mut machine);
            let count = machine.read(0x3020);
            pause(&mut machine);
            machine.write(0x3020, count.wrapping_add(1));
            pause(&mut machine);
            machine.write(0x3011, 0);
            pause(&mut machine);
        }
        machine.run_to_stop();
        assert_eq!(machine.read(0x3021), 200);
        assert_eq!(machine.read(0x3020), 400_u16 as u8, "{seed}");
    }
    assert!(waits > 1000, "they hardly met: {waits}");
}

#[test]
fn a_step_reads_what_it_pushed_itself_wherever_the_time_is_cut() {
    // At $3180, in I-RAM, or at $6180, in BW-RAM: JSL $C03410, and JSR ($34C0,X). S is at their
    // last byte, so their first push changes it. For JSL, the bank becomes 0. For JSR, the address
    // becomes $31C0 or $61C0, which has $3420. $34C0 has $3430.
    for (code, target, stack) in
        [([0x22, 0x10, 0x34, 0xC0], 0x3410, 0x83), ([0xFC, 0xC0, 0x34, 0xEA], 0x3420, 0x82)]
    {
        for high in [0x31, 0x61] {
            // REP #$10, LDX #stack, TXS, SEP #$10, LDX #0, JMP
            let program =
                [0xC2, 0x10, 0xA2, stack, high, 0x9A, 0xE2, 0x10, 0xA2, 0x00, 0x4C, 0x80, high];
            let mut machine = Machine::new(&program, &[], &[]);
            let start = u32::from(high) << 8 | 0x80;
            for (pointer, low) in [(0x34C0, 0x30), (start + 0x40, 0x20)] {
                machine.write_all(&[(pointer, low), (pointer + 1, 0x34)]);
            }
            for (address, &byte) in (start..).zip(&code) {
                machine.write(address, byte);
            }
            machine.start();
            machine.run_until(|machine| machine.chip.processor().location() == start);
            machine.run(machine.chip.processor_time() - machine.clock);
            let mut whole = machine.clone();
            whole.run(100);
            for first in 1..60 {
                let mut cut = machine.clone();
                cut.run(first);
                if first == 1 {
                    // All pushes are still held, and the step has read the first one.
                    let pushed = match high {
                        0x31 => cut.chip.i_ram()[0x100 + usize::from(stack)],
                        _ => cut.ram[0x100 + usize::from(stack)],
                    };
                    assert_eq!(pushed, code[usize::from(stack) - 0x80]);
                    assert_eq!(cut.chip.processor().location(), target);
                    continue;
                }
                cut.run(100 - first);
                assert!(cut == whole, "{first}");
            }
        }
    }
}
