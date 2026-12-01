//! Our own program for the DSP-1, a mathematics chip in cartridges.
//!
//! The chip is a processor with a program and data of its maker's. **Neither is here, or was used
//! to write this.** This crate does the work of the commands that are described in public, with
//! ordinary mathematics. The other commands are missing: [`COMMANDS`] says which, and
//! `README.md` says what that means for games.
//!
//! # How the main processor talks to it
//!
//! From fullsnes, "NEC uPD77C25 - Registers & Flags & Overview" and "DSP1 Commands":
//!
//! - There is one 16-bit data register, DR. A command is one byte. Inputs and outputs are 16-bit
//!   values: first the low byte, then the high byte.
//! - RQM is 1 when the chip waits for the main processor. A complete value that is **read or
//!   written** clears it, and the chip goes on. It does not know which of the two happened. So:
//!   - What is written while the chip expects inputs is an input, also when it is meant as a
//!     command. Only the end of a command lets another start.
//!   - A read while it expects an input takes what DR has as that input.
//!   - A write while it sends outputs counts as if that output was read.
//! - After a command, DR has [`IDLE`]. It is no command, so reading too much starts nothing.
//!
//! What these sources do not say, and is a **guess** here:
//!
//! - A complete value while the chip is busy changes DR, and nothing else. The next output
//!   replaces it.
//! - An unknown command byte takes as long as a command, does nothing and leaves DR as it was.
//! - DR has [`IDLE`] after a reset, and the chip is ready at once.
//! - The half of a value that was transferred is forgotten when the length changes.
//! - A byte write leaves the other half of DR as it was. A write to the status does nothing.
//!
//! # How long it takes
//!
//! The SNESdev Wiki's "DSP-1" gives cycles for the command, and for each input and output. It does
//! not say what they are. Where the long ones are (after the last input) shows that they come
//! **after** each value. That they are the chip's own cycles is a guess. fullsnes gives the chip's
//! highest clock (8.192 MHz), and not the boards' clocks. That highest clock is used, so the time
//! is the shortest that fits: the result cannot be read before it.
//!
//! # What the core has to do
//!
//! It chooses a [`Wiring`], and asks it whether an address is the chip's. Then it calls
//! [`Dsp1::read`] and [`Dsp1::write`] with the time in master clocks. The chip uses no ROM or RAM
//! and never makes an IRQ, so it can be left alone for any time.
//!
//! [`Dsp1`] is forge's `Stateful`, for savestates. After loading, [`Dsp1::fits`] says whether it can be
//! like this at the core's time.
#![forbid(unsafe_code)]

mod commands;
mod math;
mod ports;
mod state;

pub use commands::{COMMANDS, Command, CommandLog, DATA_ROM_TEST, Support, command};
pub use ports::{Port, Wiring};

use commands::{MOST_INPUTS, MOST_OUTPUTS};

/// What DR has when the chip waits for a command. It is no command.
pub const IDLE: u8 = 0x80;

/// Each byte that is read after a missing command. The chip says that it is ready all the time,
/// so that no game waits forever, and ignores what is written. **This is our own choice, and not
/// what the chip does.** As nobody knows how many values the command has, it ends at the first
/// write after a read, which is taken as a command.
pub const UNANSWERED: u8 = 0;

/// The chip's cycles after a command byte, from the SNESdev Wiki's "DSP-1": the same for all.
const COMMAND_CYCLES: u16 = 6;

/// The status bits that are known, from fullsnes. It has the upper byte of SR. The others are 0:
/// for the user's flags and for the serial port's two, that is a guess.
mod status {
    /// RQM: the chip waits for the main processor.
    pub const REQUEST: u8 = 0x80;
    /// DRS: the first half of a 16-bit value was transferred.
    pub const SECOND_HALF: u8 = 0x10;
    /// DRC: DR is 8 bits long. That it is set while the chip waits for a command follows from
    /// commands being one byte, as fullsnes says when it compares them with the DSP-4's.
    pub const ONE_BYTE: u8 = 0x04;
}

/// The master clocks that `cycles` of the chip take at 8.192 MHz, rounded down.
const fn master_clocks(cycles: u16) -> u64 {
    cycles as u64 * 21_477_272 / 8_192_000
}

/// What the chip waits for, or will wait for when it is no longer busy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Command,
    /// Input `index` of `opcode`.
    Input {
        opcode: u8,
        index: u8,
    },
    /// Until output `index` of `opcode` was taken.
    Output {
        opcode: u8,
        index: u8,
    },
    /// After a missing command. `read`: something was read since.
    Unanswered {
        read: bool,
    },
}

/// What happens when the chip is no longer busy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Work {
    /// The master clock at which it is done.
    done: u64,
    /// What it puts into DR.
    result: Option<u16>,
    /// Whether DR is one byte long from then on.
    one_byte: bool,
}

/// The chip. All of it is plain data, and it can be copied at any time.
///
/// Times are master clocks since power-on, and must not go back. Only a [`Dsp1::reset`] can
/// start from an earlier one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dsp1 {
    dr: u16,
    one_byte: bool,
    second_half: bool,
    phase: Phase,
    work: Option<Work>,
    inputs: [i16; MOST_INPUTS],
    outputs: [i16; MOST_OUTPUTS],
    log: CommandLog,
}

impl Default for Dsp1 {
    fn default() -> Self {
        Self::new()
    }
}

impl Dsp1 {
    /// A chip that waits for its first command.
    #[must_use]
    pub fn new() -> Self {
        Self {
            dr: IDLE.into(),
            one_byte: true,
            second_half: false,
            phase: Phase::Command,
            work: None,
            inputs: [0; MOST_INPUTS],
            outputs: [0; MOST_OUTPUTS],
            log: CommandLog::default(),
        }
    }

    /// Resets the chip. The log stays. The chip is ready at once, so the time makes no difference.
    pub fn reset(&mut self, _clock: u64) {
        *self = Self { log: std::mem::take(&mut self.log), ..Self::new() };
    }

    /// Runs up to `clock`, and never past it. It does not have to be called: each access does it.
    pub fn run_to(&mut self, clock: u64) {
        let Some(work) = self.work.filter(|work| work.done <= clock) else { return };
        self.work = None;
        if let Some(result) = work.result {
            self.dr = result;
        }
        if self.one_byte != work.one_byte {
            self.one_byte = work.one_byte;
            self.second_half = false;
        }
    }

    /// The chip never makes an IRQ.
    #[must_use]
    pub fn irq(&self) -> bool {
        false
    }

    /// When the chip's registers will next change by themselves: exactly when it is no longer
    /// busy. `None` when they only change with an access.
    #[must_use]
    pub fn next_event(&self) -> Option<u64> {
        self.work.map(|work| work.done)
    }

    /// The commands that were sent.
    #[must_use]
    pub fn log(&self) -> &CommandLog {
        &self.log
    }

    /// Empties the log.
    pub fn clear_log(&mut self) {
        self.log = CommandLog::default();
    }

    /// Reads a register at `clock`.
    pub fn read(&mut self, port: Port, clock: u64) -> u8 {
        self.run_to(clock);
        match port {
            Port::Status => self.status(),
            Port::Data => {
                if let Phase::Unanswered { read } = &mut self.phase {
                    *read = true;
                    return UNANSWERED;
                }
                let [low, high] = self.dr.to_le_bytes();
                let byte = if self.second_half { high } else { low };
                self.transferred(clock);
                byte
            }
        }
    }

    /// Writes a register at `clock`.
    pub fn write(&mut self, port: Port, value: u8, clock: u64) {
        self.run_to(clock);
        if port == Port::Status {
            return;
        }
        match self.phase {
            Phase::Unanswered { read: false } => return,
            Phase::Unanswered { read: true } => {
                self.phase = Phase::Command;
                self.dr = IDLE.into();
            }
            _ => {}
        }
        let [low, high] = self.dr.to_le_bytes();
        let halves = if self.second_half { [low, value] } else { [value, high] };
        self.dr = u16::from_le_bytes(halves);
        self.transferred(clock);
    }

    fn status(&self) -> u8 {
        let bit = |set, bit| if set { bit } else { 0 };
        bit(self.work.is_none(), status::REQUEST)
            | bit(self.second_half, status::SECOND_HALF)
            | bit(self.one_byte, status::ONE_BYTE)
    }

    /// A byte of DR was read or written. The chip goes on when that completes a value and it was
    /// waiting for one.
    fn transferred(&mut self, clock: u64) {
        if !self.one_byte {
            self.second_half = !self.second_half;
            if self.second_half {
                return;
            }
        }
        if self.work.is_some() {
            self.log.too_early = self.log.too_early.saturating_add(1);
            return;
        }
        match self.phase {
            Phase::Command => self.start(self.dr as u8, clock),
            Phase::Input { opcode, index } => self.input(opcode, index, clock),
            Phase::Output { opcode, index } => self.output(opcode, index, clock),
            Phase::Unanswered { .. } => {}
        }
    }

    fn start(&mut self, opcode: u8, clock: u64) {
        if opcode != IDLE {
            self.log.add(opcode);
        }
        let support = command(opcode).map(|command| command.support);
        if support == Some(Support::Missing) || opcode == DATA_ROM_TEST {
            self.log.first_missing.get_or_insert(opcode);
            self.phase = Phase::Unanswered { read: false };
            return;
        }
        if support.is_some() {
            self.inputs = [0; MOST_INPUTS];
            self.phase = Phase::Input { opcode, index: 0 };
        }
        self.work_for(COMMAND_CYCLES, clock, None);
    }

    fn input(&mut self, opcode: u8, index: u8, clock: u64) {
        let Some(command) = command(opcode) else { return };
        let i = usize::from(index);
        self.inputs[i] = self.dr as i16;
        let mut result = None;
        if i + 1 < command.input_cycles.len() {
            self.phase = Phase::Input { opcode, index: index + 1 };
        } else {
            self.outputs = commands::run(opcode, &self.inputs);
            self.phase = Phase::Output { opcode, index: 0 };
            result = Some(self.outputs[0] as u16);
        }
        self.work_for(command.input_cycles[i], clock, result);
    }

    fn output(&mut self, opcode: u8, index: u8, clock: u64) {
        let Some(command) = command(opcode) else { return };
        let i = usize::from(index);
        let result = if i + 1 < command.output_cycles.len() {
            self.phase = Phase::Output { opcode, index: index + 1 };
            self.outputs[i + 1] as u16
        } else {
            self.phase = Phase::Command;
            IDLE.into()
        };
        self.work_for(command.output_cycles[i], clock, Some(result));
    }

    fn work_for(&mut self, cycles: u16, clock: u64, result: Option<u16>) {
        self.work = Some(Work {
            done: clock.saturating_add(master_clocks(cycles)),
            result,
            one_byte: self.phase == Phase::Command,
        });
    }
}
