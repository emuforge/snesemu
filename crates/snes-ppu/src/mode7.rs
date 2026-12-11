//! Mode 7: one map of 1024x1024 pixels, turned and scaled by a matrix.
//!
//! Rules: fullsnes, "SNES PPU Rotation/Scaling", and Super Famicom Development Wiki,
//! "Registers" ($211A to $2120) and "Backgrounds". Both have the same formula for the
//! bits that the hardware leaves out.

use crate::beam::{Beam, FIRST_PIXEL_DOT, WIDTH};
use crate::memory::VramWords;
use crate::registers::Registers;
use crate::scene::{MARGIN, Pixels, Scene, Shared};

/// Per-scanline Mode 7 register and occlusion snapshot captured on demand for optional
/// HD Mode 7 and widescreen extras. Never populated when capture is disabled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mode7Line {
    /// Whether Mode 7 BG1 is active on this scanline (not forced blank, mode 7, BG1 on main).
    pub active: bool,
    /// 1-based SNES scanline number (`1..=239`).
    pub line: u16,
    /// Active vertical mosaic row offset.
    pub mosaic_row: u16,
    /// Raw `MOSAIC` (`$2106`) register.
    pub mosaic: u8,
    /// Raw `M7SEL` (`$211A`) register.
    pub m7sel: u8,
    /// Whether EXTBG (`SETINI` bit 6) is enabled on this scanline.
    pub extbg: bool,
    /// Whether direct color mode is enabled on BG1.
    pub direct_colour: bool,
    /// `INIDISP` master brightness (`0..=15`).
    pub brightness: u8,
    /// `M7A`, `M7B`, `M7C`, `M7D` affine matrix registers.
    pub matrix: [i16; 4],
    /// `M7HOFS`, `M7VOFS` scroll registers.
    pub m7_scroll: [i16; 2],
    /// `M7X`, `M7Y` center registers.
    pub m7_centre: [i16; 2],
    /// `CGWSEL` (`$2130`) color math control register.
    pub cgwsel: u8,
    /// `CGADSUB` (`$2131`) color math enable register.
    pub cgadsub: u8,
    /// Fixed color (`COLDATA`, 15-bit RGB555).
    pub fixed_colour: u16,
    /// Scanline backdrop color (`CGRAM[0]`, 15-bit RGB555).
    pub backdrop: u16,
    /// 256-bit mask of columns where Mode 7 BG1 (or backdrop behind transparent Mode 7) was
    /// NOT occluded by a foreground sprite or EXTBG pixel.
    pub bg1_mask: [u64; 4],
}

impl Mode7Line {
    /// Returns `true` if SNES column `x` (`0..256`) was visible Mode 7 BG1 or backdrop.
    #[inline]
    #[must_use]
    pub const fn bg1_visible(&self, x: usize) -> bool {
        if x >= 256 {
            return false;
        }
        (self.bg1_mask[x >> 6] >> (x & 63)) & 1 != 0
    }
}

/// The scroll minus the centre, with 10 bits and a sign. The bits between them are lost.
fn origin(regs: &Registers) -> [i32; 2] {
    [0, 1].map(|axis| {
        let distance = i32::from(regs.m7_scroll[axis]) - i32::from(regs.m7_centre[axis]);
        if distance < 0 { distance | !0x3FF } else { distance & 0x3FF }
    })
}

/// A coordinate of the screen, flipped if `flip` is set. The flips are bits 0 and 1 of
/// M7SEL.
fn flipped(coordinate: usize, flip: bool) -> i32 {
    (if flip { coordinate ^ 0xFF } else { coordinate }) as i32
}

/// The line of the screen that is drawn. BG1's mosaic bit does this for both layers.
fn screen_line(regs: &Registers, line: u16, mosaic_row: u16) -> i32 {
    let line = if regs.mosaic & 1 != 0 { line - mosaic_row } else { line };
    flipped(usize::from(line), regs.m7sel & 2 != 0)
}

/// Draws the pixels `from..to` of BG1, and of BG2 if EXTBG gives it.
///
/// With EXTBG, a pixel's bit 7 is its priority on BG2. BG2's vertical mosaic comes from
/// BG1's bit, and the horizontal one from its own.
pub fn draw(
    scene: &Scene<'_>,
    shared: &Shared,
    from: usize,
    to: usize,
    bg1: &mut Pixels,
    bg2: Option<&mut Pixels>,
) {
    let regs = scene.regs;
    let sizes = [0, 1].map(|layer| regs.mosaic_size(layer).unwrap_or(1));
    let base = shared.backgrounds[0][0];
    if sizes[0] == 1 && bg2.is_none() {
        draw_bg1_direct(scene, from, base, &mut bg1[MARGIN + from..MARGIN + to]);
        return;
    }
    let start = (from - from % sizes[0]).min(from - from % sizes[1]);
    let mut texels = [0; WIDTH];
    read_line(scene, start, &mut texels[start..to]);

    let colour_of = |texel: u8| if texel == 0 { 0 } else { base | u16::from(texel) };
    let target = &mut bg1[MARGIN + from..MARGIN + to];
    if sizes[0] == 1 {
        for (pixel, &texel) in target.iter_mut().zip(&texels[from..to]) {
            *pixel = colour_of(texel);
        }
    } else {
        for (pixel, x) in target.iter_mut().zip(from..to) {
            *pixel = colour_of(texels[x - x % sizes[0]]);
        }
    }

    if let Some(bg2) = bg2 {
        let bases = shared.backgrounds[1];
        for (pixel, x) in bg2[MARGIN + from..MARGIN + to].iter_mut().zip(from..to) {
            let texel = texels[x - x % sizes[1]];
            let colour = u16::from(texel & 0x7F);
            *pixel = if colour == 0 { 0 } else { bases[usize::from(texel >> 7)] | colour };
        }
    }
}

/// What is shown outside of the map: the map again.
const REPEAT: u8 = 0;
/// What is shown outside of the map: nothing.
const TRANSPARENT: u8 = 2;
/// What is shown outside of the map: the first tile.
const FIRST_TILE: u8 = 3;

/// Computes starting coordinates and per-pixel step for `start`.
fn line_setup(scene: &Scene<'_>, start: usize) -> ([i32; 2], [i32; 2]) {
    let regs = scene.regs;
    let [a, b, c, d] = regs.matrix.map(i32::from);
    let [origin_x, origin_y] = origin(regs);
    let line = screen_line(regs, scene.line, scene.mosaic_row);
    let flip = regs.m7sel & 1 != 0;

    // These have 8 bits of fraction. The lowest 6 bits of these products are lost, and
    // those of the products with the column are not.
    let row = |by_x: i32, by_y: i32, centre: i16| {
        ((by_x * origin_x) & !63)
            + ((by_y * origin_y) & !63)
            + ((by_y * line) & !63)
            + (i32::from(centre) << 8)
    };
    let column = flipped(start, flip);
    let x = row(a, b, regs.m7_centre[0]) + a * column;
    let y = row(c, d, regs.m7_centre[1]) + c * column;
    let step = if flip { [-a, -c] } else { [a, c] };
    ([x, y], step)
}

/// Writes BG1 pixels directly when there is no horizontal mosaic or EXTBG.
fn draw_bg1_direct(scene: &Scene<'_>, start: usize, base: u16, target: &mut [u16]) {
    let (pos, step) = line_setup(scene, start);
    match scene.regs.m7sel >> 6 {
        TRANSPARENT => walk_bg1::<TRANSPARENT>(scene.vram, pos, step, base, target),
        FIRST_TILE => walk_bg1::<FIRST_TILE>(scene.vram, pos, step, base, target),
        _ => walk_bg1::<REPEAT>(scene.vram, pos, step, base, target),
    }
}

fn walk_bg1<const OUTSIDE: u8>(
    vram: &VramWords,
    [mut x, mut y]: [i32; 2],
    step: [i32; 2],
    base: u16,
    target: &mut [u16],
) {
    let texel_of = |tile: usize, pixel: usize| (vram[tile * 64 + pixel] >> 8) as u8;
    for out in target {
        let (column, row) = ((x >> 8).cast_unsigned(), (y >> 8).cast_unsigned());
        let pixel = (((row & 7) << 3) | (column & 7)) as usize;
        let inside = (column | row) < 1024;
        let texel = if inside || OUTSIDE == REPEAT {
            let place = ((((row >> 3) & 127) << 7) | ((column >> 3) & 127)) as usize;
            texel_of(usize::from(vram[place] & 0xFF), pixel)
        } else if OUTSIDE == FIRST_TILE {
            texel_of(0, pixel)
        } else {
            0
        };
        *out = if texel == 0 { 0 } else { base | u16::from(texel) };
        x += step[0];
        y += step[1];
    }
}

/// Reads the texels of a line from `start` on.
fn read_line(scene: &Scene<'_>, start: usize, texels: &mut [u8]) {
    let (pos, step) = line_setup(scene, start);
    match scene.regs.m7sel >> 6 {
        TRANSPARENT => walk::<TRANSPARENT>(scene.vram, pos, step, texels),
        FIRST_TILE => walk::<FIRST_TILE>(scene.vram, pos, step, texels),
        _ => walk::<REPEAT>(scene.vram, pos, step, texels),
    }
}

/// Follows a line through the map.
fn walk<const OUTSIDE: u8>(
    vram: &VramWords,
    [mut x, mut y]: [i32; 2],
    step: [i32; 2],
    texels: &mut [u8],
) {
    // A word has an entry of the map in its low byte, and a pixel of a tile in its high
    // byte.
    let texel_of = |tile: usize, pixel: usize| (vram[tile * 64 + pixel] >> 8) as u8;
    for texel in texels {
        let (column, row) = ((x >> 8).cast_unsigned(), (y >> 8).cast_unsigned());
        let pixel = (((row & 7) << 3) | (column & 7)) as usize;
        let inside = (column | row) < 1024;
        *texel = if inside || OUTSIDE == REPEAT {
            let place = ((((row >> 3) & 127) << 7) | ((column >> 3) & 127)) as usize;
            texel_of(usize::from(vram[place] & 0xFF), pixel)
        } else if OUTSIDE == FIRST_TILE {
            texel_of(0, pixel)
        } else {
            0
        };
        x += step[0];
        y += step[1];
    }
}

/// What the multiplier has for MPY while mode 7 draws, as 24 bits.
///
/// fullsnes, "SNES PPU Rotation/Scaling" ("M7A/M7B Port Notes") lists the product of each
/// half dot, from column -3 to 336.5. That column 0 is the dot of the first pixel is a
/// guess. The 340 dots then end just where they begin.
pub fn multiplier(regs: &Registers, beam: Beam, short_line: bool, mosaic_row: u16) -> u32 {
    let [a, b, c, d] = regs.matrix.map(i32::from);
    let [origin_x, origin_y] = origin(regs);
    let line = screen_line(regs, beam.line, mosaic_row);

    let half_dots = i32::from(beam.half_dot(short_line));
    let mut half_column = half_dots - i32::from(FIRST_PIXEL_DOT) * 2;
    if half_column < -6 {
        half_column += 680;
    }
    let product = match half_column {
        -6 => a * origin_x,
        -5 => d * origin_y,
        -4 => b * origin_y,
        -3 => c * origin_x,
        -2 => b * line,
        -1 => d * line,
        _ => {
            let column = (half_column / 2) as usize & 0xFF;
            (if half_column & 1 == 0 { a } else { c }) * flipped(column, regs.m7sel & 1 != 0)
        }
    };
    (product >> 3).cast_unsigned() & 0xFF_FFFF
}
