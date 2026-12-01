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
}

/// The colours of a piece of a line.
pub struct Colours {
    /// The colours, from the start of the piece.
    pub pixels: [u16; 2 * WIDTH],
    /// Whether there are two for each pixel.
    pub hires: bool,
    /// What was used of VRAM, which can be too much. Objects are not in this.
    pub pages: Pages,
}

/// Whether there are two colours for each pixel.
pub fn is_hires(regs: &Registers) -> bool {
    regs.hires() && !regs.forced_blank()
}

/// Whether colour math can do anything in this line.
pub fn has_math(regs: &Registers) -> bool {
    regs.cgadsub & 0x3F != 0 && regs.cgwsel & 0x30 != 0x30
}

/// Draws the pixels `range`, which is not empty. It only depends on the scene and the
/// pixel to its left, so a line can be drawn at once or in pieces.
pub fn draw(
    scene: &Scene<'_>,
    range: Range<usize>,
    previous: &mut Previous,
    kept: &mut Kept,
) -> Colours {
    let regs = scene.regs;
    let mut colours = Colours { pixels: [0; 2 * WIDTH], hires: is_hires(regs), pages: 0 };
    if regs.forced_blank() {
        *previous = Previous::default();
        return colours;
    }
    let math = has_math(regs);
    let sub_needed = colours.hires || (math && regs.cgwsel & 2 != 0);
    let shared = Shared::new(regs, math);
    let ([mut main, sub], pages) = screens(scene, &shared, range.clone(), sub_needed, kept);
    colours.pages = pages;

    let level = regs.inidisp & 0x0F;
    let target = &mut colours.pixels;
    let clips = regs.cgwsel & 0xC0 != 0;
    if !math && !clips && !colours.hires {
        let pixels = &main[MARGIN + range.start..MARGIN + range.end];
        let last = pixels[pixels.len() - 1];
        *previous = Previous { colour: colour_of(scene, last), ..Previous::default() };
        if regs.direct_colour() {
            look_up(scene, pixels, target);
            colour::darken(&mut target[..range.len()], level);
        } else {
            let palette = kept.palette.get(scene.colours, level);
            for (colour, &pixel) in target.iter_mut().zip(pixels) {
                *colour = palette[usize::from(pixel as u8)];
            }
        }
    } else if !clips
        && regs.cgwsel & 2 == 0
        && !colours.hires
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
        let palette = kept.palette.get_with_math(scene.colours, level, math);
        for (colour, &pixel) in target.iter_mut().zip(&*pixels) {
            // Those with math come after the 256 without it.
            let entry = (pixel & 0xFF) | ((pixel & MATH) / (MATH / 256));
            *colour = palette[usize::from(entry)];
        }
    } else {
        let mixer = Mixer::new(scene, &main, &sub, range.clone(), *previous, &mut kept.windows);
        match (colours.hires, regs.cgadsub & 0x80 != 0) {
            (false, false) => mixer.mix::<false, false>(target),
            (false, true) => mixer.mix::<false, true>(target),
            (true, false) => mixer.mix::<true, false>(target),
            (true, true) => mixer.mix::<true, true>(target),
        }
        *previous = mixer.last();
        let len = range.len() << u8::from(colours.hires);
        colour::darken(&mut target[..len], level);
    }
    colours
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

/// Makes the main screen and, if it is needed, the sub screen. Layers that are off, or
/// hidden in all of the line, are not drawn. Also gives what was used of VRAM.
fn screens(
    scene: &Scene<'_>,
    shared: &Shared,
    range: Range<usize>,
    sub_needed: bool,
    Kept { windows, strips, .. }: &mut Kept,
) -> ([Pixels; 2], Pages) {
    let regs = scene.regs;
    let mut pages = 0;
    let mut screens = [EMPTY; 2];
    screens[0].fill(shared.backdrop);
    let add =
        |screens: &mut [Pixels; 2], shown: [Shown; 2], mask: &Mask, main: &Pixels, sub: &Pixels| {
            for ((screen, shown), layer) in screens.iter_mut().zip(shown).zip([main, sub]) {
                match shown {
                    Shown::None => {}
                    Shown::Part => overlay(screen, layer, Some(mask), range.clone()),
                    Shown::All => overlay(screen, layer, None, range.clone()),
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
            add(&mut screens, first, &windows.get(0).mask, &bg1, &bg1);
            add(&mut screens, second, &windows.get(1).mask, &bg2, &bg2);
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
                let screen = &mut screens[screen];
                background::add(scene, shared, layer, range.clone(), strips, screen);
                pages |= background::pages(regs, layer, strips);
            } else if shown != NOWHERE {
                let mut pixels = Layer::EMPTY;
                background::draw(scene, shared, layer, range.clone(), strips, &mut pixels);
                pages |= background::pages(regs, layer, strips);
                let sub = if regs.hires_mode() { &pixels.sub } else { &pixels.main };
                add(&mut screens, shown, &windows.get(layer).mask, &pixels.main, sub);
            }
        }
    }

    if scene.objects.any {
        let shown = shown(regs, OBJECTS, sub_needed, windows);
        if shown != NOWHERE {
            let pixels = object_pixels(scene.objects, shared, range.clone());
            add(&mut screens, shown, &windows.get(OBJECTS).mask, &pixels, &pixels);
        }
    }
    (screens, pages)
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
