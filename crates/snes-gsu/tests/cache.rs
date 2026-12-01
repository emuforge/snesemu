//! The code cache: which bytes are loaded when, what that costs, and what the main processor
//! sees of it. All times are at 10.7 MHz (6 clocks for a byte from memory, and 2 from the
//! cache), if nothing else is said.

mod common;

use common::{BOTH, Cart, GO};

const ALT1: u8 = 0x3d;

/// The cache, as the main processor sees it.
fn cache(cart: &mut Cart) -> Vec<u8> {
    (0x3100..0x3300).map(|address| cart.read(address).unwrap()).collect()
}

#[test]
fn code_outside_of_the_cached_area_takes_a_memory_access_for_each_byte() {
    // The first NOP fetches NOP, NOP fetches STOP, and STOP fetches one more byte.
    let mut cart = Cart::with(&[0x01, 0x00]);
    assert_eq!(cart.go(0x8000), 3 * 6);
    cart.write(0x3039, 1);
    assert_eq!(cart.go(0x8000), 3 * 5);
    assert!(cache(&mut cart).iter().all(|&byte| byte == 0));
}

#[test]
fn code_in_ram_takes_as_long_as_code_in_rom() {
    let mut cart = Cart::with(&[]);
    cart.ram[0x9000..0x9003].copy_from_slice(&[0xd1, 0x00, 0x01]);
    cart.write(0x3034, 0x70);
    assert_eq!(cart.go(0x9000), 3 * 6);
    assert_eq!(cart.get(1), 1);
}

#[test]
fn a_loop_in_the_cache_is_fetched_from_memory_only_once() {
    // CACHE at $800F, so the line starts at $8010. IWT R12,#n, MOVE R13,R15, NOP, LOOP, NOP, STOP
    let time = |count: u8| {
        let mut cart = Cart::with(&[1; 15]);
        let program = [0x02, 0xfc, count, 0x00, 0x2f, 0x1d, 0x01, 0x3c, 0x01, 0x00];
        cart.rom[0xf..0xf + program.len()].copy_from_slice(&program);
        cart.go(0x800f)
    };
    // The end of the line is loaded when the loop jumps for the first time.
    // Its bytes are 0 to 10, and one was fetched before the jump took place.
    let first = time(2) - time(1);
    let next = time(3) - time(2);
    assert_eq!(next, 3 * 2);
    assert_eq!(time(40) - time(3), 37 * next);
    // From the jump on, 5 more bytes are loaded and NOP, LOOP and NOP are run again from the
    // cache. STOP and the byte after it no longer come from memory.
    assert!(first > next);
}

#[test]
fn cache_loads_the_start_of_its_line() {
    // CACHE at $8005, then STOP. R15 is $8006, so CBR is $8000 and 6 bytes are loaded before
    // it. STOP was fetched already. After it, one byte is loaded.
    let mut cart = Cart::with(&[0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0x02, 0x00, 0xa8, 0xa9]);
    let time = cart.go(0x8005);
    assert_eq!(time, (2 + 6 + 1) * 6);
    assert_eq!(cart.read_word(0x303e), 0x8000);
    let expect = [0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0x02, 0x00, 0xa8, 0x00];
    assert_eq!(cache(&mut cart)[..9], expect);
}

#[test]
fn cache_changes_nothing_when_it_is_there_already() {
    // NOPs and CACHE at 2. CBR is 0.
    let mut cart = Cart::cached(&[0x01, 0x01, 0x02, 0x00]);
    let before = cache(&mut cart);
    assert_eq!(cart.cycles(), 3);
    assert_eq!(cache(&mut cart), before);
}

#[test]
fn a_jump_loads_the_end_of_its_line_and_the_start_of_the_next_one() {
    // This is in the cached area, as CBR is 0, and bank 0 has the ROM there too. BRA from 3 to $25
    // with a NOP as its delay slot, and STOP there.
    let mut program = vec![1; 0x40];
    for (byte, at) in program.iter_mut().zip(0..) {
        *byte = 0xb0 | at & 0xf;
    }
    program[0x03..0x06].copy_from_slice(&[0x05, 0x20, 0x01]);
    program[0x25] = 0x00;
    let mut cart = Cart::with(&program);

    // 0 to 2, then 3, 4 and 5. At the jump, 6 to 15, then $20 to $24, and $25. STOP's next byte
    // is $26.
    let time = cart.go(3);
    assert_eq!(time, (3 + 3 + 10 + 5 + 1 + 1) * 6);
    let found = cache(&mut cart);
    assert_eq!(found[..0x10], program[..0x10]);
    assert_eq!(found[0x10..0x20], [0; 0x10]);
    assert_eq!(found[0x20..0x27], program[0x20..0x27]);
    assert_eq!(found[0x27..0x40], [0; 0x19]);

    // The first line is full, and the second one is not. So it is loaded again.
    assert_eq!(cart.go(3), 3 * 2 + (5 + 1 + 1) * 6);
}

#[test]
fn a_line_that_was_filled_by_running_it_is_loaded() {
    // 16 NOPs and STOP. STOP and the byte after it come from memory in both runs.
    let mut program = vec![1; 17];
    program[16] = 0;
    let mut cart = Cart::with(&program);
    assert_eq!(cart.go(0), 18 * 6);
    assert_eq!(cart.go(0), 16 * 2 + 2 * 6);
    // Without GO, all is empty again.
    cart.write(0x3030, 0);
    assert_eq!(cart.go(0), 18 * 6);
}

#[test]
fn the_cached_area_has_512_bytes_and_wraps_in_the_cache() {
    // As in fullsnes' example: CACHE at $C3A5 makes CBR $C3A0. $C3A0-C3FF is at
    // $32A0-32FF, and $C400-C59F is at $3100-329F.
    let mut cart = Cart::with(&[]);
    for address in 0xc3a0..0xc5c0 {
        // ADD R0 to ADD R7. Bytes that are 512 apart differ.
        cart.rom[address - 0x8000] = 0x50 + (((address >> 4) + (address >> 9)) & 7) as u8;
    }
    cart.rom[0x43a5] = 0x02;
    cart.rom[0x45b0] = 0x00;
    cart.go(0xc3a5);
    assert_eq!(cart.read_word(0x303e), 0xc3a0);
    let found = cache(&mut cart);
    for address in 0xc3a0..0xc5a0 {
        let expect = cart.rom[address - 0x8000];
        assert_eq!(found[address & 0x1ff], expect, "{address:04x}");
    }
    // What is after the area was not loaded, or $C5A0 would be here.
    assert_ne!(cart.rom[0x45a0], cart.rom[0x43a0]);
}

#[test]
fn the_main_processor_loads_lines_by_writing_their_last_byte() {
    let mut cart = Cart::with(&[]);
    cart.rom.fill(0);
    for at in 0..15 {
        cart.write(0x3100 + at, 0xd1);
    }
    // Without the last byte, the line is empty. The ROM has STOP.
    cart.go(0);
    assert_eq!(cart.get(1), 0);
    // That loaded two bytes of the line, so write it again.
    for at in 0..15 {
        cart.write(0x3100 + at, 0xd1);
    }
    cart.write(0x310f, 0x00);
    assert_eq!(cart.go(0), 16 * 2 + 6);
    assert_eq!(cart.get(1), 15);
}

#[test]
fn a_program_in_the_cache_needs_no_bus() {
    let mut cart = Cart::cached(&[0xd1, 0xfe, 0x00, 0x90, 0x00]);
    cart.write(0x303a, 0);
    cart.set(15, 0);
    assert!(!cart.gsu.has_rom() && !cart.gsu.has_ram());
    cart.finish();
    assert_eq!((cart.get(1), cart.get(14)), (1, 0x9000));

    // STOP in the last byte of the last line fetches one more, and that needs the ROM.
    cart.sfr();
    cart.write(0x32ff, 0x00);
    cart.set(15, 0x1ff);
    cart.run_to(cart.now + 1000);
    assert!(cart.gsu.running());
    assert_eq!(cart.gsu.next_event(), None);
    cart.write(0x303a, 0x10);
    // IWT R14 made the ROM buffer wait for the ROM too. It reads first (4 cycles), and then
    // the byte is fetched.
    assert_eq!(cart.finish(), 8 + 6);
    assert_eq!(cart.get(15), 0x201);
}

#[test]
fn ljmp_and_cache_empty_the_cache() {
    // LJMP to 0:$0010, which is the second line of the cache. CBR changes, so it comes from the
    // ROM.
    let mut cart = Cart::cached(&[0xf0, 0x10, 0x00, 0xa8, 0x00, ALT1, 0x98, 0x01]);
    for at in 0..16 {
        cart.write(0x3110 + at, 0x00);
    }
    cart.rom[0x10..0x13].copy_from_slice(&[0xd3, 0x00, 0x01]);
    cart.go(0);
    assert_eq!(cart.get(3), 1);
    assert_eq!(cart.read_word(0x303e), 0x0010);
    assert_eq!(cache(&mut cart)[0x10..0x13], [0xd3, 0x00, 0x01]);
}

#[test]
fn stopping_the_gsu_clears_cbr_and_the_cache() {
    // CACHE, and a BRA to itself.
    let mut cart = Cart::with(&[0x02, 0x05, 0xfe, 0x01]);
    cart.set(15, 0x8000);
    cart.run_to(500);
    assert!(cart.gsu.running());
    cart.write(0x3030, 0);
    assert!(!cart.gsu.running() && !cart.gsu.irq());
    assert_eq!(cart.sfr() & GO, 0);
    assert_eq!(cart.read_word(0x303e), 0);
    // It stays as it is.
    let before = cart.gsu.clone();
    cart.run_to(100_000);
    assert_eq!(cart.gsu, before);
}

#[test]
fn a_gsu_without_the_rom_waits_until_it_gets_it() {
    let mut cart = Cart::with(&[0xd1, 0x00, 0x01]);
    cart.write(0x303a, 0);
    cart.set(15, 0x8000);
    cart.run_to(5000);
    assert!(cart.gsu.running());
    assert_eq!(cart.gsu.next_event(), None);
    cart.write(0x303a, BOTH);
    assert_eq!(cart.finish(), 3 * 6);
    assert_eq!(cart.get(1), 1);
}
