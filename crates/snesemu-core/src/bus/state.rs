//! Savestates of the bus and all that it connects, with forge's [`Stateful`]. They are whole sections:
//! the bus itself with DMA, the multiplier and divider, and the pads, then the cartridge's memory, the
//! picture, the sound side, and the chip.
//!
//! **Before it is saved, everything that is late catches up** ([`Bus::for_state`]), and is at the
//! same clock. So one moment always has the same state, however late each part was, and a state
//! that was loaded can be checked: no part can have more to catch up with than the next event.
//! Catching up changes nothing that follows, and this is also what each part's own tests check.
//!
//! **Some of it follows from the rest,** and is not in a state: what each page has and how fast
//! it is, when the next IRQ is, what the chip's interrupt is and when it can change, and
//! when something is next due. It is found again after loading.

use forge_state::{StateIo, Stateful, state_struct};

use super::{Bus, Line, MAIN_MEMORY, NEVER, PADS_CLOCKS, PAGE_BITS, SPEED_MASK};

/// Times are below this, so that no sum of them is too large. It is 100 years.
const LAST: u64 = 1 << 56;
/// An address that has fast ROM, if MEMSEL says so.
const FAST_ROM: u32 = 0x80_8000;
/// The last line of the longest frame.
const MOST_LINES: u16 = 312;
/// The clocks of the shortest and the longest line.
const SHORTEST_LINE: u64 = 1360;
const LONGEST_LINE: u64 = 1368;

state_struct!(Line { number, start, skips_153 });

impl Bus {
    /// Brings everything up to now, also what is only worked out when it is read.
    pub(crate) fn for_state(&mut self) {
        self.catch_up();
        if self.dma.hdma == 0
            && self.hdma_at != super::NEVER
            && self.hdma_at != self.line.start + super::at::HDMA_SETUP
            && self.clock >= self.hdma_at
        {
            self.hdma_at = super::NEVER;
        }
        self.math.finish(self.cycles);
    }

    /// The tags of its sections, in their order.
    pub(crate) fn tags(&self) -> Vec<[u8; 4]> {
        let chip = self.chip.as_ref().map(super::Chip::tags).unwrap_or_default();
        [*b"BUS ", *b"CART", *b"PPU ", *b"SND "].into_iter().chain(chip).collect()
    }

    /// The bus's own state.
    fn own_state(&mut self, io: &mut StateIo) {
        let mut fast_rom = self.pages[(FAST_ROM >> PAGE_BITS) as usize] & SPEED_MASK == 6;
        let Self {
            clock,
            next: _,
            pause: _,
            event: _,
            cycles,
            open_bus,
            main,
            main_address,
            pages: _,
            cartridge: _,
            chip: _,
            chip_at: _,
            chip_irq: _,
            chip_left: _,
            clock_written: _,
            ppu: _,
            sound: _,
            pads,
            dma,
            math,
            line,
            previous,
            line_end,
            vblank,
            frames,
            enabled,
            io: io_port,
            h_time,
            v_time,
            nmi_at,
            nmi_flag,
            nmi_line,
            nmi_latch,
            irq_at: _,
            irq_flag,
            irq_since,
            refresh_at,
            last_refresh,
            hdma_at,
            pads_at,
            last_pads,
            pads_busy,
            joypads,
            msu1: _,
            extra_scanlines: _,
            extra_vblank_left: _,
        } = self;
        clock.state(io);
        cycles.state(io);
        open_bus.state(io);
        main.state(io);
        main_address.state(io);
        fast_rom.state(io);
        pads.state(io);
        dma.state(io);
        math.state(io);
        line.state(io);
        previous.state(io);
        line_end.state(io);
        vblank.state(io);
        frames.state(io);
        enabled.state(io);
        io_port.state(io);
        h_time.state(io);
        v_time.state(io);
        nmi_at.state(io);
        nmi_flag.state(io);
        nmi_line.state(io);
        nmi_latch.state(io);
        irq_flag.state(io);
        irq_since.state(io);
        refresh_at.state(io);
        last_refresh.state(io);
        hdma_at.state(io);
        pads_at.state(io);
        last_pads.state(io);
        pads_busy.state(io);
        joypads.state(io);
        if io.loading() {
            self.set_fast_rom(fast_rom);
        }
    }

    /// Whether the bus's own values can be like this: they were loaded. Those that are not here can
    /// have any value.
    fn is_sane(&self) -> bool {
        let now = self.clock;
        let Line { number, start, .. } = self.line;
        // What is still to come in this line, which can have passed while the processor was stopped.
        let in_line = |time: u64| time == NEVER || (start..self.line_end).contains(&time);
        let times = now < LAST
            && start <= now
            && now < self.line_end
            && (SHORTEST_LINE..=LONGEST_LINE).contains(&(self.line_end - start))
            && self.previous.start <= start
            && start - self.previous.start <= LONGEST_LINE
            // Events come at once, so those are after now.
            && (in_line(self.nmi_at) && self.nmi_at > now)
            && (self.pads_at == NEVER || (now + 1..=now + PADS_CLOCKS).contains(&self.pads_at))
            && in_line(self.refresh_at)
            && in_line(self.hdma_at)
            && self.irq_since <= now
            && self.last_refresh <= now
            && self.last_pads.is_none_or(|last| last <= now)
            // A cycle takes 6 clocks, and a frame takes many.
            && self.cycles <= now / 6
            && self.frames <= now;
        times
            && number <= MOST_LINES
            && self.previous.number <= MOST_LINES
            && (self.pads_at != NEVER || !self.pads_busy)
            && self.main_address < MAIN_MEMORY as u32
            && self.h_time < 0x200
            && self.v_time < 0x200
            && self.pads.is_sane()
            && self.dma.is_sane()
            && self.math.is_sane(self.cycles)
    }

    /// Whether the other parts, which were loaded too, are at the same time.
    fn is_together(&self) -> bool {
        self.ppu.line() == self.line.number
            && self.ppu.in_vblank() == self.vblank
            && self.sound.is_at(self.clock)
            && self.chip.as_ref().is_none_or(|chip| chip.fits(self.clock))
    }
}

impl Stateful for Bus {
    /// [`Bus::for_state`] comes before saving. After it has failed, the bus cannot be used until
    /// another state is loaded.
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"BUS ", 1, |io, _| self.own_state(io));
        // Its size is the cartridge's, and not in the state.
        io.section(*b"CART", 1, |io, _| io.bytes(self.cartridge.ram_mut()));
        self.ppu.state(io);
        self.sound.state(io);
        if let Some(chip) = &mut self.chip {
            chip.state(io);
        }
        if io.loading() && io.failed().is_none() {
            if self.is_sane() && self.is_together() {
                self.find_irq(self.clock + 1);
                self.look_at_chip();
            } else {
                io.fail("the console has values that it cannot have");
            }
        }
    }
}
