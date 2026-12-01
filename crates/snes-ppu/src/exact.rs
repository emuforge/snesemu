//! Draws one dot at a time, with each rule as the documents have it and no shortcuts. It
//! shares only the registers, the order of layers and what an object is with the fast
//! code.
//!
//! This is for tests, and for the switch [`Ppu::set_exact`](crate::Ppu::set_exact).
//! Sources are Super Famicom Development Wiki ("Backgrounds", "Rendering the Screen" and
//! "Windows"), SNESdev Wiki ("Backgrounds", "Offset-per-tile" and "Windows") and fullsnes
//! ("SNES PPU Color-Math", "SNES PPU Resolution" and "SNES PPU Rotation/Scaling").

use crate::draw::Previous;
use crate::memory::VRAM_WORDS;
use crate::priority::{BACKDROP, MODES, OBJECTS, order_of};
use crate::scene::{MARGIN, Scene};
use crate::window::{COLOUR, logic, select};

/// A pixel of a screen, as a colour and the layer that it is from.
#[derive(Clone, Copy)]
struct Seen {
    colour: u16,
    layer: usize,
    /// It is an object with one of the palettes 0 to 3.
    without_math: bool,
}

/// Draws the pixel at `x`, and says whether it has two colours, for high resolution.
/// Otherwise they are the same.
pub fn draw(scene: &Scene<'_>, x: usize, previous: &mut Previous) -> ([u16; 2], bool) {
    let regs = scene.regs;
    if regs.forced_blank() {
        *previous = Previous::default();
        return ([0; 2], false);
    }
    let main = front(scene, x, 0);
    let sub = front(scene, x, 1);
    let inside = in_window(scene, COLOUR, x);
    // Nowhere, outside of the window, in it, or everywhere.
    let in_area = |area: u8| match area & 3 {
        0 => false,
        1 => !inside,
        2 => inside,
        _ => true,
    };
    let black = in_area(regs.cgwsel >> 6);
    let colour = if black { 0 } else { main.colour };
    let math =
        !in_area(regs.cgwsel >> 4) && regs.cgadsub & (1 << main.layer) != 0 && !main.without_math;
    let uses_sub = regs.cgwsel & 2 != 0;
    let with_sub = uses_sub && sub.layer != BACKDROP;
    // Not in black areas, and not where the fixed colour is used because the sub screen
    // has nothing.
    let halved = regs.cgadsub & 0x40 != 0 && !black && (!uses_sub || with_sub);
    let mask = |set: bool| if set { 0xFFFF } else { 0 };
    let made = Previous {
        colour,
        clipped: mask(black),
        math: mask(math),
        with_sub: mask(math && with_sub),
        halved: mask(math && halved),
    };

    let result = |colour: u16, partner: u16, how: &Previous| {
        if how.math == 0 {
            return colour;
        }
        let other = if how.with_sub != 0 { partner } else { regs.fixed_colour };
        let mix = |shift: u32| {
            let (a, b) = (i32::from(colour >> shift & 31), i32::from(other >> shift & 31));
            let sum = if regs.cgadsub & 0x80 != 0 { a - b } else { a + b };
            let sum = if how.halved != 0 { sum >> 1 } else { sum };
            (sum.clamp(0, 31) as u16) << shift
        };
        mix(0) | mix(5) | mix(10)
    };
    let dark = |colour: u16| {
        let level = u16::from(regs.inidisp & 15);
        let factor = if level == 0 { 0 } else { level + 1 };
        let channel = |shift: u32| ((colour >> shift & 31) * factor / 16) << shift;
        channel(0) | channel(5) | channel(10)
    };

    let right = dark(result(colour, sub.colour, &made));
    // The sub pixel is to the left of the main one. What is done to it is what was done to
    // the main pixel before it, and that pixel, before math, is what it is mixed with.
    let sub_colour = if previous.clipped != 0 { 0 } else { sub.colour };
    let left = dark(result(sub_colour, previous.colour, previous));
    *previous = made;
    if regs.hires() { ([left, right], true) } else { ([right; 2], false) }
}

/// Goes from front to back to the first thing that can be seen. The last one is the
/// backdrop, which is CGRAM's first colour on both screens.
fn front(scene: &Scene<'_>, x: usize, screen: usize) -> Seen {
    let regs = scene.regs;
    for entry in order_of(regs.bgmode).text.split(' ') {
        let (kind, priority) = entry.split_at(1);
        let (layer, priority) = match kind {
            "S" => (OBJECTS, priority.parse().expect("a digit")),
            _ => (kind.parse::<usize>().expect("a digit") - 1, u16::from(priority == "H")),
        };
        let bit = 1 << layer;
        if regs.screens[screen] & bit == 0
            || (regs.windowed[screen] & bit != 0 && in_window(scene, layer, x))
        {
            continue;
        }
        let pixel = if layer == OBJECTS {
            let object = scene.objects.pixels[MARGIN + x];
            (object != 0).then_some(Pixel {
                index: object & 0xFF,
                priority: object >> 8,
                direct: None,
            })
        } else if regs.mode() == 7 {
            mode_7(scene, layer, x)
        } else {
            tiled(scene, layer, x, screen)
        };
        if let Some(pixel) = pixel.filter(|pixel| pixel.priority == priority) {
            let colour = pixel.direct.unwrap_or(scene.colours[usize::from(pixel.index)]);
            let without_math = layer == OBJECTS && pixel.index < 192;
            return Seen { colour, layer, without_math };
        }
    }
    Seen { colour: scene.colours[0], layer: BACKDROP, without_math: false }
}

/// A pixel of a layer that is not transparent.
struct Pixel {
    index: u16,
    priority: u16,
    direct: Option<u16>,
}

fn in_window(scene: &Scene<'_>, target: usize, x: usize) -> bool {
    let select = select(scene.regs, target);
    let [left_1, right_1, left_2, right_2] = scene.regs.window_edges.map(usize::from);
    let one = (left_1..=right_1).contains(&x) != (select & 1 != 0);
    let two = (left_2..=right_2).contains(&x) != (select & 4 != 0);
    match (select & 2 != 0, select & 8 != 0) {
        (false, false) => false,
        (true, false) => one,
        (false, true) => two,
        (true, true) => match logic(scene.regs, target) {
            0 => one || two,
            1 => one && two,
            2 => one != two,
            _ => one == two,
        },
    }
}

/// `bbgggrrr` and the tile's three palette bits.
fn direct_colour(index: u16, palette: u16) -> u16 {
    let red = (index & 7) * 4 + (palette & 1) * 2;
    let green = (index >> 3 & 7) * 4 + (palette >> 1 & 1) * 2;
    let blue = (index >> 6) * 8 + (palette >> 2) * 4;
    red + green * 32 + blue * 1024
}

/// A word of a layer's map, at a place in the layer. `x` is in pixels of the 256.
fn map_word(scene: &Scene<'_>, layer: usize, x: usize, y: usize) -> u16 {
    let regs = scene.regs;
    let large = regs.bgmode >> (4 + layer) & 1 != 0;
    // Tiles are always 16 of the 512 pixels wide in modes 5 and 6.
    let width = if large && !regs.hires_mode() { 16 } else { 8 };
    let height = if large { 16 } else { 8 };
    let maps_across = 1 + usize::from(regs.bgsc[layer] & 1);
    let maps_down = 1 + usize::from(regs.bgsc[layer] >> 1 & 1);
    let (column, row) = (x / width, y / height);
    let map = (row / 32 % maps_down) * maps_across + column / 32 % maps_across;
    let base = usize::from(regs.bgsc[layer] >> 2) * 1024;
    scene.vram[(base + map * 1024 + row % 32 * 32 + column % 32) % VRAM_WORDS]
}

fn tiled(scene: &Scene<'_>, layer: usize, x: usize, screen: usize) -> Option<Pixel> {
    let regs = scene.regs;
    let planes = MODES[regs.mode()].words[layer] * 2;
    if planes == 0 {
        return None;
    }
    let mosaic = regs.mosaic >> layer & 1 != 0;
    let size = if mosaic { usize::from(regs.mosaic >> 4) + 1 } else { 1 };
    let x = x / size * size;
    let mut y = usize::from(scene.line);
    if mosaic {
        y -= usize::from(scene.mosaic_row);
    }
    if regs.hires_mode() && regs.interlace() {
        y = y * 2 + if mosaic { 0 } else { usize::from(scene.field) };
    }

    let fine = usize::from(regs.hofs[layer] % 8);
    let mut across = x + usize::from(regs.hofs[layer]);
    let mut down = y + usize::from(regs.vofs[layer]);
    // The columns are those that can be seen, also in part. The first one is not moved.
    let column = (x + fine) / 8;
    if MODES[regs.mode()].offset_per_tile && column > 0 {
        let entry_x = (column - 1) * 8 + usize::from(regs.hofs[2] / 8 * 8);
        let entry_y = usize::from(regs.vofs[2]);
        let first = map_word(scene, 2, entry_x, entry_y);
        let applies = 1 << (13 + layer);
        let (h, v) = if regs.mode() != 4 {
            (first, map_word(scene, 2, entry_x, entry_y + 8))
        } else if first & 0x8000 == 0 {
            (first, 0)
        } else {
            (0, first)
        };
        if h & applies != 0 {
            across = column * 8 + (x + fine) % 8 + usize::from(h % 1024 / 8 * 8);
        }
        if v & applies != 0 {
            down = y + usize::from(v % 1024);
        }
    }

    let word = map_word(scene, layer, across, down);
    let large = regs.bgmode >> (4 + layer) & 1 != 0;
    let (tile_x, width) = if regs.hires_mode() {
        // The even pixels are for the sub screen, and mosaic shows them on both.
        (across % 8 * 2 + usize::from(screen == 0 && !mosaic), 16)
    } else if large {
        (across % 16, 16)
    } else {
        (across % 8, 8)
    };
    let height = if large { 16 } else { 8 };
    let tile_x = if word & 0x4000 != 0 { width - 1 - tile_x } else { tile_x };
    let tile_y = down % height;
    let tile_y = if word & 0x8000 != 0 { height - 1 - tile_y } else { tile_y };
    let tile = (usize::from(word & 0x3FF) + tile_x / 8 + tile_y / 8 * 16) % 1024;
    let address = usize::from(regs.tiles[layer]) * 4096 + tile * planes * 4 + tile_y % 8;
    let index = (0..planes).fold(0, |index, plane| {
        let word = scene.vram[(address + plane / 2 * 8) % VRAM_WORDS];
        index | (word >> (plane % 2 * 8 + 7 - tile_x % 8) & 1) << plane
    });
    if index == 0 {
        return None;
    }
    let palette = word >> 10 & 7;
    let mode_0 = if regs.mode() == 0 { layer as u16 * 32 } else { 0 };
    let first = if planes == 8 { 0 } else { (palette << planes) + mode_0 };
    let direct = (planes == 8 && regs.cgwsel & 1 != 0).then(|| direct_colour(index, palette));
    Some(Pixel { index: first + index, priority: word >> 13 & 1, direct })
}

fn mode_7(scene: &Scene<'_>, layer: usize, x: usize) -> Option<Pixel> {
    let regs = scene.regs;
    if layer == 1 && regs.setini & 0x40 == 0 {
        return None;
    }
    let size = usize::from(regs.mosaic >> 4) + 1;
    let x = if regs.mosaic >> layer & 1 != 0 { x / size * size } else { x };
    // BG1's bit is for the lines of both layers.
    let mosaic_row = if regs.mosaic & 1 != 0 { scene.mosaic_row } else { 0 };
    let y = i64::from(scene.line - mosaic_row);
    let screen_x = if regs.m7sel & 1 != 0 { 255 - x as i64 } else { x as i64 };
    let screen_y = if regs.m7sel & 2 != 0 { 255 - y } else { y };

    let clip = |value: i64| if value < 0 { value | !0x3FF } else { value & 0x3FF };
    let [centre_x, centre_y] = regs.m7_centre.map(i64::from);
    let org_x = clip(i64::from(regs.m7_scroll[0]) - centre_x);
    let org_y = clip(i64::from(regs.m7_scroll[1]) - centre_y);
    let place = |along: i16, across: i16, centre: i64| {
        let (along, across) = (i64::from(along), i64::from(across));
        let cut = |product: i64| product & !63;
        let sum = cut(along * org_x) + cut(across * org_y) + cut(across * screen_y);
        (sum + centre * 256 + along * screen_x) >> 8
    };
    let [a, b, c, d] = regs.matrix;
    let (map_x, map_y) = (place(a, b, centre_x), place(c, d, centre_y));
    let outside = !(0..1024).contains(&map_x) || !(0..1024).contains(&map_y);
    let tile = match (outside, regs.m7sel >> 6) {
        (true, 2) => return None,
        (true, 3) => 0,
        _ => {
            let entry = map_y.rem_euclid(1024) / 8 * 128 + map_x.rem_euclid(1024) / 8;
            usize::from(scene.vram[entry as usize] & 0xFF)
        }
    };
    let in_tile = map_y.rem_euclid(8) * 8 + map_x.rem_euclid(8);
    let texel = scene.vram[tile * 64 + in_tile as usize] >> 8;
    let (index, priority) = if layer == 1 { (texel & 0x7F, texel >> 7) } else { (texel, 0) };
    let direct = (layer == 0 && regs.cgwsel & 1 != 0).then(|| direct_colour(texel, 0));
    (index != 0).then_some(Pixel { index, priority, direct })
}
