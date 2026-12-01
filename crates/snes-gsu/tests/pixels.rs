//! PLOT and RPIX, compared with a reference that puts one pixel at a time into the tiles.

mod common;

use common::{BOTH, Cart, Random};

const ALT1: u8 = 0x3d;

/// What a drawing depends on.
#[derive(Clone, Copy, Debug)]
struct Mode {
    scmr: u8,
    por: u8,
    scbr: u8,
}

impl Mode {
    /// The bits of a pixel.
    fn depth(self) -> usize {
        match self.scmr % 4 {
            0 => 2,
            1 => 4,
            3 => 8,
            _ => panic!("a reserved mode"),
        }
    }

    /// Where the tile of a pixel is, from the pictures of the tile numbers in fullsnes.
    fn tile(self, x: usize, y: usize) -> usize {
        let objects = self.por & 0x10 != 0;
        match (self.scmr & 0x24, objects) {
            (0x00, false) => x / 8 * 16 + y / 8,
            (0x04, false) => x / 8 * 20 + y / 8,
            (0x20, false) => x / 8 * 24 + y / 8,
            _ => {
                // Four quarters of 128 by 128 pixels, and each has 16 rows of 16 tiles.
                let quarter = if y >= 128 { 2 } else { 0 } + if x >= 128 { 1 } else { 0 };
                quarter * 256 + (y % 128) / 8 * 16 + (x % 128) / 8
            }
        }
    }

    /// Where one bit of a pixel is: the byte, and the bit in it.
    fn bit(self, x: usize, y: usize, plane: usize) -> (usize, usize) {
        let tile = self.scbr as usize * 1024 + self.tile(x, y) * self.depth() * 8;
        let byte = [0x00, 0x01, 0x10, 0x11, 0x20, 0x21, 0x30, 0x31][plane];
        ((tile + y % 8 * 2 + byte) % 0x2_0000, 7 - x % 8)
    }

    fn put(self, ram: &mut [u8], x: usize, y: usize, colour: u8) {
        for plane in 0..self.depth() {
            let (byte, bit) = self.bit(x, y, plane);
            let byte = byte % ram.len();
            if colour >> plane & 1 == 1 {
                ram[byte] |= 1 << bit;
            } else {
                ram[byte] &= !(1 << bit);
            }
        }
    }

    fn get(self, ram: &[u8], x: usize, y: usize) -> u8 {
        let mut colour = 0;
        for plane in 0..self.depth() {
            let (byte, bit) = self.bit(x, y, plane);
            colour |= (ram[byte % ram.len()] >> bit & 1) << plane;
        }
        colour
    }

    /// The colour that a pixel gets, if it is drawn.
    fn colour(self, colr: u8, x: usize, y: usize) -> Option<u8> {
        let mut colour = colr;
        if self.por & 2 != 0 && self.depth() < 8 && x % 2 != y % 2 {
            colour /= 16;
        }
        let test = match self.depth() {
            2 => colour % 4,
            4 => colour % 16,
            _ if self.por & 8 != 0 => colour % 16,
            _ => colour,
        };
        (test != 0 || self.por & 1 != 0).then_some(colour)
    }
}

/// All depths and heights, and OBJ mode in both ways.
fn modes() -> impl Iterator<Item = Mode> {
    [0, 1, 3].into_iter().flat_map(|depth| {
        [(0x00, 0), (0x04, 0), (0x20, 0), (0x24, 0), (0x04, 0x10)]
            .into_iter()
            .map(move |(height, por)| Mode { scmr: depth | height | BOTH, por, scbr: 0 })
    })
}

/// A cartridge with 128 KB of RAM whose bytes look random.
fn cart(random: &mut Random, mode: Mode, program: &[u8]) -> Cart {
    let mut cart = Cart::cached(program);
    cart.ram = (0..0x2_0000).map(|_| random.byte()).collect();
    cart.write(0x303a, mode.scmr);
    cart.write(0x3038, mode.scbr);
    cart
}

#[test]
fn plot_is_the_same_as_one_pixel_at_a_time() {
    // COLOR and CMODE come from R3 and R4. Then PLOT, n times, and RPIX, which writes
    // what is in the caches.
    let mut random = Random(0x1234_5678_9abc_def1);
    for mode in modes() {
        let mut gsu_mode = mode;
        let program = [0xb4, ALT1, 0x4e, 0xb3, 0x4e, 0x4c, 0x3c, 0x01, ALT1, 0x4c, 0x00];
        let mut cart = cart(&mut random, mode, &program);
        let mut ram = cart.ram.clone();
        cart.set(13, 5);
        for _ in 0..300 {
            gsu_mode.por = mode.por | random.byte() & 0x0f;
            let (x, y) = (random.below(256) as u16, random.below(256) as u16);
            let count = 1 + random.below(20) as u16;
            // COLOR changes the upper bits, unless POR keeps them. So clear POR first.
            let colr = if random.once_in(4) { random.byte() & 0x33 } else { random.byte() };
            let pass = |cart: &mut Cart, por: u8| {
                cart.set(4, por.into());
                cart.set(3, colr.into());
                cart.set(1, x);
                cart.set(2, y);
                cart.set(12, count);
            };
            // Only POR's bits for PLOT and OBJ mode: the other two change what COLOR does. Bit 3
            // is in `cleared_and_frozen`.
            gsu_mode.por &= !0x0c;
            pass(&mut cart, gsu_mode.por);
            cart.go(0);
            for n in 0..count as usize {
                let (x, y) = ((x as usize + n) % 256, y as usize);
                if let Some(colour) = gsu_mode.colour(colr, x, y) {
                    gsu_mode.put(&mut ram, x, y, colour);
                }
            }
            assert!(cart.ram == ram, "{gsu_mode:?} at {x}, {y}, {count} pixels of {colr:02x}");
            assert_eq!(cart.get(1), x + count);
        }
    }
}

#[test]
fn rpix_reads_the_pixel_and_sets_zero() {
    let mut random = Random(0x9876_5432_1fed_cba9);
    for mode in modes() {
        for scbr in [0, 1, 0x2f, 0xff] {
            let mode = Mode { scbr, ..mode };
            let mut cart = cart(&mut random, mode, &[0xb4, ALT1, 0x4e, 0x15, ALT1, 0x4c, 0x00]);
            cart.set(4, mode.por.into());
            for _ in 0..100 {
                let (x, y) = (random.byte(), random.byte());
                // Only the low bytes count.
                cart.set(1, u16::from_be_bytes([random.byte(), x]));
                cart.set(2, u16::from_be_bytes([random.byte(), y]));
                cart.go(0);
                let colour = mode.get(&cart.ram, x.into(), y.into());
                assert_eq!(cart.get(5), colour.into(), "{mode:?} at {x}, {y}");
                assert_eq!(cart.flags() & common::Z != 0, colour == 0);
                assert_eq!(cart.flags() & common::S, 0);
            }
        }
    }
}

#[test]
fn drawing_wherever_the_cursor_goes_is_the_same_as_one_pixel_at_a_time() {
    // A program of random INC, DEC and PLOT. Only what RPIX wrote at the end is compared.
    let mut random = Random(0x0bad_cafe_1234_5677);
    for round in 0..200 {
        let mode = modes().nth(round % 15).unwrap();
        let mode = Mode { por: mode.por | 1, scbr: random.byte(), ..mode };
        let colr = random.byte();
        let steps: Vec<u8> = (0..400)
            .map(|_| [0x4c, 0x4c, 0x4c, 0xd1, 0xe1, 0xd2, 0xe2][random.below(7) as usize])
            .collect();
        let start = [0xb4, ALT1, 0x4e, 0xb3, 0x4e];
        let program = [&start, &steps[..], &[ALT1, 0x4c, 0x00]].concat();
        let mut cart = cart(&mut random, mode, &program);
        let mut ram = cart.ram.clone();
        let (mut x, mut y) = (random.byte(), random.byte());
        for (n, value) in [(1, x), (2, y), (3, colr), (4, mode.por)] {
            cart.set(n, value.into());
        }
        cart.go(0);
        for step in steps {
            match step {
                0x4c => {
                    mode.put(
                        &mut ram,
                        x.into(),
                        y.into(),
                        mode.colour(colr, x.into(), y.into()).unwrap(),
                    );
                    x = x.wrapping_add(1);
                }
                0xd1 => x = x.wrapping_add(1),
                0xe1 => x = x.wrapping_sub(1),
                0xd2 => y = y.wrapping_add(1),
                _ => y = y.wrapping_sub(1),
            }
        }
        assert!(cart.ram == ram, "{mode:?}");
    }
}

#[test]
fn transparent_pixels_only_move_the_cursor() {
    // Each is COLR, POR, SCMR's depth, and if a pixel is drawn at an even and an odd X.
    let cases = [
        (0x00, 0x00, 1, [false, false]),
        (0x00, 0x01, 1, [true, true]),
        // Only the bits of the depth count.
        (0xfc, 0x00, 0, [false, false]),
        (0xf0, 0x00, 1, [false, false]),
        (0xf0, 0x00, 3, [true, true]),
        // With dithering, every other pixel is COLR / 16. With 256 colours, there is none.
        (0x50, 0x02, 1, [false, true]),
        (0x05, 0x02, 1, [true, false]),
        (0x50, 0x02, 3, [true, true]),
        (0x40, 0x02, 0, [false, false]),
    ];
    for (colr, por, depth, drawn) in cases {
        for (x, drawn) in (0..).zip(drawn) {
            let mut cart = Cart::cached(&[0xb4, ALT1, 0x4e, 0xb3, 0x4e, 0x4c, ALT1, 0x4c, 0x00]);
            cart.write(0x303a, BOTH | depth);
            // All colours have all bits set, so that a pixel of colour 0 shows too.
            cart.ram.fill(0xff);
            for (n, value) in [(1, x), (2, 0), (3, colr), (4, por)] {
                cart.set(n, value);
            }
            cart.go(0);
            let changed = cart.ram.iter().any(|&byte| byte != 0xff);
            assert_eq!(changed, drawn, "{colr:02x} with POR {por:02x}, depth {depth}, X {x}");
            assert_eq!(cart.get(1), x + 1);
        }
    }
}

#[test]
fn kept_upper_bits_do_not_count_for_transparency() {
    // COLR is $F0 first. Then CMODE keeps its upper bits, and COLOR changes the lower ones.
    for (low, drawn) in [(0x00, false), (0x03, true)] {
        #[rustfmt::skip]
        let program = [
            0xa0, 0xf0, 0x4e,           // IBT R0,#$F0, COLOR
            0xa0, 0x08, ALT1, 0x4e,     // IBT R0,#8, CMODE
            0xa0, low, 0x4e,            // IBT R0,#low, COLOR
            0x4c, ALT1, 0x4c, 0x00,
        ];
        let mut cart = Cart::cached(&program);
        cart.write(0x303a, BOTH | 3);
        cart.go(0);
        assert_eq!(cart.ram.iter().any(|&byte| byte != 0), drawn);
    }
}

#[test]
fn pixels_stay_in_the_cache_until_they_have_to_go() {
    // 7 pixels, then 1 that fills it, or 1 somewhere else, and STOP without an RPIX.
    let drawn = |program: &[u8]| {
        let mut cart = Cart::cached(&[&[0xb3, 0x4e], program, &[0x00]].concat());
        cart.set(3, 1);
        cart.go(0);
        cart.ram[0]
    };
    assert_eq!(drawn(&[0x4c; 7]), 0x00);
    assert_eq!(drawn(&[0x4c; 8]), 0xff);
    assert_eq!(drawn(&[0x4c, 0xd2, 0x4c]), 0x80);
    // Going away and coming back changes nothing.
    assert_eq!(drawn(&[0x4c, 0xd2, 0xe2, 0x4c]), 0x00);
}

#[test]
fn a_full_pixel_cache_is_written_in_the_background() {
    // Time of 8 pixels, and of 8 and some more. At 10.7 MHz, one byte takes 3 cycles.
    let cycles = |scmr, pixels: usize, more: &[u8]| {
        let program = [&[0xb3, 0x4e][..], &vec![0x4c; pixels], more, &[0x00]].concat();
        let mut cart = Cart::cached(&program);
        cart.write(0x303a, scmr);
        cart.set(3, 1);
        cart.cycles() - 2
    };
    for (depth, planes) in [(0, 2), (1, 4), (3, 8)] {
        let scmr = BOTH | depth;
        assert_eq!(cycles(scmr, 8, &[]), 8);
        // The second 8 wait until the first ones are written.
        assert_eq!(cycles(scmr, 16, &[]), 8 + u64::max(8, 3 * planes));
        // RPIX waits for them, and then reads.
        assert_eq!(cycles(scmr, 8, &[ALT1, 0x4c]), 8 + u64::max(2, 3 * planes) + 3 * planes);
        // One pixel needs a read and a write.
        assert_eq!(cycles(scmr, 1, &[ALT1, 0x4c]), 1 + 2 + 9 * planes);
        assert_eq!(cycles(scmr, 0, &[ALT1, 0x4c]), 2 + 3 * planes);
        // One pixel in each of 3 rows. The third one waits for the first one.
        let rows = [0x4c, 0xd2, 0x4c, 0xd2, 0x4c];
        assert_eq!(cycles(scmr, 0, &rows), 3 + u64::max(2, 6 * planes));
        // fullsnes: PLOT takes up to 48 cycles, and RPIX up to 74.
        if planes == 8 {
            let more = [&rows[..], &[ALT1, 0x4c]].concat();
            assert_eq!(cycles(scmr, 0, &more) - cycles(scmr, 0, &rows), 2 * 48 + 24);
        }
    }
}
