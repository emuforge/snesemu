//! Tests of the decompression, through the chip's registers. `tests/` has those of the rest.
//!
//! **What is from outside:** fullsnes' example, which is a text and what it is in each mode, and for mode 0
//! what the chip gave for two short inputs. The round trips go through compressors of our own, which
//! are the decompression turned around. They have the coder's table of the port. Those of modes 1 and
//! 2 are written from fullsnes' description in another way than `pixels.rs`.
//!
//! **What the round trips cannot show:** a mistake that both sides have. That is a wrong number in the
//! table, or a rule that fullsnes has wrong or that was misread for both. **The examples are the check
//! of that, but they are short:** 64 bytes each, which are 4 tiles in mode 1 and 2 in mode 2.
//! They use all 15 contexts of mode 1, 29 of the 31 of mode 2 and 22 of the 30 of mode 0
//! ([`the_examples_use_most_contexts`]). What only matters in the others or in longer data is not checked
//! from outside for modes 1 and 2. fullsnes does not say whether its examples were checked on a
//! console. Only data of a game, with what a console makes of it, can show more.

use std::collections::BTreeSet;

use forge_state::{StateIo, Stateful};

use crate::mode0::EVOLUTION;
use crate::{PROGRAM, Place, Spc7110};

/// "Compression/Decompression Example" in fullsnes' "SPC7110 Notes".
const TEXT: &[u8; 64] = b"Test123.ABCDABCDAAAAAAAAaaaabbbbccccdddd7654321076543210.Test123";
/// The same in mode 0.
#[rustfmt::skip]
const TEXT_AS_MODE_0: [u8; 45] = [
    0x68, 0x91, 0x36, 0x15, 0xF8, 0xBF, 0x42, 0x35, 0x2F, 0x67, 0x3D, 0xB7, 0xAA, 0x05, 0xB4, 0xF7,
    0x70, 0x7A, 0x26, 0x20, 0xEA, 0x58, 0x2C, 0x09, 0x61, 0x00, 0xC5, 0x00, 0x8C, 0x6F, 0xFF, 0xD1,
    0x42, 0x9D, 0xEE, 0x7F, 0x72, 0x87, 0xDF, 0xD6, 0x5F, 0x92, 0x65, 0x00, 0x00,
];
/// The same in mode 1.
#[rustfmt::skip]
const TEXT_AS_MODE_1: [u8; 47] = [
    0x4B, 0xF6, 0x80, 0x1E, 0x3A, 0x4C, 0x42, 0x6C, 0xDA, 0x16, 0x0F, 0xC6, 0x44, 0xED, 0x64, 0x10,
    0x77, 0xAF, 0x50, 0x00, 0x05, 0xC0, 0x01, 0x27, 0x22, 0xB0, 0x83, 0x51, 0x05, 0x32, 0x4A, 0x1E,
    0x74, 0x93, 0x08, 0x76, 0x07, 0xE5, 0x32, 0x12, 0xB4, 0x99, 0x9E, 0x55, 0xA3, 0xF8, 0x00,
];
/// The same in mode 2.
#[rustfmt::skip]
const TEXT_AS_MODE_2: [u8; 52] = [
    0x13, 0xB3, 0x27, 0xA6, 0xF4, 0x5C, 0xD8, 0xED, 0x6C, 0x6D, 0xF8, 0x76, 0x80, 0xA7, 0x87, 0x20,
    0x39, 0x4B, 0x37, 0x1A, 0xCC, 0x3F, 0xE4, 0x3D, 0xBE, 0x65, 0x2D, 0x89, 0x7E, 0x0B, 0x0A, 0xD3,
    0x46, 0xD5, 0x0C, 0x1F, 0xD3, 0x81, 0xF3, 0xAD, 0xDD, 0xE8, 0x5C, 0xC0, 0xBD, 0x62, 0xAA, 0xCB,
    0xF8, 0xB5, 0x38, 0x00,
];
const EXAMPLES: [&[u8]; 3] = [&TEXT_AS_MODE_0, &TEXT_AS_MODE_1, &TEXT_AS_MODE_2];

/// Where the compressed data is in the data ROM, and the directory.
const DATA: usize = 0x02_3456;
const DIRECTORY: usize = 0x01_2345;
const ENTRY: usize = 0xAB;

/// A ROM file in which an entry of the directory has data in a mode.
fn rom(mode: u8, data: &[u8]) -> Vec<u8> {
    let mut rom = vec![0; PROGRAM + 0x10_0000];
    let entry = PROGRAM + DIRECTORY + ENTRY * 4;
    let [_, high, middle, low] = (DATA as u32).to_be_bytes();
    rom[entry..entry + 4].copy_from_slice(&[mode, high, middle, low]);
    rom[PROGRAM + DATA..][..data.len()].copy_from_slice(data);
    rom
}

/// A chip that started it, after it skips some bytes.
fn started(rom: &[u8], skip: u16) -> Spc7110 {
    let mut chip = Spc7110::new();
    let [low, middle, high, _] = (DIRECTORY as u32).to_le_bytes();
    let [skip_low, skip_high] = skip.to_le_bytes();
    for (register, value) in (0x4801..).zip([low, middle, high, ENTRY as u8, skip_low, skip_high]) {
        chip.write(register, value, 0, rom, &mut []);
    }
    chip
}

fn take(chip: &mut Spc7110, count: usize, rom: &[u8]) -> Vec<u8> {
    (0..count).map(|_| chip.read(0x4800, 0, rom, &[]).unwrap()).collect()
}

/// The arithmetic coder, turned around.
///
/// The decoder keeps how far its value is above the lowest one of the range, so an encoder keeps that
/// lowest one, and it is what the data is in the end. Adding to it can carry into bits that were
/// already sent.
struct Encoder {
    contexts: [(u8, bool); 31],
    used: BTreeSet<usize>,
    sent: Vec<bool>,
    low: u16,
    top: u16,
}

impl Encoder {
    fn new() -> Self {
        let used = BTreeSet::new();
        Self { contexts: [(0, false); 31], used, sent: Vec::new(), low: 0, top: 0xFF }
    }

    fn symbol(&mut self, context: usize, symbol: bool) {
        self.used.insert(context);
        let (state, invert) = &mut self.contexts[context];
        let now = &EVOLUTION[usize::from(*state)];
        self.top -= u16::from(now.prob);
        if symbol != *invert {
            self.low += self.top + 1;
            self.top = u16::from(now.prob) - 1;
            *invert ^= now.toggle_invert;
            *state = now.next_lps;
        } else if self.top < 0x7F {
            *state = now.next_mps;
        }
        if self.low > 0xFF {
            self.low &= 0xFF;
            let zero = self.sent.iter().rposition(|bit| !bit).expect("it is below 1");
            self.sent[zero..].iter_mut().for_each(|bit| *bit = !*bit);
        }
        while self.top < 0x7F {
            self.sent.push(self.low & 0x80 != 0);
            self.low = self.low << 1 & 0xFF;
            self.top = self.top << 1 | 1;
        }
    }

    /// The data, and which contexts were used.
    fn finish(mut self) -> (Vec<u8>, BTreeSet<usize>) {
        self.sent.extend((0..8).rev().map(|bit| self.low >> bit & 1 != 0));
        let byte = |bits: &[bool]| {
            bits.iter().enumerate().fold(0, |all, (at, bit)| all | u8::from(*bit) << (7 - at))
        };
        (self.sent.chunks(8).map(byte).collect(), self.used)
    }
}

fn compress_mode_0(data: &[u8]) -> (Vec<u8>, BTreeSet<usize>) {
    let mut encoder = Encoder::new();
    let mut before = std::collections::VecDeque::from([false; 16]);
    for byte in data {
        // Which bits of this half differ from those 16 bits before.
        let mut differ = 0usize;
        for bit in 0..8 {
            let value = byte >> (7 - bit) & 1 != 0;
            let symbol = value != before.pop_front().unwrap();
            before.push_back(value);
            if bit == 4 {
                differ = 0;
            }
            encoder.symbol(bit / 4 * 15 + (1 << (bit % 4)) - 1 + differ, symbol);
            differ = differ << 1 | usize::from(symbol);
        }
    }
    encoder.finish()
}

/// The pixels of tiles, from left to right and from the top down. Bitplane 0 is the highest bit.
fn pixels(bits: usize, data: &[u8]) -> Vec<usize> {
    let mut pixels = Vec::new();
    for tile in data.chunks(bits * 8) {
        for row in 0..8 {
            for shift in (0..8).rev() {
                let plane = |plane: usize| tile.get(plane / 2 * 16 + row * 2 + plane % 2);
                // What is missing at the end can be anything.
                let bit = |at| usize::from(plane(at).map_or(0, |byte| byte >> shift & 1));
                pixels.push((0..bits).fold(0, |value, at| value << 1 | bit(at)));
            }
        }
    }
    pixels
}

/// The context of a symbol, from the symbols before it and the relation, written as a list.
fn context(bits: usize, before: &[usize], relation: usize) -> usize {
    match (bits, before) {
        (2, []) => [0, 1, 2, 3, 4][relation],
        (2, [0]) => [5, 7, 9, 11, 13][relation],
        (2, [_]) => [6, 8, 10, 12, 14][relation],
        (_, []) => 0,
        (_, [0]) => 1,
        (_, [_]) => 2,
        (_, [0, 0]) => [3, 4, 5, 6, 7][relation],
        (_, [0, _]) => [8, 9, 10, 11, 12][relation],
        (_, [_, 0]) => 13,
        (_, [_, _]) => 14,
        (_, [0, 0, third]) => [15, 17, 19, 21, 23][relation] + third,
        (_, [0, _, third]) => 25 + third,
        (_, [_, 0, third]) => 27 + third,
        (_, [_, _, third]) => 29 + third,
        _ => unreachable!(),
    }
}

/// Modes 1 and 2, with 2 and 4 bits for each pixel.
fn compress_pixels(bits: usize, data: &[u8]) -> (Vec<u8>, BTreeSet<usize>) {
    let mut encoder = Encoder::new();
    let pixels = pixels(bits, data);
    let mut recent: Vec<usize> = (0..1 << bits).collect();
    let use_now = |list: &mut Vec<usize>, value| {
        list.retain(|&other| other != value);
        list.insert(0, value);
    };
    for (at, value) in pixels.iter().enumerate() {
        let back = |count| if count <= at { pixels[at - count] } else { 0 };
        let (left, above, corner) = (back(if bits == 2 { 2 } else { 1 }), back(8), back(9));
        let relation = match BTreeSet::from([left, above, corner]).len() {
            1 => 0,
            3 => 4,
            _ if left == above => 1,
            _ if above == corner => 2,
            _ => 3,
        };
        use_now(&mut recent, left);
        let mut order = recent.clone();
        for value in [corner, above, left] {
            use_now(&mut order, value);
        }
        let rank = order.iter().position(|other| other == value).unwrap();
        let mut before = Vec::new();
        for shift in (0..bits).rev() {
            let symbol = rank >> shift & 1;
            encoder.symbol(context(bits, &before, relation), symbol != 0);
            before.push(symbol);
        }
    }
    encoder.finish()
}

fn compress_and_say(mode: u8, data: &[u8]) -> (Vec<u8>, BTreeSet<usize>) {
    match mode {
        0 => compress_mode_0(data),
        1 => compress_pixels(2, data),
        _ => compress_pixels(4, data),
    }
}

fn compress(mode: u8, data: &[u8]) -> Vec<u8> {
    compress_and_say(mode, data).0
}

struct Random(u64);

/// How many kinds [`Random::data`] has.
const KINDS: usize = 8;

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

    fn data(&mut self, kind: usize, length: usize) -> Vec<u8> {
        let mut data: Vec<u8> = Vec::with_capacity(length + 200);
        while data.len() < length {
            let n = data.len();
            match kind {
                1 => data.push(if self.below(20) == 0 { self.next() as u8 } else { 0 }),
                2 => data.push(if self.below(50) == 0 { self.next() as u8 } else { 0xFF }),
                3 if n >= 2 && self.below(10) != 0 => data.push(data[n - 2]),
                4 => {
                    let byte = self.next() as u8;
                    data.extend(std::iter::repeat_n(byte, 1 + self.below(200)));
                }
                5 => data.push((n / 3) as u8),
                // Shapes in tiles with 2 or 4 bitplanes, of which some are empty.
                6 => {
                    let (from, to, planes) = (self.below(8), self.below(8), self.next());
                    let row = ((0xFFu16 >> from) & (0xFFu16 << to)) as u8;
                    let plane = |at| (at / 16 * 2 + at % 2) as u32;
                    data.extend((0..32).map(|at| row * (planes >> plane(at) & 1) as u8));
                }
                7 => {
                    let (kind, length) = (self.below(7), 1 + self.below(300));
                    data.extend(self.data(kind, length));
                }
                _ => data.push(self.next() as u8),
            }
        }
        data.truncate(length);
        data
    }
}

#[test]
fn fullsnes_example_decompresses_to_its_text_in_each_mode() {
    for (mode, example) in (0..).zip(EXAMPLES) {
        let rom = rom(mode, example);
        assert_eq!(take(&mut started(&rom, 0), 64, &rom), TEXT, "mode {mode}");
    }
}

#[test]
fn two_short_inputs_give_what_the_chip_gave() {
    // jolly_codger lists 8 bytes of input and of output for each as the SPC7110's, and neviksti quotes
    // that on 2008-06-24 (https://forums.nesdev.org/viewtopic.php?p=34421#p34421).
    let check = |input: &[u8], want: &[u8]| {
        let rom = rom(0, input);
        assert_eq!(take(&mut started(&rom, 0), want.len(), &rom), want, "{input:02X?}");
    };
    check(&[0x00, 0x45, 0, 0, 0, 0, 0, 0], &[0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20]);
    // 8 bytes of ones are only enough for 6 bytes, and what came after them is not given. With more
    // ones, the last two are also what the list has. With zeros, they are not.
    let want = [0xFF, 0x77, 0xCC, 0xCC, 0x55, 0xDD, 0x00, 0x00];
    check(&[0xFF; 8], &want[..6]);
    check(&[0xFF; 16], &want);
}

#[test]
fn our_compressors_give_exactly_fullsnes_examples() {
    for (mode, example) in (0..).zip(EXAMPLES) {
        assert_eq!(compress(mode, TEXT), example, "mode {mode}");
    }
}

#[test]
fn the_examples_use_most_contexts() {
    let unused: [&[usize]; 3] = [&[2, 5, 6, 11, 12, 13, 14, 26], &[], &[16, 20]];
    for ((mode, all), want) in [(0, 30), (1, 15), (2, 31)].into_iter().zip(unused) {
        let (_, used) = compress_and_say(mode, TEXT);
        let unused: Vec<usize> = (0..all).filter(|context| !used.contains(context)).collect();
        assert_eq!(unused, want, "mode {mode}");
    }
}

/// Checks that data comes back, and gives the contexts that it used.
fn check(mode: u8, data: &[u8], filler: u8, what: &str) -> BTreeSet<usize> {
    let (compressed, used) = compress_and_say(mode, data);
    let mut rom = rom(mode, &compressed);
    // What comes after the data must not matter.
    rom[PROGRAM + DATA + compressed.len()..].fill(filler);
    let got = take(&mut started(&rom, 0), data.len(), &rom);
    let wrong = got.iter().zip(data).position(|(got, want)| got != want);
    assert_eq!(wrong, None, "mode {mode}, {what}, {} bytes", data.len());
    used
}

#[test]
fn each_mode_gives_data_of_every_kind_and_length_back_and_uses_all_its_contexts() {
    let mut random = Random(0x7110);
    for (mode, all) in [(0, 30), (1, 15), (2, 31)] {
        let mut used = BTreeSet::new();
        for length in (0..300).chain([1023, 1024, 4095, 30_000, 65_535, 65_536]) {
            for kind in 0..KINDS {
                let data = random.data(kind, length);
                used.extend(check(mode, &data, length as u8, &format!("kind {kind}")));
            }
        }
        assert_eq!(used, (0..all).collect(), "mode {mode}");
    }
}

#[test]
fn what_random_compressed_data_gives_can_be_compressed_again() {
    let mut random = Random(0xC0DE);
    for round in 0..300 {
        let mode = (round % 3) as u8;
        let data = random.data([0, 1, 2, 4][round / 3 % 4], 3000);
        let rom = rom(mode, &data);
        let output = take(&mut started(&rom, 0), 2000, &rom);
        check(mode, &output, 0xA5, "random compressed data");
    }
}

#[test]
fn a_state_that_is_saved_anywhere_in_a_mode_goes_on_with_the_same_bytes() {
    let mut random = Random(0x5A7E);
    for mode in 0..3 {
        let data = random.data(7, 400);
        let other = random.data(0, 400);
        let rom = rom(mode, &compress(mode, &data));
        let mut chip = started(&rom, 0);
        // Each place in several tiles, also between the bytes of a row.
        for done in 0..=data.len() {
            let mut io = StateIo::save();
            chip.state(&mut io);
            let bytes = io.into_bytes();
            // It goes into a chip that is in the middle of something else.
            let mut loaded = started(&self::rom((mode + 1) % 3, &other), 0);
            take(&mut loaded, done % 50, &rom);
            let mut io = StateIo::load(bytes.clone());
            loaded.state(&mut io);
            assert_eq!(io.failed(), None);
            assert_eq!(loaded, chip, "mode {mode}, after {done}");
            let mut io = StateIo::save();
            loaded.state(&mut io);
            assert_eq!(io.into_bytes(), bytes);
            assert_eq!(take(&mut loaded, data.len() - done, &rom), data[done..]);
            take(&mut chip, 1, &rom);
        }
    }
}

#[test]
fn a_new_start_in_any_mode_forgets_the_run_before_it() {
    for (first, second) in [(0, 2), (1, 2), (2, 1), (2, 0), (1, 1), (2, 2)] {
        let before = rom(first, EXAMPLES[usize::from(first)]);
        let after = rom(second, EXAMPLES[usize::from(second)]);
        for done in [0, 1, 17, 40] {
            let mut chip = started(&before, 0);
            take(&mut chip, done, &before);
            chip.write(0x4806, 0, 0, &after, &mut []);
            assert_eq!(take(&mut chip, 64, &after), TEXT, "{first} and then {second}");
        }
    }
}

#[test]
fn zeros_compress_to_a_128th_of_their_symbols() {
    // At the last state of a context, one bit is 128 expected ones (neviksti, 2008-06-24). All modes
    // have as many symbols as bits.
    for mode in 0..3 {
        let size = compress(mode, &[0; 65_536]).len();
        assert!((512..600).contains(&size), "mode {mode}: {size}");
    }
}

#[test]
fn bytes_are_skipped_as_the_mode_says_only_if_480b_says_so() {
    for (mode, example) in (0..).zip(EXAMPLES) {
        let rom = rom(mode, example);
        for (control, times) in [(0, 1), (1, 1), (2, 1 << mode), (3, 1 << mode)] {
            let mut chip = started(&rom, 0);
            chip.write(0x480B, control, 0, &rom, &mut []);
            chip.write(0x4805, 5, 0, &rom, &mut []);
            chip.write(0x4806, 0, 0, &rom, &mut []);
            assert_eq!(take(&mut chip, 64 - 5 * times, &rom), TEXT[5 * times..]);
        }
    }
}

#[test]
fn every_state_can_be_reached_from_the_first_one() {
    let mut reached = vec![0usize];
    let mut at = 0;
    while at < reached.len() {
        let state = &EVOLUTION[reached[at]];
        for next in [state.next_lps, state.next_mps].map(usize::from) {
            if !reached.contains(&next) {
                reached.push(next);
            }
        }
        at += 1;
    }
    assert_eq!(reached.len(), EVOLUTION.len());
}

#[test]
fn the_first_bytes_are_skipped_and_the_counter_counts_only_reads() {
    let rom = rom(0, &TEXT_AS_MODE_0);
    let mut chip = started(&rom, 9);
    let counter = |chip: &mut Spc7110| {
        u16::from_le_bytes([0x4809, 0x480A].map(|at| chip.read(at, 0, &rom, &[]).unwrap()))
    };
    assert_eq!(counter(&mut chip), 0);
    chip.write(0x4809, 0x02, 0, &rom, &mut []);
    chip.write(0x480A, 0x01, 0, &rom, &mut []);
    assert_eq!(take(&mut chip, 3, &rom), TEXT[9..12]);
    assert_eq!(counter(&mut chip), 0xFF);
    // Each address of bank $50 is the same port, and the counter stops nothing.
    chip.write(0x480A, 0x00, 0, &rom, &mut []);
    chip.write(0x4809, 0x01, 0, &rom, &mut []);
    for (at, want) in TEXT[12..].iter().enumerate() {
        assert_eq!(chip.place(0x50_0000 + at as u32 * 997), Place::Decompressed);
        assert_eq!(chip.read(0x50_0000 + at as u32 * 997, 0, &rom, &[]), Some(*want));
    }
    assert_eq!(counter(&mut chip), 0xFFFF - 50);
}

#[test]
fn the_status_is_ready_after_a_start_until_it_is_read() {
    let rom = rom(0, &TEXT_AS_MODE_0);
    assert_eq!(Spc7110::new().read(0x480C, 0, &rom, &[]), Some(0));
    let mut chip = started(&rom, 0);
    assert_eq!(chip.read(0x480C, 0, &rom, &[]), Some(0x80));
    assert_eq!(chip.read(0x480C, 0, &rom, &[]), Some(0));
    assert_eq!(take(&mut chip, 64, &rom), TEXT);
    // Writing $4806 again starts it again.
    chip.write(0x4806, 0, 0, &rom, &mut []);
    assert_eq!(chip.read(0x480C, 0, &rom, &[]), Some(0x80));
    assert_eq!(take(&mut chip, 64, &rom), TEXT);
}

#[test]
fn a_mode_that_does_not_exist_gives_zeros_and_is_counted() {
    for mode in [3, 4, 0xFF] {
        let rom = rom(mode, &TEXT_AS_MODE_0);
        let mut chip = started(&rom, 100);
        assert_eq!((chip.missing().count, chip.missing().mode), (1, mode));
        assert_eq!(chip.read(0x480C, 0, &rom, &[]), Some(0x80));
        assert_eq!(take(&mut chip, 64, &rom), [0; 64]);
        chip.write(0x4806, 0, 0, &rom, &mut []);
        chip.reset(0);
        assert_eq!(chip.missing().count, 2);
    }
    for mode in 0..3 {
        let rom = rom(mode, EXAMPLES[usize::from(mode)]);
        assert_eq!(started(&rom, 9).missing(), crate::Missing::default());
    }
}

/// The self-test in all three games reads each register once before it writes to the port. Its
/// "REG INIT" is only right when both of these are 0.
#[test]
fn the_data_port_gives_nothing_until_something_is_written_to_it() {
    let rom: Vec<u8> = (0..0x12_0000_u32).map(|at| (at % 251) as u8 | 1).collect();
    let data = rom[crate::PROGRAM];
    for (register, value) in (0x4811..=0x4818).map(|register| (register, 0)) {
        let mut chip = Spc7110::new();
        for _ in 0..2 {
            assert_eq!(chip.read(0x481A, 0, &rom, &[]), Some(0));
            assert_eq!(chip.read(0x4810, 0, &rom, &[]), Some(0));
            assert_eq!(chip.read(0x4811, 0, &rom, &[]), Some(0), "the address stays");
            chip.write(register, value, 0, &rom, &mut []);
            assert_eq!(chip.read(0x481A, 0, &rom, &[]), Some(data));
            assert_eq!(chip.read(0x4810, 0, &rom, &[]), Some(data));
            chip.reset(0);
        }
    }
}
