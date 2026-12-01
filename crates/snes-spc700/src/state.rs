//! Savestates: all of the processor, with forge's [`Stateful`].

use forge_state::{StateIo, Stateful, state_enum};

use crate::{Spc700, Stage};

state_enum!(Stage { Fetch, Address, Access });

impl Stateful for Spc700 {
    /// It is a section of its own. Only a stage that there is not is refused, as any other values
    /// are safe.
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"S700", 1, |io, _| {
            let Self { a, x, y, sp, psw, pc, opcode, stage, step, addr, operand, data } = self;
            a.state(io);
            x.state(io);
            y.state(io);
            sp.state(io);
            psw.state(io);
            pc.state(io);
            opcode.state(io);
            stage.state(io);
            step.state(io);
            addr.state(io);
            operand.state(io);
            data.state(io);
        });
    }
}
