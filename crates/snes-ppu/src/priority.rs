//! Modes: the layers that each one has, and what is in front of what.

/// What a mode has.
pub struct Mode {
    /// For each layer, the words in a row of a tile: half of the bits of a pixel. 0 is for
    /// a layer that the mode does not have. Mode 7's layers are not made of such tiles.
    pub words: [usize; 4],
    /// Whether BG3's map moves the columns of the others.
    pub offset_per_tile: bool,
}

/// The modes (SNESdev Wiki, "PPU registers", BGMODE).
pub const MODES: [Mode; 8] = [
    Mode { words: [1, 1, 1, 1], offset_per_tile: false },
    Mode { words: [2, 2, 1, 0], offset_per_tile: false },
    Mode { words: [2, 2, 0, 0], offset_per_tile: true },
    Mode { words: [4, 2, 0, 0], offset_per_tile: false },
    Mode { words: [4, 1, 0, 0], offset_per_tile: true },
    Mode { words: [2, 1, 0, 0], offset_per_tile: false },
    Mode { words: [2, 0, 0, 0], offset_per_tile: true },
    Mode { words: [0, 0, 0, 0], offset_per_tile: false },
];

/// The number of the objects' layer. The backgrounds are 0 to 3. These are also the bits
/// of the registers that choose layers.
pub const OBJECTS: usize = 4;
/// The number of the backdrop: its bit in CGADSUB.
pub const BACKDROP: usize = 5;

/// How far in front each thing is. Larger is nearer, and 0 is the backdrop.
#[derive(Clone, Copy)]
pub struct Order {
    /// Each layer's tiles with priority 0 and with priority 1.
    pub backgrounds: [[u8; 2]; 4],
    /// Objects of each priority.
    pub objects: [u8; 4],
    /// The same as text, from front to back: `S3` is an object of priority 3, `1H` a tile
    /// of BG1 with priority 1, and `1L` one with priority 0.
    pub text: &'static str,
}

const fn order(text: &'static str) -> Order {
    let mut order = Order { backgrounds: [[0; 2]; 4], objects: [0; 4], text };
    let text = text.as_bytes();
    let count = text.len().div_ceil(3);
    let mut i = 0;
    while i < count {
        let depth = (count - i) as u8;
        let (kind, priority) = (text[i * 3], text[i * 3 + 1]);
        if kind == b'S' {
            order.objects[(priority - b'0') as usize] = depth;
        } else {
            order.backgrounds[(kind - b'1') as usize][(priority == b'H') as usize] = depth;
        }
        i += 1;
    }
    order
}

/// Each mode's order. SNESdev Wiki, "PPU registers" (BGMODE), Super Famicom Development
/// Wiki, "Backgrounds" and fullsnes' "Background Priority Chart" all have it.
static ORDERS: [Order; 8] = [
    order("S3 1H 2H S2 1L 2L S1 3H 4H S0 3L 4L"),
    order("S3 1H 2H S2 1L 2L S1 3H S0 3L"),
    order("S3 1H S2 2H S1 1L S0 2L"),
    order("S3 1H S2 2H S1 1L S0 2L"),
    order("S3 1H S2 2H S1 1L S0 2L"),
    order("S3 1H S2 2H S1 1L S0 2L"),
    order("S3 1H S2 S1 1L S0"),
    // BG2 is there only with EXTBG.
    order("S3 S2 2H S1 1L S0 2L"),
];

/// Mode 1's order when bit 3 of BGMODE is set.
static MODE_1_BG3_IN_FRONT: Order = order("3H S3 1H 2H S2 1L 2L S1 S0 3L");

/// The order for a value of BGMODE.
pub fn order_of(bgmode: u8) -> &'static Order {
    match bgmode & 0x0F {
        0x09 => &MODE_1_BG3_IN_FRONT,
        mode => &ORDERS[usize::from(mode & 7)],
    }
}
