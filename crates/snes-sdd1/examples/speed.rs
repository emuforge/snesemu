//! Times the decompression, on one core of this computer (a few seconds):
//!
//! ```sh
//! cargo run --release -p snes-sdd1 --locked --example speed
//! ```
//!
//! Each byte goes through [`Sdd1::dma_read`], as in a DMA. The compressed data is random, and is no
//! measurement of games. **Random data is hard:** nothing can be predicted, so it has many short
//! runs. Data with few ones has long runs. A DMA takes 8 clocks for each byte, so on an NTSC
//! console it needs 2.68 MB each second at most. **Only compare times on the same
//! computer and in the same run.**

use std::hint::black_box;
use std::time::Instant;

use snes_sdd1::Sdd1;

fn main() {
    let mut seed = 0x1234_5678_9ABC_DEF1_u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u8
    };
    for (name, sparse) in [("random", false), ("few ones", true)] {
        let mut rom: Vec<u8> = (0..0x10_0000)
            .map(|_| if sparse { random() & random() & random() & random() } else { random() })
            .collect();
        for (planes, what) in
            ["2 bitplanes", "8 bitplanes", "4 bitplanes", "bytes"].iter().enumerate()
        {
            rom[0] = (planes << 6) as u8;
            // The best of 5 rounds, each of 4 MB.
            let best = (0..5)
                .map(|_| {
                    let mut chip = Sdd1::new();
                    chip.watch(0x4300, 0x09);
                    chip.watch(0x4304, 0xC0);
                    chip.write(0x4800, 1, &mut []);
                    let start = Instant::now();
                    let mut sum = 0u64;
                    for _ in 0..64 {
                        chip.write(0x4801, 1, &mut []);
                        while let Some(byte) = chip.dma_read(0, 0xC0_0000, &rom) {
                            sum += u64::from(byte);
                        }
                    }
                    black_box(sum);
                    start.elapsed()
                })
                .min()
                .unwrap_or_default();
            let speed = f64::from(64 * 0x1_0000) / best.as_secs_f64() / 1e6;
            println!("{name:9} {what:12} {speed:6.1} MB/s, {:5.1} times a DMA", speed / 2.684_659);
        }
    }
}
