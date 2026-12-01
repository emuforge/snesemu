//! DMA and HDMA: the eight channels and their registers, and what they do on the [`Bus`].
//!
//! The documents are "DMA and HDMA" and "Timing" of the Super Famicom Development Wiki (anomie's
//! documents, <https://wiki.superfamicom.org/dma-and-hdma>), the SNESdev Wiki's "DMA
//! registers" and fullsnes. These are guesses, as they do not say:
//!
//! - **HDMA takes 18 clocks** besides its channels and bytes. The documents say "about 18", and
//!   that is likely because it is lined up as a DMA is.
//! - **In a line, HDMA first sends for all channels,** and then goes on in all their tables.
//! - **A channel that is turned on in the middle of a frame** sends nothing until its table says so.
//! - **HDMA or refresh in the middle of a DMA** only adds its own clocks.
//! - The A-bus reads open bus as the last byte on the bus.

use forge_state::state_struct;

use crate::bus::Bus;

/// What HDMA takes besides its channels and bytes.
const HDMA_CLOCKS: u64 = 18;

/// What is added to the B-bus address for each byte of a unit, and how many there are.
const UNITS: [(usize, [u8; 4]); 8] = [
    (1, [0, 0, 0, 0]),
    (2, [0, 1, 0, 1]),
    (2, [0, 0, 0, 0]),
    (4, [0, 0, 1, 1]),
    (4, [0, 1, 2, 3]),
    (4, [0, 1, 0, 1]),
    (2, [0, 0, 0, 0]),
    (4, [0, 0, 1, 1]),
];

/// One channel: its registers, $43x0 to $43xB, and what HDMA keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Channel {
    control: u8,
    b_address: u8,
    a_address: u16,
    a_bank: u8,
    /// How many bytes DMA still has to send, or HDMA's indirect address.
    count: u16,
    indirect_bank: u8,
    table: u16,
    lines: u8,
    unused: u8,
    /// HDMA sends a unit in the next line.
    send: bool,
    /// HDMA is at the end of its table in this frame.
    ended: bool,
}
state_struct!(Channel {
    control,
    b_address,
    a_address,
    a_bank,
    count,
    indirect_bank,
    table,
    lines,
    unused,
    send,
    ended,
});

impl Channel {
    const POWER_ON: Self = Self {
        control: 0xFF,
        b_address: 0xFF,
        a_address: 0xFFFF,
        a_bank: 0xFF,
        count: 0xFFFF,
        indirect_bank: 0xFF,
        table: 0xFFFF,
        lines: 0xFF,
        unused: 0xFF,
        send: false,
        ended: false,
    };

    const fn to_a_bus(self) -> bool {
        self.control & 0x80 != 0
    }

    const fn indirect(&self) -> bool {
        self.control & 0x40 != 0
    }

    const fn unit(&self) -> (usize, [u8; 4]) {
        UNITS[(self.control & 7) as usize]
    }
}

/// All channels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dma {
    channels: [Channel; 8],
    /// MDMAEN: the channels that were started, and those of a running DMA that are not done.
    pub(crate) started: u8,
    /// How many of the processor's cycles come before it stops for the DMA.
    pub(crate) delay: u8,
    /// HDMAEN.
    pub(crate) hdma: u8,
}
state_struct!(Dma { channels, started, delay, hdma });

impl Dma {
    /// Whether they can be like this: they were loaded.
    pub(crate) const fn is_sane(&self) -> bool {
        self.delay <= 1
    }

    /// As it is when the console is turned on.
    #[must_use]
    pub const fn new() -> Self {
        Self { channels: [Channel::POWER_ON; 8], started: 0, delay: 0, hdma: 0 }
    }

    /// The reset button. The channels' registers stay.
    pub fn reset(&mut self) {
        (self.started, self.delay, self.hdma) = (0, 0, 0);
    }

    /// Writes MDMAEN. After one more cycle, the processor stops.
    pub(crate) fn start(&mut self, channels: u8) {
        (self.started, self.delay) = (channels, 1);
    }

    /// Whether no DMA is started, and HDMA cannot write to memory until a register is written: it only
    /// sends to the B-bus, and not to the port for main memory.
    pub(crate) fn leaves_memory(&self) -> bool {
        let is_safe = |channel: &Channel| {
            let (size, offsets) = channel.unit();
            let mut to =
                offsets[..size].iter().map(|&offset| channel.b_address.wrapping_add(offset));
            !channel.to_a_bus() && to.all(|address| address != 0x80)
        };
        let on = (0..8).filter(|index| self.hdma & 1 << index != 0);
        self.started == 0 && on.into_iter().all(|index| is_safe(&self.channels[index]))
    }

    /// Reads $4300 to $437F, if there is something.
    pub(crate) fn read(&self, address: u16) -> Option<u8> {
        let channel = &self.channels[usize::from(address >> 4 & 7)];
        Some(match address & 0x0F {
            0x0 => channel.control,
            0x1 => channel.b_address,
            0x2 => channel.a_address as u8,
            0x3 => (channel.a_address >> 8) as u8,
            0x4 => channel.a_bank,
            0x5 => channel.count as u8,
            0x6 => (channel.count >> 8) as u8,
            0x7 => channel.indirect_bank,
            0x8 => channel.table as u8,
            0x9 => (channel.table >> 8) as u8,
            0xA => channel.lines,
            0xB | 0xF => channel.unused,
            _ => return None,
        })
    }

    /// Writes one of them.
    pub(crate) fn write(&mut self, address: u16, value: u8) {
        let channel = &mut self.channels[usize::from(address >> 4 & 7)];
        let low = |word: u16| word & 0xFF00 | u16::from(value);
        let high = |word: u16| word & 0x00FF | u16::from(value) << 8;
        match address & 0x0F {
            0x0 => channel.control = value,
            0x1 => channel.b_address = value,
            0x2 => channel.a_address = low(channel.a_address),
            0x3 => channel.a_address = high(channel.a_address),
            0x4 => channel.a_bank = value,
            0x5 => channel.count = low(channel.count),
            0x6 => channel.count = high(channel.count),
            0x7 => channel.indirect_bank = value,
            0x8 => channel.table = low(channel.table),
            0x9 => channel.table = high(channel.table),
            0xA => channel.lines = value,
            0xB | 0xF => channel.unused = value,
            _ => {}
        }
    }
}

impl Bus {
    /// Runs all channels that were started. `next` is how many clocks the processor's next cycle has.
    ///
    /// The two waits are never 0: the first one is up to a multiple of 8 clocks since the
    /// console was turned on, and the second up to a multiple of `next` since the
    /// processor stopped ("Timing").
    pub(crate) fn run_dma(&mut self, next: u64) {
        let stopped = self.clock;
        self.clock += 8 - self.clock % 8;
        self.clock += 8;
        for index in 0..8 {
            if self.dma.started & 1 << index != 0 {
                self.clock += 8;
                self.run_channel(index);
                self.dma.started &= !(1 << index);
            }
        }
        self.clock += next - (self.clock - stopped) % next;
        self.arm();
    }

    fn run_channel(&mut self, index: usize) {
        let (size, offsets) = self.dma.channels[index].unit();
        for byte in 0.. {
            if self.clock >= self.next_pause() {
                self.pause_dma();
                // HDMA on the same channel ends it.
                if self.dma.started & 1 << index == 0 {
                    return;
                }
            }
            let channel = &mut self.dma.channels[index];
            let address = u32::from(channel.a_bank) << 16 | u32::from(channel.a_address);
            channel.a_address = match channel.control >> 3 & 3 {
                0 => channel.a_address.wrapping_add(1),
                2 => channel.a_address.wrapping_sub(1),
                _ => channel.a_address,
            };
            channel.count = channel.count.wrapping_sub(1);
            let (to_a_bus, left) = (channel.to_a_bus(), channel.count);
            let b_address = channel.b_address.wrapping_add(offsets[byte % size]);
            let given = if to_a_bus { None } else { self.dma_from_chip(index, address) };
            if let Some(value) = given {
                self.clock += 8;
                self.open_bus = value;
                self.write_b(b_address, value);
            } else {
                self.transfer(address, b_address, to_a_bus);
            }
            if left == 0 {
                return;
            }
        }
    }

    /// Moves a byte, which takes 8 clocks, whatever is at both ends.
    fn transfer(&mut self, address: u32, b_address: u8, to_a_bus: bool) {
        self.clock += 8;
        // Main memory cannot be at both ends. Then nothing is written to the port, or what is on
        // the bus is written to memory, and the port's address does not move on.
        let memory_twice = b_address == 0x80 && Self::is_main_memory(address);
        if to_a_bus {
            let value = if memory_twice { self.open_bus } else { self.read_b(b_address) };
            self.open_bus = value;
            self.write_a(address, value);
        } else {
            let value = self.read_a(address);
            if !memory_twice {
                self.write_b(b_address, value);
            }
        }
    }

    fn is_main_memory(address: u32) -> bool {
        address >> 17 == 0x7E >> 1 || address & 0x40_E000 == 0
    }

    /// Whether the A-bus reaches an address. It cannot reach the B-bus, or most of the processor's own
    /// registers. The documents differ on those: this is what fullsnes measured for reads.
    pub(crate) fn a_bus_reaches(address: u32) -> bool {
        address & 0x40_0000 != 0
            || !matches!(address & 0xFFFF, 0x2100..0x2200 | 0x4000..0x4210 | 0x4300..0x4380)
    }

    fn read_a(&mut self, address: u32) -> u8 {
        if Self::a_bus_reaches(address) {
            self.open_bus = self.load(address);
        }
        self.open_bus
    }

    fn write_a(&mut self, address: u32, value: u8) {
        if Self::a_bus_reaches(address) {
            self.store(address, value);
        }
    }

    fn read_table(&mut self, index: usize) -> u8 {
        let channel = &mut self.dma.channels[index];
        let address = u32::from(channel.a_bank) << 16 | u32::from(channel.table);
        channel.table = channel.table.wrapping_add(1);
        self.clock += 8;
        self.read_a(address)
    }

    /// The start of a frame: each channel that is on begins its table.
    pub(crate) fn set_up_hdma(&mut self) {
        for channel in &mut self.dma.channels {
            (channel.send, channel.ended) = (false, false);
        }
        let on = self.dma.hdma;
        if on == 0 {
            return;
        }
        // A DMA on the same channel ends.
        self.dma.started &= !on;
        self.clock += HDMA_CLOCKS;
        for index in (0..8).filter(|index| on & 1 << index != 0) {
            let channel = &mut self.dma.channels[index];
            channel.table = channel.a_address;
            self.next_entry(index, false);
        }
    }

    /// Reads the next entry of a table. `last` says that no later channel is active.
    fn next_entry(&mut self, index: usize, last: bool) {
        let lines = self.read_table(index);
        self.read_indirect(index, lines, last);
    }

    fn read_indirect(&mut self, index: usize, lines: u8, last: bool) {
        if self.dma.channels[index].indirect() {
            let first = self.read_table(index);
            self.dma.channels[index].count = if lines == 0 && last {
                // Only one byte is read, as the high one.
                u16::from(first) << 8
            } else {
                u16::from_le_bytes([first, self.read_table(index)])
            };
        }
        let channel = &mut self.dma.channels[index];
        (channel.lines, channel.send, channel.ended) = (lines, true, lines == 0);
    }

    /// The channels that are on and not at the end of their table.
    fn active_hdma(&self) -> u8 {
        let running = |index: &usize| !self.dma.channels[*index].ended;
        self.dma.hdma & (0..8).filter(running).fold(0, |active, index| active | 1 << index)
    }

    /// HDMA in a line.
    pub(crate) fn run_hdma(&mut self) {
        let active = self.active_hdma();
        if active == 0 {
            return;
        }
        self.dma.started &= !active;
        self.clock += HDMA_CLOCKS;
        for index in (0..8).filter(|index| active & 1 << index != 0) {
            if self.dma.channels[index].send {
                self.send_unit(index);
            }
        }
        for index in (0..8).filter(|index| active & 1 << index != 0) {
            let channel = &mut self.dma.channels[index];
            channel.lines = channel.lines.wrapping_sub(1);
            channel.send = channel.lines & 0x80 != 0;
            if channel.lines & 0x7F == 0 {
                self.next_entry(index, active >> index == 1);
            } else {
                // It reads the table all the same, and does not use it.
                self.clock += 8;
            }
        }
    }

    fn send_unit(&mut self, index: usize) {
        let (size, offsets) = self.dma.channels[index].unit();
        for offset in &offsets[..size] {
            let channel = &mut self.dma.channels[index];
            let (bank, address) = if channel.indirect() {
                (channel.indirect_bank, &mut channel.count)
            } else {
                (channel.a_bank, &mut channel.table)
            };
            let from = u32::from(bank) << 16 | u32::from(*address);
            *address = address.wrapping_add(1);
            let b_address = channel.b_address.wrapping_add(*offset);
            let to_a_bus = channel.to_a_bus();
            self.transfer(from, b_address, to_a_bus);
        }
    }
}
