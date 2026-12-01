//! The buffers and their waits, and what is done when a bus is taken from the GSU. All times are
//! at 10.7 MHz, where a byte takes 3 cycles, if nothing else is said.

mod common;

use common::{BOTH, Cart, READS};

const ALT1: u8 = 0x3d;
const ALT2: u8 = 0x3e;
const ALT3: u8 = 0x3f;

/// How long a program in the cache takes, in cycles, at 10.7 and at 21.4 MHz.
fn both(program: &[u8]) -> [u64; 2] {
    let program = [program, &[0x00]].concat();
    let mut slow = Cart::cached(&program);
    slow.set(14, 0x8000);
    let mut fast = slow.clone();
    fast.write(0x3039, 1);
    [slow.cycles(), fast.go(0) - 2]
}

#[test]
fn a_second_store_waits_for_the_first_one() {
    // One STW, and then 0 to 12 NOPs before the next one.
    for pause in 0..12 {
        let program = [&[0x31][..], &vec![0x01; pause], &[0x31]].concat();
        let pause = pause as u64;
        let expect = [1 + (pause + 1).max(6), 1 + (pause + 1).max(10)];
        assert_eq!(both(&program), expect, "{pause} cycles between them");
    }
    // STB takes half as long.
    assert_eq!(both(&[ALT1, 0x31, 0x31]), [2 + 3, 2 + 5]);
}

#[test]
fn loads_and_ramb_wait_for_a_store() {
    // STW, then LDW: 6 to write, and 6 to read.
    assert_eq!(both(&[0x31, 0x41]), [1 + 6 + 6, 1 + 10 + 10]);
    assert_eq!(both(&[0x31, ALT2, 0xdf]), [1 + 6, 1 + 10]);
    // RAMB does not wait for pixels, and others do.
    assert_eq!(both(&[0x31, 0x01, 0x01, 0x01, 0x01]), [5, 5]);
}

#[test]
fn getb_waits_for_the_rom_buffer() {
    // INC R14, 0 to 6 NOPs, GETB. fullsnes: GETB takes 1 to 6 cycles.
    for pause in 0..8 {
        for (get, length) in
            [(&[0xef][..], 1), (&[ALT1, 0xef], 2), (&[0xdf], 1), (&[ALT3, 0xdf], 2)]
        {
            let program = [&[0xde][..], &vec![0x01; pause], get].concat();
            let pause = pause as u64;
            let expect = [4, 6].map(|wait| 1 + u64::max(pause + length, wait));
            assert_eq!(both(&program), expect, "{pause} cycles, then {get:02x?}");
        }
    }
    // Without a change of R14, there is nothing to wait for.
    assert_eq!(both(&[0xde, 1, 1, 1, 1, 1, 1, 0xef, 0xef]), [9, 9]);
}

#[test]
fn code_from_a_memory_waits_for_its_buffer() {
    // In the ROM, INC R14 is followed by a wait for the ROM buffer.
    let time = |program: &[u8], bank| {
        let mut cart = Cart::with(&[program, &[0x00, 0x01]].concat());
        cart.ram[0x8000..0x8000 + program.len()].copy_from_slice(program);
        cart.ram[0x8000 + program.len()] = 0;
        cart.write(0x3034, bank);
        cart.set(2, 0x100);
        cart.go(0x8000) / 2
    };
    for (bank, inc_r14, store) in [(0x00, 4, 0), (0x70, 0, 6)] {
        let plain = time(&[0x01], bank);
        assert_eq!(plain, 3 * 3);
        assert_eq!(time(&[0xde], bank), plain + inc_r14, "INC R14 in bank {bank:02x}");
        assert_eq!(time(&[0x32], bank), plain + store, "STW in bank {bank:02x}");
    }
}

#[test]
fn sfr_shows_when_the_rom_buffer_reads() {
    // NOP to start with at 0, INC R14 at 2, and NOPs. The buffer reads from 4 to 12.
    let mut cart = Cart::cached(&[0xde]);
    cart.set(15, 0);
    for time in 0..20 {
        cart.run_to(time);
        // An instruction is done when it starts, so this can be seen 2 clocks early.
        assert_eq!(cart.sfr() & READS != 0, (3..12).contains(&time), "at {time}");
    }
}

#[test]
fn instructions_that_need_the_ram_wait_for_it() {
    // STW, STB, SBK, SM, SMS, LDW, LDB, LM, LMS, RPIX
    #[rustfmt::skip]
    let programs: [&[u8]; 10] = [
        &[0x32], &[ALT1, 0x32], &[0x90], &[ALT2, 0xf1, 0x00, 0x01], &[ALT2, 0xa1, 0x00],
        &[0x42], &[ALT1, 0x42], &[ALT1, 0xf1, 0x00, 0x01], &[ALT1, 0xa1, 0x00], &[ALT1, 0x4c],
    ];
    for program in programs {
        let program = [&[0xd3], program, &[0xd4, 0x00]].concat();
        let mut cart = Cart::cached(&program);
        cart.write(0x303a, 0x10);
        cart.set(0, 0x1234);
        cart.set(15, 0);
        cart.run_to(1000);
        assert!(cart.gsu.running(), "{program:02x?}");
        assert_eq!(cart.gsu.next_event(), None);
        assert!(cart.ram.iter().all(|&byte| byte == 0));
        // The time when it gets it back does not depend on how it was run.
        cart.write(0x303a, BOTH);
        cart.finish();
        assert_eq!((cart.get(3), cart.get(4)), (1, 1), "{program:02x?}");
    }
}

#[test]
fn plot_needs_the_ram_only_when_the_first_cache_is_full() {
    let mut cart =
        Cart::cached(&[0xb3, 0x4e, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0x00]);
    cart.write(0x303a, 0x10);
    cart.set(3, 1);
    cart.set(15, 0);
    cart.run_to(1000);
    assert_eq!(cart.gsu.next_event(), None);
    assert_eq!(cart.ram[0], 0);
    cart.write(0x303a, BOTH);
    cart.finish();
    assert_eq!((cart.ram[0], cart.get(1)), (0xff, 8));
}

#[test]
fn only_getb_getc_and_romb_wait_for_the_rom_when_the_code_is_cached() {
    for get in [&[0xef][..], &[0xdf], &[ALT3, 0xdf]] {
        let program = [&[0xde, 0xd3], get, &[0xd4, 0x00]].concat();
        let mut cart = Cart::cached(&program);
        cart.write(0x303a, 0x08);
        cart.set(15, 0);
        cart.run_to(1000);
        assert_eq!(cart.gsu.next_event(), None, "{get:02x?}");
        cart.write(0x303a, BOTH);
        // It reads 4 cycles, and after GETB, INC R4 and STOP follow.
        assert_eq!(cart.finish(), 2 * (4 + 2).max(get.len() as u64 + 2));
        assert_eq!((cart.get(3), cart.get(4)), (1, 1));
    }
    // RAMB does not.
    let mut cart = Cart::cached(&[0xde, ALT2, 0xdf, 0x00]);
    cart.write(0x303a, 0x08);
    cart.go(0);
    assert!(!cart.gsu.running());
}
