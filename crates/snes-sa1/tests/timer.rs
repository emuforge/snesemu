//! The H/V timer, as the SA-1's program sees it.

mod common;

use common::{Machine, copy_all, store_all};

/// A program that sets the timer, with its IRQ on, and then waits in a loop. Its handler counts
/// in $3000.
fn counting(control: u8, h: u16, v: u16) -> Machine {
    let ([h_low, h_high], [v_low, v_high]) = (h.to_le_bytes(), v.to_le_bytes());
    let mut program = store_all(&[
        (0x2212, h_low),
        (0x2213, h_high),
        (0x2214, v_low),
        (0x2215, v_high),
        (0x220A, 0x40),
        (0x2210, control),
        (0x2211, 0x00),
    ]);
    program.extend([0x58, 0xCB, 0x80, 0xFD]); // CLI, loop: WAI, BRA loop
    // PHA, LDA #$40, STA $220B, INC $3000, PLA, RTI
    let irq = [0x48, 0xA9, 0x40, 0x8D, 0x0B, 0x22, 0xEE, 0x00, 0x30, 0x68, 0x40];
    Machine::new(&program, &[], &irq)
}

#[test]
fn its_interrupts_come_as_often_as_they_should() {
    const LINE: u64 = 341 * 4;
    const PICTURE: u64 = LINE * 262;
    for (control, h, v, period) in [
        (0x01, 100, 0, Some(LINE)),
        (0x01, 340, 300, Some(LINE)),
        (0x01, 341, 0, None),
        (0x02, 500, 200, Some(PICTURE)),
        (0x02, 0, 262, None),
        (0x03, 7, 261, Some(PICTURE)),
        (0x03, 341, 10, None),
        (0x00, 10, 10, None),
        (0x80, 10, 10, None),
        (0x81, 511, 0, Some(512 * 4)),
        (0x82, 0, 300, Some(512 * 512 * 4)),
        (0x83, 5, 1, Some(512 * 512 * 4)),
    ] {
        let mut machine = counting(control, h, v);
        machine.start();
        let mut times = Vec::new();
        for count in 1..4 {
            for _ in 0..40_000 {
                if machine.read(0x3000) == count {
                    times.push(machine.clock);
                    break;
                }
                machine.run(48);
            }
        }
        // Each is found at a multiple of 56 clocks, at most 56 late.
        match period {
            None => assert!(times.is_empty(), "{control:02x} {h} {v}"),
            Some(period) => {
                assert_eq!(times.len(), 3, "{control:02x} {h} {v}");
                for pair in times.windows(2) {
                    let gap = (pair[1] - pair[0]).abs_diff(period);
                    assert!(gap <= 56, "{control:02x} {h} {v} {times:?}");
                }
            }
        }
    }
}

#[test]
fn a_read_of_h_keeps_all_counters_until_the_next() {
    // STA $2211, then 250 NOPs, then all four twice. Only $2302 looks at the counters.
    for (control, line) in [(0x00, 341), (0x80, 512)] {
        let mut program = store_all(&[(0x2210, control), (0x2211, 0)]);
        program.extend([0xEA; 1500]);
        program.extend(copy_all(&[(0x2302, 0x3000), (0x2303, 0x3001)]));
        program.extend([0xEA; 700]);
        program.extend(copy_all(&[
            (0x2304, 0x3002),
            (0x2305, 0x3003),
            (0x2303, 0x3004),
            (0x2302, 0x3005),
            (0x2303, 0x3006),
            (0x2304, 0x3007),
        ]));
        let mut machine = Machine::new(&program, &[], &[]);
        machine.start();
        machine.run_to_stop();
        let seen: Vec<_> = (0x3000..0x3008).map(|address| machine.read(address)).collect();
        // From the write of $2211, 2 cycles for each NOP, and 4 for the read: 2 clocks each, and 4
        // for a count.
        let first = (1500 * 2 + 4) / 2;
        let h = u16::from_le_bytes([seen[0], seen[1]]);
        assert_eq!((h, seen[2], seen[3]), (first % line, (first / line) as u8, 0));
        assert_eq!(seen[4], seen[1]);
        // Then come 1 more load of $2303 with 2 stores around it, and so on: 4 cycles each.
        let second = (1500 * 2 + 4 + 12 + 700 * 2 + 28) / 2;
        let h = u16::from_le_bytes([seen[5], seen[6]]);
        assert_eq!((h, seen[7]), (second % line, (second / line) as u8));
    }
}
