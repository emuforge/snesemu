//! SingleStepTests/spc700 (MIT), commit `67d15f492b2740964abd4efd1229e0ec9c342228`:
//! <https://github.com/SingleStepTests/spc700>
//!
//! The repository's description says "JSMoo-based": another emulator made these cases. They are no
//! measurement of a chip.
//!
//! # The known difference
//!
//! The loads with `[dp]+Y` ([`WAIT_MOVED`]) have the wait before the pointer is read here, as
//! cycle 3. In Bleakley's table (row 10), it is after the pointer, as cycle 5, and this crate
//! does that. Which one the chip does is not known, as no measurement was found. These cases for the store (D7) agree with the table. So the test requires that the
//! wait of each of these loads is cycle 3, moves it to cycle 5, and compares everything
//! as for other opcodes. No case is left out.
//!
//! `SNES_TESTS` is the folder that has its clone, as `spc700`. Run it in release:
//!
//! ```text
//! SNES_TESTS=... cargo test --release -p snes-spc700 --test single_step -- --nocapture
//! ```

use serde::Deserialize;
use snes_spc700::{Bus, Spc700};
use std::path::PathBuf;

/// `OR`, `AND`, `EOR`, `CMP`, `ADC`, `SBC` and `MOV` with `A,[dp]+Y`.
const WAIT_MOVED: [u8; 7] = [0x17, 0x37, 0x57, 0x77, 0x97, 0xB7, 0xF7];

#[derive(Deserialize)]
struct Case {
    name: String,
    initial: Registers,
    #[serde(rename = "final")]
    after: Registers,
    cycles: Vec<(Option<u16>, Option<u8>, String)>,
}

#[derive(Deserialize)]
struct Registers {
    pc: u16,
    a: u8,
    x: u8,
    y: u8,
    sp: u8,
    psw: u8,
    ram: Vec<(u16, u8)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Call {
    Read(u16, u8),
    Write(u16, u8),
    Idle,
}

struct Recorder {
    ram: Vec<u8>,
    calls: Vec<Call>,
}

impl Bus for Recorder {
    fn read(&mut self, addr: u16) -> u8 {
        let value = self.ram[usize::from(addr)];
        self.calls.push(Call::Read(addr, value));
        value
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.ram[usize::from(addr)] = value;
        self.calls.push(Call::Write(addr, value));
    }
    fn idle(&mut self) {
        self.calls.push(Call::Idle);
    }
}

/// How many reads the data gives no value for. They are of memory that a case does not set.
#[derive(Default)]
struct Seen {
    cycles: usize,
    reads_without_value: usize,
}

fn run(case: &Case, opcode: u8, bus: &mut Recorder, seen: &mut Seen) -> Result<(), String> {
    for &(addr, value) in &case.initial.ram {
        bus.ram[usize::from(addr)] = value;
    }
    let from = &case.initial;
    let mut cpu = Spc700::new(from.pc);
    (cpu.a, cpu.x, cpu.y, cpu.sp, cpu.psw) = (from.a, from.x, from.y, from.sp, from.psw);
    // SLEEP and STOP never end. Their cases stop after 7 cycles.
    let endless = matches!(opcode, 0xEF | 0xFF);
    for (number, (addr, value, kind)) in case.cycles.iter().enumerate() {
        bus.calls.clear();
        cpu.cycle(bus);
        let calls = &bus.calls[..];
        let right = match (kind.as_str(), addr, value, calls) {
            ("read", Some(a), Some(v), [Call::Read(b, w)]) => a == b && v == w,
            ("read", Some(a), None, [Call::Read(b, _)]) => {
                seen.reads_without_value += 1;
                a == b
            }
            ("write", Some(a), Some(v), [Call::Write(b, w)]) => a == b && v == w,
            ("wait", None, None, [Call::Idle]) => true,
            _ => false,
        };
        if !right {
            return Err(format!("cycle {number}: {calls:X?}, not {kind} {addr:X?} {value:X?}"));
        }
        let last = number + 1 == case.cycles.len();
        if cpu.at_instruction_start() != (last && !endless) {
            return Err(format!("it ended at the wrong cycle, or did not end, at {number}"));
        }
        seen.cycles += 1;
    }
    if cpu.is_halted() != endless {
        return Err("is_halted is wrong".into());
    }
    let to = &case.after;
    let got = (cpu.pc, cpu.a, cpu.x, cpu.y, cpu.sp, cpu.psw);
    let want = (to.pc, to.a, to.x, to.y, to.sp, to.psw);
    if got != want {
        return Err(format!("PC, A, X, Y, SP and PSW: {got:X?}, not {want:X?}"));
    }
    // Every write was compared above, so no other memory changed.
    for &(addr, value) in &to.ram {
        let got = bus.ram[usize::from(addr)];
        if got != value {
            return Err(format!("memory at {addr:04X}: {got:02X}, not {value:02X}"));
        }
    }
    Ok(())
}

#[test]
fn every_case_of_every_opcode_has_the_same_cycles_registers_and_memory() {
    let Some(root) = std::env::var_os("SNES_TESTS") else {
        println!("not run: SNES_TESTS is not set (see the top of tests/single_step.rs)");
        return;
    };
    let folder = PathBuf::from(root).join("spc700/v1");
    let mut bus = Recorder { ram: vec![0; 0x10000], calls: Vec::new() };
    let mut seen = Seen::default();
    let (mut cases, mut failed, mut moved) = (0, 0, 0);
    for opcode in 0..=255u8 {
        let path = folder.join(format!("{opcode:02x}.json"));
        let text = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut list: Vec<Case> = serde_json::from_slice(&text).expect("a file of cases");
        assert!(!list.is_empty(), "{opcode:02X} has no cases");
        if WAIT_MOVED.contains(&opcode) {
            for case in &mut list {
                let kinds: Vec<&str> = case.cycles.iter().map(|cycle| &cycle.2[..]).collect();
                assert_eq!(
                    kinds,
                    ["read", "read", "wait", "read", "read", "read"],
                    "{}",
                    case.name
                );
                let wait = case.cycles.remove(2);
                case.cycles.insert(4, wait);
                moved += 1;
            }
        }
        let mut wrong = 0;
        for case in &list {
            cases += 1;
            if let Err(error) = run(case, opcode, &mut bus, &mut seen) {
                wrong += 1;
                if wrong <= 3 {
                    println!("{}: {error}", case.name);
                }
            }
        }
        if wrong != 0 {
            println!("{opcode:02X}: {wrong} of {} cases differ", list.len());
        }
        failed += wrong;
    }
    println!(
        "{cases} cases and {} cycles compared, {failed} cases differ; {} reads had no value \
         to compare, and their address was compared",
        seen.cycles, seen.reads_without_value
    );
    println!("in {moved} of these cases, for {WAIT_MOVED:02X?}, the wait was moved (see the top)");
    assert_eq!(failed, 0);
}
