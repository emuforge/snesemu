//! Times the SA-1 with a mixed program, on one core of the computer:
//!
//! ```sh
//! cargo run --release -p snes-sa1 --locked --example speed
//! ```
//!
//! The program is 4,000 groups of instructions, chosen by numbers that look random but are always
//! the same, and it repeats. Each pass has the same number of instructions, as its conditional
//! branches go to the next one. It changes the width of A. Its mix is made up, and is no
//! measurement of games. **So use it to compare two versions of this crate, and not to say how fast
//! a game runs.** Only compare on the same computer, several times, with both versions in turns. It
//! prints a hash of I-RAM, BW-RAM and the time at the end. Two versions that do the same have the
//! same one.

use std::time::Instant;

use snes_sa1::{Region, Sa1};

/// Numbers that look random (xorshift).
struct Random(u32);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % limit
    }

    fn pick(&mut self, choices: &[u8]) -> u8 {
        choices[self.below(choices.len())]
    }
}

/// ORA, AND, EOR, ADC, LDA, CMP, SBC and STA. The other modes are a fixed distance from these.
const LOADS: [u8; 7] = [0x01, 0x21, 0x41, 0x61, 0xA1, 0xC1, 0xE1];
const GROUP: [u8; 8] = [0x01, 0x21, 0x41, 0x61, 0xA1, 0xC1, 0xE1, 0x81];

/// Makes a ROM, and says how many instructions a pass of its program has. It counts its passes
/// in $0010 to $0012 of I-RAM.
fn program() -> (Vec<u8>, u64) {
    let mut random = Random(0x6502_0816);
    let mut code = vec![
        0x18, 0xFB, // CLC, XCE
        0xE2, 0x30, // SEP #$30
        0xA9, 0xFF, 0x8D, 0x2A, 0x22, // LDA #$FF, STA $222A: I-RAM can be written
        0xA9, 0x80, 0x8D, 0x27, 0x22, // LDA #$80, STA $2227: BW-RAM too
    ];
    let start = 0x8000 + code.len() as u16;
    let mut wide = false;
    let mut count = 0;
    for _ in 0..4000 {
        let value = random.below(256) as u8;
        let offset = 0x20 + random.below(0x80) as u8;
        // Absolute addresses in I-RAM, and in the window of BW-RAM.
        let i_ram = 1 + random.below(5) as u8;
        let window = 0x60 + random.below(0x1F) as u8;
        count += 1;
        match random.below(100) {
            0..14 => {
                code.extend([random.pick(&LOADS) + 0x08, value]);
                code.extend(wide.then_some(value ^ 0x5A));
            }
            14..34 => code.extend([random.pick(&GROUP) + 0x04, offset]),
            34..46 => code.extend([random.pick(&GROUP) + 0x0C, value, i_ram]),
            46..54 => code.extend([random.pick(&GROUP) + 0x1C, value, window]),
            54..58 => code.extend([random.pick(&GROUP) + 0x0E, value, value, 0x40]),
            58..62 => code.extend([random.pick(&LOADS) + 0x1C, value, 0x80 + i_ram]),
            62..68 => code.extend([random.pick(&[0xA2, 0xA0]), value]),
            // INX, INY, DEX, DEY, TXA, TYA, XBA, INC, DEC, ASL, LSR, CLC, SEC.
            68..78 => code.push(random.pick(&[
                0xE8, 0xC8, 0xCA, 0x88, 0x8A, 0x98, 0xEB, 0x1A, 0x3A, 0x0A, 0x4A, 0x18, 0x38,
            ])),
            // ASL, INC, DEC and TSB.
            78..82 => code.extend([random.pick(&[0x06, 0xE6, 0xC6, 0x04]), offset]),
            // A branch to the next instruction.
            82..92 => {
                code.extend([random.pick(&[0x10, 0x30, 0x90, 0xB0, 0xD0, 0xF0, 0x80]), 0]);
            }
            // JSR and its RTS.
            92..94 => {
                code.extend([0x20, 0x00, 0xFF]);
                count += 1;
            }
            // PHA and PLA.
            94..97 => {
                code.extend([0x48, 0x68]);
                count += 1;
            }
            // Arithmetic: STA $2251, STA $2253, LDA $2306.
            97..98 => {
                code.extend([0x8D, 0x51, 0x22, 0x8D, 0x53, 0x22, 0xAD, 0x06, 0x23]);
                count += 2;
            }
            // REP and SEP, for M.
            _ => {
                wide = random.below(2) == 0;
                code.extend([if wide { 0xC2 } else { 0xE2 }, 0x20]);
            }
        }
    }
    // SEP #$20, REP #$20, INC $10, SEP #$20, JMP.
    let [low, high] = start.to_le_bytes();
    code.extend([0xC2, 0x20, 0xE6, 0x10, 0xE2, 0x20, 0x4C, low, high]);
    count += 4;
    assert!(code.len() < 0x7F00, "the program has {} bytes", code.len());
    let mut rom = vec![0xEA; 0x10_0000];
    rom[..code.len()].copy_from_slice(&code);
    rom[0x7F00] = 0x60; // RTS
    (rom, count)
}

/// A hash of the memory and the time (FNV-1a).
fn hash(chip: &Sa1, ram: &[u8]) -> u64 {
    let time = chip.processor_time().to_le_bytes();
    let bytes = chip.i_ram().iter().chain(ram).chain(&time);
    bytes.fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    })
}

/// A chip that runs from $8000, or waits or is stopped at once.
fn chip(rom: &[u8], ram: &mut [u8], control: u8) -> Sa1 {
    let mut chip = Sa1::new(Region::Ntsc);
    for (register, value) in [(0x2204, 0x80), (0x2201, 0x80), (0x2200, control)] {
        chip.write(register, value, 0, rom, ram);
    }
    chip
}

fn main() {
    /// Half a minute of the console.
    const CLOCKS: u64 = 21_477_270 * 30;

    let (rom, count) = program();
    // Very long calls, and those of a main processor that looks after each of its instructions.
    for piece in [1_000_000, 1364, 24, 8] {
        let mut ram = vec![0; 0x2_0000];
        let mut sa1 = chip(&rom, &mut ram, 0);
        let start = Instant::now();
        let mut clock = 0;
        while clock < CLOCKS {
            clock = (clock + piece).min(CLOCKS);
            sa1.run_to(clock, &rom, &mut ram);
        }
        let seconds = start.elapsed().as_secs_f64();
        // The counter has 16 bits, so a run of this length does not pass its end.
        let passes = u64::from(u16::from_le_bytes([sa1.i_ram()[0x10], sa1.i_ram()[0x11]]));
        println!(
            "{piece:7} clocks a call: {:.1} million instructions a second, {:.0} times as fast as \
             the chip, {:.2} clocks for each, {passes} passes. Hash: {:016x}",
            (passes * count) as f64 / seconds / 1e6,
            clock as f64 / 21_477_270.0 / seconds,
            clock as f64 / (passes * count) as f64,
            hash(&sa1, &ram),
        );
    }

    // WAI in a loop, and the wait bit.
    let wait = [0xCB, 0x80, 0xFD];
    for (name, control) in [("WAI", 0), ("the wait bit", 0x40)] {
        let mut ram = [];
        let mut sa1 = chip(&wait, &mut ram, control);
        let start = Instant::now();
        let calls = 50_000_000;
        for call in 1..=calls {
            sa1.run_to(call * 24, &wait, &mut ram);
        }
        let each = start.elapsed().as_secs_f64() * 1e9 / calls as f64;
        println!("{name}: {each:.1} ns a call. Time: {}", sa1.time());
    }
}
