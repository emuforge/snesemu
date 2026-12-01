//! Savestates of whole consoles, which run random programs of our own: without a chip, and with each
//! chip that there is.

mod waits;

use super::*;
use crate::cartridge::{Map, tests::rom};
use crate::chip::Chip;
use crate::nec::tests::{all, newer, others};

/// Numbers that look random, and are the same each time (xorshift).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn byte(&mut self) -> u8 {
        self.next() as u8
    }

    fn once_in(&mut self, times: u64) -> bool {
        self.below(times) == 0
    }

    fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.below(choices.len() as u64) as usize]
    }
}

/// A kind of cartridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Plain(Map),
    Cx4,
    SuperFx,
    Sa1,
    Dsp1,
    Sdd1,
    /// With a clock.
    Spc7110,
    Obc1,
    Srtc,
    /// A DSP-2 from another crate.
    Dsp2,
    /// And an ST010, whose memory has a battery.
    St010,
}

const KINDS: [Kind; 12] = [
    Kind::Plain(Map::LoRom),
    Kind::Plain(Map::HiRom),
    Kind::Cx4,
    Kind::SuperFx,
    Kind::Sa1,
    Kind::Dsp1,
    Kind::Sdd1,
    Kind::Spc7110,
    Kind::Obc1,
    Kind::Srtc,
    Kind::Dsp2,
    Kind::St010,
];

/// 2000-02-28 23:59:58.
const TIME: u64 = 951_782_398;

/// Where the main processor's program is in main memory, with $7E as its bank. It is not in the
/// ROM, as chips can take that. The other places are in the first 8 KB, which bank 0 has too.
const PROGRAM: usize = 0x2000;
/// Where the handlers of interrupts are.
const HANDLERS: usize = 0x200;
/// Jumps to them, where a Super FX's vectors point: BRK, COP, NMI and IRQ. All others do too here.
const JUMPS: usize = 0x100;
/// Where the programs of chips are, in the upper half of bank 0.
const CHIP_PROGRAM: u16 = 0xA000;
/// The handler of the SA-1's own interrupts.
const SA1_HANDLER: u16 = 0xE000;

/// LDA and STA.
fn store(code: &mut Vec<u8>, address: u16, value: u8) {
    let [low, high] = address.to_le_bytes();
    code.extend([0xA9, value, 0x8D, low, high]);
}

/// LDA, and STA to $7F0000 or a little above.
fn read(code: &mut Vec<u8>, address: u16, to: u8) {
    let [low, high] = address.to_le_bytes();
    code.extend([0xAD, low, high, 0x8F, to, 0x00, 0x7F]);
}

/// A part of the main processor's program, which has 8-bit registers.
fn part(random: &mut Random, kind: Kind, code: &mut Vec<u8>) {
    let [a, b, c] = [random.byte(), random.byte(), random.byte()];
    match random.below(22) {
        // The picture. The screen is mostly on.
        0 => store(code, 0x2100, random.pick(&[0x0F, 0x0F, 0x08, 0x8F])),
        1 | 2 => store(code, 0x2101 + u16::from(a) % 0x32, b),
        3 => {
            let register = 0x210D + u16::from(a % 8);
            store(code, register, b);
            store(code, register, c & 3);
        }
        4 => store(code, 0x2133, random.pick(&[0x00, 0x00, 0x04, 0x08, 0x01, 0x03, 0x05])),
        5 => store(code, 0x2105, random.pick(&[0x01, 0x09, 0x03, 0x07, 0x05, 0x00, 0x12])),
        // DMA, between main memory or the ROM and VRAM, CGRAM, OAM, main memory or the colour. It is
        // for one or two of the first four channels.
        6 | 7 => {
            let channels = [a & 3, b & 3];
            for channel in channels.map(|channel| 0x4300 + u16::from(channel) * 0x10) {
                store(code, channel, random.pick(&[0x00, 0x01, 0x02, 0x09, 0x80]));
                store(code, channel + 1, random.pick(&[0x18, 0x22, 0x04, 0x80, 0x32]));
                store(code, channel + 2, random.byte());
                store(code, channel + 3, 0x80 | random.byte());
                store(code, channel + 4, random.pick(&[0x7F, 0x7F, 0x00]));
                // Not 0, which is 65,536 bytes.
                store(code, channel + 5, random.byte() | 1);
                store(code, channel + 6, random.byte() & 1);
            }
            // It stays in the upper half of main memory, where the program is not.
            store(code, 0x2183, 1);
            store(code, 0x2182, random.byte() & 0x7F);
            store(code, 0x420B, 1 << channels[0] | 1 << channels[1]);
        }
        // HDMA with a table that is anything, for the last four channels.
        8 => {
            let channel = 0x4340 + u16::from(a & 3) * 0x10;
            store(code, channel, random.pick(&[0x00, 0x02, 0x03, 0x40, 0x42]));
            store(code, channel + 1, random.pick(&[0x32, 0x0D, 0x26, 0x21, 0x31]));
            store(code, channel + 2, b);
            store(code, channel + 3, c);
            store(code, channel + 4, 0x7F);
            store(code, channel + 7, 0x7F);
            store(code, 0x420C, 0x10 << (a & 3) | random.byte() & 0xF0);
        }
        9 => store(code, 0x420C, a & b & 0xF0),
        // Interrupts, with the pads. And NMI and the pads, with WAI.
        10 => {
            store(code, 0x4207 + 2 * u16::from(a & 1), b);
            store(code, 0x4208 + 2 * u16::from(a & 1), 0);
            store(code, 0x4200, 0x81 | c & 0x30);
            code.push(random.pick(&[0x58, 0x58, 0x78]));
        }
        11 if random.once_in(6) => {
            store(code, 0x4200, 0x81);
            code.push(0xCB);
        }
        // A product or a quotient, which may not be done when it is read.
        12 => {
            store(code, 0x4202, a);
            store(code, 0x4203, b);
            code.extend(vec![0xEA; usize::from(c % 4)]);
            read(code, 0x4216, a);
        }
        13 => {
            store(code, 0x4204, a);
            store(code, 0x4206, b);
            code.extend(vec![0xEA; usize::from(c % 9)]);
            read(code, 0x4214, a);
        }
        14 => read(code, random.pick(&[0x4210, 0x4211, 0x4212, 0x4218, 0x4219, 0x421A, 0x4016]), a),
        15 => read(code, 0x2134 + u16::from(a % 12), b),
        16 => store(code, 0x4016, a & 1),
        // The sound side, whose program also answers.
        17 => {
            store(code, 0x2142, a);
            read(code, 0x2143, b);
        }
        18 => store(code, random.pick(&[0x420D, 0x4201, 0x2180, 0x2181, 0x2182]), a),
        // A short loop.
        19 => code.extend([0xA2, a, 0xCA, 0xD0, 0xFD]),
        // Save memory, in the banks of all maps and chips, and around them.
        20 => {
            let [from, to] = [0, 1].map(|_| random.pick(&[0x70, 0x70, 0x40, 0x72, 0xF0]));
            code.extend([0xAF, a, b & 7, from, 0x8F, b, c & 7, to, 0xEE, a, 0x60 | c & 0xF]);
        }
        _ => chip_part(random, kind, code),
    }
    if random.once_in(3) {
        chip_part(random, kind, code);
    }
}

/// A part that uses the chip.
fn chip_part(random: &mut Random, kind: Kind, code: &mut Vec<u8>) {
    let [a, b, c] = [random.byte(), random.byte(), random.byte()];
    match (kind, random.below(6)) {
        (Kind::Plain(_), _) => code.push(0xEA),
        (Kind::Cx4, 0 | 1) => {
            store(code, 0x7F4D, a & 3);
            store(code, 0x7F4F, b);
        }
        (Kind::Cx4, 2) => store(code, 0x7F48, a & 1),
        // DMA from the ROM to its RAM.
        (Kind::Cx4, 3) => {
            for (at, value) in (0x7F40..).zip([a, 0x80, 0x00, b & 0x7F, 0, c, 0x60, 0x00]) {
                store(code, at, value);
            }
        }
        (Kind::Cx4, 4) => store(code, random.pick(&[0x7F51, 0x7F56, 0x7F59, 0x7F53, 0x7F5D]), 0),
        (Kind::Cx4, _) => read(code, random.pick(&[0x7F5E, 0x6000, 0x6123, 0x7F80]), a),
        (Kind::SuperFx, 0..=2) => {
            read(code, 0x3031, a);
            store(code, 0x3037, random.pick(&[0x00, 0x20, 0x80]));
            store(code, 0x3039, b & 1);
            store(code, 0x303A, random.pick(&[0x18, 0x18, 0x08, 0x10, 0x39]));
            store(code, 0x3034, random.pick(&[0x70, 0x70, 0x00]));
            store(code, 0x301E, c);
            store(code, 0x301F, 0xA0);
        }
        (Kind::SuperFx, 3) => store(code, 0x303A, random.pick(&[0x00, 0x18, 0x18])),
        (Kind::SuperFx, 4) => store(code, 0x3030, a & 0x3E),
        (Kind::SuperFx, _) => read(code, 0x3030 + u16::from(a & 1), b),
        // It mostly runs, with messages and interrupts.
        (Kind::Sa1, 0 | 1) => store(code, 0x2200, a & 0x9F),
        (Kind::Sa1, 2) => {
            store(code, 0x2201, random.pick(&[0xA0, 0x80, 0x00]));
            store(code, 0x2202, b);
        }
        (Kind::Sa1, 3) => store(code, random.pick(&[0x2224, 0x2231, 0x2232, 0x2235]), a),
        (Kind::Sa1, 4) => store(code, random.pick(&[0x3000, 0x6000]) | u16::from(a), b),
        (Kind::Sa1, _) => read(code, random.pick(&[0x2300, 0x3000, 0x3001, 0x6000]), a),
        // Commands that are there, missing or unknown, and values.
        (Kind::Dsp1, 0..=2) => store(code, 0x6000, random.pick(&[0x00, 0x04, 0x10, 0x28, 0x02, a])),
        (Kind::Dsp1, 3) => read(code, 0x7000, a),
        (Kind::Dsp1, _) => read(code, 0x6000, a),
        // Channels that can decompress, and some that do, from an address that stays.
        (Kind::Sdd1, 0..=2) => {
            let channel = 0x4300 + u16::from(a & 3) * 0x10;
            let values = [0x09, 0x18, b, 0x80 | c, 0x00, a | 1, b & 1];
            for (at, value) in (channel..).zip(values) {
                store(code, at, value);
            }
            store(code, 0x4800, 0x0F);
            store(code, 0x4801, 1 << (a & 3) | c & 0x0F);
            store(code, 0x420B, 1 << (a & 3));
        }
        (Kind::Sdd1, 3) => store(code, 0x4804 + u16::from(a & 3), b),
        (Kind::Sdd1, 4) => store(code, 0x4800 | u16::from(a & 1), b),
        (Kind::Sdd1, _) => read(code, 0x4800 + u16::from(a & 0xF), b),
        (Kind::Spc7110, 0) => {
            for (at, value) in (0x4801..).zip([a & 0xF, 0, 0, b & 3, 0, 0, 0, 0xFF, 0, 0]) {
                store(code, at, value);
            }
            store(code, 0x4806, c & 1);
        }
        (Kind::Spc7110, 1) => read(code, 0x4800 + u16::from(a % 0x0D), b),
        (Kind::Spc7110, 2) => {
            store(code, random.pick(&[0x4830, 0x4831, 0x4832, 0x4833]), a);
            store(code, 0x4810 + u16::from(b % 9), c);
            read(code, random.pick(&[0x4810, 0x481A]), a);
        }
        (Kind::Spc7110, 3) => {
            store(code, 0x4820 + u16::from(a % 16), b);
            read(code, 0x4828 + u16::from(c % 8), b);
        }
        // Values, the status, and memory.
        (Kind::Dsp2, 0..=2) => code.extend([0xA9, a, 0x8F, b, 0x80, 0x20 | c & 0x9F]),
        (Kind::Dsp2, _) => {
            code.extend([0xAF, a, 0x80 | b & 0x40, 0x20 | c & 0x9F, 0x8F, a, 0x00, 0x7F]);
        }
        (Kind::St010, 0..=2) => code.extend([0xA9, a, 0x8F, b & 1, 0, 0x60 | c & 0x88]),
        (Kind::St010, _) => {
            code.extend([0xAF, a & 1, b & 0x0F, 0x60 | c & 8, 0x8F, a, 0x00, 0x7F]);
        }
        (Kind::Obc1, 0..=3) => store(code, 0x7FF0 + u16::from(a & 7), b),
        (Kind::Obc1, _) => read(code, 0x7FF0 + u16::from(a & 7), b),
        // The clock is set or read, or anything is sent.
        (Kind::Srtc, 0) => {
            for value in [0xE, 4, 0xD, 0xE, 0, a, b, c, 3, 1, 2, 8, 2, 2, 0, 0, 10, 0xD] {
                store(code, 0x2801, value);
            }
        }
        (Kind::Srtc, 1) => store(code, 0x2801, a),
        (Kind::Srtc, 2) => store(code, 0x2801, 0xD),
        (Kind::Srtc, _) => read(code, 0x2800 + u16::from(a & 1), b),
        // The clock is set, or read.
        (Kind::Spc7110, _) => {
            store(code, 0x4840, 1);
            store(code, 0x4841, random.pick(&[0x03, 0x0C]));
            store(code, 0x4841, a & 0x0F);
            if b & 1 == 0 {
                store(code, 0x4841, c & 7);
            }
            read(code, 0x4841, b);
            read(code, 0x4842, c);
            store(code, 0x4840, 0);
        }
    }
}

/// What the SA-1 runs.
fn sa1_part(random: &mut Random, code: &mut Vec<u8>) {
    let [a, b] = [random.byte(), random.byte()];
    match random.below(10) {
        0 => store(code, 0x2209, a),
        1 => store(code, 0x220A, a & 0xF0),
        2 => {
            store(code, 0x2210, a & 0x83);
            store(code, 0x2212, b);
        }
        // DMA of up to 127 bytes, or a conversion. In I-RAM, they are not where the stack is.
        3 => {
            for (at, value) in [(0x2230, 0x80 | a & 0x47), (0x2238, b & 0x7F)] {
                store(code, at, value);
            }
            store(code, 0x2236, 2 + a % 5);
            store(code, 0x2237, b);
        }
        4 => {
            store(code, 0x2230, random.pick(&[0x30, 0xA0]));
            store(code, 0x2236, 2 + b % 5);
        }
        5 => store(code, 0x2250 + u16::from(a % 5), b),
        6 => code.extend([0xAD, a % 14, 0x23, 0x8D, b, 0x30]),
        7 => code.extend([0xEE, a, 0x60]),
        8 if random.once_in(40) => {
            store(code, 0x220A, 0xF0);
            code.push(0xCB);
        }
        _ => code.extend([0xEE, a, 0x30]),
    }
}

/// Random bytes that are a program for the chip.
fn chip_program(random: &mut Random, kind: Kind) -> Vec<u8> {
    let mut code = Vec::new();
    match kind {
        Kind::Plain(_) | Kind::Dsp1 | Kind::Obc1 | Kind::Srtc | Kind::Dsp2 | Kind::St010 => {}
        // Data to decompress.
        Kind::Sdd1 | Kind::Spc7110 => code.extend((0..0x800).map(|_| random.byte())),
        // Jumps, waits, accesses to the cartridge, and anything.
        Kind::Cx4 => {
            while code.len() < 0x800 {
                let (any, low) = (random.next() as u16, u16::from(random.byte()));
                let word = match random.below(16) {
                    0 => 0x612E,
                    1 => 0x1C00,
                    2 => 0x0A00 | low,
                    3 => 0x7C00 | low & 3,
                    4 => 0x3C00,
                    5 => 0xFC00,
                    _ => any & 0xFBFF,
                };
                code.extend(word.to_le_bytes());
            }
        }
        // Few of them stop it, and some draw.
        Kind::SuperFx => code.extend((0..0x800).map(|_| match random.below(8) {
            0 => 0x4C,
            1 => random.pick(&[0x02, 0x3C, 0xDF, 0xEF, 0x4E]),
            _ => random.byte(),
        })),
        // It can write to all of its memory, and has interrupts. Where it replaces the main
        // processor's vectors, they are the same.
        Kind::Sa1 => {
            let [nmi, irq] = [JUMPS + 8, JUMPS + 12].map(|jump| (jump as u16).to_le_bytes());
            for (at, value) in (0x220C..).zip([nmi, irq].into_iter().flatten()) {
                store(&mut code, at, value);
            }
            store(&mut code, 0x222A, 0xFF);
            store(&mut code, 0x2227, 0x80);
            code.push(0x58);
            while code.len() < 0x2000 {
                sa1_part(random, &mut code);
            }
            let [low, high] = CHIP_PROGRAM.to_le_bytes();
            code.extend([0x4C, low, high]);
        }
    }
    code
}

/// A game with nothing but what starts the program in main memory.
fn game(random: &mut Random, kind: Kind) -> Vec<u8> {
    let (map, chip, size) = match kind {
        Kind::Plain(map) => (map, 0x02, 0x1_0000),
        Kind::Cx4 => (Map::LoRom, 0xF3, 0x1_0000),
        Kind::SuperFx => (Map::LoRom, 0x15, 0x1_0000),
        Kind::Sa1 => (Map::LoRom, 0x35, 0x1_0000),
        Kind::Dsp1 => (Map::HiRom, 0x05, 0x1_0000),
        Kind::Sdd1 => (Map::LoRom, 0x45, 0x1_0000),
        Kind::Spc7110 => (Map::HiRom, 0xF9, 0x11_0000),
        Kind::Obc1 => (Map::LoRom, 0x25, 0x1_0000),
        Kind::Srtc => (Map::HiRom, 0x55, 0x1_0000),
        Kind::Dsp2 => (Map::LoRom, 0x05, 0x1_0000),
        Kind::St010 => (Map::LoRom, 0xF6, 0x10_0000),
    };
    let mut file = rom(size, map, chip, 5);
    if kind == Kind::Spc7110 {
        file[0xFFBF] = 0;
        // The data ROM.
        file[0x10_0000..].iter_mut().for_each(|byte| *byte = random.byte());
    }
    // Where the upper half of bank 0 is.
    let upper = if map == Map::HiRom { 0x8000 } else { 0 };
    let bank = &mut file[upper..upper + 0x8000];
    // SEI, CLC, XCE, REP #$10, LDX #$1FFF, TXS, SEP #$30, JML $7E2000
    let start =
        [0x78, 0x18, 0xFB, 0xC2, 0x10, 0xA2, 0xFF, 0x1F, 0x9A, 0xE2, 0x30, 0x5C, 0x00, 0x20, 0x7E];
    bank[..start.len()].copy_from_slice(&start);
    let program = chip_program(random, kind);
    bank[usize::from(CHIP_PROGRAM) - 0x8000..][..program.len()].copy_from_slice(&program);
    // PHA, LDA #$F0, STA $220B, PLA, RTI
    let handler = [0x48, 0xA9, 0xF0, 0x8D, 0x0B, 0x22, 0x68, 0x40];
    bank[usize::from(SA1_HANDLER) - 0x8000..][..handler.len()].copy_from_slice(&handler);
    if kind == Kind::Cx4 {
        bank[0x7FBF] = 0x10;
    }
    if kind == Kind::St010 {
        bank[0x7FBF] = 0x01;
    }
    let vectors = [(0x4, 0x04), (0x6, 0x00), (0xA, 0x08), (0xE, 0x0C), (0x14, 0x04), (0x1A, 0x08)];
    for (vector, jump) in vectors.into_iter().chain([(0x1E, 0x0C)]) {
        bank[0x7FE0 + vector..][..2].copy_from_slice(&[jump, 0x01]);
    }
    bank[0x7FFC..0x7FFE].copy_from_slice(&[0x00, 0x80]);
    file
}

/// What the sound processor runs, at $0200: all timers, noise with echo, and answers in port 3.
const SOUND: [u8; 79] = [
    0x8F, 0x03, 0xFA, 0x8F, 0x05, 0xFB, 0x8F, 0x02, 0xFC, 0x8F, 0x07, 0xF1, // timers
    0x8F, 0x6D, 0xF2, 0x8F, 0x80, 0xF3, // ESA
    0x8F, 0x6C, 0xF2, 0x8F, 0x1F, 0xF3, 0x8F, 0x3D, 0xF2, 0x8F, 0x01, 0xF3, // FLG, NON
    0x8F, 0x07, 0xF2, 0x8F, 0x7F, 0xF3, 0x8F, 0x00, 0xF2, 0x8F, 0x7F, 0xF3, // GAIN, VOL
    0x8F, 0x0C, 0xF2, 0x8F, 0x7F, 0xF3, 0x8F, 0x4C, 0xF2, 0x8F, 0x01, 0xF3, // MVOL, KON
    0x8F, 0x7D, 0xF2, 0x8F, 0x02, 0xF3, // EDL
    0x60, 0x84, 0xFD, 0x60, 0x84, 0xFE, 0x60, 0x84, 0xFF, // clrc, adc a, each output
    0x60, 0x84, 0xF6, 0xC4, 0xF7, // and what is in port 2; mov $f7, a
    0xC5, 0x00, 0x30, 0x2F, 0xED, // mov !$3000, a; bra to the first clrc
];

/// Turns a console on, and puts a random program into its memory.
fn console_of(random: &mut Random, kind: Kind, video: Video, file: &[u8]) -> Console {
    let settings = Settings { video: Some(video), memory: random.byte(), time: TIME };
    let mut console = Console::load_with(file, &settings, others).expect("a game");

    let mut code = vec![0x58];
    store(&mut code, 0x2183, 1);
    store(&mut code, 0x2100, 0x0F);
    store(&mut code, 0x212C, 0x1F);
    store(&mut code, 0x4200, 0x81);
    match kind {
        Kind::Plain(_) => {}
        Kind::Cx4 => {
            let [low, high] = CHIP_PROGRAM.to_le_bytes();
            let registers = [(0x7F4A, high), (0x7F49, low), (0x7F51, 0), (0x7F50, 0x33)];
            registers.into_iter().for_each(|(at, value)| store(&mut code, at, value));
            for (at, &value) in (0x7F60..).zip(&file[0x7FE0..0x8000]) {
                store(&mut code, at, value);
            }
        }
        Kind::SuperFx
        | Kind::Dsp1
        | Kind::Sdd1
        | Kind::Spc7110
        | Kind::Obc1
        | Kind::Srtc
        | Kind::Dsp2
        | Kind::St010 => {}
        Kind::Sa1 => {
            let [low, high] = CHIP_PROGRAM.to_le_bytes();
            let [handler, page] = SA1_HANDLER.to_le_bytes();
            for (at, value) in (0x2203..).zip([low, high, handler, page, handler, page]) {
                store(&mut code, at, value);
            }
            let registers = [(0x2201, 0xA0), (0x2226, 0x80), (0x2229, 0xFF), (0x2200, 0)];
            registers.into_iter().for_each(|(at, value)| store(&mut code, at, value));
        }
    }
    while code.len() < 0x6000 {
        part(random, kind, &mut code);
    }
    code.extend([0x4C, 0x00, 0x20]);

    // BRK and COP start again. NMI and IRQ count, and IRQ also ends the chip's.
    let mut handlers = vec![0x58, 0x5C, 0x00, 0x20, 0x7E];
    let nmi = handlers.len();
    handlers.extend([0x48, 0xAD, 0x10, 0x42, 0xE6, 0x10, 0x68, 0x40]);
    let irq = handlers.len();
    handlers.extend([0x48, 0xAD, 0x11, 0x42, 0xE6, 0x11]);
    match kind {
        Kind::Plain(_)
        | Kind::Dsp1
        | Kind::Sdd1
        | Kind::Spc7110
        | Kind::Obc1
        | Kind::Srtc
        | Kind::Dsp2
        | Kind::St010 => {}
        Kind::Cx4 => [1, 0].into_iter().for_each(|value| store(&mut handlers, 0x7F51, value)),
        Kind::SuperFx => handlers.extend([0xAD, 0x31, 0x30]),
        Kind::Sa1 => store(&mut handlers, 0x2202, 0xA0),
    }
    handlers.extend([0x68, 0x40]);

    let memory = console.bus.main_memory_mut();
    memory[PROGRAM..][..code.len()].copy_from_slice(&code);
    memory[HANDLERS..][..handlers.len()].copy_from_slice(&handlers);
    for (at, handler) in [0, 0, nmi, irq].into_iter().enumerate() {
        let [low, high] = ((HANDLERS + handler) as u16).to_le_bytes();
        memory[JUMPS + at * 4..][..3].copy_from_slice(&[0x4C, low, high]);
    }
    // What DMA and HDMA find. Most of HDMA's entries are short.
    memory[0x1_0000..].fill_with(|| random.byte() & random.byte());
    if kind == Kind::SuperFx {
        let program = chip_program(random, kind);
        let ram = console.bus.cartridge.ram_mut();
        ram.iter_mut().zip(program.iter().cycle()).for_each(|(byte, &value)| *byte = value);
    }
    console.bus.sound.start(&SOUND, 0x200);
    console
}

/// Buttons that change.
fn held(random: &mut Random) -> [u16; 2] {
    [random.next() as u16, random.next() as u16]
}

/// Whether all that can be seen of a frame is the same. What is beside a picture does not count.
fn look_the_same(one: &Console, other: &Console) -> bool {
    let [a, b] = [one, other].map(Console::picture);
    let shape = |picture: &Picture| (picture.width, picture.height, picture.interlaced);
    let rows = a.pixels.chunks(a.stride).zip(b.pixels.chunks(b.stride));
    shape(&a) == shape(&b)
        && rows.into_iter().all(|(one, other)| one[..a.width] == other[..a.width])
        && one.sound() == other.sound()
}

/// Where a state is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moment {
    /// At the end of a frame, as forge's app does it.
    Frame,
    /// Anywhere.
    Any,
    /// In the middle of the picture.
    Line,
    /// While the pads are read automatically.
    Pads,
    /// When a DMA was started, and the processor has not stopped for it.
    Dma,
    /// While the chip is at work.
    Chip,
}

const MOMENTS: [Moment; 6] =
    [Moment::Frame, Moment::Any, Moment::Line, Moment::Pads, Moment::Dma, Moment::Chip];

/// Whether the chip is at work.
fn chip_works(console: &Console) -> bool {
    match &console.bus.chip {
        None => false,
        Some(Chip::Cx4(chip)) => !chip.is_quiet(),
        Some(Chip::SuperFx(gsu, ..)) => gsu.running(),
        Some(Chip::Sa1(sa1)) => sa1.processor_time() > sa1.time(),
        // They are only at work in an access, or have no work that stays.
        Some(
            Chip::Dsp1(..)
            | Chip::Nec(..)
            | Chip::Sdd1(_)
            | Chip::Spc7110(_)
            | Chip::Obc1(_)
            | Chip::Srtc(_),
        ) => false,
    }
}

/// Goes on until such a moment comes, and says whether it did.
fn go_to(moment: Moment, console: &mut Console, random: &mut Random) -> bool {
    for _ in 0..random.below(3) {
        console.run_frame(held(random));
    }
    if moment == Moment::Frame {
        return true;
    }
    (0..random.below(3000)).for_each(|_| console.step());
    (0..60_000).any(|_| {
        console.step();
        let (line, pads) = console.bus.line_and_pads();
        match moment {
            Moment::Frame | Moment::Any => true,
            Moment::Line => (1..225).contains(&line) && random.once_in(50),
            Moment::Pads => pads && random.once_in(20),
            Moment::Dma => console.bus.dma.started != 0,
            Moment::Chip => chip_works(console),
        }
    })
}

fn check_going_on(kind: Kind, video: Video, seed: u64) {
    let mut random = Random(seed);
    let file = game(&mut random, kind);
    let mut plain = console_of(&mut random, kind, video, &file);
    // It is doing something else, with the same cartridge.
    let mut other = console_of(&mut random, kind, video, &file);
    let mut found = [0; MOMENTS.len()];
    for round in 0..18 {
        let moment = MOMENTS[round % MOMENTS.len()];
        found[round % MOMENTS.len()] += u32::from(go_to(moment, &mut plain, &mut random));
        go_to(Moment::Any, &mut other, &mut random);
        let at = format!("{kind:?} {video:?} {seed:X}, round {round}");

        // One has never saved anything, and goes on from here as the others do.
        let mut never_saved = plain.clone();
        let state = plain.save_state();
        let settings = Settings { video: Some(video), memory: random.byte(), time: TIME };
        let mut new = Console::load_with(&file, &settings, others).expect("a game");
        for loaded in [&mut new, &mut other] {
            loaded.load_state(&state).expect("a state");
            assert!(loaded.save_state() == state, "{at}");
        }
        for step in 0..40 {
            never_saved.step();
            for console in [&mut plain, &mut new, &mut other] {
                console.step();
                assert_eq!(console.cpu(), never_saved.cpu(), "{at}, step {step}");
                assert_eq!(console.bus.clock, never_saved.bus.clock, "{at}, step {step}");
            }
            let state = never_saved.clone().save_state();
            // One of them is only saved now and then.
            assert!(new.save_state() == state, "{at}, step {step}");
            assert!(step % 8 != 0 || other.save_state() == state, "{at}, step {step}");
        }
        for frame in 0..3 {
            let held = held(&mut random);
            never_saved.run_frame(held);
            for console in [&mut plain, &mut new, &mut other] {
                console.run_frame(held);
                assert!(look_the_same(console, &never_saved), "{at}, frame {frame}");
            }
            let state = never_saved.clone().save_state();
            assert!(plain.save_state() == state, "{at}, frame {frame}");
            assert!(new.save_state() == state, "{at}, frame {frame}");
            assert!(other.save_state() == state, "{at}, frame {frame}");
        }
    }
    // The program did not go wrong, so this is what it was meant to test.
    let location = plain.cpu().location();
    assert!(
        matches!(location, 0x7E_2000..0x7E_A000 | 0x0100..0x0300),
        "{kind:?} {seed:X}: {location:06X}"
    );
    let works = matches!(kind, Kind::Cx4 | Kind::SuperFx | Kind::Sa1);
    let all = if works { &found[..] } else { &found[..5] };
    assert!(all.iter().all(|&count| count > 0), "{kind:?} {video:?} {seed:X}: {found:?}");
}

#[test]
fn a_loaded_console_goes_on_as_one_that_was_never_saved_from_any_moment() {
    for (number, kind) in (1..).zip(KINDS) {
        check_going_on(kind, Video::Ntsc, 0x1234_5678_9ABC_DEF1 * number);
        check_going_on(kind, Video::Pal, 0x0F1E_2D3C_4B5A_6979 * number);
    }
}

fn check_saving(kind: Kind, seed: u64) {
    let mut random = Random(seed);
    let file = game(&mut random, kind);
    let mut plain = console_of(&mut random, kind, Video::Ntsc, &file);
    let mut saved = plain.clone();
    let mut exact = plain.clone();
    exact.set_exact(true);
    for round in 0..12 {
        for _ in 0..random.below(5000) {
            for console in [&mut plain, &mut saved, &mut exact] {
                console.step();
            }
            if random.once_in(100) {
                let _ = saved.save_state();
            }
        }
        if random.once_in(4) {
            let _ = saved.save_state();
            for console in [&mut plain, &mut saved, &mut exact] {
                console.reset();
            }
        }
        let held = held(&mut random);
        for console in [&mut plain, &mut saved, &mut exact] {
            console.run_frame(held);
        }
        let at = format!("{kind:?} {seed:X}, round {round}");
        assert!(look_the_same(&saved, &plain), "{at}");
        assert!(look_the_same(&exact, &plain), "{at}, exact");
        if round % 3 == 2 {
            let state = plain.clone().save_state();
            assert!(saved.save_state() == state, "{at}");
            assert!(exact.save_state() == state, "{at}, exact");
        }
    }
}

#[test]
fn saving_changes_nothing_that_follows_also_before_a_reset_or_when_the_picture_is_exact() {
    for (number, kind) in (1..).zip(KINDS) {
        check_saving(kind, 0x1357_9BDF_0246_8ACF * number);
    }
}

#[test]
fn a_state_of_another_console_or_cartridge_is_refused_and_changes_nothing() {
    let mut random = Random(0x7777_1234_ABCD_0001);
    let mut states = Vec::new();
    for kind in KINDS {
        for video in [Video::Ntsc, Video::Pal] {
            let file = game(&mut random, kind);
            let mut console = console_of(&mut random, kind, video, &file);
            console.run_frame([0; 2]);
            states.push((format!("{kind:?} {video:?}"), console.save_state(), console));
        }
    }
    // These have other sizes, with the same map and no chip.
    for (size, ram) in [(0x2_0000, 5), (0x1_0000, 3), (0x1_0000, 0)] {
        let file = rom(size, Map::LoRom, 2, ram);
        let mut console = Console::load(&file, &Settings::default()).expect("a game");
        states.push((format!("{size:X} {ram}"), console.save_state(), console));
    }
    for (name, own, console) in &states {
        for (from, state, _) in &states {
            let mut loaded = console.clone();
            assert_eq!(loaded.load_state(state).is_ok(), from == name, "{name} from {from}");
            if from != name {
                assert!(look_the_same(&loaded, console));
                assert!(loaded.save_state() == *own);
                // It goes on as if nothing had happened.
                let mut console = console.clone();
                for console in [&mut loaded, &mut console] {
                    console.run_frame([0; 2]);
                }
                assert!(look_the_same(&loaded, &console), "{name} from {from}");
                assert!(loaded.save_state() == console.save_state(), "{name} from {from}");
            }
        }
    }
    // It says why.
    let mut console = states[0].2.clone();
    let why = |state: &[u8]| console.load_state(state).unwrap_err();
    let [video, map] = [&states[1].1, &states[2].1].map(|state| &state[..]);
    let mut newer = states[0].1.clone();
    newer[4] = 2;
    let found: Vec<String> = [video, map, &states[4].1, &newer, &[]].map(why).to_vec();
    assert_eq!(
        found,
        [
            "this state is from a PAL console",
            "this state is from another kind of cartridge",
            "this is not a state of this kind of console and cartridge",
            "section CONS is version 2, this build reads up to 1",
            "this is not a state of this kind of console and cartridge",
        ]
    );
}

/// The places of a state that are not only memory, where anything can be, and some that are: all of
/// a small section, and the start and the end of a large one. With a chip, which is then what is
/// new, there are fewer of the picture's and the sound side's.
fn places(state: &[u8], has_chip: bool) -> Vec<usize> {
    let mut places = Vec::new();
    let mut start = 0;
    while start < state.len() {
        let size = state[start + 8..start + 16].try_into().expect("8 bytes");
        let end = start + 16 + u64::from_le_bytes(size) as usize;
        let (first, last) = match &state[start..start + 4] {
            b"BUS " => (40, 300),
            b"CART" => (16, 1),
            b"PPU " => (180, 1800),
            b"SND " => (60, 800),
            _ => (350, 400),
        };
        let few = has_chip && matches!(&state[start..start + 4], b"PPU " | b"SND ");
        let is_place = |&at: &usize| {
            (at < start + first || at + last >= end) && (!few || at % 11 == 0) || at % 4093 == 0
        };
        places.extend((start..end).filter(is_place));
        start = end;
    }
    places
}

/// Each damaged state is refused and changes nothing, or it runs. This is also checked for
/// overflow, as tests are built with those checks.
fn check_damage(kind: Kind, moment: Moment, seed: u64) {
    let mut random = Random(seed);
    let file = game(&mut random, kind);
    let mut console = console_of(&mut random, kind, Video::Ntsc, &file);
    for _ in 0..20 {
        console.run_frame(held(&mut random));
    }
    assert!(go_to(moment, &mut console, &mut random), "{kind:?}");
    let state = console.save_state();
    let before = console.clone();
    let console_has_chip = console.bus.chip.is_some();
    let mut check = |bad: &[u8], random: &mut Random, what: &dyn std::fmt::Debug| {
        let runs = console.load_state(bad).is_ok();
        if runs {
            assert!(console.save_state().len() < state.len() + 0x10_0000, "{what:?}");
            (0..random.below(100)).for_each(|_| console.step());
            for _ in 0..2 {
                console.run_frame([random.next() as u16, 0]);
            }
            console.clone_from(&before);
        } else {
            assert!(look_the_same(&console, &before), "{what:?}");
            assert!(console.save_state() == state, "{what:?}");
        }
        runs
    };
    let mut ran = Vec::new();
    let places = places(&state, console_has_chip);
    for &at in &places {
        let mut bad = state.clone();
        bad[at] = match random.below(6) {
            0 => 0,
            1 => 0xFF,
            2 => bad[at] ^ 1 << random.below(8),
            3 => bad[at].wrapping_add(1),
            4 => bad[at].wrapping_sub(1),
            _ => random.byte(),
        };
        if bad[at] == state[at] {
            bad[at] ^= 0x80;
        }
        ran.push(check(&bad, &mut random, &(kind, moment, at)));
    }
    for round in 0..200 {
        let mut bad = state.clone();
        for _ in 0..2 + random.below(3) {
            bad[random.pick(&places)] = random.byte();
        }
        ran.push(check(&bad, &mut random, &(kind, moment, "several", round)));
    }
    for &length in &places {
        if random.once_in(4) {
            assert!(!check(&state[..length], &mut random, &(kind, moment, "cut", length)));
        }
    }
    let refused = ran.iter().filter(|&&ran| !ran).count();
    let ran = ran.len() - refused;
    println!("{kind:?}: {} bytes, {refused} refused and {ran} ran", state.len());
    assert!(refused > 300 && ran > 500, "{kind:?}: {refused} were refused and {ran} ran");
}

#[test]
fn no_damaged_state_can_stop_a_console_without_a_chip() {
    check_damage(Kind::Plain(Map::LoRom), Moment::Line, 0x1111_2222_3333_4445);
}

#[test]
fn no_damaged_state_can_stop_one_before_a_dma() {
    check_damage(Kind::Plain(Map::HiRom), Moment::Dma, 0x2222_3333_4444_5555);
}

#[test]
fn no_damaged_state_can_stop_one_with_a_cx4() {
    check_damage(Kind::Cx4, Moment::Chip, 0x3333_4444_5555_6667);
}

#[test]
fn no_damaged_state_can_stop_one_with_a_super_fx() {
    check_damage(Kind::SuperFx, Moment::Chip, 0x4444_5555_6666_7777);
}

#[test]
fn no_damaged_state_can_stop_one_with_an_sa1() {
    check_damage(Kind::Sa1, Moment::Chip, 0x5555_6666_7777_8889);
}

#[test]
fn no_damaged_state_can_stop_one_with_a_dsp1() {
    check_damage(Kind::Dsp1, Moment::Any, 0x6666_7777_8888_9991);
}

#[test]
fn no_damaged_state_can_stop_one_with_an_sdd1() {
    check_damage(Kind::Sdd1, Moment::Any, 0x7777_8888_9999_AAA3);
}

#[test]
fn no_damaged_state_can_stop_one_with_an_spc7110_and_its_clock() {
    check_damage(Kind::Spc7110, Moment::Any, 0x8888_9999_AAAA_BBB5);
}

#[test]
fn no_damaged_state_can_stop_one_with_an_obc1() {
    check_damage(Kind::Obc1, Moment::Any, 0x9999_AAAA_BBBB_CCC7);
}

#[test]
fn no_damaged_state_can_stop_one_with_an_s_rtc() {
    check_damage(Kind::Srtc, Moment::Any, 0xAAAA_BBBB_CCCC_DDD9);
}

#[test]
fn no_damaged_state_can_stop_one_with_a_chip_from_another_crate() {
    check_damage(Kind::St010, Moment::Any, 0xBBBB_CCCC_DDDD_EEEB);
}

#[test]
fn only_another_crate_has_most_of_necs_chips_and_it_is_asked_first() {
    let mut random = Random(5);
    let settings = Settings::default();
    for (kind, which) in [(Kind::Dsp2, "DSP-2"), (Kind::St010, "ST010")] {
        let file = game(&mut random, kind);
        assert_eq!(Console::load(&file, &settings).err(), Some(Error::Chip(which)));
        let console = Console::load_with(&file, &settings, others).expect("a game");
        assert_eq!(console.unknown_to_chip().as_deref(), Some("not a real one"));
    }
    // The core has its own DSP-1, when the other one has none.
    let file = game(&mut random, Kind::Dsp1);
    let chip = |chips| Console::load_with(&file, &settings, chips).expect("a game").bus.chip;
    assert!(matches!(chip(others), Some(Chip::Dsp1(..))));
    assert!(matches!(chip(all), Some(Chip::Nec(..))));
    assert!(chip(all) == chip(all) && chip(all) != chip(others));
}

#[test]
fn a_state_only_goes_into_the_same_version_of_the_same_crates_chip() {
    let mut random = Random(6);
    let settings = Settings::default();
    let file = game(&mut random, Kind::St010);
    let load = |chips| Console::load_with(&file, &settings, chips).expect("a game");
    let state = load(others).save_state();
    assert_eq!(load(others).load_state(&state), Ok(()));
    let mut other = load(newer);
    let before = other.save_state();
    let error = "this state is from another version of the cartridge's chip".to_owned();
    assert_eq!(other.load_state(&state), Err(error));
    assert!(other.save_state() == before);
    // Neither does one of the core's own DSP-1 go into another one, or the other way round.
    let file = game(&mut random, Kind::Dsp1);
    let load = |chips| Console::load_with(&file, &settings, chips).expect("a game");
    let (mut own, mut added) = (load(others), load(all));
    let states = [own.save_state(), added.save_state()];
    assert!(own.load_state(&states[1]).is_err() && added.load_state(&states[0]).is_err());
}

#[test]
fn a_battery_keeps_the_memory_of_a_chip_from_another_crate() {
    let mut random = Random(7);
    let mut file = game(&mut random, Kind::St010);
    // As in the real cartridge, there is no other RAM.
    file[0x7FD8] = 0;
    let load = || Console::load_with(&file, &Settings::default(), others).expect("a game");
    let mut console = load();
    assert_eq!(console.battery(), Some(&[0xFF; 0x1000][..]));
    console.bus.store(0x68_0FFF, 0x5A);
    // The chip changes its memory by itself, some time after this.
    console.bus.store(0xE0_0000, 0x33);
    assert_eq!(console.bus.load(0x60_0001), 0);
    console.run_frame([0; 2]);
    let kept = console.battery().expect("a battery").to_vec();
    assert_eq!((kept.len(), kept[0], kept[0xFFF]), (0x1000, 0x33, 0x5A));
    let mut later = load();
    assert!(!later.load_battery(&kept[1..]) && !later.load_battery(&[]));
    assert!(later.load_battery(&kept));
    assert_eq!(later.battery(), Some(&kept[..]));
    assert_eq!([0x68_0000, 0xEF_0FFF].map(|at| later.bus.load(at)), [0x33, 0x5A]);
    later.reset();
    assert_eq!(later.bus.load(0x68_0FFF), 0x5A);
}

/// A console with a cartridge that has an SPC7110 and a clock, at a time.
fn with_clock(time: u64) -> Console {
    let mut random = Random(9);
    let file = game(&mut random, Kind::Spc7110);
    Console::load(&file, &Settings { time, ..Settings::default() }).expect("a game")
}

/// The clock's registers 0 to 5: the seconds, the minutes and the hours, ones first.
fn clock_shows(console: &mut Console) -> [u8; 6] {
    let mut set = |address, value| console.bus.store(address, value);
    set(0x4840, 0);
    set(0x4840, 1);
    set(0x4841, 0x0C);
    set(0x4841, 0);
    let shown = [0; 6].map(|_| console.bus.load(0x4841) & 0xF);
    console.bus.store(0x4840, 0);
    shown
}

#[test]
fn a_battery_keeps_the_ram_and_the_clock_which_goes_on_while_the_console_is_off() {
    let mut console = with_clock(TIME);
    assert_eq!(clock_shows(&mut console), [8, 5, 9, 5, 3, 2]);
    console.bus.store(0x4830, 0x80);
    console.bus.store(0x6000, 0x5A);
    console.run_frame([0; 2]);
    let kept = console.battery().expect("a battery").to_vec();
    assert_eq!((kept.len(), kept[0]), (0x8000 + 24, 0x5A));
    // It only changes when the game uses the clock or the RAM, so that it is not always written.
    (0..180).for_each(|_| console.run_frame([0; 2]));
    assert_eq!(console.battery(), Some(&kept[..]));
    clock_shows(&mut console);
    console.run_frame([0; 2]);
    assert_ne!(console.battery(), Some(&kept[..]));

    // It is turned on again 65 seconds later.
    let mut later = with_clock(TIME + 65);
    assert!(later.load_battery(&kept));
    assert_eq!(later.battery().map(|kept| kept[0]), Some(0x5A));
    assert_eq!(clock_shows(&mut later), [3, 0, 1, 0, 0, 0]);
    // Data that does not fit changes nothing, and the RAM alone fits.
    let before = later.save_state();
    let mut wrong = kept.clone();
    wrong[0x8000] = 0x10;
    assert!(!later.load_battery(&wrong) && !later.load_battery(&kept[1..]));
    assert!(!later.load_battery(&kept[..0x7FFF]));
    assert!(later.save_state() == before);
    assert!(later.load_battery(&[0x77; 0x8000]));
    assert_eq!(later.battery().map(|kept| kept[0]), Some(0x77));
    assert_eq!(clock_shows(&mut later), [3, 0, 1, 0, 0, 0]);
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut random = Random(1);
    let layouts = KINDS.map(|kind| {
        let file = game(&mut random, kind);
        let mut console = console_of(&mut random, kind, Video::Ntsc, &file);
        console.run_frame([0; 2]);
        let mut io = StateIo::probe();
        console.state(&mut io);
        io.shape_hash()
    });
    let [plain, cx4, gsu, sa1] =
        [10981133087580633158, 7700216350836657341, 2245677303522539895, 5255591618205767390];
    let [dsp1, sdd1, spc7110] = [11262974344656637225, 16460546538192501949, 16212824066204827674];
    let [obc1, srtc] = [1093327018428704641, 4375875381791987735];
    // With the made-up chip of the tests.
    let [dsp2, st010] = [11513435626682398329, 13278075817804478073];
    let chips = [cx4, gsu, sa1, dsp1, sdd1, spc7110, obc1, srtc, dsp2, st010];
    assert_eq!(layouts[..2], [plain, plain]);
    assert_eq!(layouts[2..], chips);
}

#[test]
#[ignore = "it only measures, and is for a release build"]
fn how_long_saving_and_loading_take() {
    for (seed, kind) in (1..4).flat_map(|seed| KINDS.map(|kind| (seed, kind))) {
        let mut random = Random(0x1234_5678_9ABC_DEF1 * seed);
        let file = game(&mut random, kind);
        let mut console = console_of(&mut random, kind, Video::Ntsc, &file);
        (0..60).for_each(|_| console.run_frame([0; 2]));
        let state = console.save_state();
        let mut times = [Vec::new(), Vec::new()];
        for _ in 0..1000 {
            let start = std::time::Instant::now();
            let state = console.save_state();
            times[0].push(start.elapsed());
            let start = std::time::Instant::now();
            console.load_state(&state).expect("its own state");
            times[1].push(start.elapsed());
        }
        // The middle ones.
        let [save, load] = times.map(|mut times| {
            times.sort();
            times[times.len() / 2]
        });
        let picture = if console.picture().interlaced { "interlaced" } else { "not interlaced" };
        println!("{kind:?}, {picture}: {} bytes, save {save:?}, load {load:?}", state.len());
    }
}
