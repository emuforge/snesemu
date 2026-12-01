//! Modes 1 and 2 of the decompression, for tiles with 2 and 4 bits for each pixel. **This file is our
//! own, and no port.** Its rules are from Martin Korth's fullsnes, "SPC7110 Decompression Algorithm"
//! (<https://problemkaputt.de/fullsnes.htm>), and the code has a structure of its own. The symbols come
//! from the [`Coder`], which is a part of the port in `mode0.rs`. neviksti's later files, which have
//! these modes, were not opened.
//!
//! For each pixel, from the first to the last and from left to right:
//!
//! 1. **Three earlier pixels** are looked at: one to the left, the one 8 pixels back, which is above
//!    it in a tile, and the one 9 back. In mode 1, the left one is **2** pixels back, and in mode 2
//!    it is 1 back. Before the first pixel, all are 0. Which of the three are the same is their
//!    [`relation`], and there are five.
//! 2. **The symbols,** 2 or 4 of them with the first one highest, are a rank. The relation and the
//!    symbols before choose the context of each, as [`Pixels::rank_of_2`] and [`Pixels::rank_of_4`] say.
//! 3. **An order of all values** is kept, with the most recent first. The left pixel's value moves to its
//!    front. A copy of it then also gets the value 9 back, the one above and the left one to its
//!    front, one after another. The rank is the place of the new pixel's value in that copy.
//!
//! **Each 8 pixels are a row,** and make one byte for each bitplane. The highest bit of a value is
//! bitplane 0, and the leftmost pixel is bit 7. The bytes come as in the console's tiles: bitplanes 0 and
//! 1 in turn for 8 rows, and then 2 and 3.
//!
//! **Guesses:**
//! - **A row is decoded when its first byte is needed,** as in fullsnes. The chip can do it earlier, and
//!   that cannot be seen here.
//! - **Where the bytes of bitplanes 2 and 3 are kept:** fullsnes writes them at an index that always
//!   grows, and reads them at one below 16. Here, both are their place in the tile. Its example has
//!   two tiles, and is right with that.

use crate::mode0::Coder;

/// How many bits a pixel has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Depth {
    /// Mode 1.
    Two,
    /// Mode 2.
    Four,
}

/// What both modes keep besides the coder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pixels {
    /// The last 16 pixels, with 4 bits each. The last one is in bits 0-3.
    earlier: u64,
    /// The order of the values, with 4 bits each. The first one is in bits 0-3.
    order: u64,
    /// The rows of a tile that were decoded, as they are given.
    tile: [u8; 32],
    /// The next byte of the tile.
    position: u8,
}

impl Default for Pixels {
    /// Before the first pixel: the values are in their own order.
    fn default() -> Self {
        Self { earlier: 0, order: 0xFEDC_BA98_7654_3210, tile: [0; 32], position: 0 }
    }
}

/// Which of the left pixel, the one above and the one 9 back are the same.
const fn relation(left: u8, above: u8, corner: u8) -> u8 {
    match (left == above, above == corner, left == corner) {
        (true, true, _) => 0,
        (true, ..) => 1,
        (_, true, _) => 2,
        (.., true) => 3,
        _ => 4,
    }
}

/// Moves a value to the front of an order. Those that were before it move back by one place.
const fn to_front(order: u64, value: u8) -> u64 {
    const ONES: u64 = 0x1111_1111_1111_1111;
    // Its place is the lowest of the 4-bit groups that are 0 here, and gets bit 3 set. Groups above it
    // can get it too. The bits up to it are replaced.
    let differs = order ^ (ONES * value as u64);
    let found = differs.wrapping_sub(ONES) & !differs & (ONES << 3);
    let up_to = ((found & found.wrapping_neg()) << 1).wrapping_sub(1);
    (order << 4 | value as u64) & up_to | order & !up_to
}

impl Pixels {
    /// Decompresses a byte.
    pub fn byte(&mut self, depth: Depth, coder: &mut Coder, next: &mut impl FnMut() -> u8) -> u8 {
        let bits = match depth {
            Depth::Two => 2,
            Depth::Four => 4,
        };
        let at = usize::from(self.position) % (bits * 8);
        if at < 16 && at.is_multiple_of(2) {
            for _ in 0..8 {
                self.pixel(depth, coder, next);
            }
            for plane in 0..bits {
                self.tile[plane / 2 * 16 + at + plane % 2] = self.row_of(bits - 1 - plane);
            }
        }
        self.position = ((at + 1) % (bits * 8)) as u8;
        self.tile[at]
    }

    /// One bit of each of the last 8 pixels. The last pixel is bit 0.
    fn row_of(&self, bit: usize) -> u8 {
        (0..8).fold(0, |row, pixel| row | ((self.earlier >> (pixel * 4 + bit) & 1) << pixel) as u8)
    }

    /// The value of a pixel that is 1 to 16 pixels back.
    const fn back(&self, pixels: u32) -> u8 {
        (self.earlier >> ((pixels - 1) * 4) & 0xF) as u8
    }

    fn pixel(&mut self, depth: Depth, coder: &mut Coder, next: &mut impl FnMut() -> u8) {
        let (above, corner) = (self.back(8), self.back(9));
        let (left, rank) = match depth {
            Depth::Two => {
                let left = self.back(2);
                (left, Self::rank_of_2(relation(left, above, corner), coder, next))
            }
            Depth::Four => {
                let left = self.back(1);
                (left, Self::rank_of_4(relation(left, above, corner), coder, next))
            }
        };
        self.order = to_front(self.order, left);
        let order = to_front(to_front(to_front(self.order, corner), above), left);
        self.earlier = self.earlier << 4 | order >> (rank * 4) & 0xF;
    }

    /// Two symbols. The relation is the first one's context, and it and the first symbol choose one of
    /// ten for the second one.
    fn rank_of_2(relation: u8, coder: &mut Coder, next: &mut impl FnMut() -> u8) -> u8 {
        let first = coder.symbol(relation, next);
        first << 1 | coder.symbol(5 + relation * 2 + first, next)
    }

    /// Four symbols. The relation only matters for the third one if the first is 0, and for the
    /// fourth one if the first two are.
    fn rank_of_4(relation: u8, coder: &mut Coder, next: &mut impl FnMut() -> u8) -> u8 {
        let one = coder.symbol(0, next);
        let two = one << 1 | coder.symbol(1 + one, next);
        // 5 for 0, 5 for 1, and one each for 2 and 3.
        let third = if two < 2 { 3 + two * 5 + relation } else { 11 + two };
        let three = two << 1 | coder.symbol(third, next);
        // 10 for 0, and 2 each for 1, 2 and 3. The third symbol chooses between two.
        let fourth = if two == 0 { 15 + relation * 2 } else { 23 + two * 2 };
        three << 1 | coder.symbol(fourth + (three & 1), next)
    }
}

impl forge_state::Stateful for Pixels {
    fn state(&mut self, io: &mut forge_state::StateIo) {
        // Any values can be run. The position is put into its tile when it is used.
        let Self { earlier, order, tile, position } = self;
        earlier.state(io);
        order.state(io);
        tile.state(io);
        position.state(io);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_a_value_to_the_front_keeps_the_others_in_their_order() {
        let mut order = Pixels::default().order;
        let mut list: Vec<u8> = (0..16).collect();
        let mut seed = 0x7110_u32;
        for _ in 0..5000 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let value = (seed >> 16 & 0xF) as u8;
            list.retain(|&other| other != value);
            list.insert(0, value);
            order = to_front(order, value);
            let got: Vec<u8> = (0..16).map(|at| (order >> (at * 4) & 0xF) as u8).collect();
            assert_eq!(got, list);
        }
    }

    #[test]
    fn the_five_relations_are_all_that_three_pixels_can_have() {
        assert_eq!(relation(1, 1, 1), 0);
        assert_eq!(relation(1, 1, 2), 1);
        assert_eq!(relation(1, 2, 2), 2);
        assert_eq!(relation(1, 2, 1), 3);
        assert_eq!(relation(1, 2, 3), 4);
    }
}
