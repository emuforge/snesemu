//! The processor: its registers, flags and instructions.
//!
//! The instructions are in Overload's table 2.4, their times in [`timing`](crate::timing).

use crate::bus::{Access, Cartridge};
use crate::tables::DATA_ROM;
use crate::{Cx4, RAM_SIZE, timing};

pub(crate) const MASK: u32 = 0xFF_FFFF;
const SIGN: u32 = 0x80_0000;
/// P has 15 bits.
pub(crate) const PAGE: u16 = 0x7FFF;
/// The registers that read and write the cartridge's ROM and RAM.
const ROM_PORT: u8 = 0x2E;
const RAM_PORT: u8 = 0x2F;
/// Registers $50 to $5F (Overload, table 3).
const CONSTANTS: [u32; 16] = [
    0x00_0000, 0xFF_FFFF, 0x00_FF00, 0xFF_0000, 0x00_FFFF, 0xFF_FF00, 0x80_0000, 0x7F_FFFF,
    0x00_8000, 0x00_7FFF, 0xFF_7FFF, 0xFF_FF7F, 0x01_0000, 0xFE_FFFF, 0x00_0100, 0x00_FEFF,
];

/// The flags (Overload, table 1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    /// Z: the result is 0.
    pub zero: bool,
    /// N: bit 23 of the result.
    pub negative: bool,
    /// T, which fullsnes calls C: a carry, or no borrow. Both sources say that it is an ordinary
    /// carry, although it is named "Greater Than".
    pub carry: bool,
    /// V: the signed result does not fit, "standard overflow" (Overload, 2018-09-06).
    pub overflow: bool,
}

/// Instructions that are not known, and that did nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unknown {
    /// How many there were. It stays at the highest number.
    pub count: u32,
    /// The last one.
    pub last: u16,
}

/// The registers. Registers of 24 bits have 0 above them. The numbers are those that instructions use
/// (Overload, tables 2 and 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cpu {
    /// The accumulator.
    pub a: u32,
    /// The flags.
    pub flags: Flags,
    /// $01: the high 24 bits of a product.
    pub mach: u32,
    /// $02: its low 24 bits.
    pub macl: u32,
    /// $03: the byte to or from the cartridge.
    pub mbr: u8,
    /// $08: what was read from the data ROM.
    pub romb: u32,
    /// $0C: three bytes to or from the data RAM.
    pub ramb: u32,
    /// $13: the address on the cartridge's bus.
    pub mar: u32,
    /// $1C: the base address in the data RAM (12 bits).
    pub dpr: u16,
    /// $28: P, the page that far jumps and calls go to (15 bits).
    pub p: u16,
    /// $60 to $6F, and again at $70: R0 to R15.
    pub r: [u32; 16],
    /// The stack. An entry has the page in bits 22-8, and where to go on in the lower ones.
    pub stack: [u32; 8],
    /// How many entries of the stack are used, modulo 8.
    pub depth: u8,
    /// The half of the cache that the program is in.
    pub half: u8,
    /// The page that the program is in (15 bits).
    pub page: u16,
    /// $20: IP, the next instruction in this page.
    pub ip: u8,
}

impl Default for Cpu {
    /// The values at a reset (Overload, tables 1 to 3).
    fn default() -> Self {
        Self {
            a: MASK,
            flags: Flags::default(),
            mach: 0,
            macl: 0,
            mbr: 0,
            romb: DATA_ROM[0],
            ramb: 0,
            mar: MASK,
            dpr: 0,
            p: 0x00FF,
            r: [0; 16],
            stack: [0; 8],
            depth: 0,
            half: 0,
            page: 0,
            ip: 0,
        }
    }
}

/// Where the program goes on.
enum Flow {
    Next,
    Skip,
    /// IP has been set, in the same page.
    Jump,
    /// To a page and an instruction in it, which can be in this page.
    Far(u16, u8),
    Halt,
}

impl Cpu {
    fn register(&self, number: u8) -> u32 {
        let number = number & 0x7F;
        if number >= 0x60 {
            return self.r[usize::from(number & 15)];
        }
        match number {
            0x01 => self.mach,
            0x02 => self.macl,
            0x03 => self.mbr.into(),
            0x08 => self.romb,
            0x0C => self.ramb,
            0x13 => self.mar,
            0x1C => self.dpr.into(),
            0x20 => self.ip.into(),
            0x28 => self.p.into(),
            0x50..=0x5F => CONSTANTS[usize::from(number & 15)],
            _ => 0,
        }
    }

    /// Returns whether it was IP.
    fn set_register(&mut self, number: u8, value: u32) -> bool {
        let number = number & 0x7F;
        match number {
            0x03 => self.mbr = value as u8,
            0x0C => self.ramb = value,
            0x13 => self.mar = value,
            0x1C => self.dpr = value as u16 & 0xFFF,
            0x20 => self.ip = value as u8,
            0x28 => self.p = value as u16 & PAGE,
            0x60.. => self.r[usize::from(number & 15)] = value,
            _ => {}
        }
        number == 0x20
    }

    /// The second operand: with bit 10 the low byte itself, and otherwise the register it names.
    fn operand(&self, op: u16) -> u32 {
        if op & 0x0400 != 0 { (op & 0xFF).into() } else { self.register(op as u8) }
    }

    /// The accumulator, shifted left by 0, 1, 8 or 16 bits (Overload, note 2).
    fn shifted(&self, op: u16) -> u32 {
        self.a << [0, 1, 8, 16][usize::from(op >> 8 & 3)] & MASK
    }

    /// How far to shift (Overload, note 3).
    fn count(&self, op: u16) -> u32 {
        let count = self.operand(op) & 0x1F;
        if count > 24 { 0 } else { count }
    }

    fn set_zn(&mut self, value: u32) {
        self.flags.zero = value == 0;
        self.flags.negative = value & SIGN != 0;
    }

    fn set_a(&mut self, value: u32) {
        self.a = value & MASK;
        self.set_zn(self.a);
    }

    fn add(&mut self, a: u32, b: u32) -> u32 {
        let sum = a + b;
        let result = sum & MASK;
        self.set_zn(result);
        self.flags.carry = sum > MASK;
        self.flags.overflow = !(a ^ b) & (a ^ result) & SIGN != 0;
        result
    }

    fn subtract(&mut self, a: u32, b: u32) -> u32 {
        let result = a.wrapping_sub(b) & MASK;
        self.set_zn(result);
        self.flags.carry = a >= b;
        self.flags.overflow = (a ^ b) & (a ^ result) & SIGN != 0;
        result
    }

    /// The conditions of jumps and calls, in the order of their instructions.
    fn condition(&self, number: u16) -> bool {
        match number {
            0 => true,
            1 => self.flags.zero,
            2 => self.flags.carry,
            3 => self.flags.negative,
            _ => self.flags.overflow,
        }
    }

    fn push(&mut self) {
        self.stack[usize::from(self.depth & 7)] = u32::from(self.page) << 8 | u32::from(self.ip);
        self.depth = (self.depth + 1) & 7;
    }

    fn pop(&mut self) -> Flow {
        self.depth = self.depth.wrapping_sub(1) & 7;
        let entry = self.stack[usize::from(self.depth)];
        Flow::Far((entry >> 8) as u16 & PAGE, entry as u8)
    }

    /// Where a jump or call that is taken goes: with bit 9, to the page in P.
    fn target(&mut self, op: u16) -> Flow {
        if op & 0x0200 != 0 {
            return Flow::Far(self.p, op as u8);
        }
        self.ip = op as u8;
        Flow::Jump
    }

    /// The address in the data RAM: the accumulator, or with bit 10 DPR and the low byte.
    fn ram_address(&self, op: u16) -> usize {
        let address =
            if op & 0x0400 != 0 { u32::from(self.dpr) + u32::from(op & 0xFF) } else { self.a };
        (address & 0xFFF) as usize
    }
}

impl Cx4 {
    /// Does one instruction, which begins in the cycle [`Cx4::now`].
    pub(crate) fn step(&mut self, cartridge: &mut Cartridge) {
        let at = self.cpu.ip;
        let op = self.cache[usize::from(self.cpu.half & 1)].words[usize::from(at)];
        self.cpu.ip = at.wrapping_add(1);
        match self.execute(op, cartridge) {
            Flow::Next => {
                self.now += timing::INSTRUCTION;
                if at == 0xFF {
                    self.end_of_page();
                }
            }
            Flow::Skip => {
                self.now += 2 * timing::INSTRUCTION;
                // The skipped instruction can be the last in this page or the first in the next.
                self.cpu.ip = at.wrapping_add(2);
                if at >= 0xFE {
                    self.end_of_page();
                }
            }
            Flow::Jump => self.now += timing::JUMP,
            Flow::Far(page, ip) => {
                self.now += timing::JUMP;
                self.cpu.ip = ip;
                self.enter(page);
            }
            Flow::Halt => {
                self.now += timing::INSTRUCTION;
                self.stop();
            }
        }
    }

    #[inline]
    fn execute(&mut self, op: u16, cartridge: &mut Cartridge) -> Flow {
        let cpu = &mut self.cpu;
        match op >> 8 {
            0x00..=0x03 => {}
            0x08 | 0x0A | 0x0C | 0x0E | 0x10 | 0x12 | 0x14 | 0x16 | 0x18 | 0x1A => {
                if cpu.condition((op >> 10) - 2) {
                    return cpu.target(op);
                }
            }
            // Only $1C00 was tested. That the low bits do nothing is a guess, from $3C and $40.
            0x1C..=0x1F => self.wait_for_access(),
            0x24..=0x27 => {
                let flags = cpu.flags;
                let flag = [flags.overflow, flags.carry, flags.zero, flags.negative];
                if flag[usize::from(op >> 8 & 3)] == (op & 1 != 0) {
                    return Flow::Skip;
                }
            }
            0x28 | 0x2A | 0x2C | 0x2E | 0x30 | 0x32 | 0x34 | 0x36 | 0x38 | 0x3A => {
                if cpu.condition((op >> 10) - 10) {
                    cpu.push();
                    return cpu.target(op);
                }
            }
            0x3C..=0x3F => return cpu.pop(),
            0x40..=0x43 => cpu.mar = cpu.mar.wrapping_add(1) & MASK,
            0x48..=0x4F => {
                cpu.subtract(cpu.operand(op), cpu.shifted(op));
            }
            0x50..=0x57 => {
                cpu.subtract(cpu.shifted(op), cpu.operand(op));
            }
            0x59 => cpu.set_a(cpu.a as u8 as i8 as u32),
            0x5A => cpu.set_a(cpu.a as u16 as i16 as u32),
            0x60 | 0x64 => cpu.a = cpu.operand(op),
            0x61 => return self.load_mbr(op as u8, cartridge),
            0x65 => cpu.mbr = op as u8,
            0x62 => cpu.mar = cpu.r[usize::from(op & 15)],
            0x66 => cpu.mar = (op & 0xFF).into(),
            0x63 => cpu.p = cpu.r[usize::from(op & 15)] as u16 & PAGE,
            0x67 => cpu.p = op & 0xFF,
            0x68..=0x6A | 0x6C..=0x6E => {
                let value = self.ram.get(cpu.ram_address(op)).copied().unwrap_or(0);
                let shift = (op >> 8 & 3) * 8;
                cpu.ramb = cpu.ramb & !(0xFF << shift) | u32::from(value) << shift;
            }
            0x70..=0x73 => cpu.romb = DATA_ROM[(cpu.a & 0x3FF) as usize],
            0x74..=0x77 => cpu.romb = DATA_ROM[usize::from(op & 0x3FF)],
            0x7C => cpu.p = cpu.p & 0x7F00 | op & 0xFF,
            0x7D => cpu.p = cpu.p & 0x00FF | (op & 0x7F) << 8,
            0x80..=0x87 => cpu.a = cpu.add(cpu.shifted(op), cpu.operand(op)),
            0x88..=0x8F => cpu.a = cpu.subtract(cpu.operand(op), cpu.shifted(op)),
            0x90..=0x97 => cpu.a = cpu.subtract(cpu.shifted(op), cpu.operand(op)),
            0x98..=0x9F => {
                let signed = |value: u32| i64::from((value << 8) as i32 >> 8);
                let product = signed(cpu.a) * signed(cpu.operand(op));
                cpu.mach = (product >> 24) as u32 & MASK;
                cpu.macl = product as u32 & MASK;
            }
            // All 24 bits are inverted, also those above a low byte (Overload, 2018-09-06).
            0xA0..=0xA7 => cpu.set_a(cpu.shifted(op) ^ !cpu.operand(op)),
            0xA8..=0xAF => cpu.set_a(cpu.shifted(op) ^ cpu.operand(op)),
            0xB0..=0xB7 => cpu.set_a(cpu.shifted(op) & cpu.operand(op)),
            0xB8..=0xBF => cpu.set_a(cpu.shifted(op) | cpu.operand(op)),
            0xC0..=0xC7 => cpu.set_a(cpu.a >> cpu.count(op)),
            0xC8..=0xCF => cpu.set_a(((cpu.a << 8) as i32 >> 8 >> cpu.count(op)) as u32),
            0xD0..=0xD7 => {
                let count = cpu.count(op);
                cpu.set_a(cpu.a >> count | cpu.a << (24 - count));
            }
            0xD8..=0xDF => cpu.set_a(cpu.a << cpu.count(op)),
            0xE0 => {
                if cpu.set_register(op as u8, cpu.a) {
                    return Flow::Jump;
                }
            }
            0xE1 => return self.store_mbr(op as u8, cartridge),
            0xE8..=0xEA | 0xEC..=0xEE => {
                let address = cpu.ram_address(op);
                if address < RAM_SIZE {
                    self.ram[address] = (cpu.ramb >> ((op >> 8 & 3) * 8)) as u8;
                }
            }
            0xF0..=0xF3 => std::mem::swap(&mut cpu.a, &mut cpu.r[usize::from(op & 15)]),
            0xF8..=0xFB => {
                cpu.a = 0;
                cpu.dpr = 0;
                cpu.p = 0;
                cpu.ramb = 0;
            }
            0xFC.. => return Flow::Halt,
            _ => {
                self.unknown.count = self.unknown.count.saturating_add(1);
                self.unknown.last = op;
            }
        }
        Flow::Next
    }

    /// `$61xx`: MBR gets a byte from R0 to R15, or from the cartridge when it is there. It gets 0
    /// from all others (Overload, 2019-11-22).
    fn load_mbr(&mut self, number: u8, cartridge: &mut Cartridge) -> Flow {
        match number & 0x7F {
            port @ (ROM_PORT | RAM_PORT) => self.access(port, false, cartridge),
            0x60.. => self.cpu.mbr = self.cpu.register(number) as u8,
            _ => self.cpu.mbr = 0,
        }
        Flow::Next
    }

    /// `$E1xx`: the byte in MBR goes to R0 to R15, or to the cartridge's RAM.
    fn store_mbr(&mut self, number: u8, cartridge: &mut Cartridge) -> Flow {
        match number & 0x7F {
            RAM_PORT => self.access(RAM_PORT, true, cartridge),
            0x60.. => {
                self.cpu.set_register(number, self.cpu.mbr.into());
            }
            _ => {}
        }
        Flow::Next
    }

    /// Begins an access to the cartridge, in this cycle or when the last one is done.
    fn access(&mut self, port: u8, writes: bool, cartridge: &mut Cartridge) {
        if let Some(last) = self.access {
            self.now = self.now.max(last.ready);
            self.finish_access(cartridge);
        }
        let waitstates =
            if port == ROM_PORT { self.ports.rom_wait() } else { self.ports.ram_wait() };
        let ready = self.now + timing::cartridge(waitstates);
        let write = writes.then_some(self.cpu.mbr);
        self.access = Some(Access { address: self.cpu.mar, write, ready });
    }

    /// `$1C00`. With the cycle of the instruction itself, it ends when the data is there.
    fn wait_for_access(&mut self) {
        if let Some(access) = self.access {
            self.now = self.now.max(access.ready - timing::INSTRUCTION);
        }
    }
}
