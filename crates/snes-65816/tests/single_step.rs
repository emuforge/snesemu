//! Runs SingleStepTests' 65816 set (<https://github.com/SingleStepTests/65816>, MIT, at
//! 307c63f5673c8c6b861c52f71ddb89212a227480): 5,080,400 cases, 10,000 for each opcode and
//! mode, and 100 for MVN and MVP. Each test here runs 32 of its 512 files.
//!
//! It is not in the repository. `SNES_TESTS` is the folder that has it as `65816`. Without
//! that, these tests say so and pass. Run them in release, as they read 2.7 GB:
//!
//! ```sh
//! SNES_TESTS=... cargo test --release -p snes-65816 --locked --test single_step -- --test-threads 6
//! ```
//!
//! A case gives the registers and memory before and after one instruction, and each
//! cycle. This compares all registers and memory. It compares the kind of every cycle,
//! and the address and value of all that are not internal. [`Bus::idle`] has no
//! address, and an internal cycle is any with VDA, VPA and VPB low in the set. The other
//! pins (VDA and VPA apart, E, M, X and MLB) are not compared, as the bus does not see
//! them.
//!
//! It also checks that the interrupt inputs are sampled once, just before the last cycle of
//! every instruction. The set says nothing about interrupts.

use std::path::Path;

use serde::Deserialize;
use snes_65816::{Bus, Cpu, Interrupts, Next};

#[derive(Deserialize)]
struct Case<'a> {
    #[serde(borrow)]
    name: &'a str,
    initial: State,
    #[serde(rename = "final")]
    expected: State,
    #[serde(borrow)]
    cycles: Vec<(Option<u32>, Option<u8>, &'a str)>,
}

#[derive(Deserialize)]
struct State {
    pc: u16,
    s: u16,
    p: u8,
    a: u16,
    x: u16,
    y: u16,
    dbr: u8,
    d: u16,
    pbr: u8,
    e: u8,
    ram: Vec<(u32, u8)>,
}

impl State {
    fn cpu(&self) -> Cpu {
        Cpu {
            a: self.a,
            x: self.x,
            y: self.y,
            s: self.s,
            d: self.d,
            pc: self.pc,
            pbr: self.pbr,
            dbr: self.dbr,
            p: self.p,
            e: self.e != 0,
            next: Next::Instruction,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cycle {
    Read(u32, u8),
    Vector(u32, u8),
    Write(u32, u8),
    Idle,
}

struct Memory {
    bytes: Vec<u8>,
    cycles: Vec<Cycle>,
    /// How many cycles had run each time that the inputs were sampled.
    samples: Vec<usize>,
}

impl Bus for Memory {
    fn read(&mut self, address: u32) -> u8 {
        let value = self.bytes[address as usize];
        self.cycles.push(Cycle::Read(address, value));
        value
    }

    fn read_vector(&mut self, address: u32) -> u8 {
        let value = self.bytes[address as usize];
        self.cycles.push(Cycle::Vector(address, value));
        value
    }

    fn write(&mut self, address: u32, value: u8) {
        self.bytes[address as usize] = value;
        self.cycles.push(Cycle::Write(address, value));
    }

    fn idle(&mut self) {
        self.cycles.push(Cycle::Idle);
    }

    fn interrupts(&mut self) -> Interrupts {
        self.samples.push(self.cycles.len());
        Interrupts::default()
    }

    fn acknowledge_nmi(&mut self) {
        panic!("no NMI was asked for");
    }
}

/// The cycles of a case. WAI and STP end with one that has no pins set, for a CPU that has
/// stopped. It is left out, and [`run_case`] looks at `next` instead.
fn expected_cycles(case: &Case) -> Vec<Cycle> {
    let described = case.cycles.iter().filter(|(.., pins)| *pins != "--------");
    described
        .map(|&(address, value, pins)| {
            let pins = pins.as_bytes();
            if &pins[..3] == b"---" {
                return Cycle::Idle;
            }
            let address = address.expect("a cycle that uses the bus has an address");
            let value = value.expect("a cycle that uses the bus has a value");
            match (pins[2], pins[3]) {
                (b'v', b'r') => Cycle::Vector(address, value),
                (b'-', b'r') => Cycle::Read(address, value),
                (b'-', b'w') => Cycle::Write(address, value),
                _ => panic!("pins that this test does not know in {}", case.name),
            }
        })
        .collect()
}

/// Runs a case, and says what is different.
fn run_case(opcode: u8, case: &Case, memory: &mut Memory) -> Result<(), String> {
    for &(address, value) in &case.initial.ram {
        memory.bytes[address as usize] = value;
    }
    memory.cycles.clear();
    memory.samples.clear();
    let mut cpu = case.initial.cpu();
    cpu.settle();
    let expected = expected_cycles(case);

    // A step of MVN or MVP moves one byte, and the case moves all of them.
    let is_move = matches!(opcode, 0x44 | 0x54);
    let steps = if is_move { usize::from(case.initial.a) + 1 } else { 1 };
    let mut expected_samples = Vec::with_capacity(steps);
    for _ in 0..steps {
        cpu.step(memory);
        expected_samples.push(memory.cycles.len() - 1);
    }
    // WAI also samples before its first internal cycle.
    let mut next = Next::Instruction;
    match opcode {
        0xcb => {
            expected_samples.insert(0, 1);
            next = Next::Wait;
        }
        0xdb => {
            expected_samples.clear();
            next = Next::Stopped;
        }
        _ => {}
    }

    let mut after = case.expected.cpu();
    after.next = next;
    let mut result = Ok(());
    if cpu != after {
        result = Err(format!("registers: {cpu:x?}, and not {after:x?}"));
    } else if memory.cycles != expected {
        let at = (0..).find(|&at| memory.cycles.get(at) != expected.get(at)).unwrap_or(0);
        result = Err(format!(
            "cycle {at} (of {}): {:x?}, and not {:x?}",
            expected.len(),
            memory.cycles.get(at),
            expected.get(at)
        ));
    } else if memory.samples != expected_samples {
        result = Err(format!("sampled at {:?}, not {expected_samples:?}", memory.samples));
    }
    for &(address, value) in &case.expected.ram {
        let found = memory.bytes[address as usize];
        if result.is_ok() && found != value {
            result = Err(format!("memory at {address:06x}: {found:02x}, and not {value:02x}"));
        }
    }

    // Leave the memory as it was for the next case.
    for &(address, _) in case.initial.ram.iter().chain(&case.expected.ram) {
        memory.bytes[address as usize] = 0;
    }
    for cycle in &memory.cycles {
        if let Cycle::Write(address, _) = *cycle {
            memory.bytes[address as usize] = 0;
        }
    }
    result
}

/// Runs all cases of 16 opcodes in both modes.
fn run_opcodes(high: u8) {
    let Some(folder) = std::env::var_os("SNES_TESTS") else {
        println!("Not run: SNES_TESTS is not set. It is the folder with 65816/v1.");
        return;
    };
    let folder = Path::new(&folder).join("65816/v1");
    let mut memory = Memory { bytes: vec![0; 0x100_0000], cycles: Vec::new(), samples: Vec::new() };
    let (mut cases, mut failures) = (0, Vec::new());
    for opcode in (0..16).map(|low| high << 4 | low) {
        for mode in ["e", "n"] {
            let path = folder.join(format!("{opcode:02x}.{mode}.json"));
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let file: Vec<Case> = serde_json::from_str(&text)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let expected_count = if matches!(opcode, 0x44 | 0x54) { 100 } else { 10_000 };
            assert_eq!(file.len(), expected_count, "cases in {}", path.display());
            cases += file.len();
            let failed: Vec<(&str, String)> = file
                .iter()
                .filter_map(|case| {
                    run_case(opcode, case, &mut memory).err().map(|error| (case.name, error))
                })
                .collect();
            if let Some((name, error)) = failed.first() {
                let count = failed.len();
                failures.push(format!("{opcode:02x}.{mode}: {count} cases. {name}: {error}"));
                if std::env::var_os("SNES_TESTS_LIST").is_some() {
                    for (name, error) in &failed {
                        println!("{name}: {error}");
                    }
                }
            }
        }
    }
    println!("Opcodes {high:x}0 to {high:x}f: {cases} cases");
    assert!(failures.is_empty(), "cases that differ:\n{}", failures.join("\n"));
}

/// One test for each 16 opcodes, so that they run beside each other.
macro_rules! opcodes {
    ($($name:ident: $high:expr,)*) => {
        $(
            #[test]
            fn $name() {
                run_opcodes($high);
            }
        )*
    };
}

opcodes! {
    opcodes_00_to_0f_match_every_case: 0x0,
    opcodes_10_to_1f_match_every_case: 0x1,
    opcodes_20_to_2f_match_every_case: 0x2,
    opcodes_30_to_3f_match_every_case: 0x3,
    opcodes_40_to_4f_match_every_case: 0x4,
    opcodes_50_to_5f_match_every_case: 0x5,
    opcodes_60_to_6f_match_every_case: 0x6,
    opcodes_70_to_7f_match_every_case: 0x7,
    opcodes_80_to_8f_match_every_case: 0x8,
    opcodes_90_to_9f_match_every_case: 0x9,
    opcodes_a0_to_af_match_every_case: 0xa,
    opcodes_b0_to_bf_match_every_case: 0xb,
    opcodes_c0_to_cf_match_every_case: 0xc,
    opcodes_d0_to_df_match_every_case: 0xd,
    opcodes_e0_to_ef_match_every_case: 0xe,
    opcodes_f0_to_ff_match_every_case: 0xf,
}
