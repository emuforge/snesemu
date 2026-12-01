//! Measures how fast the chip is on one core, with made-up work. Run it with
//! `cargo run --release -p snes-dsp --example speed --locked`.
//!
//! The voices loop over 64 blocks of random bytes that use all filters, with shift 8, at
//! pitches from $0800 to $2400, and with ADSR whose sustain does not fall. Voices that do not
//! play are released, and their pitch stays as it is. The echo has the longest buffer,
//! eight coefficients and feedback, and all voices go into it. Each row makes one minute
//! of sound three times, and the best time counts. The output of each
//! way to make it is compared with that of single steps.

use std::hint::black_box;
use std::time::Instant;

use snes_dsp::{Dsp, RAM_SIZE, STEPS};

const SAMPLES: u32 = 32_000 * 60;

type Ram = Box<[u8; RAM_SIZE]>;

fn machine(playing: u8, echo: bool) -> (Dsp, Ram) {
    let mut ram: Ram = vec![0; RAM_SIZE].try_into().unwrap();
    let mut random = 1u32;
    for block in 0..64u8 {
        let at = 0x1000 + usize::from(block) * 9;
        ram[at] = 0x80 | (block % 4) << 2 | if block == 63 { 3 } else { 0 };
        for byte in &mut ram[at + 1..at + 9] {
            random = random.wrapping_mul(0x915F_77F5).wrapping_add(1);
            *byte = (random >> 24) as u8;
        }
    }
    ram[0x200..0x204].copy_from_slice(&[0, 0x10, 0, 0x10]);

    let mut dsp = Dsp::new();
    for (voice, filter) in (0..8).zip([0x0C, 0x21, 0x2B, 0x2B, 0x13, 0xFE, 0xF3, 0xF9]) {
        let registers = [0x30, 0x28, 0, 0x08 + voice * 4, 0, 0xFF, 0xE0];
        for (register, value) in (0..).zip(registers) {
            dsp.write(voice << 4 | register, value);
        }
        dsp.write(voice << 4 | 0x0F, filter);
    }
    let echo = if echo { [0x30, 0x40, 0x00] } else { [0x00, 0x00, 0x20] };
    for (register, value) in [
        (0x0C, 0x60),
        (0x1C, 0x60),
        (0x2C, echo[0]),
        (0x3C, echo[0]),
        (0x0D, echo[1]),
        (0x4D, 0xFF),
        (0x5D, 0x02),
        (0x6D, 0x80),
        (0x7D, 0x0F),
        (0x6C, echo[2]),
        (0x4C, 0xFF),
    ] {
        dsp.write(register, value);
    }
    // All start, so that the released ones go on through their blocks.
    (0..32 * 100).for_each(|_| _ = dsp.step(&mut ram));
    dsp.write(0x5C, !playing);
    (0..32 * 400).for_each(|_| _ = dsp.step(&mut ram));
    let heard = (0..8).filter(|voice| dsp.read(voice << 4 | 8) != 0).count();
    assert_eq!(heard, playing.count_ones() as usize, "voices that play");
    (dsp, ram)
}

/// Makes the sound with parts of so many steps (or single steps), and gives the samples in a
/// second and a sum of the sound.
fn measure(machine: &(Dsp, Ram), steps: Option<u32>, sound: bool) -> (f64, u64, Dsp) {
    let mut best = f64::INFINITY;
    let (mut sum, mut end) = (0u64, None);
    for _ in 0..3 {
        let (mut dsp, mut ram) = machine.clone();
        dsp.set_sound(sound);
        sum = 0;
        let mut out = |left: i16, right: i16| {
            sum = sum.wrapping_mul(31).wrapping_add((left as u64) << 16 ^ right as u64);
        };
        let mut left = SAMPLES * u32::from(STEPS);
        let start = Instant::now();
        match steps {
            None => {
                for _ in 0..left {
                    if let Some((left, right)) = black_box(&mut dsp).step(&mut ram) {
                        out(left, right);
                    }
                }
            }
            Some(steps) => {
                while left != 0 {
                    let part = steps.min(left);
                    black_box(&mut dsp).run(part, &mut ram, &mut out);
                    left -= part;
                }
            }
        }
        best = best.min(start.elapsed().as_secs_f64());
        end = Some(dsp);
    }
    (f64::from(SAMPLES) / best, sum, end.unwrap())
}

fn main() {
    println!("{:34}{:>14}{:>12}", "", "samples/s", "real time");
    for (name, playing, echo) in [
        ("8 voices, echo", 0xFF, true),
        ("8 voices, no echo", 0xFF, false),
        ("4 voices, 4 released, echo", 0x0F, true),
        ("8 released, no echo", 0x00, false),
    ] {
        let machine = machine(playing, echo);
        println!("{name}");
        for sound in [true, false] {
            let mut first = None;
            for (way, steps) in [
                ("single steps", None),
                ("run, 64 samples at a time", Some(64 * 32)),
                ("run, 16 samples at a time", Some(16 * 32)),
                ("run, 4 samples at a time", Some(4 * 32)),
                ("run, 500 steps at a time", Some(500)),
                ("run, 100 steps at a time", Some(100)),
            ] {
                let (rate, sum, end) = measure(&machine, steps, sound);
                let result = (sum, end);
                let way = format!("  {way}{}", if sound { "" } else { ", no sound" });
                println!("{way:34}{rate:>14.0}{:>11.0}x", rate / 32_000.0);
                assert!(*first.get_or_insert_with(|| result.clone()) == result, "{way} differs");
            }
        }
        for samples in [16, 64] {
            let (dsp, ram) = &machine;
            let start = Instant::now();
            for _ in 0..1_000_000 {
                black_box(black_box(dsp).access(ram, samples));
            }
            println!("  access, {samples} samples: {:.0} ns", start.elapsed().as_secs_f64() * 1e3);
        }
    }
}
