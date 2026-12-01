//! The backgrounds of modes 0 to 6, which are made of tiles.
//!
//! Rules: Super Famicom Development Wiki, "Backgrounds" and "Rendering the Screen", and
//! SNESdev Wiki, "Backgrounds" and "Offset-per-tile".

use crate::memory::VRAM_WORDS;
use crate::priority::MODES;
use crate::scene::{EMPTY, MARGIN, Pixels, Scene, Shared, mosaic_across, put_eight};
use crate::tiles;

/// A layer's pixels.
pub struct Layer {
    /// Those of the main screen. In modes 5 and 6, these are the odd ones of the 512.
    pub main: Pixels,
    /// In modes 5 and 6, those of the sub screen: the even ones. Other modes do not use
    /// this, and both screens have the same pixels.
    pub sub: Pixels,
}

impl Layer {
    /// A layer with no pixels.
    pub const EMPTY: Layer = Layer { main: EMPTY, sub: EMPTY };
}

/// Draws the pixels `from..to` of a layer. Others can be changed too.
pub fn draw(
    scene: &Scene<'_>,
    shared: &Shared,
    layer: usize,
    from: usize,
    to: usize,
    out: &mut Layer,
) {
    let words = MODES[scene.regs.mode()].words[layer];
    match (words, scene.regs.hires_mode()) {
        (1, false) => draw_tiles::<1, false>(scene, shared, layer, from, to, out),
        (2, false) => draw_tiles::<2, false>(scene, shared, layer, from, to, out),
        (4, false) => draw_tiles::<4, false>(scene, shared, layer, from, to, out),
        (1, true) => draw_tiles::<1, true>(scene, shared, layer, from, to, out),
        (2, true) => draw_tiles::<2, true>(scene, shared, layer, from, to, out),
        _ => {}
    }
}

fn draw_tiles<const WORDS: usize, const HIRES: bool>(
    scene: &Scene<'_>,
    shared: &Shared,
    layer: usize,
    from: usize,
    to: usize,
    out: &mut Layer,
) {
    let regs = scene.regs;
    let mosaic = regs.mosaic_size(layer);
    let size = mosaic.unwrap_or(1);
    let start = from - from % size;

    let offset_per_tile = MODES[regs.mode()].offset_per_tile;
    let first_tiles = usize::from(regs.tiles[layer]) << 12;
    // Only mode 0 gives each layer its own palettes.
    let palettes = if regs.mode() == 0 { layer as u16 * 32 } else { 0 };
    let direct = regs.direct_colour() && layer == 0;
    let large = regs.bgmode & (0x10 << layer) != 0;
    let line = line_in_layer(scene, mosaic.is_some());

    let (hofs, vofs) = (regs.hofs[layer], regs.vofs[layer]);
    let fine = usize::from(hofs & 7);
    for column in (start + fine) / 8..=(to - 1 + fine) / 8 {
        // The first column is never moved.
        let (hofs, vofs) = if offset_per_tile && column > 0 {
            column_offsets(scene, layer, column - 1)
        } else {
            (hofs, vofs)
        };
        let x = (hofs & !7) + (column * 8) as u16;
        let y = line + vofs;
        let entry = map_entry(scene, layer, x, y);

        let flip_x = entry & 0x4000 != 0;
        let flip_y = entry & 0x8000 != 0;
        let mut tile = entry & 0x3FF;
        if large && (y & 8 != 0) != flip_y {
            tile += 16;
        }
        let row = if flip_y { !y & 7 } else { y & 7 };
        let palette = (entry >> 10) & 7;
        let colour = match WORDS {
            1 => palettes + palette * 4,
            2 => palette * 16,
            _ if direct => palette << 8,
            _ => 0,
        };
        let base = shared.backgrounds[layer][usize::from(entry >> 13 & 1)] | colour;
        let pixels_of = |tile: u16| {
            let address = first_tiles + usize::from(tile & 0x3FF) * WORDS * 8 + usize::from(row);
            tiles::row::<WORDS>(scene.vram, address, flip_x)
        };
        let at = MARGIN + column * 8 - fine;
        if HIRES {
            // Tiles are always two wide, and each has 4 pixels for each screen.
            let (left, right) = (pixels_of(tile), pixels_of(tile + 1));
            let (left, right) = if flip_x { (right, left) } else { (left, right) };
            put_eight(&mut out.sub, at, every_other(left) | (every_other(right) << 32), base);
            let (left, right) = (every_other(left >> 8), every_other(right >> 8));
            put_eight(&mut out.main, at, left | (right << 32), base);
        } else {
            if large && (x & 8 != 0) != flip_x {
                tile += 1;
            }
            put_eight(&mut out.main, at, pixels_of(tile), base);
        }
    }

    mosaic_across(&mut out.main, size, from, to);
    if HIRES && mosaic.is_some() {
        // A block is twice as wide in the 512 pixels, and shows its first, even one.
        mosaic_across(&mut out.sub, size, from, to);
        out.main[MARGIN + from..MARGIN + to].copy_from_slice(&out.sub[MARGIN + from..MARGIN + to]);
    }
}

/// Puts bytes 0, 2, 4 and 6 together in the lower half.
fn every_other(pixels: u64) -> u64 {
    let pixels = pixels & 0x00FF_00FF_00FF_00FF;
    let pixels = (pixels | (pixels >> 8)) & 0x0000_FFFF_0000_FFFF;
    (pixels | (pixels >> 16)) & 0xFFFF_FFFF
}

/// The line of the layer that is drawn, without its scroll.
///
/// Mosaic takes away how far down in its block the line is (fullsnes, "SNES PPU BG
/// Control"). Modes 5 and 6 have twice as many lines with interlace, and each field has
/// every other one. With mosaic, both fields have the upper one, as a block is then twice
/// as high (Super Famicom Development Wiki, "Rendering the Screen").
fn line_in_layer(scene: &Scene<'_>, mosaic: bool) -> u16 {
    let line = scene.line - if mosaic { scene.mosaic_row } else { 0 };
    if !(scene.regs.hires_mode() && scene.regs.interlace()) {
        line
    } else if mosaic {
        line * 2
    } else {
        line * 2 + scene.field
    }
}

/// The map's word for a place in a layer.
///
/// Tiles are 8 or 16 wide and high. In modes 5 and 6, they are always 16 of the 512 pixels
/// wide, which are 8 here.
#[inline(always)]
fn map_entry(scene: &Scene<'_>, layer: usize, x: u16, y: u16) -> u16 {
    let large = scene.regs.bgmode & (0x10 << layer) != 0;
    let column = usize::from(x >> if large && !scene.regs.hires_mode() { 4 } else { 3 });
    let row = usize::from(y >> if large { 4 } else { 3 });
    let map = scene.regs.bgsc[layer];
    let mut address = (usize::from(map & 0xFC) << 8) + ((row & 31) << 5) + (column & 31);
    if map & 1 != 0 {
        address += (column & 32) << 5;
    }
    if map & 2 != 0 {
        // The maps below follow those beside each other.
        address += (row & 32) << if map & 1 != 0 { 6 } else { 5 };
    }
    scene.vram[address % VRAM_WORDS]
}

/// The scroll of a column in modes 2, 4 and 6, which comes from BG3's map. `entry` counts
/// the map's entries from the left of BG3: 0 is for the second column of the layer.
///
/// The line does not matter, only BG3's scroll does. The vertical offset is from 8 lines
/// further down, except in mode 4, which has one entry that says which of both it is.
fn column_offsets(scene: &Scene<'_>, layer: usize, entry: usize) -> (u16, u16) {
    const BG3: usize = 2;
    let regs = scene.regs;
    let (mut hofs, mut vofs) = (regs.hofs[layer], regs.vofs[layer]);
    let applies = 0x2000 << layer;
    let x = (regs.hofs[BG3] & !7) + (entry * 8) as u16;
    let y = regs.vofs[BG3];
    let first = map_entry(scene, BG3, x, y);
    if regs.mode() == 4 {
        if first & applies != 0 {
            if first & 0x8000 != 0 {
                vofs = first & 0x3FF;
            } else {
                hofs = first & 0x3F8;
            }
        }
    } else {
        if first & applies != 0 {
            hofs = first & 0x3F8;
        }
        let second = map_entry(scene, BG3, x, y + 8);
        if second & applies != 0 {
            vofs = second & 0x3FF;
        }
    }
    (hofs, vofs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_other_pixel_is_taken() {
        let pixels = u64::from_le_bytes([1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(every_other(pixels).to_le_bytes(), [1, 3, 5, 7, 0, 0, 0, 0]);
        assert_eq!(every_other(pixels >> 8).to_le_bytes(), [2, 4, 6, 8, 0, 0, 0, 0]);
    }
}
