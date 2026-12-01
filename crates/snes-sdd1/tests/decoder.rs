//! The decompression. Most tests compress data and decompress it again.
//!
//! **What this cannot show:** the compressor is our own, from the same description. If both
//! misread it in the same way, or the table of states has a wrong number, all of these still
//! pass. Only data that a game or a console's chip made can show that. The limits that
//! Andreas Naive gives for how well data can be compressed, and his table of codewords, are checks of
//! their own, for part of it.

mod common;

use common::{HEADERS, KINDS, Random, compress};
use snes_sdd1::decoder::{Decoder, Planes};

fn decompress(data: &[u8], length: usize) -> Vec<u8> {
    let mut bytes = data.iter().copied();
    // What comes after the data must not matter.
    let mut next = || bytes.next().unwrap_or(0xA5);
    let mut decoder = Decoder::start(&mut next);
    (0..length).map(|_| decoder.byte(&mut next)).collect()
}

fn check(header: u8, data: &[u8], what: &str) -> usize {
    let compressed = compress(header, data);
    assert_eq!(compressed[0] & 0xF0, header);
    let got = decompress(&compressed, data.len());
    let wrong = got.iter().zip(data).position(|(got, want)| got != want);
    assert_eq!(wrong, None, "header {header:02X}, {what}, {} bytes", data.len());
    compressed.len()
}

#[test]
fn every_mode_gives_data_of_every_kind_back() {
    let mut random = Random(0x5DD1_5DD1);
    for header in HEADERS {
        for kind in 0..KINDS {
            for _ in 0..4 {
                let length = 1 + random.below(5000);
                let data = random.data(kind, length);
                check(header, &data, &format!("kind {kind}"));
            }
        }
    }
}

#[test]
fn every_length_comes_back() {
    let mut random = Random(77);
    for header in HEADERS {
        for length in (0..=300).chain([1023, 1024, 1025, 65535, 65536]) {
            let kind = random.below(KINDS);
            let data = random.data(kind, length);
            check(header, &data, &format!("kind {kind}"));
        }
    }
}

#[test]
fn what_random_compressed_data_gives_can_be_compressed_again() {
    // This reaches codewords and states that made-up data may not.
    let mut random = Random(0xC0DE);
    for round in 0..400 {
        let header = HEADERS[round % 16];
        let mut data = random.data([0, 1, 2, 5][round / 16 % 4], 600);
        data[0] = data[0] & 0xF | header;
        check(header, &decompress(&data, 2000), "random compressed data");
    }
}

#[test]
fn zeros_compress_to_nearly_a_128th_and_not_more() {
    // "The highest compression rate the algorithm can reach is 128:1" (Naive).
    for header in HEADERS {
        let size = check(header, &vec![0; 65536], "zeros");
        assert!((512..700).contains(&size), "header {header:02X}: {size} bytes");
    }
}

#[test]
fn nothing_grows_by_more_than_half_for_long() {
    // "The worst asymptotical rate that can be reached with a fixed header is 2:3" (Naive).
    let mut random = Random(99);
    for header in HEADERS {
        for kind in 0..KINDS {
            let data = random.data(kind, 20_000);
            let size = check(header, &data, "growing");
            assert!(size <= 30_000 + 64, "header {header:02X}, kind {kind}: {size} bytes");
        }
    }
}

#[test]
fn data_that_fits_its_bitplanes_is_smaller_than_with_others() {
    // Tiles with 4 bitplanes, in which some bitplanes are empty. This tells the two kinds of
    // tiles apart by what they are for.
    let mut random = Random(4);
    let mut data = Vec::new();
    for _ in 0..300 {
        let row = (random.next() as u8) & 0x3C;
        data.extend((0..32).map(|at| match at {
            0..16 if at % 2 == 0 => row,
            16.. if at % 2 == 1 => !row,
            _ => 0,
        }));
    }
    let size = |header| check(header, &data, "tiles");
    assert_eq!(Planes::new(0x80), Planes::Four);
    for other in [0x00, 0x40, 0xC0] {
        assert!(size(0x80) < size(other), "{other:02X}");
    }
}

#[test]
fn any_data_can_be_decompressed_for_as_long_as_one_likes() {
    let mut random = Random(5);
    for round in 0..64 {
        let mut decoder = Decoder::start(&mut || (round as u8) << 4);
        let mut sum = 0u32;
        for _ in 0..5000 {
            let byte = if round < 32 { 0xFF } else { random.next() as u8 };
            sum = sum.wrapping_add(decoder.byte(&mut || byte).into());
        }
        std::hint::black_box(sum);
    }
}
