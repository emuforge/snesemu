//! The registers, and how a DMA gets decompressed bytes. fullsnes' "S-DD1 I/O Ports" has the
//! registers, and Near's posts of 2016-04-29 how $4802-$480F are read. The crate's
//! documentation says when a run begins and ends, and how much of that is a guess.

use forge_state::state_struct;

use crate::decoder::Decoder;
use crate::map::{Place, mirror, place};

/// What the chip knows of a DMA channel, from the writes to its registers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Channel {
    /// $43x0.
    control: u8,
    /// $43x2-$43x4.
    source: u32,
    /// $43x5-$43x6. A run counts it down.
    count: u16,
}

impl Channel {
    /// From the A-bus to the B-bus, with an address that does not change.
    const fn can_decompress(self) -> bool {
        self.control & 0x88 == 0x08
    }
}

/// All of an S-DD1's state, without the ROM and the RAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sdd1 {
    /// $4800.
    enabled: u8,
    /// $4801.
    armed: u8,
    /// $4804-$4807.
    banks: [u8; 4],
    channels: [Channel; 8],
    /// Whether there is a run, and which channel's it is.
    running: bool,
    channel: u8,
    /// The address of the next byte of the compressed data, as the main processor has it.
    data: u32,
    decoder: Decoder,
}

impl Sdd1 {
    /// The chip as it is turned on.
    #[must_use]
    pub fn new() -> Self {
        Self {
            enabled: 0,
            armed: 0,
            banks: [0, 1, 2, 3],
            channels: [Channel::default(); 8],
            running: false,
            channel: 0,
            data: 0,
            decoder: Decoder::default(),
        }
    }

    /// The reset button. **A guess:** it is as it was turned on, but for what it knows of the DMA's
    /// registers, which stay in the console too.
    pub fn reset(&mut self) {
        *self = Self { channels: self.channels, ..Self::new() };
    }

    /// What an address of the main processor has. It depends on $4804-$4807.
    #[must_use]
    pub fn place(&self, address: u32) -> Place {
        place(address & 0xFF_FFFF, self.banks)
    }

    /// What $4804-$4807 have. No other register changes [`Sdd1::place`].
    #[must_use]
    pub fn banks(&self) -> [u8; 4] {
        self.banks
    }

    /// Where an address is in a ROM of a size, if it is ROM. This is the quick way for a core that has
    /// the ROM itself.
    #[must_use]
    pub fn rom_address(&self, address: u32, size: usize) -> Option<usize> {
        match self.place(address) {
            Place::Rom(at) => mirror(at, size),
            _ => None,
        }
    }

    /// What the main processor reads at an address, or `None` if it is open bus. It never changes
    /// anything. **A DMA first has to ask [`Sdd1::dma_read`].**
    #[must_use]
    pub fn read(&self, address: u32, rom: &[u8], ram: &[u8]) -> Option<u8> {
        match self.place(address) {
            Place::Registers => Some(match address & 0xF {
                0 => self.enabled,
                1 => self.armed,
                at @ 4..=7 => self.banks[at as usize - 4],
                _ => return mirror((address & 0xFFFF) as usize, rom.len()).map(|at| rom[at]),
            }),
            Place::Rom(at) => mirror(at, rom.len()).map(|at| rom[at]),
            Place::Ram(at) => mirror(at, ram.len()).map(|at| ram[at]),
            Place::Nothing => None,
        }
    }

    /// Writes a byte of the main processor to a register or to the RAM. Anything else is ignored.
    pub fn write(&mut self, address: u32, value: u8, ram: &mut [u8]) {
        match self.place(address) {
            Place::Registers => match address & 0xF {
                0 => (self.enabled, self.running) = (value, false),
                1 => (self.armed, self.running) = (value, false),
                at @ 4..=7 => self.banks[at as usize - 4] = value & 0x8F,
                _ => {}
            },
            Place::Ram(at) => {
                if let Some(at) = mirror(at, ram.len()) {
                    ram[at] = value;
                }
            }
            Place::Rom(_) | Place::Nothing => {}
        }
    }

    /// Sees that the main processor writes to $4300-$437F. The bank does not matter, and other
    /// addresses are ignored.
    pub fn watch(&mut self, address: u16, value: u8) {
        if !matches!(address, 0x4300..0x4380) {
            return;
        }
        let index = address >> 4 & 7;
        let channel = &mut self.channels[usize::from(index)];
        let value_in = |word: u32, byte: u32| {
            let shift = byte * 8;
            word & !(0xFF << shift) | u32::from(value) << shift
        };
        match address & 0xF {
            0 => channel.control = value,
            at @ 2..=4 => channel.source = value_in(channel.source, u32::from(at) - 2),
            at @ 5..=6 => channel.count = value_in(channel.count.into(), u32::from(at) - 5) as u16,
            _ => return,
        }
        self.running &= u16::from(self.channel) != index;
    }

    /// The next byte for a DMA from the A-bus to the B-bus. `channel` is 0 to 7, and `address` is what
    /// it would read. `None` says that the chip has nothing to do with it, and that the DMA reads
    /// that address as always. Then nothing changes.
    #[inline]
    pub fn dma_read(&mut self, channel: usize, address: u32, rom: &[u8]) -> Option<u8> {
        let bit = 1 << (channel & 7);
        if self.enabled & self.armed & bit == 0 {
            return None;
        }
        self.decompress(channel & 7, address, rom)
    }

    fn decompress(&mut self, channel: usize, address: u32, rom: &[u8]) -> Option<u8> {
        let known = self.channels[channel];
        if !known.can_decompress() || address != known.source {
            return None;
        }
        // The ROM is read as the main processor sees it, so a block can change in a run.
        let banks = self.banks;
        let rom_byte = |address| match place(address, banks) {
            Place::Rom(at) => Some(mirror(at, rom.len()).map_or(0, |at| rom[at])),
            _ => None,
        };
        rom_byte(address)?;
        let starts = !self.running || usize::from(self.channel) != channel;
        let mut data = if starts { address } else { self.data };
        let mut next = || {
            let byte = rom_byte(data);
            data = after(data);
            byte.unwrap_or(0)
        };
        if starts {
            self.decoder = Decoder::start(&mut next);
            (self.running, self.channel) = (true, channel as u8);
        }
        let byte = self.decoder.byte(&mut next);
        self.data = data;
        let count = &mut self.channels[channel].count;
        *count = count.wrapping_sub(1);
        if *count == 0 {
            self.running = false;
            self.armed &= !(1 << channel);
        }
        Some(byte)
    }
}

/// The address after one in the ROM. Outside of $C0-$FF, only the upper halves of the banks have ROM.
const fn after(address: u32) -> u32 {
    if address >= 0xC0_0000 {
        (address + 1) & 0x3F_FFFF | 0xC0_0000
    } else {
        (address + 1) | 0x8000
    }
}

impl Default for Sdd1 {
    fn default() -> Self {
        Self::new()
    }
}

state_struct!(Channel { control, source, count });

impl forge_state::Stateful for Sdd1 {
    /// All of it, as the section `SDD1`.
    fn state(&mut self, io: &mut forge_state::StateIo) {
        io.section(*b"SDD1", 1, |io, _| {
            let Self { enabled, armed, banks, channels, running, channel, data, decoder } = self;
            enabled.state(io);
            armed.state(io);
            banks.state(io);
            channels.state(io);
            running.state(io);
            channel.state(io);
            data.state(io);
            *data &= 0xFF_FFFF;
            decoder.state(io);
        });
    }
}
