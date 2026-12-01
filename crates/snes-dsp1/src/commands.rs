//! Which commands there are, what is known of each, and how long each one takes.
//!
//! The names and numbers are from fullsnes, "DSP-n/ST010/ST011 - BIOS Functions". Inputs, outputs,
//! equations and cycles are from the SNESdev Wiki, "DSP-1", which has only eight commands.

use crate::math;

/// How far a command is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    /// Its inputs, outputs and equation are described in public, and it is written from that.
    Described,
    /// **A guess:** only its name is described. It is the same as that of a described command,
    /// and it is answered like that one. How the two differ is not known.
    SameName,
    /// Only its name is described, and not its inputs and outputs. It is not answered: see
    /// [`UNANSWERED`](crate::UNANSWERED).
    Missing,
}

/// A command that the chip has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    /// The byte that starts it.
    pub opcode: u8,
    /// What it does, in a few words.
    pub name: &'static str,
    /// How far it is there.
    pub support: Support,
    /// For each 16-bit input, the chip's cycles after it. Empty when the command is missing.
    pub input_cycles: &'static [u16],
    /// For each 16-bit output, the chip's cycles after it. Empty when the command is missing.
    pub output_cycles: &'static [u16],
}

const fn described(
    opcode: u8,
    name: &'static str,
    input_cycles: &'static [u16],
    output_cycles: &'static [u16],
) -> Command {
    Command { opcode, name, support: Support::Described, input_cycles, output_cycles }
}

const fn same_name(command: Command, opcode: u8) -> Command {
    Command { opcode, support: Support::SameName, ..command }
}

const fn missing(opcode: u8, name: &'static str) -> Command {
    Command { opcode, name, support: Support::Missing, input_cycles: &[], output_cycles: &[] }
}

const MULTIPLY: Command = described(0x00, "multiply", &[12, 4], &[4]);
const RANGE: Command = described(0x18, "compare a vector's size", &[12, 4, 4, 8], &[4]);

/// All commands that are named in public, and how far each one is there. **This is the one place
/// that says what is missing.** Any other byte is not known to be a command, and does nothing.
pub const COMMANDS: [Command; 29] = [
    MULTIPLY,
    same_name(MULTIPLY, 0x20),
    described(0x10, "inverse", &[12, 73], &[2, 4]),
    described(0x04, "sine and cosine", &[12, 24], &[3, 4]),
    described(0x08, "a vector's size, squared", &[14, 4, 4], &[2, 4]),
    RANGE,
    same_name(RANGE, 0x38),
    described(0x28, "a vector's size", &[15, 4, 127], &[4]),
    described(0x0C, "rotate in 2D", &[12, 3, 37], &[2, 4]),
    described(0x1C, "rotate in 3D", &[13, 3, 2, 2, 2, 107], &[6, 2, 4]),
    missing(0x02, "set up the projection"),
    missing(0x0A, "data of a raster line"),
    missing(0x06, "project an object"),
    missing(0x0E, "coordinates of a point on the screen"),
    missing(0x01, "set attitude A"),
    missing(0x11, "set attitude B"),
    missing(0x21, "set attitude C"),
    missing(0x0D, "global to object coordinates, A"),
    missing(0x1D, "global to object coordinates, B"),
    missing(0x2D, "global to object coordinates, C"),
    missing(0x03, "object to global coordinates, A"),
    missing(0x13, "object to global coordinates, B"),
    missing(0x23, "object to global coordinates, C"),
    missing(0x0B, "inner product with forward attitude A"),
    missing(0x1B, "inner product with forward attitude B"),
    missing(0x2B, "inner product with forward attitude C"),
    missing(0x14, "rotate an angle in 3D"),
    missing(0x0F, "memory test"),
    missing(0x2F, "ROM version"),
];

/// The test command that sends out the chip's data ROM. **It is never answered,** as that data is
/// the maker's. It is not in [`COMMANDS`], so that nobody adds it by mistake.
pub const DATA_ROM_TEST: u8 = 0x1F;

/// What [`COMMANDS`] says of `opcode`, or `None` when it is not there.
#[must_use]
pub fn command(opcode: u8) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.opcode == opcode)
}

/// Most inputs of a command that is there.
pub(crate) const MOST_INPUTS: usize = 6;
/// Most outputs of a command that is there.
pub(crate) const MOST_OUTPUTS: usize = 3;

/// Works out a command that is there. Outputs that it does not have are 0.
pub(crate) fn run(opcode: u8, i: &[i16; MOST_INPUTS]) -> [i16; MOST_OUTPUTS] {
    let pair = |(a, b)| [a, b, 0];
    match opcode {
        0x00 | 0x20 => [math::multiply(i[0], i[1]), 0, 0],
        0x10 => pair(math::inverse(i[0], i[1])),
        0x04 => pair(math::triangle(i[0], i[1])),
        0x08 => {
            let size = math::radius([i[0], i[1], i[2]]);
            [size as i16, (size >> 16) as i16, 0]
        }
        0x18 | 0x38 => [math::range([i[0], i[1], i[2]], i[3]), 0, 0],
        0x28 => [math::distance([i[0], i[1], i[2]]), 0, 0],
        0x0C => pair(math::rotate(i[0], i[1], i[2])),
        0x1C => math::polar([i[0], i[1], i[2]], [i[3], i[4], i[5]]),
        _ => [0; MOST_OUTPUTS],
    }
}

/// The command bytes that a game sent, and how often it was too early. It is for reports, and
/// nothing in the chip depends on it.
///
/// After a missing command, what comes next can be wrong, as nobody knows where that command
/// ends. **Only the first missing command is certain.**
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandLog {
    /// One bit for each command byte: byte `n` is bit `n % 64` of word `n / 64`. The idle value
    /// ([`IDLE`](crate::IDLE)) is not counted.
    pub sent: [u64; 4],
    /// The first missing command, [`DATA_ROM_TEST`] included.
    pub first_missing: Option<u8>,
    /// How many complete values were read or written while the chip was busy, and so did nothing.
    pub too_early: u32,
}

impl CommandLog {
    /// Was this command byte sent?
    #[must_use]
    pub fn was_sent(&self, opcode: u8) -> bool {
        self.sent[usize::from(opcode / 64)] >> (opcode % 64) & 1 != 0
    }

    /// The bytes that were sent and are not answered, from the lowest: missing commands, and bytes
    /// that are not known to be one.
    pub fn not_answered(&self) -> impl Iterator<Item = u8> + '_ {
        (0..=u8::MAX).filter(|&opcode| {
            self.was_sent(opcode) && command(opcode).is_none_or(|c| c.support == Support::Missing)
        })
    }

    pub(crate) fn add(&mut self, opcode: u8) {
        self.sent[usize::from(opcode / 64)] |= 1 << (opcode % 64);
    }
}
