//! A compressor, written from "A Possible Design of a Compressor" in Andreas Naive's description
//! (<https://wiki.superfamicom.org/s-dd1>), and random numbers. It shares the table of states with the
//! decoder, and nothing else. So a table that is wrong is not found by compressing.
#![allow(dead_code)]

use snes_sdd1::decoder::STATES;

/// What the first 4 bits of the data can be.
pub const HEADERS: [u8; 16] = {
    let mut all = [0; 16];
    let mut n = 0;
    while n < 16 {
        all[n] = (n as u8) << 4;
        n += 1;
    }
    all
};

/// The bits in the order in which they are coded, each with its bitplane.
fn bits(header: u8, data: &[u8]) -> Vec<(usize, u8)> {
    let mut bits = Vec::with_capacity(data.len() * 8 + 8);
    let planes = match header >> 6 {
        0 => 2,
        1 => 8,
        2 => 4,
        _ => {
            for byte in data {
                bits.extend((0..8).map(|plane| (plane, byte >> plane & 1)));
            }
            return bits;
        }
    };
    for (row, pair) in data.chunks(2).enumerate() {
        let first = row / 8 * 2 % planes;
        for shift in (0..8).rev() {
            for (second, plane) in [first, first + 1].into_iter().enumerate() {
                // The byte that is missing at the end of an odd length can be anything.
                bits.push((plane, pair.get(second).map_or(0, |byte| byte >> shift & 1)));
            }
        }
    }
    bits
}

/// The run that a code's encoder is in, and which codeword it will be.
#[derive(Clone, Copy, Default)]
struct Pending {
    zeros: usize,
    word: Option<usize>,
}

/// The codeword of a run that ended: after 1, how many zeros fewer than the most it has, with the lowest
/// bit first.
pub fn codeword(code: u8, zeros: usize, one: bool) -> Vec<u8> {
    let most = (1 << code) - usize::from(one);
    if !one {
        assert!(zeros <= most);
        return vec![0];
    }
    let fewer = most - zeros;
    std::iter::once(1).chain((0..code).map(|bit| (fewer >> bit & 1) as u8)).collect()
}

/// Compresses data so that it has the header's 4 bits.
pub fn compress(header: u8, data: &[u8]) -> Vec<u8> {
    let earlier_bits: &[usize] =
        [&[1, 7, 8, 9][..], &[1, 8, 9], &[1, 7, 8], &[1, 2, 8, 9]][usize::from(header >> 4 & 3)];
    let mut history = vec![vec![0u8; 9]; 8];
    let mut contexts = std::collections::HashMap::new();
    let mut pending = [Pending::default(); 8];
    // In the order in which the decoder needs them.
    let mut words: Vec<Vec<u8>> = Vec::new();

    for (plane, bit) in bits(header, data) {
        let past = &mut history[plane];
        let seen: Vec<u8> = earlier_bits.iter().map(|back| past[past.len() - back]).collect();
        past.push(bit);
        let (state, likely) = contexts.entry((plane % 2, seen)).or_insert((0u8, 0u8));
        let step = STATES[usize::from(*state)];
        let run = &mut pending[usize::from(step.code)];
        let word = *run.word.get_or_insert_with(|| {
            words.push(Vec::new());
            words.len() - 1
        });
        if bit != *likely {
            words[word] = codeword(step.code, run.zeros, true);
            *run = Pending::default();
            if *state < 2 {
                *likely ^= 1;
            }
            *state = step.after_one;
        } else {
            run.zeros += 1;
            if run.zeros == 1 << step.code {
                words[word] = codeword(step.code, run.zeros, false);
                *run = Pending::default();
                *state = step.after_zeros;
            }
        }
    }
    // Nothing after the last bit is decoded, so runs that did not end can be all zeros.
    for (code, run) in pending.iter().enumerate() {
        if let Some(word) = run.word {
            words[word] = codeword(code as u8, run.zeros, false);
        }
    }
    let header = (4..8).rev().map(|bit| header >> bit & 1);
    let bits: Vec<u8> = header.chain(words.into_iter().flatten()).collect();
    bits.chunks(8)
        .map(|byte| byte.iter().enumerate().fold(0, |all, (at, bit)| all | bit << (7 - at)))
        .collect()
}

/// Random numbers that are the same each time (xorshift).
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }

    /// Data of a kind: random bytes, mostly zeros, mostly ones, repeated rows, tiles with
    /// shapes, long runs, a counter, or a mix of them.
    pub fn data(&mut self, kind: usize, length: usize) -> Vec<u8> {
        let mut data = Vec::with_capacity(length + 64);
        while data.len() < length {
            let n = data.len();
            match kind {
                0 => data.push(self.next() as u8),
                1 => data.push(if self.below(20) == 0 { self.next() as u8 } else { 0 }),
                2 => data.push(if self.below(50) == 0 { self.next() as u8 } else { 0xFF }),
                3 if n >= 32 && self.below(10) != 0 => data.push(data[n - 32]),
                4 => {
                    let (from, to) = (self.below(8), self.below(8));
                    let planes = self.next() as u8;
                    let row = ((0xFFu16 >> from) & (0xFFu16 << to)) as u8;
                    data.extend(
                        (0..32).map(|at| if planes >> (at & 7) & 1 != 0 { row } else { 0 }),
                    );
                }
                5 => {
                    let byte = self.next() as u8;
                    data.extend(std::iter::repeat_n(byte, 1 + self.below(200)));
                }
                6 => data.push((n / 3) as u8),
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

/// How many kinds [`Random::data`] has.
pub const KINDS: usize = 8;
