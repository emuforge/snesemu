//! The registers, the data ROM's port, the mathematics and the map. `src/tests.rs` has the
//! decompression.

use forge_state::{StateIo, Stateful};
use snes_spc7110::{PROGRAM, Place, Rate, Spc7110, mirror};

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }
}

/// A ROM file in which each byte of the data ROM tells a lot about where it is.
fn rom(data: usize) -> Vec<u8> {
    (0..PROGRAM + data).map(byte_at).collect()
}

fn byte_at(at: usize) -> u8 {
    (at ^ at >> 8 ^ at >> 16).wrapping_mul(31) as u8
}

fn data_at(at: usize) -> u8 {
    byte_at(PROGRAM + at)
}

/// The chip with a ROM.
struct Cart {
    chip: Spc7110,
    rom: Vec<u8>,
}

impl Cart {
    fn new() -> Self {
        Self { chip: Spc7110::new(), rom: rom(0x10_0000) }
    }

    fn read(&mut self, address: u32) -> u8 {
        self.chip.read(address, 0, &self.rom, &[]).unwrap()
    }

    fn write(&mut self, address: u32, value: u8) {
        self.chip.write(address, value, 0, &self.rom, &mut []);
    }

    /// Writes bytes to registers that follow each other, with the lowest byte first.
    fn set(&mut self, address: u32, bytes: usize, value: u32) {
        for (register, byte) in (address..).zip(value.to_le_bytes()).take(bytes) {
            self.write(register, byte);
        }
    }

    fn get(&mut self, address: u32, bytes: u32) -> u32 {
        (0..bytes).fold(0, |all, at| all | u32::from(self.read(address + at)) << (at * 8))
    }

    /// Sets the port's mode and registers. The offset comes last, as that takes the mode over.
    fn port(&mut self, mode: u8, base: u32, offset: u16, step: u16) {
        self.write(0x4818, mode);
        self.set(0x4811, 3, base);
        self.set(0x4816, 2, step.into());
        self.set(0x4814, 2, offset.into());
    }

    fn base_and_offset(&mut self) -> (u32, u32) {
        (self.get(0x4811, 3), self.get(0x4814, 2))
    }
}

#[test]
fn the_port_reads_at_the_base_and_steps_by_one() {
    let mut cart = Cart::new();
    cart.port(0x00, 0x01_FFFE, 0x1234, 0x10);
    for at in 0x01_FFFE..0x02_0005 {
        assert_eq!(cart.read(0x4810), data_at(at));
    }
    assert_eq!(cart.base_and_offset(), (0x02_0005, 0x1234));
}

#[test]
fn the_port_steps_by_a_step_with_or_without_a_sign() {
    let mut cart = Cart::new();
    for (mode, step, want) in [
        (0x01, 0x0123, 0x03_0123),
        (0x01, 0xFFFE, 0x03_FFFE),
        (0x05, 0xFFFE, 0x02_FFFE),
        // One has no sign, and the step is not used.
        (0x04, 0xFFFE, 0x03_0001),
    ] {
        cart.port(mode, 0x03_0000, 0, step);
        assert_eq!(cart.read(0x4810), data_at(0x03_0000), "{mode:02X}");
        assert_eq!(cart.base_and_offset(), (want, 0), "{mode:02X}");
    }
    // The base has 24 bits.
    cart.port(0x05, 0, 0, 0xFFFF);
    cart.read(0x4810);
    assert_eq!(cart.base_and_offset(), (0xFF_FFFF, 0));
}

#[test]
fn the_port_can_read_at_base_and_offset_and_step_the_offset() {
    let mut cart = Cart::new();
    for (mode, offset, at) in
        [(0x02, 0x8000, 0x04_8000), (0x0A, 0x8000, 0x03_8000), (0x0A, 0x7FFF, 0x04_7FFF)]
    {
        cart.port(mode, 0x04_0000, offset, 0);
        assert_eq!(cart.read(0x4810), data_at(at), "{mode:02X}");
        assert_eq!(cart.base_and_offset(), (0x04_0001, offset.into()));
    }
    // The offset has 16 bits.
    cart.port(0x13, 0x04_0000, 0xFFFF, 3);
    assert_eq!(cart.read(0x4810), data_at(0x04_FFFF));
    assert_eq!(cart.read(0x4810), data_at(0x04_0002));
    assert_eq!(cart.base_and_offset(), (0x04_0000, 5));
}

#[test]
fn writing_both_bytes_of_the_offset_in_any_order_takes_the_mode_over_and_can_add_it() {
    for (mode, offset, want) in [
        (0x00, 0x1280_u16, 0x05_0000),
        (0x20, 0x1280, 0x05_0080),
        (0x28, 0x1280, 0x04_FF80),
        (0x28, 0x1270, 0x05_0070),
        (0x40, 0x9280, 0x05_9280),
        (0x48, 0x9280, 0x04_9280),
        (0x60, 0x9280, 0x05_0000),
    ] {
        for order in [[0, 1], [1, 0]] {
            let mut cart = Cart::new();
            cart.set(0x4811, 3, 0x05_0000);
            cart.write(0x4818, mode);
            for at in order {
                assert_eq!(cart.get(0x4811, 3), 0x05_0000, "nothing yet");
                cart.write(0x4814 + at, offset.to_le_bytes()[at as usize]);
                cart.write(0x4814 + at, offset.to_le_bytes()[at as usize]);
            }
            // The second byte was written once more, and alone that does nothing.
            assert_eq!(cart.get(0x4811, 3), want, "{mode:02X}");
        }
    }
    // A new mode waits for the offset.
    let mut cart = Cart::new();
    cart.port(0x00, 0x10, 0, 7);
    cart.write(0x4818, 0x01);
    cart.read(0x4810);
    assert_eq!(cart.get(0x4811, 3), 0x11);
    cart.write(0x4814, 0);
    cart.read(0x4810);
    assert_eq!(cart.get(0x4811, 3), 0x12);
    cart.write(0x4815, 0);
    cart.read(0x4810);
    assert_eq!(cart.get(0x4811, 3), 0x19);
}

#[test]
fn the_second_port_reads_at_base_and_offset_and_can_add_it() {
    for (mode, at, want) in [
        (0x00, 0x06_F000, 0x06_0000),
        (0x08, 0x05_F000, 0x06_0000),
        (0x60, 0x06_F000, 0x06_F000),
        (0x68, 0x05_F000, 0x05_F000),
    ] {
        let mut cart = Cart::new();
        cart.port(mode, 0x06_0000, 0xF000, 9);
        assert_eq!(cart.read(0x481A), data_at(at), "{mode:02X}");
        assert_eq!(cart.base_and_offset(), (want, 0xF000), "{mode:02X}");
    }
}

#[test]
fn products_and_quotients_are_the_numbers_that_they_should_be() {
    let mut random = Random(6);
    let edges = [0u32, 1, 2, 0x7FFF, 0x8000, 0xFFFF, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF];
    for round in 0..20_000 {
        let mut number = || match random.below(3) {
            0 => edges[random.below(edges.len())],
            _ => random.next() as u32 >> random.below(32),
        };
        let (a, b) = (number(), number() as u16);
        let signed = round % 2 == 1;
        let mut cart = Cart { chip: Spc7110::new(), rom: Vec::new() };
        cart.write(0x482E, signed.into());
        cart.set(0x4820, 4, a);
        cart.set(0x4824, 2, b.into());
        let product = if signed {
            (i64::from(a as u16 as i16) * i64::from(b as i16)) as u32
        } else {
            (a & 0xFFFF) * u32::from(b)
        };
        assert_eq!(cart.get(0x4828, 4), product, "{a:X} * {b:X}");
        assert_eq!(cart.read(0x482F), 0);

        cart.set(0x4826, 2, b.into());
        let (quotient, remainder) = match (b, signed) {
            (0, _) => (0, a & 0xFFFF),
            (_, false) => (a / u32::from(b), a % u32::from(b)),
            (_, true) => {
                let (a, b) = (i64::from(a as i32), i64::from(b as i16));
                ((a / b) as u32, (a % b) as u32 & 0xFFFF)
            }
        };
        assert_eq!(cart.get(0x4828, 4), quotient, "{a:X} / {b:X}, {signed}");
        assert_eq!(cart.get(0x482C, 2), remainder, "{a:X} / {b:X}, {signed}");
        assert_eq!(cart.get(0x4820, 4), a);
    }
}

#[test]
fn the_map_is_what_macdonald_and_dark_force_say() {
    let mut cart = Cart::new();
    for (register, value) in [(0x4831, 2), (0x4832, 5), (0x80_4833, 7)] {
        cart.write(register, value);
        assert_eq!(cart.read(register), value);
    }
    let window = [0, 2, 5, 7];
    for bank in 0..0x100usize {
        let at = |low: usize| (bank << 16 | low) as u32;
        let inside = |low: usize| (bank & 0xF) << 16 | low;
        let rom = |block: usize, low: usize| match block {
            0 => Place::Program(inside(low)),
            _ => Place::Data(window[block] << 20 | inside(low)),
        };
        let place = |low| cart.chip.place(at(low));
        match bank {
            0x00..=0x3F | 0x80..=0xBF => {
                let block = bank >> 4 & 3;
                let block = if block == 1 { 0 } else { block };
                assert_eq!(place(0x8000), rom(block, 0x8000), "{bank:02X}");
                assert_eq!(place(0xFFFF), rom(block, 0xFFFF), "{bank:02X}");
                assert_eq!(place(0x6000), Place::Ram(0));
                assert_eq!(place(0x7FFF), Place::Ram(0x1FFF));
                for low in 0x2200..0x6000 {
                    let register = matches!(low, 0x4800..=0x480C | 0x4810..=0x4818 | 0x481A)
                        || matches!(low, 0x4820..=0x4834 | 0x4840..=0x4842);
                    let want = if register { Place::Registers } else { Place::Nothing };
                    assert_eq!(place(low), want, "{low:04X}");
                }
            }
            0x50 => assert_eq!(place(0x1234), Place::Decompressed),
            0x40..=0x7F => assert_eq!(place(0x9234), Place::Nothing),
            _ => assert_eq!(place(0x1234), rom(bank >> 4 & 3, 0x1234)),
        }
    }
}

#[test]
fn the_rom_s_two_parts_are_mirrored_on_their_own() {
    // 2 MB of data ROM: block 2 is block 0 again (Dark Force's example).
    let size = PROGRAM + 0x20_0000;
    let mut chip = Spc7110::new();
    assert_eq!(chip.rom_address(0xC0_1234, size), Some(0x1234));
    assert_eq!(chip.rom_address(0x1F_8000, size), Some(0xF_8000));
    assert_eq!(chip.rom_address(0xD0_0001, size), Some(PROGRAM + 1));
    assert_eq!(chip.rom_address(0xE0_0001, size), Some(PROGRAM + 0x10_0001));
    assert_eq!(chip.rom_address(0xF0_0001, size), Some(PROGRAM + 1));
    chip.write(0x4831, 1, 0, &[], &mut []);
    assert_eq!(chip.rom_address(0xD0_0001, size), Some(PROGRAM + 0x10_0001));
    assert_eq!(chip.rom_address(0x00_6000, size), None);
    // Without a data ROM, and with a small program.
    assert_eq!(chip.rom_address(0xD0_0000, 0x8000), None);
    assert_eq!(chip.rom_address(0xC0_8001, 0x8000), Some(1));
    assert_eq!(chip.rom_address(0xC0_0000, 0), None);
    assert_eq!(mirror(0x35, 0x30), Some(0x25));
}

#[test]
fn the_ram_can_only_be_used_while_it_is_on() {
    let mut chip = Spc7110::new();
    let mut ram = vec![0x11; 0x2000];
    chip.write(0x00_6005, 0x22, 0, &[], &mut ram);
    assert_eq!(chip.read(0x00_6005, 0, &[], &ram), None);
    chip.write(0x00_4830, 0x80, 0, &[], &mut ram);
    assert_eq!(chip.read(0xBF_6005, 0, &[], &ram), Some(0x11));
    chip.write(0x3F_6005, 0x22, 0, &[], &mut ram);
    assert_eq!(chip.read(0x80_6005, 0, &[], &ram), Some(0x22));
    assert_eq!(chip.read(0x80_6005, 0, &[], &[]), None);
}

#[test]
fn a_cartridge_without_a_clock_has_none_and_is_always_ready() {
    let mut cart = Cart::new();
    cart.chip.set_time(1_000_000, 5);
    assert_eq!(cart.chip.battery(10), None);
    assert!(!cart.chip.load_battery(&[0; 24], 0, 10));
    cart.write(0x4840, 1);
    for value in [0xC, 0] {
        assert_eq!(cart.read(0x4842), 0x80);
        cart.write(0x4841, value);
    }
    assert_eq!((cart.read(0x4840), cart.read(0x4841)), (1, 0));
    assert!(cart.chip.rtc().is_none());
}

#[test]
fn a_reset_turns_the_chip_on_again_and_the_clock_goes_on() {
    // All zeros, so that the decompression is mode 0.
    let rom = vec![0; PROGRAM + 0x1000];
    let mut chip = Spc7110::with_rtc(1000, Rate::NTSC);
    let fresh = chip.clone();
    for (register, value) in [(0x4831, 9), (0x4830, 0x80), (0x4811, 4), (0x4806, 1), (0x4840, 1)] {
        chip.write(register, value, 0, &rom, &mut []);
    }
    assert_ne!(chip, fresh);
    chip.reset(0);
    assert_eq!(chip, fresh);
    // 10 seconds and a bit later.
    chip.reset(220_000_000);
    let saved = chip.battery(220_000_000).unwrap();
    assert_eq!(saved[16..], 1010u64.to_le_bytes());
}

#[test]
fn nothing_stops_the_program_whatever_is_read_and_written() {
    let mut random = Random(9);
    for size in [0, 1, PROGRAM, PROGRAM + 1, PROGRAM + 0x1_2345] {
        let (rom, mut ram) = (vec![0x5A; size], vec![0; size.min(0x1001)]);
        let mut chip = Spc7110::with_rtc(random.next(), Rate::PAL);
        let mut clock = 0u64;
        for round in 0..20_000 {
            clock = clock.wrapping_add(random.next() >> random.below(64));
            let register = 0x4800 | random.below(0x50) as u32;
            let value = random.next() as u8;
            // A start can skip up to 64 KB, which takes a while.
            match random.below(4) {
                0 => chip.write(random.next() as u32, value, clock, &rom, &mut ram),
                1 if register == 0x4806 && round % 16 != 0 => {}
                1 => chip.write(register, value, clock, &rom, &mut ram),
                2 => drop(chip.read(register, clock, &rom, &ram)),
                _ => drop(chip.read(random.next() as u32, clock, &rom, &ram)),
            }
            if round % 1000 == 0 {
                chip.set_time(random.next(), clock);
                let saved = chip.battery(clock).unwrap();
                assert!(chip.load_battery(&saved, random.next(), clock));
            }
        }
    }
}

fn save(chip: &mut Spc7110) -> Vec<u8> {
    let mut io = StateIo::save();
    chip.state(&mut io);
    io.into_bytes()
}

/// A chip in the middle of everything.
fn busy(random: &mut Random, rom: &[u8], with_rtc: bool) -> Spc7110 {
    let mut chip = if with_rtc { Spc7110::with_rtc(99_999, Rate::NTSC) } else { Spc7110::new() };
    for _ in 0..200 {
        let register = 0x4801 + random.below(0x42) as u32;
        chip.write(register, random.next() as u8, 1000, rom, &mut []);
    }
    for _ in 0..50 {
        chip.read(0x4800, 1000, rom, &[]);
    }
    chip
}

#[test]
fn a_loaded_state_is_equal_and_goes_on_the_same_way() {
    let mut random = Random(10);
    let rom = rom(0x1_0000);
    for round in 0..40 {
        let with_rtc = round % 2 == 0;
        let mut chip = busy(&mut random, &rom, with_rtc);
        let bytes = save(&mut chip);
        let mut loaded = busy(&mut random, &rom, with_rtc);
        let mut io = StateIo::load(bytes.clone());
        loaded.state(&mut io);
        assert_eq!(io.failed(), None);
        assert_eq!(loaded, chip);
        assert_eq!(save(&mut loaded), bytes);
        for at in 0..2000u32 {
            let (register, clock) = (0x4800 + at % 0x43, 1000 + u64::from(at) * 100_000);
            let want = chip.read(register, clock, &rom, &[]);
            assert_eq!(loaded.read(register, clock, &rom, &[]), want);
        }
        assert_eq!(loaded, chip);

        // It does not go into a cartridge that has a clock when this one has none, or the reverse.
        let mut other = busy(&mut random, &rom, !with_rtc);
        let mut io = StateIo::load(bytes);
        other.state(&mut io);
        assert!(io.failed().is_some());
    }
}

#[test]
fn a_damaged_state_fails_or_can_still_be_run() {
    let mut random = Random(11);
    let rom = rom(0x1_0000);
    let bytes = save(&mut busy(&mut random, &rom, true));
    for round in 0..3000u64 {
        let mut damaged = bytes.clone();
        for _ in 0..1 + random.below(4) {
            let at = 16 + random.below(bytes.len() - 16);
            damaged[at] = random.next() as u8;
        }
        let mut loaded = Spc7110::with_rtc(0, Rate::NTSC);
        loaded.state(&mut StateIo::load(damaged));
        for register in 0x4800..0x4843 {
            loaded.read(register, round << 20, &rom, &[]);
        }
        for _ in 0..40 {
            loaded.read(0x4800, round << 20, &rom, &[]);
            loaded.read(0x4841, round << 40, &rom, &[]);
        }
    }
    for length in 0..bytes.len() {
        let mut io = StateIo::load(bytes[..length].to_vec());
        Spc7110::with_rtc(0, Rate::NTSC).state(&mut io);
        assert!(io.failed().is_some());
    }
}

#[test]
fn the_layouts_of_saved_states_are_the_recorded_ones() {
    // If one changes, its section needs a new version, and the old one still has to be read.
    for (mut chip, want) in [
        (Spc7110::new(), 615_748_653_595_199_428),
        (Spc7110::with_rtc(0, Rate::PAL), 7_183_848_446_481_761_522),
    ] {
        let mut io = StateIo::probe();
        chip.state(&mut io);
        assert_eq!(io.shape_hash(), want, "{}", io.shape());
    }
}
