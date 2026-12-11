//! True per-scanline HD Mode 7 and `bsnes-hd`-style extended-FOV 16:9 widescreen extra for
//! `snesemu`.
//!
//! Pure Rust, zero external runtime dependencies (reads only `snes-ppu`'s optional `Mode7Line`
//! trace plus read-only VRAM/CGRAM views), `#![forbid(unsafe_code)]`, 100% WASM-compatible, and
//! a strict zero-cost no-op whenever both `hd_mode7` (`Off (1x)`) and `widescreen` (`Off`) are
//! disabled.
#![forbid(unsafe_code)]

use snes_ppu::Mode7Line;

/// UI choices for [`HdScale`].
pub const SCALE_CHOICES: &[&str] = &["Off (1x)", "2x", "4x"];

/// Extra SNES columns rendered on each side in 16:9 Mode 7 widescreen (`56 + 256 + 56 = 368`).
pub const WIDESCREEN_SIDE: usize = 56;

/// Mode 7 outside-of-map modes (`M7SEL` bits 7..6).
const OUTSIDE_REPEAT: u8 = 0;
const OUTSIDE_TRANSPARENT: u8 = 2;
const OUTSIDE_FIRST_TILE: u8 = 3;

/// HD Mode 7 internal resolution multiplier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HdScale {
    /// Disabled (1x stock hardware, zero-cost).
    #[default]
    Off,
    /// 2x internal HD Mode 7 sampling with vertical perspective interpolation.
    X2,
    /// 4x internal HD Mode 7 sampling with vertical perspective interpolation.
    X4,
}

impl HdScale {
    /// Maps a [`SCALE_CHOICES`] menu index (`0..=2`) to an [`HdScale`].
    #[inline]
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::X2,
            2 => Self::X4,
            _ => Self::Off,
        }
    }

    /// Integer scale factor (`1`, `2`, or `4`).
    #[inline]
    #[must_use]
    pub const fn factor(self) -> usize {
        match self {
            Self::Off => 1,
            Self::X2 => 2,
            Self::X4 => 4,
        }
    }

    /// Returns `true` when disabled (`1x`).
    #[inline]
    #[must_use]
    pub const fn is_off(self) -> bool {
        matches!(self, Self::Off)
    }
}

/// True per-scanline HD Mode 7 and extended-FOV 16:9 widescreen renderer.
#[derive(Clone, Debug, Default)]
pub struct HdMode7 {
    scale: HdScale,
    widescreen: bool,
}

impl HdMode7 {
    /// Creates a new renderer with both HD Mode 7 and widescreen disabled.
    #[must_use]
    pub const fn new() -> Self {
        Self { scale: HdScale::Off, widescreen: false }
    }

    /// Updates the HD Mode 7 scale (`0` = Off, `1` = 2x, `2` = 4x).
    pub fn set_scale(&mut self, scale: HdScale) {
        self.scale = scale;
    }

    /// Enables or disables 16:9 extended-FOV Mode 7 widescreen.
    pub fn set_widescreen(&mut self, enabled: bool) {
        self.widescreen = enabled;
    }

    /// Active HD scale.
    #[inline]
    #[must_use]
    pub const fn scale(&self) -> HdScale {
        self.scale
    }

    /// Whether 16:9 extended-FOV widescreen is enabled.
    #[inline]
    #[must_use]
    pub const fn widescreen(&self) -> bool {
        self.widescreen
    }

    /// Returns `true` when either HD Mode 7 or widescreen is active.
    #[inline]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        !self.scale.is_off() || self.widescreen
    }

    /// Returns `Some(16.0 / 9.0)` when widescreen is enabled, or `None` otherwise.
    #[inline]
    #[must_use]
    pub fn preferred_shape(&self) -> Option<f64> {
        self.widescreen.then_some(16.0 / 9.0)
    }

    /// Returns the display aspect ratio: `16:9` when widescreen is enabled, else `stock_square`.
    #[inline]
    #[must_use]
    pub fn aspect_ratio(&self, stock_square: f64) -> f64 {
        if self.widescreen { 16.0 / 9.0 } else { stock_square }
    }

    /// Renders the HD Mode 7 and/or extended-FOV 16:9 widescreen frame into `dst`.
    ///
    /// Returns `None` immediately with zero allocations when both `scale == HdScale::Off` and
    /// `!widescreen`.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        base_rgba: &[u8],
        src_width: usize,
        src_height: usize,
        interlaced: bool,
        trace: Option<&[Mode7Line]>,
        vram: &[u16; 0x8000],
        cgram: &[u16; 256],
        dst: &mut Vec<u8>,
    ) -> Option<(usize, usize)> {
        if !self.is_active() || src_width == 0 || src_height == 0 {
            return None;
        }
        let required = src_width.checked_mul(src_height)?.checked_mul(4)?;
        if base_rgba.len() < required {
            return None;
        }

        let scale = self.scale.factor();
        let side = if self.widescreen { WIDESCREEN_SIDE } else { 0 };
        let hires_x = if src_width >= 512 { 2 } else { 1 };
        let v_div = if interlaced { 2 } else { 1 };
        let snes_lines = (src_height / v_div).max(1);

        let base_w = 256 + side * 2;
        let out_w = base_w * scale;
        let out_h = snes_lines * scale;
        let needed_bytes = out_w.checked_mul(out_h)?.checked_mul(4)?;
        dst.resize(needed_bytes, 0);

        let trace_slice = trace.unwrap_or(&[]);

        for y in 0..snes_lines {
            let src_y = (y * v_div).min(src_height - 1);
            let src_row = &base_rgba[src_y * src_width * 4..(src_y + 1) * src_width * 4];
            let m7 = trace_slice.get(y).filter(|line| line.active);

            match m7 {
                Some(line) => {
                    let next = trace_slice.get(y + 1).filter(|n| n.active);
                    render_mode7_scanline(
                        line,
                        next,
                        src_row,
                        hires_x,
                        scale,
                        side,
                        out_w,
                        vram,
                        cgram,
                        &mut dst[y * scale * out_w * 4..(y + 1) * scale * out_w * 4],
                    );
                }
                None => {
                    render_passthrough_scanline(
                        src_row,
                        hires_x,
                        scale,
                        side,
                        out_w,
                        &mut dst[y * scale * out_w * 4..(y + 1) * scale * out_w * 4],
                    );
                }
            }
        }

        Some((out_w, out_h))
    }
}

/// Copies a non-Mode-7 scanline into the output buffer (centered with clean black pillars when
/// widescreen is enabled, scaled cleanly by `scale`).
fn render_passthrough_scanline(
    src_row: &[u8],
    hires_x: usize,
    scale: usize,
    side: usize,
    out_w: usize,
    out_band: &mut [u8],
) {
    let row_bytes = out_w * 4;
    let first_row = &mut out_band[..row_bytes];
    let left_px = side * scale;
    let right_start_px = (side + 256) * scale;

    // Fill left/right pillars with opaque black when widescreen is enabled.
    if left_px > 0 {
        for px in first_row[..left_px * 4].as_chunks_mut::<4>().0 {
            *px = [0, 0, 0, 0xFF];
        }
        for px in first_row[right_start_px * 4..].as_chunks_mut::<4>().0 {
            *px = [0, 0, 0, 0xFF];
        }
    }

    let center = &mut first_row[left_px * 4..right_start_px * 4];
    if scale == 1 && hires_x == 1 {
        center.copy_from_slice(&src_row[..256 * 4]);
    } else if hires_x == 2 && scale >= 2 {
        // Preserve full 512px horizontal detail on hi-res scanlines when scaling 2x/4x.
        let rep = scale / 2;
        for sx in 0..512 {
            let p = &src_row[sx * 4..sx * 4 + 4];
            let base = sx * rep * 4;
            for k in 0..rep {
                center[base + k * 4..base + k * 4 + 4].copy_from_slice(p);
            }
        }
    } else {
        for sx in 0..256 {
            let src_idx = (sx * hires_x) * 4;
            let p = &src_row[src_idx..src_idx + 4];
            let base = sx * scale * 4;
            for k in 0..scale {
                center[base + k * 4..base + k * 4 + 4].copy_from_slice(p);
            }
        }
    }

    // Duplicate the rendered row into remaining sub-scanlines `1..scale`.
    for sy in 1..scale {
        let (head, tail) = out_band.split_at_mut(sy * row_bytes);
        tail[..row_bytes].copy_from_slice(&head[..row_bytes]);
    }
}

/// Renders one SNES Mode 7 scanline across `scale` sub-scanlines and `(256 + 2 * side) * scale`
/// horizontal pixels using true affine coordinate evaluation and vertical perspective
/// interpolation.
#[allow(clippy::too_many_arguments)]
fn render_mode7_scanline(
    line: &Mode7Line,
    next: Option<&Mode7Line>,
    src_row: &[u8],
    hires_x: usize,
    scale: usize,
    side: usize,
    out_w: usize,
    vram: &[u16; 0x8000],
    cgram: &[u16; 256],
    out_band: &mut [u8],
) {
    let lut = build_line_lut(line, cgram);
    let outside = match line.m7sel >> 6 {
        OUTSIDE_TRANSPARENT => OUTSIDE_TRANSPARENT,
        OUTSIDE_FIRST_TILE => OUTSIDE_FIRST_TILE,
        _ => OUTSIDE_REPEAT,
    };

    let (pos0, step0) = line_origin_and_step(line);
    let mosaic_v = line.mosaic & 1 != 0;
    let mosaic_h_size = if mosaic_v { usize::from(line.mosaic >> 4) + 1 } else { 1 };

    // Determine whether we can interpolate smoothly to `next` (continuous perspective floor).
    let interp_next = if scale > 1 && !mosaic_v {
        next.and_then(|n| {
            if (n.mosaic & 1) != 0 || (n.m7sel & 3) != (line.m7sel & 3) {
                return None;
            }
            let (pos1, step1) = line_origin_and_step(n);
            let da = (step1[0] - step0[0]).abs();
            let dc = (step1[1] - step0[1]).abs();
            let dx = (pos1[0] - pos0[0]).abs();
            let dy = (pos1[1] - pos0[1]).abs();
            // Reject discontinuous jumps (e.g. 2P split-screen seam in Super Mario Kart).
            if da <= 1024 && dc <= 1024 && dx <= (1 << 16) && dy <= (1 << 16) {
                Some((pos1, step1))
            } else {
                None
            }
        })
    } else {
        None
    };

    // Fallback vertical derivative from B/D when `next` is unavailable or discontinuous.
    let flip_y = line.m7sel & 2 != 0;
    let v_step = if mosaic_v {
        [0i64, 0i64]
    } else if flip_y {
        [-i64::from(line.matrix[1]), -i64::from(line.matrix[3])]
    } else {
        [i64::from(line.matrix[1]), i64::from(line.matrix[3])]
    };

    let scale_i64 = scale as i64;
    let side_i64 = side as i64;
    let left_px = side * scale;
    let right_start_px = (side + 256) * scale;
    let row_bytes = out_w * 4;

    for sy in 0..scale {
        let sy_i64 = sy as i64;
        // 16 fractional bits (8 from SNES Mode 7 fixed-point + 8 extra sub-pixel bits).
        let (pos_sub, step_sub) = if let Some((pos1, step1)) = interp_next {
            let px = (pos0[0] << 8) + (((pos1[0] - pos0[0]) << 8) * sy_i64) / scale_i64;
            let py = (pos0[1] << 8) + (((pos1[1] - pos0[1]) << 8) * sy_i64) / scale_i64;
            let sx = (step0[0] << 8) + (((step1[0] - step0[0]) << 8) * sy_i64) / scale_i64;
            let sy_s = (step0[1] << 8) + (((step1[1] - step0[1]) << 8) * sy_i64) / scale_i64;
            ([px, py], [sx, sy_s])
        } else {
            let px = (pos0[0] << 8) + ((v_step[0] << 8) * sy_i64) / scale_i64;
            let py = (pos0[1] << 8) + ((v_step[1] << 8) * sy_i64) / scale_i64;
            ([px, py], [step0[0] << 8, step0[1] << 8])
        };

        let dx = step_sub[0] / scale_i64;
        let dy = step_sub[1] / scale_i64;
        let mut cur_x = pos_sub[0] - side_i64 * step_sub[0];
        let mut cur_y = pos_sub[1] - side_i64 * step_sub[1];

        let out_row = &mut out_band[sy * row_bytes..(sy + 1) * row_bytes];
        let out_pixels = out_row.as_chunks_mut::<4>().0;

        // 1. Left extended widescreen wing (`ox = 0..left_px`).
        if left_px > 0 {
            sample_span(
                vram,
                &lut,
                outside,
                &mut cur_x,
                &mut cur_y,
                dx,
                dy,
                &mut out_pixels[..left_px],
            );
        }

        // 2. Center 256 SNES columns (`ox = left_px..right_start_px`).
        if scale == 1 && hires_x == 1 {
            // At 1x widescreen (HD Mode 7 Off), keep the exact hardware-rendered center 256px
            // so complex color math / windows / EXTBG remain bit-exact while the wings extend.
            out_pixels[left_px..right_start_px].copy_from_slice(&src_row.as_chunks::<4>().0[..256]);
            cur_x += step_sub[0] * 256;
            cur_y += step_sub[1] * 256;
        } else if mosaic_h_size > 1 {
            // Preserve intentional horizontal mosaic effect in the center.
            for sx in 0..256 {
                let p = src_px(src_row, sx * hires_x);
                let base = left_px + sx * scale;
                out_pixels[base..base + scale].fill(p);
            }
            cur_x += step_sub[0] * 256;
            cur_y += step_sub[1] * 256;
        } else {
            let center = &mut out_pixels[left_px..right_start_px];
            for sx in 0..256 {
                let base = sx * scale;
                if line.bg1_visible(sx) {
                    sample_span(
                        vram,
                        &lut,
                        outside,
                        &mut cur_x,
                        &mut cur_y,
                        dx,
                        dy,
                        &mut center[base..base + scale],
                    );
                } else {
                    // Sprite or EXTBG foreground pixel covers Mode 7 here: draw crisp base pixel.
                    let p = src_px(src_row, sx * hires_x);
                    center[base..base + scale].fill(p);
                    cur_x += dx * scale_i64;
                    cur_y += dy * scale_i64;
                }
            }
        }

        // 3. Right extended widescreen wing (`ox = right_start_px..out_w`).
        if left_px > 0 {
            sample_span(
                vram,
                &lut,
                outside,
                &mut cur_x,
                &mut cur_y,
                dx,
                dy,
                &mut out_pixels[right_start_px..],
            );
        }
    }
}

#[inline(always)]
fn src_px(src_row: &[u8], x: usize) -> [u8; 4] {
    let off = x * 4;
    [src_row[off], src_row[off + 1], src_row[off + 2], src_row[off + 3]]
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn sample_span(
    vram: &[u16; 0x8000],
    lut: &[[u8; 4]; 256],
    outside: u8,
    cur_x: &mut i64,
    cur_y: &mut i64,
    dx: i64,
    dy: i64,
    target: &mut [[u8; 4]],
) {
    match outside {
        OUTSIDE_TRANSPARENT => {
            sample_span_inner::<OUTSIDE_TRANSPARENT>(vram, lut, cur_x, cur_y, dx, dy, target);
        }
        OUTSIDE_FIRST_TILE => {
            sample_span_inner::<OUTSIDE_FIRST_TILE>(vram, lut, cur_x, cur_y, dx, dy, target);
        }
        _ => {
            sample_span_inner::<OUTSIDE_REPEAT>(vram, lut, cur_x, cur_y, dx, dy, target);
        }
    }
}

#[inline(always)]
fn sample_span_inner<const OUTSIDE: u8>(
    vram: &[u16; 0x8000],
    lut: &[[u8; 4]; 256],
    cur_x: &mut i64,
    cur_y: &mut i64,
    dx: i64,
    dy: i64,
    target: &mut [[u8; 4]],
) {
    let mut x = *cur_x;
    let mut y = *cur_y;
    for out in target {
        let col = (x >> 16) as i32 as u32;
        let row = (y >> 16) as i32 as u32;
        let pixel = (((row & 7) << 3) | (col & 7)) as usize;
        let inside = (col | row) < 1024;
        let texel = if inside || OUTSIDE == OUTSIDE_REPEAT {
            let place = ((((row >> 3) & 127) << 7) | ((col >> 3) & 127)) as usize;
            let tile = usize::from(vram[place] & 0xFF);
            (vram[tile * 64 + pixel] >> 8) as u8
        } else if OUTSIDE == OUTSIDE_FIRST_TILE {
            (vram[pixel] >> 8) as u8
        } else {
            0
        };
        *out = lut[usize::from(texel)];
        x += dx;
        y += dy;
    }
    *cur_x = x;
    *cur_y = y;
}

/// Computes the SNES Mode 7 starting coordinate at column 0 and per-column step (8 fractional bits).
fn line_origin_and_step(line: &Mode7Line) -> ([i64; 2], [i64; 2]) {
    let [a, b, c, d] = line.matrix.map(i32::from);
    let [ox, oy] = [0, 1].map(|axis| {
        let dist = i32::from(line.m7_scroll[axis]) - i32::from(line.m7_centre[axis]);
        if dist < 0 { dist | !0x3FF } else { dist & 0x3FF }
    });
    let y_src = if line.mosaic & 1 != 0 { line.line - line.mosaic_row } else { line.line };
    let sy =
        if line.m7sel & 2 != 0 { (usize::from(y_src) ^ 0xFF) as i32 } else { i32::from(y_src) };

    let row = |by_x: i32, by_y: i32, centre: i16| {
        ((by_x * ox) & !63) + ((by_y * oy) & !63) + ((by_y * sy) & !63) + (i32::from(centre) << 8)
    };
    let rx = row(a, b, line.m7_centre[0]);
    let ry = row(c, d, line.m7_centre[1]);
    let flip_x = line.m7sel & 1 != 0;
    let col0 = if flip_x { 255 } else { 0 };
    let x0 = i64::from(rx) + i64::from(a) * i64::from(col0);
    let y0 = i64::from(ry) + i64::from(c) * i64::from(col0);
    let step = if flip_x { [-i64::from(a), -i64::from(c)] } else { [i64::from(a), i64::from(c)] };
    ([x0, y0], step)
}

/// Precomputes the 256-entry RGBA8 lookup table for one Mode 7 scanline, baking in direct color,
/// fixed-color math, and INIDISP master brightness so the inner loop has zero color math.
fn build_line_lut(line: &Mode7Line, cgram: &[u16; 256]) -> [[u8; 4]; 256] {
    let mut lut = [[0u8; 4]; 256];
    let level = line.brightness & 0x0F;
    let factor = if level == 0 { 0u16 } else { u16::from(level) + 1 };

    let math_allowed = (line.cgwsel & 0x30) != 0x30 && (line.cgwsel & 2) == 0;
    let bg1_math = math_allowed && (line.cgadsub & 0x01) != 0;
    let backdrop_math = math_allowed && (line.cgadsub & 0x20) != 0;
    let subtract = (line.cgadsub & 0x80) != 0;
    let halve = (line.cgadsub & 0x40) != 0;

    for (idx, out) in lut.iter_mut().enumerate() {
        let mut rgb15 = if idx == 0 {
            line.backdrop
        } else if line.direct_colour {
            let p = idx as u16;
            let r = (p & 7) << 2;
            let g = ((p >> 3) & 7) << 2;
            let b = ((p >> 6) & 3) << 3;
            r | (g << 5) | (b << 10)
        } else {
            cgram[idx]
        };

        let do_math = if idx == 0 { backdrop_math } else { bg1_math };
        if do_math {
            rgb15 = blend_fixed(rgb15, line.fixed_colour, subtract, halve);
        }
        if factor < 16 {
            let r = ((rgb15 & 31) * factor) >> 4;
            let g = (((rgb15 >> 5) & 31) * factor) >> 4;
            let b = (((rgb15 >> 10) & 31) * factor) >> 4;
            rgb15 = r | (g << 5) | (b << 10);
        }
        *out = rgba_of(rgb15);
    }
    lut
}

#[inline(always)]
fn blend_fixed(a: u16, b: u16, subtract: bool, halve: bool) -> u16 {
    let ar = (a & 31) as i32;
    let ag = ((a >> 5) & 31) as i32;
    let ab = ((a >> 10) & 31) as i32;
    let br = (b & 31) as i32;
    let bg = ((b >> 5) & 31) as i32;
    let bb = ((b >> 10) & 31) as i32;

    let mix = |c1: i32, c2: i32| -> u16 {
        let v = if subtract { (c1 - c2).max(0) } else { c1 + c2 };
        let v = if halve { v >> 1 } else { v };
        v.clamp(0, 31) as u16
    };
    mix(ar, br) | (mix(ag, bg) << 5) | (mix(ab, bb) << 10)
}

#[inline(always)]
fn rgba_of(colour: u16) -> [u8; 4] {
    let colour = u32::from(colour);
    let apart = colour & 0x1F | (colour & 0x3E0) << 3 | (colour & 0x7C00) << 6;
    (apart << 3 | apart >> 2 & 0x07_0707 | 0xFF00_0000).to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_mode_is_zero_cost_noop() {
        let hd = HdMode7::new();
        let src = vec![0u8; 256 * 224 * 4];
        let vram = [0u16; 0x8000];
        let cgram = [0u16; 256];
        let mut dst = Vec::new();
        assert!(!hd.is_active());
        assert!(!hd.widescreen());
        assert_eq!(hd.preferred_shape(), None);
        assert_eq!(hd.render(&src, 256, 224, false, None, &vram, &cgram, &mut dst), None);
        assert_eq!(dst.capacity(), 0);
        assert!((hd.aspect_ratio(4.0 / 3.0) - 4.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn hd_mode7_samples_subpixel_vram_and_widescreen_extends_sides() {
        // Put tile 1 across the Mode 7 tilemap, with color 1 at (x < 4) and color 2 at (x >= 4).
        let mut vram = [0u16; 0x8000];
        vram[..128 * 128].fill(1); // tile 1 in low byte
        for row in 0..8 {
            for col in 0..8 {
                let texel: u16 = if col < 4 { 1 } else { 2 };
                vram[64 + row * 8 + col] |= texel << 8;
            }
        }
        let mut cgram = [0u16; 256];
        cgram[1] = 0x001F; // pure red
        cgram[2] = 0x7C00; // pure blue

        let mut trace = vec![Mode7Line::default(); 4];
        for (i, line) in trace.iter_mut().enumerate() {
            line.active = true;
            line.line = (i + 1) as u16;
            line.brightness = 15;
            // 1:1 identity matrix (256 = 1.0 in 8.8 fixed point), zoomed in 2x (a = 128 -> 0.5 texel/px).
            line.matrix = [128, 0, 0, 256];
            line.bg1_mask = [u64::MAX; 4];
        }

        let src = vec![0x80u8; 256 * 4 * 4];
        let mut dst = Vec::new();

        // 1. Widescreen 1x: widens to 368x4 and renders real Mode 7 pixels in the left/right wings!
        let mut hd = HdMode7::new();
        hd.set_widescreen(true);
        assert_eq!(hd.preferred_shape(), Some(16.0 / 9.0));
        let size = hd
            .render(&src, 256, 4, false, Some(&trace), &vram, &cgram, &mut dst)
            .expect("widescreen renders");
        assert_eq!(size, (256 + WIDESCREEN_SIDE * 2, 4));
        // Left wing pixel at ox=0 must be a real Mode 7 color (red or blue), NOT black pillar!
        assert!(dst[0] == 255 || dst[2] == 255, "left wing should render Mode 7: {:?}", &dst[..4]);

        // 2. HD Mode 7 2x + Widescreen: 736x8, samples Mode 7 at half-pixel resolution in center too.
        hd.set_scale(HdScale::X2);
        let size = hd
            .render(&src, 256, 4, false, Some(&trace), &vram, &cgram, &mut dst)
            .expect("2x widescreen renders");
        assert_eq!(size, ((256 + WIDESCREEN_SIDE * 2) * 2, 8));
        let center_start = WIDESCREEN_SIDE * 2 * 4;
        // Center col 0 (map_x = 0) should be pure red from VRAM tile 1, not the gray src_row!
        assert_eq!(&dst[center_start..center_start + 4], &[255, 0, 0, 255]);
    }
}
