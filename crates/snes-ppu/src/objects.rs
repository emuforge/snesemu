//! Objects (sprites): which ones are on a line, and their pixels.
//!
//! The objects of a line are found during the line before it, and their tiles are
//! fetched between the two. Rules: Super Famicom Development Wiki, "Sprites", SNESdev
//! Wiki, "Sprites" and "Errata", and fullsnes, "SNES PPU Sprites" and "SNES Timing PPU
//! Memory Accesses".

use forge_state::{StateIo, Stateful};

use crate::memory::{Oam, VramWords};
use crate::picture::MOST_LINES;
use crate::registers::Registers;
use crate::scene::{EMPTY, MARGIN, Pixels};
use crate::tiles;

/// The most objects on a line.
const MOST_OBJECTS: u32 = 32;
/// The most tiles, 8 pixels wide, on a line.
const MOST_TILES: u32 = 34;
/// What the search has looked at when it is done.
const ALL: u8 = 128;

/// The small and the large size for each setting of bits 5 to 7 of OBSEL, as width and
/// height.
const SIZES: [[(u16, u16); 2]; 8] = [
    [(8, 8), (16, 16)],
    [(8, 8), (32, 32)],
    [(8, 8), (64, 64)],
    [(16, 16), (32, 32)],
    [(16, 16), (64, 64)],
    [(32, 32), (64, 64)],
    [(16, 32), (32, 64)],
    [(16, 32), (32, 32)],
];

/// The search for the objects of the next line, and the flags of STAT77.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Search {
    /// More than 32 objects were on a line (STAT77 bit 6).
    pub range_over: bool,
    /// More than 34 tiles were on a line (STAT77 bit 7).
    pub time_over: bool,
    /// How many objects were looked at.
    looked_at: u8,
    /// The object that is looked at first, and is in front of all others.
    first: u8,
    /// A bit for each object that was found. Bit 0 is for `first`, bit 1 for the next, and
    /// so on.
    found: u128,
}

impl Stateful for Search {
    fn state(&mut self, io: &mut StateIo) {
        let Search { range_over, time_over, looked_at, first, found } = self;
        range_over.state(io);
        time_over.state(io);
        looked_at.state(io);
        first.state(io);
        let mut halves = [*found as u64, (*found >> 64) as u64];
        halves.state(io);
        *found = u128::from(halves[0]) | u128::from(halves[1]) << 64;
    }
}

/// One object's values.
#[derive(Clone, Copy, Debug)]
pub struct Object {
    /// From -256 to 255.
    pub x: i16,
    /// The first line, from 0 to 255.
    pub y: u16,
    /// The tile at its upper left, without the bit in `attributes`.
    pub tile: u16,
    /// The fourth byte: flips, priority, palette, and the tile's highest bit.
    pub attributes: u16,
    /// In pixels. 8, 16, 32 or 64.
    pub width: u16,
    /// How many lines of the picture it is on. Half of its rows with interlaced objects.
    pub lines: u16,
}

impl Object {
    /// Reads an object.
    ///
    /// With interlaced objects, those of 16x32 are only as high as 16x16 (SNESdev Wiki,
    /// "Errata").
    pub fn read(number: usize, oam: &Oam, regs: &Registers) -> Self {
        let [x, y, tile, attributes] =
            [0, 1, 2, 3].map(|byte| u16::from(oam.bytes[number * 4 + byte]));
        let bits = u16::from(oam.bytes[512 + number / 4]) >> (number % 4 * 2);
        let (width, height) = SIZES[usize::from(regs.obsel >> 5)][usize::from(bits >> 1 & 1)];
        let lines = match (regs.object_interlace(), width, height) {
            (false, ..) => height,
            (true, 16, 32) => 8,
            (true, ..) => height / 2,
        };
        let x = x.cast_signed() - ((bits & 1) << 8).cast_signed();
        Object { x, y, tile, attributes, width, lines }
    }

    /// Whether it counts as being on any lines: from x = -256, where it cannot be seen
    /// (the errata), up to 255, all but those that end to the left of the picture.
    pub fn counts(&self) -> bool {
        self.x == -256 || self.x + self.width.cast_signed() > 0
    }

    /// How far down in the object a line is. Objects go on at the top of the picture.
    pub fn down(&self, line: u16) -> u16 {
        line.wrapping_sub(self.y) & 0xFF
    }

    /// Whether the tile with its left at `left` is fetched. From x = -256, all of them
    /// are.
    pub fn fetches(&self, left: i16) -> bool {
        self.x == -256 || (left > -8 && left < 256)
    }

    /// The x of each of its tiles on a line, from left to right.
    pub fn lefts(&self) -> impl Iterator<Item = i16> {
        let x = self.x;
        (0..self.width.cast_signed() / 8).map(move |column| x + column * 8)
    }

    /// The row of the object's pixels on a line.
    ///
    /// Each square half of a high object is flipped on its own (SNESdev Wiki, "Errata").
    pub fn row(&self, line: u16, field: u16, regs: &Registers) -> u16 {
        let down = self.down(line);
        let row = if regs.object_interlace() { down * 2 + field } else { down };
        if self.attributes & 0x80 != 0 { row ^ (self.width - 1) } else { row }
    }

    /// The address of the row `row` of the tile that is `column` tiles from the left.
    ///
    /// Neither the column nor the row of the 16x16 tiles goes on into the other.
    pub fn address(&self, column: u16, row: u16, regs: &Registers) -> usize {
        let mut tiles = usize::from(regs.obsel & 7) << 13;
        if self.attributes & 1 != 0 {
            tiles += (usize::from((regs.obsel >> 3) & 3) + 1) << 12;
        }
        let across = (self.tile + column) & 15;
        let down = ((self.tile >> 4) + (row >> 3)) & 15;
        tiles + usize::from((down * 16 + across) * 16 + (row & 7))
    }

    /// The first colour of its palette.
    pub fn palette(&self) -> u16 {
        128 + (self.attributes >> 1 & 7) * 16
    }

    /// Its priority among the backgrounds.
    pub fn priority(&self) -> u16 {
        self.attributes >> 4 & 3
    }
}

impl Search {
    /// With nothing to look for.
    pub fn new() -> Self {
        Search { range_over: false, time_over: false, looked_at: ALL, first: 0, found: 0 }
    }

    /// Whether it can be like this: it was loaded. `looks` is whether there is a search in this
    /// line.
    pub fn is_sane(&self, looks: bool) -> bool {
        let found_later = self.found.checked_shr(self.looked_at.into()).unwrap_or(0);
        self.looked_at <= ALL
            && (looks || self.looked_at == ALL)
            && self.first < ALL
            && self.found.count_ones() <= MOST_OBJECTS
            && found_later == 0
    }

    /// Starts a search, or leaves it out (`None`) when no line follows that is drawn.
    pub fn begin(&mut self, first: Option<u8>) {
        self.found = 0;
        self.first = first.unwrap_or(0);
        self.looked_at = if first.is_some() { 0 } else { ALL };
    }

    /// Searches up to `clock` in `line`. Each object takes two dots (fullsnes, "SNES PPU
    /// Timers and Status": the flag is set at H=index*2). With the first object changed,
    /// the index is counted from that one here (a guess).
    ///
    /// The search does not stop in forced blank, but finds nothing. This is how lines
    /// after it have no objects, as undisbeliever's "INIDISP Register" describes. Real
    /// consoles can show wrong tiles there too, which is not emulated.
    ///
    /// `lines` is `None` for the exact search, object by object.
    pub fn run(
        &mut self,
        clock: u16,
        line: u16,
        oam: &Oam,
        regs: &Registers,
        lines: Option<&mut Lines>,
    ) {
        let until = clock.div_ceil(8).min(u16::from(ALL)) as u8;
        if self.looked_at >= until {
            return;
        }
        let from = std::mem::replace(&mut self.looked_at, until);
        if regs.forced_blank() {
            return;
        }
        // It is not worth it to sort all objects for a part of a line.
        let sorted = lines.and_then(|lines| {
            let whole = from == 0 && until == ALL;
            (whole || lines.fits(regs)).then(|| lines.get(oam, regs, line))
        });
        let mut new = match sorted {
            Some(objects) => {
                let below = |count: u8| if count == ALL { !0 } else { (1u128 << count) - 1 };
                objects.rotate_right(u32::from(self.first)) & below(until) & !below(from)
            }
            None => (from..until).fold(0, |new, index| {
                let object = Object::read(self.object(index), oam, regs);
                let there = object.counts() && object.down(line) < object.lines;
                new | (u128::from(there) << index)
            }),
        };
        while (self.found.count_ones() + new.count_ones()) > MOST_OBJECTS {
            // The last ones are too many.
            self.range_over = true;
            new &= !(1 << new.ilog2());
        }
        self.found |= new;
    }

    /// The objects that were found, from the last to the first. That is the order in which
    /// their tiles are fetched.
    pub fn found(&self) -> impl Iterator<Item = usize> {
        let mut left = self.found;
        let search = *self;
        std::iter::from_fn(move || {
            let index = left.checked_ilog2()?;
            left &= !(1 << index);
            Some(search.object(index as u8))
        })
    }

    /// Whether there can be too many tiles. This is never wrong when it says no.
    pub fn can_be_too_many_tiles(&self, regs: &Registers) -> bool {
        let widest = u32::from(SIZES[usize::from(regs.obsel >> 5)][1].0);
        self.found.count_ones() * (widest / 8) > MOST_TILES
    }

    /// The number of the object that is looked at after `index` others.
    fn object(&self, index: u8) -> usize {
        usize::from((self.first + index) & 0x7F)
    }

    /// Fetches the tiles of the objects that were found on the line before `line`, and
    /// calls `fetch` with each, its left, and how many tiles it is from there to the left
    /// of its object.
    ///
    /// The documents have this in the H-blank between the two lines. Here, it all happens
    /// at the start of `line`, which is when fullsnes has the time over flag set (a guess
    /// for everything else).
    ///
    /// Tiles are fetched from the last object that was found to the first, and each
    /// object's from left to right. So those that are too many are of the objects in
    /// front.
    pub fn fetch_tiles(
        &mut self,
        oam: &Oam,
        regs: &Registers,
        mut fetch: impl FnMut(&Object, i16, u16),
    ) {
        if regs.forced_blank() {
            return;
        }
        let mut fetched = 0;
        let search = *self;
        for number in search.found() {
            let object = Object::read(number, oam, regs);
            for (column, left) in (0..).zip(object.lefts()) {
                if !object.fetches(left) {
                    continue;
                }
                if fetched == MOST_TILES {
                    self.time_over = true;
                    return;
                }
                fetched += 1;
                fetch(&object, left, column);
            }
        }
    }
}

/// All objects, sorted into the lines that find them. This is done again only when OAM,
/// the sizes or interlace changed.
#[derive(Clone, Debug)]
pub struct Lines {
    sizes: u8,
    interlace: bool,
    sorted: bool,
    /// For each line, a bit for each object.
    objects: [u128; MOST_LINES],
}

impl Lines {
    /// With nothing sorted.
    pub fn new() -> Self {
        Lines { sizes: 0, interlace: false, sorted: false, objects: [0; MOST_LINES] }
    }

    /// Marks the sorted lines stale after OAM changes or a state load.
    pub fn oam_changed(&mut self) {
        self.sorted = false;
    }

    /// Whether what was sorted is still right.
    #[inline]
    fn fits(&self, regs: &Registers) -> bool {
        self.sorted && self.sizes == regs.obsel >> 5 && self.interlace == regs.object_interlace()
    }

    /// The objects that are found on a line.
    fn get(&mut self, oam: &Oam, regs: &Registers, line: u16) -> u128 {
        if !self.fits(regs) {
            self.sort(oam, regs);
        }
        self.objects[usize::from(line)]
    }

    fn sort(&mut self, oam: &Oam, regs: &Registers) {
        self.sizes = regs.obsel >> 5;
        self.interlace = regs.object_interlace();
        self.sorted = true;
        self.objects.fill(0);
        for number in 0..128 {
            let object = Object::read(number, oam, regs);
            if !object.counts() {
                continue;
            }
            for down in 0..object.lines {
                let line = usize::from((object.y + down) & 0xFF);
                if line < MOST_LINES {
                    self.objects[line] |= 1 << number;
                }
            }
        }
    }
}

/// The pixels of objects on one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectLine {
    /// 0 where there is none, or else the palette entry (128 to 255) with the object's
    /// priority above it, from bit 8. This is not how the pixels of layers are kept, as
    /// their depth depends on the mode.
    pub pixels: Pixels,
    /// Whether there is any.
    pub any: bool,
}

impl Default for ObjectLine {
    fn default() -> Self {
        ObjectLine::new()
    }
}

impl Stateful for ObjectLine {
    fn state(&mut self, io: &mut StateIo) {
        let ObjectLine { pixels, any } = self;
        pixels.state(io);
        if io.loading() {
            *any = *pixels != EMPTY;
            let is_object = |&pixel: &u16| pixel == 0 || (128..=255).contains(&(pixel & 0xFF));
            if !pixels.iter().all(|pixel| is_object(pixel) && pixel >> 8 < 4) {
                io.fail("a line has objects that there cannot be");
            }
        }
    }
}

impl ObjectLine {
    /// With no pixels.
    pub fn new() -> Self {
        ObjectLine { pixels: EMPTY, any: false }
    }

    /// Takes the pixels away.
    pub fn clear(&mut self) {
        if self.any {
            self.pixels.fill(0);
            self.any = false;
        }
    }

    /// Draws the tiles of `line`. Those of objects further in front are drawn later. It is
    /// the first object with a pixel that is seen, whatever its priority is.
    pub fn draw(
        &mut self,
        search: &mut Search,
        line: u16,
        field: u16,
        oam: &Oam,
        regs: &Registers,
        vram: &VramWords,
    ) {
        self.clear();
        search.fetch_tiles(oam, regs, |object, left, column| {
            if left <= -8 {
                return;
            }
            // Objects are one line lower than their y.
            let row = object.row(line - 1, field, regs);
            let flip = object.attributes & 0x40 != 0;
            let column = if flip { object.width / 8 - 1 - column } else { column };
            let pixels = tiles::row::<2>(vram, object.address(column, row, regs), flip);
            if pixels == 0 {
                return;
            }
            self.any = true;
            let shared = object.palette() | (object.priority() << 8);
            // The tile is at least partly in the picture, so it fits into the margins.
            let at = usize::from((left + MARGIN as i16).cast_unsigned());
            let places = (&mut self.pixels[at..at + 8]).try_into().expect("8 pixels");
            tiles::put::<true>(places, pixels, shared);
        });
    }

    /// Draws all matching objects on `line` without the 32-object / 34-tile hardware limits,
    /// while still updating `search.time_over` identically to stock hardware.
    #[cold]
    pub fn draw_unlimited(
        &mut self,
        search: &mut Search,
        line: u16,
        field: u16,
        oam: &Oam,
        regs: &Registers,
        vram: &VramWords,
    ) {
        search.fetch_tiles(oam, regs, |_, _, _| {});
        self.clear();
        if regs.forced_blank() {
            return;
        }
        let prev_line = line - 1;
        // Draw from lowest priority to highest so the first object wins on overlap.
        for index in (0..ALL).rev() {
            let number = search.object(index);
            let object = Object::read(number, oam, regs);
            if !object.counts() || object.down(prev_line) >= object.lines {
                continue;
            }
            let row = object.row(prev_line, field, regs);
            let flip = object.attributes & 0x40 != 0;
            let shared = object.palette() | (object.priority() << 8);
            for (column, left) in (0u16..).zip(object.lefts()) {
                if !object.fetches(left) || left <= -8 {
                    continue;
                }
                let col = if flip { object.width / 8 - 1 - column } else { column };
                let pixels = tiles::row::<2>(vram, object.address(col, row, regs), flip);
                if pixels == 0 {
                    continue;
                }
                self.any = true;
                let at = usize::from((left + MARGIN as i16).cast_unsigned());
                let places = (&mut self.pixels[at..at + 8]).try_into().expect("8 pixels");
                tiles::put::<true>(places, pixels, shared);
            }
        }
    }
}
