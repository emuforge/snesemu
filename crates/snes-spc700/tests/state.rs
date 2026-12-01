//! Savestates: a processor that is loaded goes on as the one that was saved, from any cycle.

use forge_state::{StateIo, Stateful};
use snes_spc700::{Bus, Spc700};

/// Numbers that look random, and are the same each time (xorshift).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    /// Memory without SLEEP and STOP, so that it goes on.
    fn memory(&mut self) -> Ram {
        let bytes = (0..0x1_0000).map(|_| match self.next() as u8 {
            0xEF | 0xFF => 0x3F,
            byte => byte,
        });
        Ram { bytes: bytes.collect(), calls: 0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Ram {
    bytes: Vec<u8>,
    calls: u64,
}

impl Bus for Ram {
    fn read(&mut self, addr: u16) -> u8 {
        self.calls += 1;
        self.bytes[usize::from(addr)]
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.calls += 1;
        self.bytes[usize::from(addr)] = value;
    }
    fn idle(&mut self) {
        self.calls += 1;
    }
}

fn save(cpu: &mut Spc700) -> Vec<u8> {
    let mut io = StateIo::save();
    cpu.state(&mut io);
    io.into_bytes()
}

fn load(cpu: &mut Spc700, state: &[u8]) -> Result<(), String> {
    let mut io = StateIo::load(state.to_vec());
    cpu.state(&mut io);
    io.failed().map_or(Ok(()), |why| Err(why.to_owned()))
}

#[test]
fn a_loaded_processor_goes_on_as_the_one_that_was_saved_from_any_cycle() {
    let mut random = Random(0x1234_5678_9ABC_DEF1);
    let mut opcodes = [false; 256];
    let mut middle = 0;
    for _ in 0..60 {
        let mut ram = random.memory();
        let mut cpu = Spc700::new(random.next() as u16);
        // It has the state of another program.
        let (mut other, mut other_ram) = (Spc700::new(random.next() as u16), random.memory());
        for _ in 0..1000 {
            (0..random.next() % 5).for_each(|_| other.cycle(&mut other_ram));
            let state = save(&mut cpu);
            let mut new = Spc700::new(0);
            load(&mut new, &state).unwrap();
            load(&mut other, &state).unwrap();
            opcodes[usize::from(cpu.opcode)] = true;
            middle += u32::from(!cpu.at_instruction_start());
            // All three go on in memory of their own, so it comes back to what there was here.
            let start = cpu.clone();
            for mut loaded in [new, other.clone()] {
                assert_eq!(loaded, start);
                let mut cpu = start.clone();
                let mut rams = [&ram.bytes, &ram.bytes].map(|bytes| Changes::new(bytes));
                for _ in 0..16 {
                    cpu.cycle(&mut rams[0]);
                    loaded.cycle(&mut rams[1]);
                    assert_eq!(loaded, cpu);
                }
                assert_eq!(rams[0], rams[1]);
            }
            cpu.cycle(&mut ram);
        }
    }
    assert!(opcodes.iter().filter(|&&seen| seen).count() >= 250, "{opcodes:?}");
    assert!(middle > 10_000, "{middle}");
}

/// Memory that is not copied: it notes what is written.
#[derive(Debug, PartialEq)]
struct Changes<'a> {
    bytes: &'a [u8],
    written: Vec<(u16, u8)>,
}

impl<'a> Changes<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, written: Vec::new() }
    }
}

impl Bus for Changes<'_> {
    fn read(&mut self, addr: u16) -> u8 {
        let written = self.written.iter().rev().find(|&&(at, _)| at == addr);
        written.map_or(self.bytes[usize::from(addr)], |&(_, value)| value)
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.written.push((addr, value));
    }
    fn idle(&mut self) {}
}

#[test]
fn a_damaged_state_is_refused_or_makes_one_call_in_each_cycle() {
    let mut random = Random(0x0F0F_1234_5555_AAA1);
    let (mut refused, mut ran) = (0, 0);
    let mut ram = random.memory();
    let mut cpu = Spc700::new(0x1234);
    for _ in 0..12 {
        (0..random.next() % 50).for_each(|_| cpu.cycle(&mut ram));
        let state = save(&mut cpu);
        for length in 0..state.len() {
            assert!(load(&mut Spc700::new(0), &state[..length]).is_err(), "{length}");
        }
        for at in 0..state.len() {
            for value in 0..=255 {
                let mut damaged = state.clone();
                damaged[at] = value;
                let mut cpu = Spc700::new(0);
                if load(&mut cpu, &damaged).is_err() {
                    refused += 1;
                    continue;
                }
                ran += 1;
                let calls = ram.calls;
                (0..30).for_each(|_| cpu.cycle(&mut ram));
                assert_eq!(ram.calls, calls + 30);
            }
        }
    }
    assert!(refused > 1000 && ran > 1000, "{refused} were refused and {ran} ran");
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    Spc700::new(0).state(&mut io);
    assert_eq!(io.shape_hash(), 8389502114034451982, "{}", io.shape());
}
