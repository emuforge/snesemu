//! VRAM, CGRAM and OAM, with the ports that the CPU reads and writes them through.

use forge_state::{StateIo, Stateful, state_struct};

/// The words of VRAM. Bit 15 of an address is not connected.
pub const VRAM_WORDS: usize = 0x8000;

/// VRAM as the parts that draw see it.
pub type VramWords = [u16; VRAM_WORDS];

/// VRAM and its port ($2115-$2119, $2139 and $213A).
///
/// Rules: fullsnes, "SNES Memory VRAM Access", and SNESdev Wiki, "PPU registers".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vram {
    /// The memory.
    pub words: Box<VramWords>,
    /// $2115: how the address moves and is remapped.
    pub mode: u8,
    address: u16,
    prefetch: u16,
}

impl Stateful for Vram {
    fn state(&mut self, io: &mut StateIo) {
        let Vram { words, mode, address, prefetch } = self;
        // Many words at a time are much faster than one.
        for words in words.as_chunks_mut::<512>().0 {
            state_of_words(words, io);
        }
        mode.state(io);
        address.state(io);
        prefetch.state(io);
    }
}

impl Vram {
    /// VRAM with zeros. What it has at power-on is not documented.
    pub fn new() -> Self {
        let words = vec![0; VRAM_WORDS].into_boxed_slice();
        let words = words.try_into().expect("the length is the same");
        Vram { words, mode: 0, address: 0, prefetch: 0 }
    }

    /// Takes the state of another one, without using new memory.
    pub fn load(&mut self, other: &Vram) {
        let Vram { words, mode, address, prefetch } = self;
        words.copy_from_slice(&other.words[..]);
        *mode = other.mode;
        *address = other.address;
        *prefetch = other.prefetch;
    }

    /// Writes $2116, or $2117 for the high byte. This also reads a word in advance, but
    /// not while the PPU is using VRAM (`locked`). What the prefetch buffer has then is
    /// not documented. Here, it keeps its value (a guess).
    pub fn write_address(&mut self, high: bool, value: u8, locked: bool) {
        self.address = set_byte(self.address, high, value);
        self.fill(locked);
    }

    /// Whether writing `value` to $2118 or $2119 now would change a word.
    pub fn would_change(&self, high: bool, value: u8) -> bool {
        let word = self.words[self.remapped()];
        set_byte(word, high, value) != word
    }

    /// Writes $2118, or $2119 for the high byte. The word changes at once, but the write
    /// is lost while the PPU is using VRAM. The address moves either way.
    pub fn write(&mut self, high: bool, value: u8, locked: bool) {
        if !locked {
            // This is the only place where VRAM changes.
            let word = &mut self.words[self.remapped()];
            *word = set_byte(*word, high, value);
        }
        if self.moves_after(high) {
            self.step();
        }
    }

    /// Reads $2139, or $213A for the high byte: a byte of the buffer. When the address
    /// moves, the buffer is filled from the address before that.
    pub fn read(&mut self, high: bool, locked: bool) -> u8 {
        let value = self.prefetch.to_le_bytes()[usize::from(high)];
        if self.moves_after(high) {
            self.fill(locked);
            self.step();
        }
        value
    }

    fn moves_after(&self, high: bool) -> bool {
        (self.mode & 0x80 != 0) == high
    }

    fn fill(&mut self, locked: bool) {
        if !locked {
            self.prefetch = self.words[self.remapped()];
        }
    }

    fn step(&mut self) {
        let step = [1, 32, 128, 128][usize::from(self.mode & 3)];
        self.address = self.address.wrapping_add(step);
    }

    /// The address of the word that is used, below [`VRAM_WORDS`]. Remapping turns the lowest 8, 9 or 10 bits
    /// left by three.
    pub fn remapped(&self) -> usize {
        let address = self.address;
        let bits = match (self.mode >> 2) & 3 {
            0 => return usize::from(address) % VRAM_WORDS,
            mapping => 7 + mapping,
        };
        let mask = (1 << bits) - 1;
        let low = address & mask;
        let turned = ((low << 3) | (low >> (bits - 3))) & mask;
        usize::from((address & !mask) | turned) % VRAM_WORDS
    }
}

/// CGRAM and its port ($2121, $2122 and $213B).
///
/// Rules: SNESdev Wiki, "PPU registers". A colour changes with its second byte, and
/// reading and writing share the address and which byte is next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cgram {
    /// The 256 colours, 15 bits each.
    pub colours: [u16; 256],
    address: u8,
    second: bool,
    latch: u8,
}
state_struct!(Cgram { colours, address, second, latch });

impl Cgram {
    /// Whether it can be like this: it was loaded.
    pub fn is_sane(&self) -> bool {
        self.colours.iter().all(|&colour| colour < 0x8000)
    }

    /// CGRAM with zeros. What it has at power-on is not documented.
    pub fn new() -> Self {
        Cgram { colours: [0; 256], address: 0, second: false, latch: 0 }
    }

    /// Writes $2121.
    pub fn write_address(&mut self, value: u8) {
        self.address = value;
        self.second = false;
    }

    /// Whether writing `value` to $2122 now would change a colour.
    pub fn would_change(&self, value: u8) -> bool {
        self.second && self.colours[usize::from(self.address)] != self.colour(value)
    }

    /// Writes $2122.
    pub fn write(&mut self, value: u8) {
        if self.second {
            self.colours[usize::from(self.address)] = self.colour(value);
        } else {
            self.latch = value;
        }
        self.step();
    }

    /// Reads $213B. Bit 7 of the second byte is from `open_bus`, PPU2's.
    pub fn read(&mut self, open_bus: u8) -> u8 {
        let [low, high] = self.colours[usize::from(self.address)].to_le_bytes();
        let value = if self.second { high | (open_bus & 0x80) } else { low };
        self.step();
        value
    }

    fn colour(&self, high: u8) -> u16 {
        u16::from_le_bytes([self.latch, high & 0x7F])
    }

    fn step(&mut self) {
        if self.second {
            self.address = self.address.wrapping_add(1);
        }
        self.second = !self.second;
    }
}

/// OAM and its port ($2102-$2104 and $2138).
///
/// Rules: fullsnes, "SNES Memory OAM Access", and SNESdev Wiki, "PPU registers".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Oam {
    /// The 512 bytes of the first table, and the 32 of the second.
    pub bytes: [u8; 544],
    /// The word address that was written. It is loaded again at V-blank.
    written: u16,
    /// Bit 7 of $2103: the first object comes from the address.
    rotate: bool,
    /// The byte address, 10 bits.
    address: u16,
    latch: u8,
}
state_struct!(Oam { bytes, written, rotate, address, latch });

impl Oam {
    /// Whether it can be like this: it was loaded.
    pub fn is_sane(&self) -> bool {
        self.written < 0x200 && self.address < 0x400
    }

    /// OAM with zeros. What it has at power-on is not documented.
    pub fn new() -> Self {
        Oam { bytes: [0; 544], written: 0, rotate: false, address: 0, latch: 0 }
    }

    /// Writes $2102, or $2103 for the high byte. Both load the whole address.
    pub fn write_address(&mut self, high: bool, value: u8) {
        if high {
            self.rotate = value & 0x80 != 0;
        }
        self.written = set_byte(self.written, high, value) & 0x1FF;
        self.reload();
    }

    /// Loads the address that was written last.
    pub fn reload(&mut self) {
        self.address = self.written << 1;
    }

    /// Writes $2104. A word of the first table changes with its second byte, and a byte
    /// of the second table at once.
    pub fn write(&mut self, value: u8) {
        let index = self.index();
        if index & 1 == 0 {
            self.latch = value;
        }
        if index >= 512 {
            self.bytes[index] = value;
        } else if index & 1 == 1 {
            self.bytes[index - 1] = self.latch;
            self.bytes[index] = value;
        }
        self.step();
    }

    /// Reads $2138.
    pub fn read(&mut self) -> u8 {
        let value = self.bytes[self.index()];
        self.step();
        value
    }

    /// The object that is in front of all others, for those scanned on `line`.
    ///
    /// Super Famicom Development Wiki, "Sprites" ("Sprite Priority"). When the next byte
    /// to write is the last of an object's four, the line is part of it.
    pub fn first_object(&self, line: u16) -> u8 {
        let object = match (self.rotate, self.address & 3) {
            (false, _) => 0,
            (true, 3) => (self.address >> 2) + line,
            (true, _) => self.address >> 2,
        };
        (object & 0x7F) as u8
    }

    /// The second table is repeated up to the end of the 10 bits (fullsnes).
    fn index(&self) -> usize {
        usize::from(if self.address < 512 { self.address } else { self.address & 0x21F })
    }

    fn step(&mut self) {
        self.address = (self.address + 1) & 0x3FF;
    }
}

/// Saves or loads words together. They are in the state as they would be one by one.
fn state_of_words<const WORDS: usize>(words: &mut [u16; WORDS], io: &mut StateIo) {
    let mut bytes = words.map(u16::to_le_bytes);
    io.bytes(bytes.as_flattened_mut());
    if io.loading() {
        *words = bytes.map(u16::from_le_bytes);
    }
}

/// Replaces one byte of a word.
fn set_byte(word: u16, high: bool, value: u8) -> u16 {
    let mut bytes = word.to_le_bytes();
    bytes[usize::from(high)] = value;
    u16::from_le_bytes(bytes)
}
