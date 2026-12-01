//! Times frames of several pictures on one core: `cargo run --release -p snes-ppu
//! --example frame_time`.
//!
//! Each picture is drawn in the same way for each frame. A frame is everything from its
//! start to its finished picture. The memories have numbers that look random, so that no
//! tile is empty. All times are the shortest and the middle one of many frames.

use std::time::Instant;

use snes_ppu::{Beam, Ppu, Region};

/// What is written in line 0 with the screen off, as registers and values.
type Setup = &'static [(u8, u8)];

/// What is written in the H-blank of each line, with the line's number added to it.
type EachLine = &'static [(u8, u8)];

/// Mode 1 with all three backgrounds and objects.
const MODE_1: Setup = &[
    (0x05, 0x01),
    (0x07, 0x00),
    (0x08, 0x08),
    (0x09, 0x10),
    (0x0B, 0x22),
    (0x0C, 0x04),
    (0x01, 0x03),
    (0x2C, 0x17),
];

/// Mode 7, turned and scaled, with objects.
const MODE_7: Setup = &[
    (0x05, 0x07),
    (0x1B, 0xC0),
    (0x1B, 0x00),
    (0x1C, 0x50),
    (0x1C, 0x00),
    (0x1D, 0xB0),
    (0x1D, 0xFF),
    (0x1E, 0xC0),
    (0x1E, 0x00),
    (0x01, 0x03),
    (0x2C, 0x11),
];

/// Colour math with the sub screen, halved, and a window for BG1 and for the math.
const MATH: Setup = &[
    (0x2D, 0x02),
    (0x30, 0x22),
    (0x31, 0x75),
    (0x23, 0x02),
    (0x25, 0x20),
    (0x26, 0x30),
    (0x27, 0xC0),
    (0x2E, 0x01),
];

const CASES: [(&str, &[Setup], EachLine); 8] = [
    ("mode 1, 3 layers, 128 objects", &[MODE_1], &[]),
    ("  and BG1's scroll in each H-blank", &[MODE_1], &[(0x0D, 0), (0x0D, 0)]),
    ("  and a window's edges in each H-blank", &[MODE_1, MATH], &[(0x26, 0), (0x27, 9)]),
    ("  and half math with the sub screen", &[MODE_1, MATH], &[]),
    ("  and pseudo-hires and math", &[MODE_1, MATH, &[(0x33, 0x08)]], &[]),
    ("mode 7, 128 objects", &[MODE_7], &[]),
    (
        "  and a new matrix in each H-blank",
        &[MODE_7],
        &[(0x1B, 0), (0x1B, 0), (0x1E, 3), (0x1E, 0)],
    ),
    ("screen off", &[&[(0x00, 0x8F)]], &[]),
];

fn main() {
    println!(
        "{:42} {:>14} {:>14} {:>14}",
        "microseconds: shortest (middle)", "picture", "no picture", "exact"
    );
    for (name, setups, each_line) in CASES {
        let times = [(true, false, 2000), (false, false, 2000), (true, true, 10)].map(
            |(picture, exact, frames)| {
                let mut ppu = prepare(setups);
                ppu.set_picture(picture);
                ppu.set_exact(exact);
                time(&mut ppu, each_line, frames)
            },
        );
        let [picture, no_picture, exact] =
            times.map(|(shortest, middle)| format!("{shortest:.1} ({middle:.1})"));
        println!("{name:42} {picture:>14} {no_picture:>14} {exact:>14}");
    }
}

/// Fills the memories and writes the registers.
fn prepare(setups: &[Setup]) -> Ppu {
    let mut random: u32 = 0x1234_5678;
    let mut byte = || {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        (random >> 11) as u8
    };
    let mut ppu = Ppu::new(Region::Ntsc);
    let at = Beam::new(0, 0);
    for (reg, value) in [(0x15, 0x80), (0x16, 0), (0x17, 0), (0x21, 0), (0x02, 0), (0x03, 0)] {
        ppu.write(reg, value, at);
    }
    for _ in 0..0x8000 {
        ppu.write(0x18, byte(), at);
        ppu.write(0x19, byte(), at);
    }
    for _ in 0..512 {
        ppu.write(0x22, byte(), at);
    }
    // 128 objects of 16x16, all over the picture. A line has about 9 of them.
    for object in 0..128u8 {
        for value in [byte(), object.wrapping_mul(7) % 208, byte(), byte()] {
            ppu.write(0x04, value, at);
        }
    }
    for _ in 0..32 {
        ppu.write(0x04, 0xAA, at);
    }
    ppu.write(0x00, 0x0F, at);
    for &(reg, value) in setups.iter().copied().flatten() {
        ppu.write(reg, value, at);
    }
    ppu
}

/// The shortest and the middle time of a frame, in microseconds. The first ones do not
/// count.
fn time(ppu: &mut Ppu, each_line: EachLine, frames: usize) -> (f64, f64) {
    let mut times: Vec<f64> = (0..frames + frames / 5 + 2)
        .map(|_| {
            let start = Instant::now();
            ppu.start_frame();
            if !each_line.is_empty() {
                for line in 0..224 {
                    for &(reg, value) in each_line {
                        ppu.write(reg, value.wrapping_add(line as u8), Beam::new(line, 1130));
                    }
                }
            }
            ppu.catch_up(Beam::new(225, 0));
            let time = start.elapsed().as_secs_f64() * 1e6;
            std::hint::black_box(ppu.picture());
            time
        })
        .collect();
    times.drain(..frames / 5 + 2);
    times.sort_by(f64::total_cmp);
    (times[0], times[times.len() / 2])
}
