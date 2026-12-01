//! Savestates: all of the chip, and the log, with forge's [`Stateful`].

use forge_state::{StateIo, Stateful, state_struct};

use crate::commands::{Command, CommandLog, Support, command};
use crate::{Dsp1, Phase, Work};

/// More clocks than the chip is ever busy.
const MOST: u64 = 1000;

state_struct!(Work { done, result, one_byte });
state_struct!(CommandLog { sent, first_missing, too_early });

/// What is in a state for all phases. What one does not have is 0.
impl Stateful for Phase {
    fn state(&mut self, io: &mut StateIo) {
        let (mut kind, mut command, mut place, mut was_read) = (0u8, 0u8, 0u8, false);
        match *self {
            Self::Command => {}
            Self::Input { opcode, index } => (kind, command, place) = (1, opcode, index),
            Self::Output { opcode, index } => (kind, command, place) = (2, opcode, index),
            Self::Unanswered { read } => (kind, was_read) = (3, read),
        }
        kind.state(io);
        command.state(io);
        place.state(io);
        was_read.state(io);
        if io.loading() {
            *self = match kind {
                0 => Self::Command,
                1 => Self::Input { opcode: command, index: place },
                2 => Self::Output { opcode: command, index: place },
                3 => Self::Unanswered { read: was_read },
                _ => return io.fail("the DSP-1 waits for something that there is not"),
            };
        }
    }
}

impl Phase {
    /// Whether the command has this input or output.
    fn is_sane(self) -> bool {
        let has = |opcode: u8, index: u8, cycles: fn(&Command) -> &[u16]| {
            command(opcode).is_some_and(|command| {
                command.support != Support::Missing && usize::from(index) < cycles(command).len()
            })
        };
        match self {
            Self::Command | Self::Unanswered { .. } => true,
            Self::Input { opcode, index } => has(opcode, index, |command| command.input_cycles),
            Self::Output { opcode, index } => has(opcode, index, |command| command.output_cycles),
        }
    }
}

impl Dsp1 {
    /// Whether a chip that was loaded can be like this at a time, which is the one at which it was
    /// saved. If not, it would be busy for too long, and a game would wait for it.
    #[must_use]
    pub fn fits(&self, clock: u64) -> bool {
        self.work.is_none_or(|work| work.done <= clock.saturating_add(MOST))
    }
}

impl Stateful for Dsp1 {
    /// It is a section of its own. After it has failed, another state has to be loaded. It does
    /// not know the time: [`Dsp1::fits`] looks at that.
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"DSP1", 1, |io, _| {
            let Self { dr, one_byte, second_half, phase, work, inputs, outputs, log } = self;
            dr.state(io);
            one_byte.state(io);
            second_half.state(io);
            phase.state(io);
            work.state(io);
            inputs.state(io);
            outputs.state(io);
            log.state(io);
            if io.loading() && !phase.is_sane() {
                io.fail("the DSP-1 is at a value that its command does not have");
            }
        });
    }
}
