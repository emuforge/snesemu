//! Times the CPU on a simple bus, with a mixed program:
//!
//! ```sh
//! cargo run --release -p snes-65816 --locked --example speed
//! ```
//!
//! The program is 6,000 instructions and groups of them, chosen by numbers that look
//! random but are always the same, and it repeats. It is long, as a computer's CPU can
//! foresee the jumps of a short one. It changes the widths of A, and of X and Y, about
//! once in 40 choices. Its mix is made up, and is no measurement of games. **So use it
//! to compare two versions of this crate, and not to say how fast a game runs.** Only
//! compare on the same computer, several times, with both versions in turns. Time a copy
//! of one version against itself too, to see how much a difference has to be. **Try to
//! find out why one is faster before you believe it:** here, the order of the fields of
//! [`Cpu`] once changed more than what was being tried.
//!
//! It prints a hash of all registers and memory at the end. Two versions that do the same
//! have the same one. With `emulation`, it stays in emulation mode.

use std::time::Instant;

use snes_65816::{Bus, Cpu, Interrupts, Next, flag};

/// 128 KiB of memory, where the upper half of each bank cannot be written, with the SNES's
/// times for slow memory and for internal cycles.
struct Memory {
    bytes: Vec<u8>,
    clock: u64,
    inputs: Interrupts,
}

impl Bus for Memory {
    #[inline]
    fn read(&mut self, address: u32) -> u8 {
        self.clock += 8;
        self.bytes[address as usize & 0x1_ffff]
    }

    #[inline]
    fn write(&mut self, address: u32, value: u8) {
        self.clock += 8;
        if address & 0x8000 == 0 {
            self.bytes[address as usize & 0x1_ffff] = value;
        }
    }

    #[inline]
    fn idle(&mut self) {
        self.clock += 6;
    }

    #[inline]
    fn interrupts(&mut self) -> Interrupts {
        self.inputs
    }

    #[inline]
    fn acknowledge_nmi(&mut self) {
        self.inputs.nmi = false;
    }
}

/// Numbers that look random (xorshift).
struct Random(u32);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % limit
    }

    fn pick(&mut self, choices: &[u8]) -> u8 {
        choices[self.below(choices.len())]
    }
}

/// What ADC, LDA and so on have in common: their opcodes for `(d,x)`. The other modes
/// are a fixed distance from there. ORA, AND, EOR, ADC, STA, LDA, CMP, SBC.
const GROUP: [u8; 8] = [0x01, 0x21, 0x41, 0x61, 0x81, 0xa1, 0xc1, 0xe1];
const LOADS: [u8; 7] = [0x01, 0x21, 0x41, 0x61, 0xa1, 0xc1, 0xe1];

/// The address of the subroutines: RTS at the first, and RTL at the second.
const RTS: [u8; 2] = [0x00, 0xff];
const RTL: [u8; 3] = [0x01, 0xff, 0x00];

/// Writes the program, which starts at $008000 with 8-bit registers.
fn program(emulation: bool) -> Vec<u8> {
    let mut random = Random(0x6502_0816);
    let (mut a_wide, mut index_wide) = (false, false);
    let mut code = Vec::new();
    for _ in 0..6000 {
        let value = random.below(256) as u8;
        // Addresses from $1000 to $2FFF, and offsets that do not reach the pointers
        // in the direct page.
        let high = 0x10 + random.below(0x20) as u8;
        let offset = random.below(0x60) as u8;
        let pointer = 0x80 + 3 * random.below(8) as u8;
        match random.below(120) {
            0..14 => {
                code.extend([random.pick(&LOADS) + 0x08, value]);
                code.extend(a_wide.then_some(value ^ 0x5a));
            }
            14..34 => code.extend([random.pick(&GROUP) + 0x04, offset]),
            34..50 => code.extend([random.pick(&GROUP) + 0x0c, value, high]),
            50..58 => {
                let mode = random.pick(&[0x1c, 0x18]);
                code.extend([random.pick(&GROUP) + mode, value, high]);
            }
            58..62 => code.extend([random.pick(&GROUP) + 0x14, offset]),
            62..66 => code.extend([random.pick(&GROUP) + 0x0e, value, high, 0x01]),
            // [d], [d],y and (d),y.
            66..72 => {
                let mode = random.pick(&[0x06, 0x16, 0x10]);
                code.extend([random.pick(&GROUP) + mode, pointer]);
            }
            // LDX and LDY, with a small number.
            72..80 => {
                code.extend([random.pick(&[0xa2, 0xa0]), value]);
                code.extend(index_wide.then_some(0));
            }
            // INX, INY, DEX, DEY, TXA, TYA, XBA, INC, DEC, ASL, LSR, CLC, SEC.
            80..90 => code.push(random.pick(&[
                0xe8, 0xc8, 0xca, 0x88, 0x8a, 0x98, 0xeb, 0x1a, 0x3a, 0x0a, 0x4a, 0x18, 0x38,
            ])),
            // ASL, INC, DEC and TSB in memory.
            90..94 => code.extend([random.pick(&[0x06, 0xe6, 0xc6, 0x04]), offset]),
            94..96 => code.extend([random.pick(&[0x0e, 0xee, 0xce]), value, high]),
            // A branch over NOP.
            96..106 => {
                let branch = random.pick(&[0x10, 0x30, 0x90, 0xb0, 0xd0, 0xf0, 0x80]);
                code.extend([branch, 1, 0xea]);
            }
            // JSR and JSL.
            106..109 => code.extend([0x20, RTS[0], RTS[1]]),
            109..111 => code.extend([0x22, RTL[0], RTL[1], RTL[2]]),
            // PHA with PLA, PHX with PLX, and PHP with PLP.
            111..114 => code.extend([0x48, 0x68]),
            114..115 => code.extend([0xda, 0xfa]),
            115..117 => code.extend([0x08, 0x28]),
            // REP or SEP, for M and X.
            _ if emulation => code.push(0xea),
            _ => {
                let bits = random.pick(&[flag::M, flag::X, flag::M | flag::X]);
                let wide = random.below(2) == 0;
                a_wide = if bits & flag::M != 0 { wide } else { a_wide };
                index_wide = if bits & flag::X != 0 { wide } else { index_wide };
                code.extend([if wide { 0xc2 } else { 0xe2 }, bits]);
            }
        }
    }
    // It starts again with 8-bit registers: SEP #$30, JMP $8000.
    code.extend([0xe2, flag::M | flag::X, 0x4c, 0x00, 0x80]);
    code
}

fn machine(emulation: bool) -> (Cpu, Memory) {
    let mut bytes = vec![0; 0x2_0000];
    let code = program(emulation);
    assert!(0x8000 + code.len() < 0xff00, "the program has {} bytes", code.len());
    bytes[0x8000..0x8000 + code.len()].copy_from_slice(&code);
    bytes[0xff00] = 0x60; // RTS
    bytes[0xff01] = 0x6b; // RTL
    // D is $0300, and this has 24-bit pointers to $2000 and after that.
    for number in 0..8 {
        let at = 0x380 + 3 * number;
        bytes[at..at + 3].copy_from_slice(&[0x10, 0x20 + number as u8, 0x00]);
    }
    let cpu = Cpu {
        a: 0,
        x: 0,
        y: 0,
        s: 0x01ff,
        d: 0x0300,
        pc: 0x8000,
        pbr: 0,
        dbr: 0,
        p: flag::M | flag::X | flag::I,
        e: emulation,
        next: Next::Instruction,
    };
    (cpu, Memory { bytes, clock: 0, inputs: Interrupts::default() })
}

/// A hash of all registers, all memory and the time (FNV-1a).
fn hash(cpu: &Cpu, memory: &Memory) -> u64 {
    let words = [cpu.a, cpu.x, cpu.y, cpu.s, cpu.d, cpu.pc].map(u16::to_le_bytes);
    let rest = [cpu.pbr, cpu.dbr, cpu.p, u8::from(cpu.e), cpu.next as u8];
    let time = memory.clock.to_le_bytes();
    let bytes = words.as_flattened().iter().chain(&rest).chain(&time).chain(&memory.bytes);
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

fn main() {
    const STEPS: u64 = 200_000_000;
    let emulation = std::env::args().any(|argument| argument == "emulation");
    let (mut cpu, mut memory) = machine(emulation);
    let mut widths = [0_u64; 4];
    for _ in 0..1_000_000 {
        widths[usize::from(cpu.p >> 4 & 3)] += 1;
        cpu.step(&mut memory);
    }
    let [both, only_a, only_index, none] = widths.map(|steps| steps as f64 / 1e4);
    println!(
        "16 bits (first 1,000,000 steps): all {both:.0}%, A only {only_a:.0}%, \
         X and Y only {only_index:.0}%, none {none:.0}%"
    );

    let (mut cpu, mut memory) = machine(emulation);
    let start = Instant::now();
    for _ in 0..STEPS {
        cpu.step(&mut memory);
    }
    let seconds = start.elapsed().as_secs_f64();
    let millions = |count: u64| count as f64 / seconds / 1e6;
    println!(
        "{:.1} million instructions and {:.0} million master clocks a second. Hash: {:016x}",
        millions(STEPS),
        millions(memory.clock),
        hash(&cpu, &memory)
    );
}
