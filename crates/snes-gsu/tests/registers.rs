//! What the main processor sees: registers and their mirrors, the memory map, and what the
//! vectors are while the GSU has the ROM.

mod common;

use common::{BOTH, C, Cart, FLAGS, GO, IRQ, S, V, Z};
use snes_gsu::{Gsu, Model, Place, mirror, vector};

/// A cart whose GSU runs a BRA to itself in the cache.
fn busy(model: Model) -> Cart {
    let mut cart = Cart::new(model);
    cart.load_cache(&[0x05, 0xfe, 0x01]);
    cart.write(0x303a, BOTH);
    cart.set(3, 0x1234);
    cart.set(15, 0);
    cart
}

#[test]
fn registers_take_their_low_byte_from_a_shared_latch() {
    let mut cart = Cart::new(Model::Gsu2);
    cart.write(0x3002, 0x34);
    assert_eq!(cart.get(1), 0, "nothing changes yet");
    cart.write(0x3003, 0x12);
    assert_eq!(cart.get(1), 0x1234);
    // Another register's high byte uses the same latch.
    cart.write(0x3009, 0x56);
    assert_eq!(cart.get(4), 0x5634);
    // R15's low byte starts nothing.
    cart.write(0x301e, 0x00);
    assert!(!cart.gsu.running());
    cart.write(0x301f, 0x80);
    assert!(cart.gsu.running());
}

#[test]
fn gsu2_mirrors_its_registers_up_to_34ff() {
    for model in [Model::Gsu1, Model::Gsu2] {
        let mut cart = Cart::new(model);
        for address in (0x3000..0x3500).filter(|a| !(0x3100..0x3300).contains(a)) {
            let value = address as u8 ^ (address >> 8) as u8;
            let base = 0x3000 | address & 0x3f;
            match base {
                0x3000..=0x301d if base & 1 == 1 => {
                    cart.write(address - 1, value);
                    cart.write(address, !value);
                    assert_eq!(cart.read_word(base - 1), u16::from_le_bytes([value, !value]));
                    assert_eq!(cart.read_word(address - 1), cart.read_word(base - 1));
                }
                0x3024 | 0x3034 => {
                    cart.write(address, value);
                    assert_eq!(cart.read(0x3034), Some(value));
                    assert_eq!(cart.read(address), Some(value));
                }
                _ => assert_eq!(cart.read(address), cart.read(base), "{address:04x}"),
            }
        }
        for address in (0x3500..0x4000).chain(0x2f00..0x3000) {
            assert_eq!(cart.read(address), None);
        }
        // Only what can be read is not 0.
        for (address, value) in [(0x3033, 1), (0x3037, 0xa0), (0x3038, 5), (0x3039, 1)] {
            cart.write(address, value);
            assert_eq!(cart.read(address), Some(0));
        }
        cart.write(0x303a, 0x3f);
        for address in [0x3032, 0x3035, 0x303a, 0x303d] {
            assert_eq!(cart.read(address), Some(0));
        }
    }
    assert_eq!(Cart::new(Model::Gsu2).read(0x303b), Some(4));
    assert_eq!(Cart::new(Model::Mario).read(0x303b), Some(1));
}

#[test]
fn mc1_has_its_own_mirrors() {
    let mut cart = Cart::new(Model::Mario);
    for n in 0..15 {
        cart.set(n, 0x4000 + n as u16 * 0x101);
    }
    cart.write(0x3030, (Z | S) as u8);
    let low = cart.read(0x3030);
    assert_eq!(low, Some((Z | S) as u8));
    for address in 0x3000..0x4000 {
        let found = cart.read(address);
        let expect = match address {
            0x3100..=0x32ff => Some(0),
            0x3480.. => None,
            _ => match (address & 0xff, address >> 8) {
                (0x80.., _) | (0x20..=0x2f, _) | (0x00..=0x1f, 0x33 | 0x34) => None,
                (0x3b | 0x7b, _) => Some(1),
                (0x30..=0x3f | 0x60..=0x7f, _) => {
                    if address & 1 == 0 {
                        low
                    } else {
                        Some(0)
                    }
                }
                // R15 is 0, as is the rest of its bytes here.
                (at, _) if at & 0x1f >= 0x1e => Some(0),
                (at, _) => {
                    let n = at as u16 >> 1 & 0xf;
                    Some((0x4000 + n * 0x101).to_le_bytes()[at as usize & 1])
                }
            },
        };
        assert_eq!(found, expect, "{address:04x}");
    }
}

#[test]
fn only_sfr_scmr_and_vcr_can_be_used_while_it_runs() {
    let mut cart = busy(Model::Gsu2);
    cart.run_to(100);
    for address in 0x3000..0x3500 {
        let found = cart.read(address);
        let expect = match address & 0x3f {
            _ if (0x3100..0x3300).contains(&address) => 0,
            0x20 | 0x30 => found.unwrap() & (FLAGS as u8) | GO as u8,
            0x2b | 0x3b => 4,
            _ => 0,
        };
        assert_eq!(found, Some(expect), "{address:04x}");
    }
    for address in (0x3000..0x3500).filter(|a| ![0x20, 0x30, 0x2a, 0x3a].contains(&(a & 0x3f))) {
        cart.write(address, 0xff);
    }
    for address in 0x3100..0x3300 {
        cart.write(address, 0xff);
    }
    let mut same = busy(Model::Gsu2);
    same.run_to(100);
    assert_eq!(cart, same);

    cart.write(0x303a, 0x00);
    assert!(!cart.gsu.has_rom() && !cart.gsu.has_ram() && cart.gsu.running());
    cart.write(0x3030, 0x00);
    assert_eq!(cart.get(3), 0x1234);
}

#[test]
fn sfr_has_the_flags_and_prefixes() {
    let mut cart = Cart::new(Model::Gsu2);
    for bits in 0..=0xff {
        cart.write(0x3030, bits & !(GO as u8));
        // There is no IRQ to read. Bits 0, 6 and 7 cannot be written.
        assert_eq!(cart.sfr(), u16::from(bits) & FLAGS);
        cart.write(0x3031, 0xff);
        assert_eq!(cart.sfr(), u16::from(bits) & FLAGS);
    }
    // The program stops in front of a NOP that is not cached, with the prefixes set.
    for (prefix, bits) in [(&[0x3d][..], 0x0100), (&[0x3e], 0x0200), (&[0x3f, 0x22], 0x1300)] {
        let mut cart = Cart::new(Model::Gsu2);
        let mut program = vec![1; 0x200];
        program[0x200 - prefix.len()..].copy_from_slice(prefix);
        cart.load_cache(&program[..0x1ff]);
        cart.write(0x32ff, prefix[prefix.len() - 1]);
        cart.set(15, 0x1f0);
        cart.run_to(1000);
        // The last prefix needs the byte after it, which needs the ROM.
        cart.write(0x303a, 0x10);
        cart.run_to(cart.now + 1);
        cart.write(0x303a, 0x00);
        assert_eq!(cart.sfr() & 0x1f00, bits, "{prefix:02x?}");
    }
}

#[test]
fn sfr_can_set_flags_for_a_program() {
    for flags in [Z, C, S, V, Z | C | S | V] {
        // Nothing here changes a flag.
        let mut cart = Cart::with(&[0x01, 0x00]);
        cart.set(15, 0x8000);
        cart.write(0x3030, (flags | GO) as u8);
        cart.finish();
        assert_eq!(cart.flags(), flags);
    }
}

#[test]
fn cfgr_keeps_the_interrupt_but_not_its_flag() {
    let mut cart = Cart::with(&[0x00]);
    cart.write(0x3037, 0x80);
    cart.set(15, 0x8000);
    assert_eq!(cart.gsu.next_event(), None);
    cart.run_to(100);
    assert!(!cart.gsu.running() && !cart.gsu.irq());
    assert_eq!(cart.sfr() & (IRQ | GO), IRQ);
}

#[test]
fn stop_is_seen_exactly_when_it_ends() {
    // The first NOP, and STOP, with 6 clocks each.
    let mut cart = Cart::with(&[0x00]);
    cart.set(15, 0x8000);
    for time in 0..12 {
        cart.run_to(time);
        assert!(cart.gsu.running() && cart.gsu.has_rom() && cart.gsu.has_ram());
        assert_eq!(cart.sfr() & (IRQ | GO), GO, "at {time}");
    }
    assert_eq!(cart.gsu.next_event(), Some(12));
    cart.run_to(12);
    assert!(cart.gsu.irq() && !cart.gsu.has_rom() && !cart.gsu.has_ram());
}

#[test]
fn reset_is_as_at_power_on() {
    let mut cart = busy(Model::Gsu1);
    cart.run_to(100);
    cart.gsu.reset(0);
    assert_eq!(cart.gsu, Gsu::new(Model::Gsu1));
}

#[test]
fn the_main_processor_reads_fixed_vectors_while_the_gsu_has_the_rom() {
    let word = |address| u16::from_le_bytes([vector(address), vector(address + 1)]);
    for base in [0xffe0, 0x8120, 0x41_0000, 0x9f_fff0] {
        let found: Vec<u16> = (0..8).map(|n| word(base + n * 2)).collect();
        let expect = [0x100, 0x100, 0x104, 0x100, 0x100, 0x108, 0x100, 0x10c];
        assert_eq!(found, expect);
    }
}

#[test]
fn each_chip_has_its_memory_map() {
    use Model::{Gsu1, Gsu2, Mario};
    use Place::{Nothing, Ram, Registers, Rom};
    #[rustfmt::skip]
    let cases = [
        // Address, MC1, GSU-1, GSU-2
        (0x00_2fff, Nothing, Nothing, Nothing),
        (0x00_3000, Registers, Registers, Registers),
        (0xbf_347f, Registers, Registers, Registers),
        (0x3f_3480, Nothing, Registers, Registers),
        (0x80_34ff, Nothing, Registers, Registers),
        (0x00_3500, Nothing, Nothing, Nothing),
        (0x00_6000, Nothing, Ram(0), Ram(0)),
        (0xbf_7fff, Nothing, Ram(0x1fff), Ram(0x1fff)),
        (0x00_8000, Rom(0), Rom(0), Rom(0)),
        (0x1f_ffff, Rom(0xf_ffff), Rom(0xf_ffff), Rom(0xf_ffff)),
        (0x20_8000, Nothing, Rom(0x10_0000), Rom(0x10_0000)),
        (0x81_8001, Rom(0x8001), Rom(0x8001), Nothing),
        (0x40_0000, Nothing, Rom(0), Rom(0)),
        (0x5f_ffff, Nothing, Rom(0x1f_ffff), Rom(0x1f_ffff)),
        (0xc1_2345, Nothing, Rom(0x1_2345), Nothing),
        (0x60_1234, Ram(0x1234), Nothing, Nothing),
        (0x70_1234, Ram(0x1234), Ram(0x1234), Ram(0x1234)),
        (0x71_8000, Ram(0x8000), Ram(0x1_8000), Ram(0x1_8000)),
        (0xf1_8000, Ram(0x8000), Ram(0x1_8000), Nothing),
        (0x78_0000, Ram(0), Nothing, Nothing),
        (0x7e_0000, Nothing, Nothing, Nothing),
        (0x7f_ffff, Nothing, Nothing, Nothing),
        (0xff_ffff, Ram(0xffff), Nothing, Nothing),
    ];
    for (address, mario, gsu1, gsu2) in cases {
        assert_eq!(Mario.place(address), mario, "MC1, {address:06x}");
        assert_eq!(Gsu1.place(address), gsu1, "GSU-1, {address:06x}");
        assert_eq!(Gsu2.place(address), gsu2, "GSU-2, {address:06x}");
    }
}

#[test]
fn registers_are_exactly_where_the_map_says() {
    for model in [Model::Mario, Model::Gsu1, Model::Gsu2] {
        let mut cart = Cart::new(model);
        for address in 0..0x1_0000 {
            // Some places in the registers' area are open bus, but none outside of it answer.
            if model.place(address) != Place::Registers {
                assert_eq!(cart.read(address), None, "{model:?}, {address:04x}");
            }
        }
    }
}

#[test]
fn memory_repeats_as_the_largest_power_of_two_and_then_the_rest() {
    assert_eq!(mirror(0, 0), None);
    assert_eq!(mirror(12345, 1), Some(0));
    for size in [0x8000, 0x1_0000, 0x10_0000] {
        for offset in [0, 1, 0x7fff, 0x8000, 0x1_2345, 0x1f_ffff] {
            assert_eq!(mirror(offset, size), Some(offset % size));
        }
    }
    // 3 parts are 0 1 2 2, and 7 are 0 1 2 3 4 5 6 6. Then they start again.
    let parts = |size| (0..16).map(|n| mirror(n, size).unwrap()).collect::<Vec<_>>();
    assert_eq!(parts(3), [0, 1, 2, 2, 0, 1, 2, 2, 0, 1, 2, 2, 0, 1, 2, 2]);
    assert_eq!(parts(7), [0, 1, 2, 3, 4, 5, 6, 6, 0, 1, 2, 3, 4, 5, 6, 6]);
    assert_eq!(parts(5), [0, 1, 2, 3, 4, 4, 4, 4, 0, 1, 2, 3, 4, 4, 4, 4]);
    for size in 1..200 {
        for offset in 0..1000 {
            assert!(mirror(offset, size).unwrap() < size);
        }
    }
}

#[test]
fn the_gsu_sees_the_rom_three_times_and_the_ram_repeats() {
    // LM from the RAM at $8010, with 32 KB, is $0010.
    let mut cart = Cart::cached(&[0x3d, 0xf1, 0x10, 0x80, 0x00]);
    cart.ram = vec![0; 0x8000];
    cart.ram[0x10] = 0x99;
    cart.go(0);
    assert_eq!(cart.get(1), 0x99);

    // Bank 3 has $1:8000 of the file, in both halves, as does bank $41.
    for (bank, at) in [(0x03, 0x8123), (0x03, 0x0123), (0x41, 0x8123)] {
        // FROM R1, ROMB, then R14 from R2, and GETB
        let mut cart = Cart::cached(&[0xb1, 0x3f, 0xdf, 0x22, 0x1e, 0xef, 0x00]);
        cart.rom[0x1_8123] = 0x5a;
        cart.set(1, bank);
        cart.set(2, at);
        cart.go(0);
        assert_eq!(cart.get(0), 0x5a, "{bank:02x}:{at:04x}");
    }
}
