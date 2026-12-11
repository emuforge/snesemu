//! Savestates: all of the chip, with forge's [`Stateful`]. The ROM, the RAM, the model and what
//! [`Ahead`](crate::Ahead) has are not in a state.

use forge_state::{StateIo, Stateful, state_struct};

use crate::{Gsu, LONGEST, Prefix};

/// Times are below this, so that no sum of them is too large. It is 100 years.
const LAST: u64 = 1 << 56;

state_struct!(Prefix { source, target, alt, with });

impl Gsu {
    /// Whether it can be like this: it was loaded. What is not here can have any value.
    fn is_sane(&self) -> bool {
        let Prefix { source, target, alt, .. } = self.prefix;
        let times = [self.clock, self.rom_ready, self.store_ready, self.pixels_ready];
        source < 16
            && target < 16
            && alt < 4
            && (self.running || !self.stopping)
            && self.rambr < 2
            && self.por < 0x20
            && self.rom_address < 0x100_0000
            && self.pixels_at & 7 == 0
            && self.cbr & 0xf == 0
            && self.filled < 16
            && self.filling & 0xf == 0
            && times.iter().all(|&time| time < LAST)
    }

    /// Whether a GSU that was loaded can be like this at a time. It was saved at that time, after
    /// [`Gsu::run_to`]. If not, it could have to catch up with any number of instructions, or
    /// wait for a time that is far away, so that it cannot be used.
    pub fn fits(&self, clock: u64) -> bool {
        // An instruction has started before that time, and fills the buffers at most when it ends.
        let soon = |time: u64| time <= clock.saturating_add(2 * LONGEST);
        (!self.running || self.clock >= clock)
            && [self.clock, self.rom_ready, self.store_ready, self.pixels_ready]
                .into_iter()
                .all(soon)
    }
}

impl Stateful for Gsu {
    /// It is a section of its own. After it has failed, another state has to be loaded. It does
    /// not know the time: [`Gsu::fits`] looks at that.
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"GSU ", 1, |io, _| {
            let Self {
                model: _,
                clock,
                running,
                stopping,
                r,
                latch,
                pipe,
                prefix,
                zero,
                carry,
                sign,
                overflow,
                irq,
                pbr,
                rombr,
                rambr,
                cfgr,
                scbr,
                clsr,
                scmr,
                colr,
                por,
                rom_address,
                rom_ready,
                rom_waiting,
                ram_address,
                store_ready,
                pixels,
                drawn,
                pixels_at,
                pixels_ready,
                cbr,
                lines,
                filled,
                filling,
                cache,
                speed_percent: _,
            } = self;
            clock.state(io);
            running.state(io);
            stopping.state(io);
            r.state(io);
            latch.state(io);
            pipe.state(io);
            prefix.state(io);
            zero.state(io);
            carry.state(io);
            sign.state(io);
            overflow.state(io);
            irq.state(io);
            pbr.state(io);
            rombr.state(io);
            rambr.state(io);
            cfgr.state(io);
            scbr.state(io);
            clsr.state(io);
            scmr.state(io);
            colr.state(io);
            por.state(io);
            rom_address.state(io);
            rom_ready.state(io);
            rom_waiting.state(io);
            ram_address.state(io);
            store_ready.state(io);
            pixels.state(io);
            drawn.state(io);
            pixels_at.state(io);
            pixels_ready.state(io);
            cbr.state(io);
            lines.state(io);
            filled.state(io);
            filling.state(io);
            cache.state(io);
            if io.loading() && !self.is_sane() {
                io.fail("the GSU has values that it cannot have");
            }
        });
    }
}
