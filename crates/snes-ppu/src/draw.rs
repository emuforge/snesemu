//! Draws a piece of a line, which is mostly all of it: puts its layers together, and makes
//! colours of them.
//!
//! Everything here goes over plain arrays, and mostly without branches, so that the
//! compiler can vectorize it. [`exact`](crate::exact) has the same rules dot by dot, with
//! where they are from. Tests compare both.

use std::ops::Range;

use forge_state::state_struct;

use crate::background::{self, Layer};
use crate::beam::WIDTH;
use crate::colour::{self, FixedMath, Palette, choose};
use crate::mode7;
use crate::objects::ObjectLine;
use crate::priority::{MODES, OBJECTS};
use crate::registers::Registers;
use crate::scene::{DEPTH, EMPTY, MARGIN, MATH, Pixels, Scene, Shared};
use crate::strip::Strips;
use crate::unchanged::{MODE_7_PAGES, Pages};
use crate::window::{self, Mask, Windows};

/// How the main pixel to the left was made, which high resolution needs. The masks have
/// all bits or none. The first pixel of a line has the default: nothing is done to its
/// sub pixel (a guess. Super Famicom Development Wiki, "Rendering the Screen" says that
/// it is not known).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Previous {
    /// Its colour before math.
    pub colour: u16,
    /// A mask: it was made black.
    pub clipped: u16,
    /// A mask: it had math.
    pub math: u16,
    /// A mask: the math was with the sub screen, and not with the fixed colour. Only set
    /// with `math`.
    pub with_sub: u16,
    /// A mask: the result was halved. Only set with `math`.
    pub halved: u16,
}
state_struct!(Previous { colour, clipped, math, with_sub, halved });

impl Previous {
    /// Whether it can be like this: it was loaded.
    pub fn is_sane(&self) -> bool {
        let Previous { colour, clipped, math, with_sub, halved } = *self;
        colour < 0x8000
            && [clipped, math, with_sub, halved].iter().all(|mask| [0, !0].contains(mask))
    }
}

/// What is kept from one piece to the next, so that it is not made again. It is found
/// from the state, and is not part of it.
#[derive(Clone, Debug)]
pub struct Kept {
    windows: Windows,
    palette: Palette,
    strips: Strips,
}

impl Kept {
    /// With nothing.
    pub fn new() -> Self {
        Kept { windows: Windows::new(), palette: Palette::new(), strips: Strips::new() }
    }

    /// Has to be called after any change of VRAM, and before something is drawn. The rest
    /// remembers what it was made from.
    pub fn vram_changed(&mut self) {
        self.strips.vram_changed();
    }

    /// Has to be called after any change of CGRAM, and before something is drawn.
    pub fn colours_changed(&mut self) {
        self.palette.mark_dirty();
    }
}

/// Whether there are two colours for each pixel.
pub fn is_hires(regs: &Registers) -> bool {
    regs.hires() && !regs.forced_blank()
}

/// Whether colour math can do anything in this line.
pub fn has_math(regs: &Registers) -> bool {
    regs.cgadsub & 0x3F != 0 && regs.cgwsel & 0x30 != 0x30
}

/// Draws the pixels `range`, which is not empty, directly into `target` (`range.len()` entries
/// for low-res, or `2 * range.len()` for high-res). Returns the VRAM pages used.
pub fn draw_into(
    scene: &Scene<'_>,
    range: Range<usize>,
    previous: &mut Previous,
    kept: &mut Kept,
    target: &mut [u16],
    trace: Option<&mut mode7::Mode7Line>,
) -> Pages {
    let regs = scene.regs;
    if regs.forced_blank() {
        if let Some(slot) = trace
            && range.start == 0
        {
            slot.active = false;
        }
        target.fill(0);
        *previous = Previous::default();
        return 0;
    }
    let hires = is_hires(regs);
    let math = has_math(regs);
    let sub_needed = hires || (math && regs.cgwsel & 2 != 0);
    let shared = Shared::new(regs, math);
    let mut main = [shared.backdrop; MARGIN + WIDTH + MARGIN];
    let mut sub_buf = EMPTY;
    let pages = if sub_needed {
        screens(scene, &shared, range.clone(), &mut main, Some(&mut sub_buf), kept)
    } else {
        screens(scene, &shared, range.clone(), &mut main, None, kept)
    };
    if let Some(slot) = trace {
        if range.start == 0 {
            if regs.mode() == 7 && (regs.screens[0] & 1) != 0 {
                *slot = mode7::Mode7Line {
                    active: true,
                    line: scene.line,
                    mosaic_row: scene.mosaic_row,
                    mosaic: regs.mosaic,
                    m7sel: regs.m7sel,
                    extbg: regs.extbg(),
                    direct_colour: regs.direct_colour(),
                    brightness: regs.inidisp & 0x0F,
                    matrix: regs.matrix,
                    m7_scroll: regs.m7_scroll,
                    m7_centre: regs.m7_centre,
                    cgwsel: regs.cgwsel,
                    cgadsub: regs.cgadsub,
                    fixed_colour: regs.fixed_colour,
                    backdrop: scene.colours[0],
                    bg1_mask: [0; 4],
                };
            } else {
                slot.active = false;
            }
        }
        if slot.active {
            let bg1_depth = shared.backgrounds[0][0] & 0xF000;
            for x in range.clone() {
                let depth = main[MARGIN + x] & 0xF000;
                if depth == 0 || depth == bg1_depth {
                    slot.bg1_mask[x >> 6] |= 1u64 << (x & 63);
                }
            }
        }
    }

    let level = regs.inidisp & 0x0F;
    let clips = regs.cgwsel & 0xC0 != 0;
    if !math && !clips && !hires {
        let pixels = &main[MARGIN + range.start..MARGIN + range.end];
        let last = pixels[pixels.len() - 1];
        *previous = Previous { colour: colour_of(scene, last), ..Previous::default() };
        if regs.direct_colour() {
            look_up(scene, pixels, target);
            colour::darken(&mut target[..range.len()], level);
        } else {
            let palette = kept.palette.get_tracked(scene.colours, level);
            for (colour, &pixel) in target.iter_mut().zip(pixels) {
                *colour = palette[usize::from(pixel as u8)];
            }
        }
    } else if !clips
        && regs.cgwsel & 2 == 0
        && !hires
        && !regs.direct_colour()
        && range.end == WIDTH
    {
        // This is the end of the line, so how the last pixel was made does not matter.
        *previous = Previous::default();
        let pixels = &mut main[MARGIN + range.start..MARGIN + range.end];
        hide_math(regs, pixels, range, &mut kept.windows);
        let math = FixedMath {
            colour: regs.fixed_colour,
            subtract: regs.cgadsub & 0x80 != 0,
            halve: regs.cgadsub & 0x40 != 0,
        };
        let palette = kept.palette.get_with_math_tracked(scene.colours, level, math);
        for (colour, &pixel) in target.iter_mut().zip(&*pixels) {
            // Those with math come after the 256 without it.
            let entry = (pixel & 0xFF) | ((pixel & MATH) / (MATH / 256));
            *colour = palette[usize::from(entry)];
        }
    } else if !hires {
        *previous = mix_lores(scene, &main, &sub_buf, range.clone(), &mut kept.windows, target);
        colour::darken(&mut target[..range.len()], level);
    } else {
        let mixer = Mixer::new(scene, &main, &sub_buf, range.clone(), *previous, &mut kept.windows);
        match regs.cgadsub & 0x80 != 0 {
            false => mixer.mix::<true, false>(target),
            true => mixer.mix::<true, true>(target),
        }
        *previous = mixer.last();
        let len = range.len() << 1;
        colour::darken(&mut target[..len], level);
    }
    pages
}

/// Takes [`MATH`] away from pixels where the colour window prevents math. It does not
/// prevent it everywhere by itself, as there would be no math then.
fn hide_math(regs: &Registers, pixels: &mut [u16], range: Range<usize>, windows: &mut Windows) {
    let (outside, inside) = (regs.cgwsel & 0x10 != 0, regs.cgwsel & 0x20 != 0);
    if outside == inside {
        return;
    }
    windows.prepare(regs, window::COLOUR);
    let window = windows.get(window::COLOUR);
    if (inside && window.nowhere) || (outside && window.everywhere) {
        return;
    }
    let outside = mask_if(outside);
    for (pixel, &window) in pixels.iter_mut().zip(&window.mask[range]) {
        *pixel &= !(MATH & (window ^ outside));
    }
}

/// How much of a layer a screen shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    None,
    /// What its window leaves.
    Part,
    All,
}

/// Finds out how much of a layer the main and the sub screen show, and prepares its
/// window if it is needed.
fn shown(regs: &Registers, layer: usize, sub_needed: bool, windows: &mut Windows) -> [Shown; 2] {
    let bit = 1 << layer;
    [(0, true), (1, sub_needed)].map(|(screen, needed)| {
        if !needed || regs.screens[screen] & bit == 0 {
            return Shown::None;
        }
        if regs.windowed[screen] & bit == 0 {
            return Shown::All;
        }
        windows.prepare(regs, layer);
        match windows.get(layer) {
            window if window.everywhere => Shown::None,
            window if window.nowhere => Shown::All,
            _ => Shown::Part,
        }
    })
}

/// Makes the main screen and, if `sub` is `Some`, the sub screen. Layers that are off, or
/// hidden in all of the line, are not drawn. Also gives what was used of VRAM.
fn screens(
    scene: &Scene<'_>,
    shared: &Shared,
    range: Range<usize>,
    main_screen: &mut Pixels,
    mut sub_screen: Option<&mut Pixels>,
    Kept { windows, strips, .. }: &mut Kept,
) -> Pages {
    let regs = scene.regs;
    let sub_needed = sub_screen.is_some();
    let mut pages = 0;
    let add = |main_screen: &mut Pixels,
               sub_screen: &mut Option<&mut Pixels>,
               shown: [Shown; 2],
               mask: &Mask,
               main: &Pixels,
               sub: &Pixels| {
        match shown[0] {
            Shown::None => {}
            Shown::Part => overlay(main_screen, main, Some(mask), range.clone()),
            Shown::All => overlay(main_screen, main, None, range.clone()),
        }
        if let Some(screen) = sub_screen.as_deref_mut() {
            match shown[1] {
                Shown::None => {}
                Shown::Part => overlay(screen, sub, Some(mask), range.clone()),
                Shown::All => overlay(screen, sub, None, range.clone()),
            }
        }
    };
    const NOWHERE: [Shown; 2] = [Shown::None; 2];

    if regs.mode() == 7 {
        let first = shown(regs, 0, sub_needed, windows);
        let second = if regs.extbg() { shown(regs, 1, sub_needed, windows) } else { NOWHERE };
        if first != NOWHERE || second != NOWHERE {
            pages = MODE_7_PAGES;
            let (mut bg1, mut bg2) = (EMPTY, EMPTY);
            let target = (second != NOWHERE).then_some(&mut bg2);
            mode7::draw(scene, shared, range.start, range.end, &mut bg1, target);
            add(main_screen, &mut sub_screen, first, &windows.get(0).mask, &bg1, &bg1);
            add(main_screen, &mut sub_screen, second, &windows.get(1).mask, &bg2, &bg2);
        }
    } else {
        for (layer, &words) in MODES[regs.mode()].words.iter().enumerate() {
            if words == 0 {
                continue;
            }
            let shown = shown(regs, layer, sub_needed, windows);
            // Often only one screen has the layer, without a window.
            let only = match shown {
                _ if !background::can_be_added(regs, layer) => None,
                [Shown::All, Shown::None] => Some(0),
                [Shown::None, Shown::All] => Some(1),
                _ => None,
            };
            if let Some(screen) = only {
                let target = if screen == 0 {
                    &mut *main_screen
                } else {
                    sub_screen.as_deref_mut().expect("sub screen needed")
                };
                background::add(scene, shared, layer, range.clone(), strips, target);
                pages |= background::pages(regs, layer, strips);
            } else if shown != NOWHERE {
                let mut pixels = Layer::EMPTY;
                background::draw(scene, shared, layer, range.clone(), strips, &mut pixels);
                pages |= background::pages(regs, layer, strips);
                let sub = if regs.hires_mode() { &pixels.sub } else { &pixels.main };
                add(
                    main_screen,
                    &mut sub_screen,
                    shown,
                    &windows.get(layer).mask,
                    &pixels.main,
                    sub,
                );
            }
        }
    }

    if scene.objects.any {
        let shown = shown(regs, OBJECTS, sub_needed, windows);
        if shown != NOWHERE {
            let pixels = object_pixels(scene.objects, shared, range.clone());
            add(main_screen, &mut sub_screen, shown, &windows.get(OBJECTS).mask, &pixels, &pixels);
        }
    }
    pages
}

/// All bits if `set`, and otherwise none.
#[inline(always)]
fn mask_if(set: bool) -> u16 {
    if set { !0 } else { 0 }
}

/// Gives objects their depth, which depends on the mode, and [`MATH`].
fn object_pixels(objects: &ObjectLine, shared: &Shared, range: Range<usize>) -> Pixels {
    let [lowest, depths @ ..] = shared.objects;
    let mut pixels = EMPTY;
    let place = MARGIN + range.start..MARGIN + range.end;
    for (pixel, &object) in pixels[place.clone()].iter_mut().zip(&objects.pixels[place]) {
        let priority = object >> 8;
        // Higher priorities are always nearer, so the largest that fits is right.
        let mut depth = lowest;
        for (i, &higher) in (1..).zip(&depths) {
            depth = depth.max(higher & mask_if(priority >= i));
        }
        let math = shared.object_math & mask_if(object & 0x40 != 0);
        *pixel = (depth | math | (object & 0xFF)) & mask_if(object != 0);
    }
    pixels
}

/// Puts a layer into a screen, where the pixel that is nearer is kept. A mask hides the
/// layer where it is set.
fn overlay(screen: &mut Pixels, layer: &Pixels, mask: Option<&Mask>, range: Range<usize>) {
    let place = MARGIN + range.start..MARGIN + range.end;
    let pixels = screen[place.clone()].iter_mut().zip(&layer[place]);
    match mask {
        None => {
            for (pixel, &new) in pixels {
                *pixel = (*pixel).max(new);
            }
        }
        Some(mask) => {
            for ((pixel, &new), &hidden) in pixels.zip(&mask[range]) {
                *pixel = (*pixel).max(new & !hidden);
            }
        }
    }
}

/// The colour of a pixel, without the brightness. An empty one has the backdrop's.
#[inline(always)]
fn colour_of(scene: &Scene<'_>, pixel: u16) -> u16 {
    if scene.regs.direct_colour() && is_bg1(scene.regs, pixel) {
        colour::direct(pixel & 0x7FF)
    } else {
        scene.colours[usize::from(pixel as u8)]
    }
}

/// Whether a pixel is of BG1.
fn is_bg1(regs: &Registers, pixel: u16) -> bool {
    let depth = (pixel / DEPTH) as u8;
    depth != 0 && crate::priority::order_of(regs.bgmode).backgrounds[0].contains(&depth)
}

/// Looks up the colours of pixels.
fn look_up(scene: &Scene<'_>, pixels: &[u16], target: &mut [u16]) {
    if scene.regs.direct_colour() {
        for (colour, &pixel) in target.iter_mut().zip(pixels) {
            *colour = colour_of(scene, pixel);
        }
    } else {
        for (colour, &pixel) in target.iter_mut().zip(pixels) {
            *colour = scene.colours[usize::from(pixel as u8)];
        }
    }
}

/// Fused branchless colour math and clipping for non-hires lines, keeping the blend loop
/// auto-vectorizable while avoiding [`Mixer`]'s five intermediate mask arrays.
fn mix_lores(
    scene: &Scene<'_>,
    main: &Pixels,
    sub: &Pixels,
    range: Range<usize>,
    windows: &mut Windows,
    target: &mut [u16],
) -> Previous {
    let regs = scene.regs;
    let subtract = regs.cgadsub & 0x80 != 0;
    let halves = regs.cgadsub & 0x40 != 0;
    match (subtract, halves) {
        (false, false) => mix_lores_inner::<false, false>(scene, main, sub, range, windows, target),
        (false, true) => mix_lores_inner::<false, true>(scene, main, sub, range, windows, target),
        (true, false) => mix_lores_inner::<true, false>(scene, main, sub, range, windows, target),
        (true, true) => mix_lores_inner::<true, true>(scene, main, sub, range, windows, target),
    }
}

fn mix_lores_inner<const SUBTRACT: bool, const HALVE: bool>(
    scene: &Scene<'_>,
    main: &Pixels,
    sub: &Pixels,
    range: Range<usize>,
    windows: &mut Windows,
    target: &mut [u16],
) -> Previous {
    let regs = scene.regs;
    let len = range.len();
    let main = &main[MARGIN + range.start..MARGIN + range.end];
    let sub = &sub[MARGIN + range.start..MARGIN + range.end];
    let fixed = regs.fixed_colour;
    let from_sub = mask_if(regs.cgwsel & 2 != 0);

    let mut main_colours = [0u16; WIDTH];
    look_up(scene, main, &mut main_colours[..len]);
    let mut sub_colours = [0u16; WIDTH];
    if from_sub != 0 {
        look_up(scene, sub, &mut sub_colours[..len]);
    }

    let (clip, no_math) = (regs.cgwsel >> 6, (regs.cgwsel >> 4) & 3);
    let [clip_outside, clip_inside] = [mask_if(clip & 1 != 0), mask_if(clip & 2 != 0)];
    let [none_outside, none_inside] = [mask_if(no_math & 1 != 0), mask_if(no_math & 2 != 0)];
    let needs_window = clip_outside != clip_inside || none_outside != none_inside;

    let main_c = &main_colours[..len];
    let sub_c = &sub_colours[..len];
    let out = &mut target[..len];

    let last_inside = if needs_window {
        windows.prepare(regs, window::COLOUR);
        let window = &windows.get(window::COLOUR).mask[range];
        for i in 0..len {
            let inside = window[i];
            let clipped = choose(inside, clip_inside, clip_outside);
            let colour = main_c[i] & !clipped;
            let math_mask =
                mask_if(main[i] & MATH != 0) & !choose(inside, none_inside, none_outside);
            let with_sub = from_sub & mask_if(sub[i] >= DEPTH) & math_mask;
            let other = choose(with_sub, sub_c[i], fixed);
            let mixed = if HALVE {
                let halved = !clipped & (with_sub | !from_sub) & math_mask;
                colour::blend::<SUBTRACT>(colour, other, halved)
            } else {
                colour::blend::<SUBTRACT>(colour, other, 0)
            };
            out[i] = choose(math_mask, mixed, colour);
        }
        window[len - 1]
    } else {
        let clipped = clip_outside;
        let not_clipped = !clipped;
        let not_none = !none_outside;
        for i in 0..len {
            let colour = main_c[i] & not_clipped;
            let math_mask = mask_if(main[i] & MATH != 0) & not_none;
            let with_sub = from_sub & mask_if(sub[i] >= DEPTH) & math_mask;
            let other = choose(with_sub, sub_c[i], fixed);
            let mixed = if HALVE {
                let halved = not_clipped & (with_sub | !from_sub) & math_mask;
                colour::blend::<SUBTRACT>(colour, other, halved)
            } else {
                colour::blend::<SUBTRACT>(colour, other, 0)
            };
            out[i] = choose(math_mask, mixed, colour);
        }
        0
    };

    let last = len - 1;
    let clipped = choose(last_inside, clip_inside, clip_outside);
    let colour = main_c[last] & !clipped;
    let math_mask =
        mask_if(main[last] & MATH != 0) & !choose(last_inside, none_inside, none_outside);
    let with_sub = from_sub & mask_if(sub[last] >= DEPTH) & math_mask;
    let halved = if HALVE { !clipped & (with_sub | !from_sub) & math_mask } else { 0 };
    Previous { colour, clipped, math: math_mask, with_sub, halved }
}

/// One value for each pixel of a piece, with the one to its left before them.
type Values = [u16; 1 + WIDTH];

/// Makes colours in a piece with math, black areas or high resolution. The fields are
/// those of [`Previous`], for each pixel.
struct Mixer {
    len: usize,
    fixed: u16,
    /// The sub screen's colours, where an empty pixel has the colour of the main backdrop.
    sub: [u16; WIDTH],
    colour: Values,
    clipped: Values,
    math: Values,
    with_sub: Values,
    halved: Values,
}

impl Mixer {
    fn new(
        scene: &Scene<'_>,
        main: &Pixels,
        sub: &Pixels,
        range: Range<usize>,
        previous: Previous,
        windows: &mut Windows,
    ) -> Self {
        let regs = scene.regs;
        let len = range.len();
        let main = &main[MARGIN + range.start..MARGIN + range.end];
        let sub = &sub[MARGIN + range.start..MARGIN + range.end];
        let mut mixer = Mixer {
            len,
            fixed: regs.fixed_colour,
            sub: [0; WIDTH],
            colour: [previous.colour; 1 + WIDTH],
            clipped: [previous.clipped; 1 + WIDTH],
            math: [previous.math; 1 + WIDTH],
            with_sub: [previous.with_sub; 1 + WIDTH],
            halved: [previous.halved; 1 + WIDTH],
        };
        if regs.hires() || regs.cgwsel & 2 != 0 {
            look_up(scene, sub, &mut mixer.sub);
        }
        look_up(scene, main, &mut mixer.colour[1..]);

        // Where the screen is black, and where there is no math: each is nowhere, outside
        // of the colour window, in it, or everywhere.
        let (clip, no_math) = (regs.cgwsel >> 6, (regs.cgwsel >> 4) & 3);
        let areas = [clip, no_math].map(|area| [mask_if(area & 1 != 0), mask_if(area & 2 != 0)]);
        let [[clip_outside, clip_inside], [none_outside, none_inside]] = areas;
        windows.prepare(regs, window::COLOUR);
        let window = &windows.get(window::COLOUR).mask[range];
        let from_sub = mask_if(regs.cgwsel & 2 != 0);
        let halves = mask_if(regs.cgadsub & 0x40 != 0);

        let pixels = main.iter().zip(sub).zip(window);
        let made = mixer.colour[1..]
            .iter_mut()
            .zip(&mut mixer.clipped[1..])
            .zip(&mut mixer.math[1..])
            .zip(&mut mixer.with_sub[1..])
            .zip(&mut mixer.halved[1..]);
        for (((&main, &sub), &inside), ((((colour, clipped), math), with_sub), halved)) in
            pixels.zip(made)
        {
            *clipped = choose(inside, clip_inside, clip_outside);
            *colour &= !*clipped;
            *math = mask_if(main & MATH != 0) & !choose(inside, none_inside, none_outside);
            // Without a sub pixel, there is only the fixed colour, and no halving.
            *with_sub = from_sub & mask_if(sub >= DEPTH) & *math;
            *halved = halves & !*clipped & (*with_sub | !from_sub) & *math;
        }
        mixer
    }

    /// How the last pixel was made.
    fn last(&self) -> Previous {
        let last = self.len;
        Previous {
            colour: self.colour[last],
            clipped: self.clipped[last],
            math: self.math[last],
            with_sub: self.with_sub[last],
            halved: self.halved[last],
        }
    }

    fn mix<const HIRES: bool, const SUBTRACT: bool>(&self, target: &mut [u16]) {
        let mut main = [0; WIDTH];
        for (i, result) in main.iter_mut().enumerate() {
            let colour = self.colour[i + 1];
            let other = choose(self.with_sub[i + 1], self.sub[i], self.fixed);
            let mixed = colour::blend::<SUBTRACT>(colour, other, self.halved[i + 1]);
            *result = choose(self.math[i + 1], mixed, colour);
        }
        if !HIRES {
            target[..self.len].copy_from_slice(&main[..self.len]);
            return;
        }
        // Sub pixels come first, and are treated as the main pixel to their left was.
        let mut first = [0; WIDTH];
        for (i, result) in first.iter_mut().enumerate() {
            let colour = self.sub[i] & !self.clipped[i];
            let other = choose(self.with_sub[i], self.colour[i], self.fixed);
            let mixed = colour::blend::<SUBTRACT>(colour, other, self.halved[i]);
            *result = choose(self.math[i], mixed, colour);
        }
        for ((pair, first), main) in target.as_chunks_mut().0.iter_mut().zip(first).zip(main) {
            *pair = [first, main];
        }
    }
}
