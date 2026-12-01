//! How many cycles the processor does in a second, on one core, with memory alone behind the bus.
//!
//! ```text
//! cargo run --release -p snes-spc700 --example speed
//! ```
//!
//! The work is a loop of 19 instructions with a subroutine, which has most kinds of addressing.
//! Each cycle is its own call to `Spc700::cycle`. The timers and the rest of the sound side are
//! not in it. It prints each of 9 runs, the median, and a checksum, which is the same when the
//! same work was done.

use snes_spc700::{Bus, Spc700};
use std::time::Instant;

struct Ram(Box<[u8; 0x10000]>);

impl Bus for Ram {
    #[inline]
    fn read(&mut self, addr: u16) -> u8 {
        self.0[usize::from(addr)]
    }
    #[inline]
    fn write(&mut self, addr: u16, value: u8) {
        self.0[usize::from(addr)] = value;
    }
    #[inline]
    fn idle(&mut self) {}
}

#[rustfmt::skip]
const LOOP: [u8; 38] = [
    0xF4, 0x20,       // MOV A,$20+X
    0x88, 0x13,       // ADC A,#$13
    0xD4, 0x20,       // MOV $20+X,A
    0xF5, 0x00, 0x10, // MOV A,!$1000+X
    0x7A, 0x30,       // ADDW YA,$30
    0xDA, 0x32,       // MOVW $32,YA
    0xF7, 0x40,       // MOV A,[$40]+Y
    0x1C,             // ASL A
    0x2D,             // PUSH A
    0xEE,             // POP Y
    0xCF,             // MUL YA
    0x62, 0x50,       // SET1 $50.3
    0x73, 0x50, 0x00, // BBC $50.3,+0
    0x3F, 0x00, 0x05, // CALL !$0500
    0x68, 0x80,       // CMP A,#$80
    0xB0, 0x00,       // BCS +0
    0x3D,             // INC X
    0x8F, 0x55, 0x51, // MOV $51,#$55
    0x5F, 0x00, 0x04, // JMP !$0400
];
/// `INC !$1100` and `RET`.
const SUBROUTINE: [u8; 4] = [0xAC, 0x00, 0x11, 0x6F];
const CYCLES: u64 = 500_000_000;

fn main() {
    let mut rates = Vec::new();
    for _ in 0..9 {
        let mut ram = Ram(Box::new([0; 0x10000]));
        ram.0[0x0400..0x0400 + LOOP.len()].copy_from_slice(&LOOP);
        ram.0[0x0500..0x0504].copy_from_slice(&SUBROUTINE);
        let mut cpu = Spc700::new(0x0400);
        cpu.sp = 0xEF;
        let start = Instant::now();
        for _ in 0..CYCLES {
            cpu.cycle(&mut ram);
        }
        let rate = CYCLES as f64 / start.elapsed().as_secs_f64() / 1e6;
        let pc = cpu.pc.to_le_bytes();
        let registers = [cpu.a, cpu.x, cpu.y, cpu.sp, cpu.psw, cpu.step];
        let bytes = ram.0.iter().chain(&registers).chain(&pc).copied();
        let sum = bytes.fold(0u64, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte.into()));
        println!("{rate:.1} million cycles a second, checksum {sum:016x}");
        rates.push(rate);
    }
    rates.sort_by(f64::total_cmp);
    let median = rates[rates.len() / 2];
    println!("median: {median:.1} million, {:.0} times the chip's 1.024 million", median / 1.024);
}
