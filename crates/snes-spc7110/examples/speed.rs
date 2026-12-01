//! Times each mode of the decompression, on one core of this computer (a few seconds):
//!
//! ```sh
//! cargo run --release -p snes-spc7110 --locked --example speed
//! ```
//!
//! Each byte is a read of $4800. The compressed data is random, and is no measurement of games.
//! **Random data is hard:** almost nothing can be predicted. Data with few ones is easier. A DMA
//! takes 8 clocks for each byte, so on an NTSC console it needs 2.68 MB each second at most. **Only
//! compare times on the same computer and in the same run.**

use std::hint::black_box;
use std::time::Instant;

use snes_spc7110::{PROGRAM, Spc7110};

const BYTES: u32 = 4 << 20;

fn main() {
    let mut seed = 0x1234_5678_9ABC_DEF1_u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u8
    };
    for (name, sparse) in [("random", false), ("few ones", true)] {
        // The data starts after the directory's first entry.
        let mut rom = vec![0; PROGRAM + 0x40_0000];
        rom[PROGRAM + 3] = 4;
        for byte in &mut rom[PROGRAM + 4..] {
            *byte = if sparse { random() & random() & random() & random() } else { random() };
        }
        for mode in 0..3 {
            rom[PROGRAM] = mode;
            // The best of 5 rounds.
            let best = (0..5)
                .map(|_| {
                    let mut chip = Spc7110::new();
                    chip.write(0x4806, 0, 0, &rom, &mut []);
                    let start = Instant::now();
                    let bytes = (0..BYTES).filter_map(|_| chip.read(0x4800, 0, &rom, &[]));
                    black_box(bytes.map(u64::from).sum::<u64>());
                    assert_eq!(chip.missing().count, 0);
                    start.elapsed()
                })
                .min()
                .unwrap_or_default();
            let speed = f64::from(BYTES) / best.as_secs_f64() / 1e6;
            println!(
                "{name:9} mode {mode} {speed:6.1} MB/s, {:5.1} times a DMA",
                speed / 2.684_659
            );
        }
    }
}
