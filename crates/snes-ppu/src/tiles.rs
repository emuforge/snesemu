//! Reading the pixels of tiles.
//!
//! A row of a tile is 1, 2 or 4 words, 8 words apart. Each has two bit planes, with the
//! lower one in the low byte and the leftmost pixel in bit 7 (fullsnes, "SNES PPU Video
//! Memory").

use crate::memory::{VRAM_WORDS, VramWords};

/// For each byte, its bits as eight bytes with 0 or 1. The leftmost pixel (bit 7) is in
/// the lowest byte.
const SPREAD: [u64; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut bit = 0;
        while bit < 8 {
            table[byte] |= (((byte >> (7 - bit)) & 1) as u64) << (bit * 8);
            bit += 1;
        }
        byte += 1;
    }
    table
};

/// The eight pixels of a tile's row from `address`, one in each byte and the leftmost in
/// the lowest. `WORDS` is how many words there are: half of the bits of a pixel.
#[inline(always)]
pub fn row<const WORDS: usize>(vram: &VramWords, address: usize, flip: bool) -> u64 {
    let mut pixels = 0;
    for pair in 0..WORDS {
        let [low, high] = vram[(address + pair * 8) % VRAM_WORDS].to_le_bytes();
        let two = SPREAD[usize::from(low)] | (SPREAD[usize::from(high)] << 1);
        pixels |= two << (pair * 2);
    }
    if flip { pixels.swap_bytes() } else { pixels }
}

/// Same as [`row`], for tile-aligned addresses known not to wrap past [`VRAM_WORDS`].
#[inline(always)]
pub fn row_aligned<const WORDS: usize>(vram: &VramWords, address: usize, flip: bool) -> u64 {
    let mut any = 0u16;
    let mut words = [0u16; WORDS];
    for (pair, slot) in words.iter_mut().enumerate() {
        let word = vram[address + pair * 8];
        *slot = word;
        any |= word;
    }
    if any == 0 {
        return 0;
    }
    let mut pixels = 0;
    for (pair, &word) in words.iter().enumerate() {
        let [low, high] = word.to_le_bytes();
        let two = SPREAD[usize::from(low)] | (SPREAD[usize::from(high)] << 1);
        pixels |= two << (pair * 2);
    }
    if flip { pixels.swap_bytes() } else { pixels }
}

/// Puts the eight pixels of a row into eight places, where the larger value is kept. Pixels
/// that are not 0 have the bits of `shared`.
///
/// The row is in memory, as the compiler then works on all of its bytes at once.
#[inline(always)]
pub fn put_nearer(places: &mut [u16; 8], row: &[u8; 8], shared: u16) {
    for (place, &pixel) in places.iter_mut().zip(row) {
        let solid = if pixel == 0 { 0 } else { !0 };
        *place = (*place).max((u16::from(pixel) | shared) & solid);
    }
}

/// Four lanes of 16 bits with a 1 in each.
const ONES: u64 = 0x0001_0001_0001_0001;

/// Puts the eight pixels of a row into eight places. Where a pixel is not 0, it is written
/// with the bits of `shared`. Elsewhere, the place becomes 0, or stays as it is if `KEEP`
/// is set.
///
/// Four places are done at a time, as lanes of one number.
#[inline(always)]
pub fn put<const KEEP: bool>(places: &mut [u16; 8], row: u64, shared: u16) {
    let (halves, _) = places.as_chunks_mut::<4>();
    for (half, pixels) in halves.iter_mut().zip([row & 0xFFFF_FFFF, row >> 32]) {
        // One byte for each lane.
        let lanes = (pixels | (pixels << 16)) & 0x0000_FFFF_0000_FFFF;
        let lanes = (lanes | (lanes << 8)) & 0x00FF_00FF_00FF_00FF;
        // This carries into the highest bit of a lane only if it is not 0, and never out
        // of it.
        let solid = ((lanes + ONES * 0x7FFF) >> 15) & ONES;
        let mut new = lanes | (solid * u64::from(shared));
        if KEEP {
            let old = half.iter().rev().fold(0, |old, &place| (old << 16) | u64::from(place));
            new |= old & !(solid * 0xFFFF);
        }
        *half = [new as u16, (new >> 16) as u16, (new >> 32) as u16, (new >> 48) as u16];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planes_are_put_together_from_the_lowest_bit() {
        let mut vram = crate::memory::Vram::new().words;
        // Pixel 0 has only plane 0, pixel 1 only plane 1, and so on, up to plane 7.
        for pair in 0..4u16 {
            let low = 0x80 >> (pair * 2);
            vram[(0x7FF8 + usize::from(pair) * 8) % VRAM_WORDS] = low | ((low >> 1) << 8);
        }
        assert_eq!(row::<4>(&vram, 0x7FF8, false).to_le_bytes(), [1, 2, 4, 8, 16, 32, 64, 128]);
        assert_eq!(row::<4>(&vram, 0x7FF8, true).to_le_bytes(), [128, 64, 32, 16, 8, 4, 2, 1]);
        assert_eq!(row::<2>(&vram, 0x7FF8, false).to_le_bytes(), [1, 2, 4, 8, 0, 0, 0, 0]);
        assert_eq!(row::<1>(&vram, 0x7FF8, false).to_le_bytes(), [1, 2, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn every_pixel_is_put_in_its_place_with_the_shared_bits() {
        for pixel in 0..=255 {
            for place in 0..8 {
                // Others next to it are 0 and 255.
                let mut row = [0, 255, 0, 255, 0, 255, 0, 255];
                row[place] = pixel;
                for shared in [0, 0xFF00, 0x1800, 0xFFFF] {
                    let old = [1, 2, 3, 4, 5, 6, 0xFFFF, 8];
                    let (mut plain, mut kept) = (old, old);
                    put::<false>(&mut plain, u64::from_le_bytes(row), shared);
                    put::<true>(&mut kept, u64::from_le_bytes(row), shared);
                    for (i, &pixel) in row.iter().enumerate() {
                        let new = shared | u16::from(pixel);
                        assert_eq!(plain[i], if pixel == 0 { 0 } else { new });
                        assert_eq!(kept[i], if pixel == 0 { old[i] } else { new });
                    }
                }
            }
        }
    }
}
