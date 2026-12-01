//! Savestates: all of the chip, with forge's [`Stateful`]. The ROM, the cartridge's RAM and the
//! [`Rate`](crate::Rate) are not in a state.

use forge_state::{StateIo, Stateful, state_struct};

use crate::bus::PAGE_BYTES;
use crate::cpu::{MASK, PAGE};
use crate::{Access, Cpu, Cx4, Flags, Half, Ports, Suspension, Unknown, Work, timing};

/// Times are below this, so that no sum of them is too large. It is 100 years.
const LAST: u64 = 1 << 56;
/// More than the next part of any work can take after the time up to which the chip ran: an access,
/// and then a byte of a DMA or an instruction that waits for the access.
const MOST: u64 = 64;

state_struct!(Flags { zero, negative, carry, overflow });
state_struct!(Unknown { count, last });
state_struct!(Cpu {
    a,
    flags,
    mach,
    macl,
    mbr,
    romb,
    ramb,
    mar,
    dpr,
    p,
    r,
    stack,
    depth,
    half,
    page,
    ip,
});
state_struct!(Ports { registers, vectors });
state_struct!(Half { words, from });
state_struct!(Access { address, write, ready });
state_struct!(Suspension { since, until });

/// What is in a state for all kinds of work. What one does not have is 0.
impl Stateful for Work {
    fn state(&mut self, io: &mut StateIo) {
        let (mut kind, mut from, mut to, mut count) = (0u8, 0u32, 0u32, 0u16);
        let (mut half, mut runs) = (0u8, false);
        match *self {
            Self::Idle => {}
            Self::Run => kind = 1,
            Self::Load { half: which, from: place, done, runs: goes_on } => {
                (kind, half, from, count, runs) = (2, which, place, done, goes_on);
            }
            Self::Dma { from: place, to: target, left } => {
                (kind, from, to, count) = (3, place, target, left);
            }
            Self::Stuck => kind = 4,
        }
        kind.state(io);
        from.state(io);
        to.state(io);
        count.state(io);
        half.state(io);
        runs.state(io);
        if io.loading() {
            *self = match kind {
                0 => Self::Idle,
                1 => Self::Run,
                2 => Self::Load { half, from, done: count, runs },
                3 => Self::Dma { from, to, left: count },
                4 => Self::Stuck,
                _ => return io.fail("the Cx4 does something that there is not"),
            };
        }
    }
}

impl Cpu {
    /// Whether all registers have only the bits that they have.
    fn is_sane(&self) -> bool {
        let wide = [self.a, self.mach, self.macl, self.romb, self.ramb, self.mar];
        wide.iter().chain(&self.r).all(|&value| value <= MASK)
            && self.stack.iter().all(|&entry| entry >> 8 <= PAGE.into())
            && self.dpr <= 0xFFF
            && self.p <= PAGE
            && self.page <= PAGE
            && self.depth < 8
            && self.half < 2
    }
}

impl Cx4 {
    /// Whether it can be like this: it was loaded.
    fn is_sane(&self) -> bool {
        let work = match self.work {
            Work::Idle | Work::Run | Work::Stuck => true,
            Work::Load { half, from, done, .. } => {
                half < 2 && from <= MASK && u32::from(done) <= PAGE_BYTES
            }
            Work::Dma { from, to, .. } => from <= MASK && to <= MASK,
        };
        let access = self.access.is_none_or(|access| {
            access.address <= MASK && (timing::INSTRUCTION..LAST).contains(&access.ready)
        });
        let suspension = self.suspension.is_none_or(|it| {
            it.since < LAST && it.since <= it.until && (it.until < LAST || it.until == u64::MAX)
        });
        self.cpu.is_sane()
            && self.ports.is_sane()
            && self.cache.iter().all(|half| half.from.is_none_or(|from| from <= MASK))
            && work
            && access
            && suspension
            && self.now < LAST
    }

    /// Whether a chip that was loaded can be like this at a time. It was saved at that time, after
    /// [`Cx4::run_to`]. If not, it could have to catch up with any number of cycles, or wait for
    /// a time that is far away, so that it cannot be used.
    #[must_use]
    pub fn fits(&self, clock: u64) -> bool {
        let cycle = self.rate.cycle(clock);
        // While it is suspended, nothing moves on from when that began.
        let (since, suspended) = match self.suspension {
            Some(Suspension { since, until }) => (since, since <= cycle && cycle <= until),
            None => (cycle, true),
        };
        let soon = |time: u64| time <= since.saturating_add(MOST);
        let works = !matches!(self.work, Work::Idle | Work::Stuck);
        suspended
            && soon(self.now)
            && (self.now >= since || !works)
            && self.access.is_none_or(|access| soon(access.ready))
    }
}

impl Stateful for Cx4 {
    /// It is a section of its own. After it has failed, another state has to be loaded. It does not
    /// know the time: [`Cx4::fits`] looks at that.
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"CX4 ", 1, |io, _| {
            let Self {
                cpu,
                ram,
                cache,
                ports,
                work,
                now,
                access,
                suspension,
                irq_line,
                irq_waits,
                unknown,
                rate: _,
            } = self;
            cpu.state(io);
            ram.state(io);
            cache.state(io);
            ports.state(io);
            work.state(io);
            now.state(io);
            access.state(io);
            suspension.state(io);
            irq_line.state(io);
            irq_waits.state(io);
            unknown.state(io);
            if io.loading() && !self.is_sane() {
                io.fail("the Cx4 has values that it cannot have");
            }
        });
    }
}
