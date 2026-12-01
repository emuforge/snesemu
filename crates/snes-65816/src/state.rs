//! Savestates: all of the CPU, with forge's [`Stateful`].

use forge_state::{StateIo, Stateful, state_enum};

use crate::{Cpu, Next};

state_enum!(Next { Instruction, Nmi, Irq, Reset, Wait, WaitEnds, Stopped });

impl Stateful for Cpu {
    /// It is a section of its own. After it has failed, another state has to be loaded.
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"C816", 1, |io, _| {
            let Self { p, next, a, x, y, s, d, pc, pbr, dbr, e } = self;
            p.state(io);
            next.state(io);
            a.state(io);
            x.state(io);
            y.state(io);
            s.state(io);
            d.state(io);
            pc.state(io);
            pbr.state(io);
            dbr.state(io);
            e.state(io);
            if io.loading() {
                let mut settled = *self;
                settled.settle();
                if settled != *self {
                    io.fail("the 65C816 has registers that do not fit its flags");
                }
            }
        });
    }
}
