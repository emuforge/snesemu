//! Windows: the two ranges of a line, and where they hide a layer or act on colours.
//!
//! Rules: SNESdev Wiki, "Windows", and fullsnes, "SNES PPU Window".

use crate::beam::WIDTH;
use crate::registers::Registers;

/// For each pixel of a line, all bits are set where the window is, and none elsewhere.
pub type Mask = [u16; WIDTH];

/// The target of the colour window. The layers have 0 to 3, and objects have 4.
pub const COLOUR: usize = 5;

/// A target's bits: for window 1 and then window 2, whether it is inverted and whether it
/// is enabled.
pub fn select(regs: &Registers, target: usize) -> u8 {
    (regs.window_select[target / 2] >> (target % 2 * 4)) & 0x0F
}

/// How a target's two windows are combined: or, and, exclusive or, or its opposite. This
/// is used only if both are enabled.
pub fn logic(regs: &Registers, target: usize) -> u8 {
    (regs.window_logic[target / 4] >> (target % 4 * 2)) & 3
}

/// A target's window in a whole line.
#[derive(Clone, Debug)]
pub struct Window {
    /// Where it is.
    pub mask: Mask,
    /// Whether it is nowhere.
    pub nowhere: bool,
    /// Whether it is everywhere.
    pub everywhere: bool,
}

/// The registers that windows are made from.
type Source = ([u8; 3], [u8; 4], [u8; 2]);

/// The windows of all six targets. Each is made when it is first needed, and kept until
/// the registers change. They remember these, so they cannot be old.
#[derive(Clone, Debug)]
pub struct Windows {
    source: Source,
    /// A bit for each target whose window was made.
    made: u8,
    windows: [Window; 6],
}

impl Windows {
    /// With none made.
    pub fn new() -> Self {
        let windows = [const { Window { mask: [0; WIDTH], nowhere: true, everywhere: false } }; 6];
        Windows { source: Source::default(), made: 0, windows }
    }

    /// Makes a target's window, if it is not there yet.
    pub fn prepare(&mut self, regs: &Registers, target: usize) {
        let source = (regs.window_select, regs.window_edges, regs.window_logic);
        if self.source != source {
            self.source = source;
            self.made = 0;
        }
        if self.made & (1 << target) == 0 {
            self.made |= 1 << target;
            let window = &mut self.windows[target];
            make(regs, target, &mut window.mask);
            window.nowhere = window.mask.iter().fold(0, |all, bits| all | bits) == 0;
            window.everywhere = window.mask.iter().fold(!0, |all, bits| all & bits) == !0;
        }
    }

    /// A target's window, after [`prepare`](Self::prepare) with the same registers.
    pub fn get(&self, target: usize) -> &Window {
        &self.windows[target]
    }
}

fn make(regs: &Registers, target: usize, mask: &mut Mask) {
    let select = select(regs, target);
    let [left_1, right_1, left_2, right_2] = regs.window_edges.map(u16::from);
    let (invert_1, invert_2) = (select & 1 != 0, select & 4 != 0);
    // Both edges are inside. A window whose left is after its right is nowhere.
    let first = |x: u16| ((x >= left_1) & (x <= right_1)) ^ invert_1;
    let second = |x: u16| ((x >= left_2) & (x <= right_2)) ^ invert_2;
    match (select & 2 != 0, select & 8 != 0, logic(regs, target)) {
        (false, false, _) => mask.fill(0),
        (true, false, _) => fill(mask, first),
        (false, true, _) => fill(mask, second),
        (true, true, 0) => fill(mask, |x| first(x) | second(x)),
        (true, true, 1) => fill(mask, |x| first(x) & second(x)),
        (true, true, 2) => fill(mask, |x| first(x) ^ second(x)),
        (true, true, _) => fill(mask, |x| !(first(x) ^ second(x))),
    }
}

#[inline(always)]
fn fill(mask: &mut Mask, inside: impl Fn(u16) -> bool) {
    for (x, bits) in (0..).zip(mask) {
        *bits = if inside(x) { !0 } else { 0 };
    }
}
