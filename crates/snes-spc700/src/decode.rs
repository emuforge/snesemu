//! Which addressing and access each opcode has.
//!
//! The opcodes are from fullsnes ("Load/Store", "ALU" and "Jump/Control Commands"), and how they
//! are grouped is from Bleakley, whose numbers are in brackets.

/// How an instruction finds [`Spc700::addr`](crate::Spc700::addr). The cycles are the ones
/// after the opcode's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Addressing {
    /// It needs none, or finds it as part of its access. No cycles.
    None,
    /// The byte after the opcode itself (16). No cycles.
    Immediate,
    /// `dp` (6). 1 cycle.
    Direct,
    /// `dp+X` (12). 2 cycles.
    DirectX,
    /// `dp+Y` (13). 2 cycles.
    DirectY,
    /// `!abs` (1). 2 cycles.
    Absolute,
    /// `!abs+X` (2 and 3). 3 cycles.
    AbsoluteX,
    /// `!abs+Y` (4). 3 cycles.
    AbsoluteY,
    /// `(X)` and `(X)+` (14). 1 cycle.
    IndirectX,
    /// `[dp+X]` (9). 4 cycles.
    IndexedIndirect,
    /// `[dp]+Y` (10). 4 cycles.
    IndirectIndexed,
    /// `dp,dp`, with the source read as the operand (7). 3 cycles.
    DirectDirect,
    /// `dp,#imm`, with the number as the operand (8). 2 cycles.
    DirectImmediate,
    /// `(X),(Y)`, with the byte at Y read as the operand (15). 2 cycles.
    IndirectIndirect,
    /// `mem.bit`: 13 bits of address, and the number of the bit as the operand (18). 2 cycles.
    MemoryBit,
}

/// What an instruction does after its [`Addressing`]. `R` is a read, `W` a write and `-` an idle
/// cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// One register or flag, or `MUL` or `DIV`: `R` of the next byte of the program, and the
    /// given number of idle cycles (5 and 17).
    Implied(u8),
    /// A register with a byte of memory: `R`.
    Load,
    /// `MOV A,(X)+`: `R-` (14b).
    LoadIncrement,
    /// A register or the operand to memory: `RW`, with a dummy read (fullsnes, "Memory Store").
    Store,
    /// `MOV (X)+,A`: `-W` (14b).
    StoreIncrement,
    /// `MOV dp,dp`: `W` (7b).
    StoreOperand,
    /// A byte in memory is changed: `RW`.
    Modify,
    /// `TSET1` and `TCLR1`: `RRW` (1e).
    TestAndModify,
    /// A byte in memory with the operand: `RW`, or `R-` for `CMP` (7a, 8 and 15).
    Combine,
    /// C becomes a bit in memory, or is combined with it: `R`, or `R-` (18a).
    BitToCarry,
    /// `MOV1 mem.bit,C`: `R-W` (18b).
    CarryToBit,
    /// `ADDW`, `SUBW` and `MOVW YA,dp`: `R-R` (6d).
    LoadWord,
    /// `CMPW`: `RR` (6c).
    CompareWord,
    /// `MOVW dp,YA`: `RWW` (6d).
    StoreWord,
    /// `INCW` and `DECW`: `RWRW` (6e).
    StepWord,
    /// A branch: `R`, and `--` if it is taken (19a).
    Branch,
    /// `BBS`, `BBC` and `CBNE`: `R-`, and then as [`Access::Branch`] (11 and 12c).
    TestBranch,
    /// `DBNZ dp`: `RW`, and then as [`Access::Branch`] (11).
    CountMemory,
    /// `DBNZ Y`: `R-`, and then as [`Access::Branch`] (19b).
    CountY,
    /// `JMP !abs`: `RR` (1c).
    Jump,
    /// `JMP [!abs+X]`: `RR` (2).
    JumpIndirect,
    /// `CALL`: `-WW--` (1b).
    Call,
    /// `PCALL`: `R-WW-` (20f).
    PageCall,
    /// `TCALL`: `R-WW-RR` (20e).
    TableCall,
    /// `BRK`: `RWWW-RR` (20a).
    Break,
    /// `RET`: `R-RR` (20g).
    Return,
    /// `RETI`: `R-RRR` (20b).
    ReturnInterrupt,
    /// `PUSH`: `RW-` (20c).
    Push,
    /// `POP`: `R-R` (20d).
    Pop,
    /// `SLEEP` and `STOP`: `R-` again and again. Bleakley does not have them, and the Wiki gives
    /// 3 and 2 cycles. In the tests, the pair goes on until their record ends.
    Halt,
}

/// The addressing and the access of each opcode.
pub static TABLE: [(Addressing, Access); 256] = {
    let mut table = [(Addressing::None, Access::Implied(0)); 256];
    let mut opcode = 0;
    while opcode < 256 {
        table[opcode] = decode(opcode as u8);
        opcode += 1;
    }
    table
};

const fn decode(opcode: u8) -> (Addressing, Access) {
    use Access::*;
    use Addressing::*;
    match opcode {
        // Single opcodes, among the regular columns below.
        0xC8 | 0xAD | 0xCD | 0x8D => (Immediate, Load),
        0x3E | 0x7E | 0xF8 | 0xEB => (Direct, Load),
        0x1E | 0x5E | 0xE9 | 0xEC => (Absolute, Load),
        0xF9 => (DirectY, Load),
        0xFB => (DirectX, Load),
        0xBF => (IndirectX, LoadIncrement),
        0xC4 | 0xCB | 0xD8 => (Direct, Store),
        0xD4 | 0xDB => (DirectX, Store),
        0xD9 => (DirectY, Store),
        0xC5 | 0xC9 | 0xCC => (Absolute, Store),
        0xD5 => (AbsoluteX, Store),
        0xD6 => (AbsoluteY, Store),
        0xC6 => (IndirectX, Store),
        0xC7 => (IndexedIndirect, Store),
        0xD7 => (IndirectIndexed, Store),
        0x8F => (DirectImmediate, Store),
        0xAF => (IndirectX, StoreIncrement),
        0xFA => (DirectDirect, StoreOperand),
        0x0E | 0x4E => (Absolute, TestAndModify),
        0x0A | 0x2A | 0x4A | 0x6A | 0x8A | 0xAA => (MemoryBit, BitToCarry),
        0xCA => (MemoryBit, CarryToBit),
        0xEA => (MemoryBit, Modify),
        0x7A | 0x9A | 0xBA => (Direct, LoadWord),
        0x5A => (Direct, CompareWord),
        0xDA => (Direct, StoreWord),
        0x1A | 0x3A => (Direct, StepWord),
        0x2F => (None, Branch),
        0x2E => (Direct, TestBranch),
        0xDE => (DirectX, TestBranch),
        0x6E => (Direct, CountMemory),
        0xFE => (None, CountY),
        0x5F => (None, Jump),
        0x1F => (AbsoluteX, JumpIndirect),
        0x3F => (Absolute, Call),
        0x4F => (None, PageCall),
        0x0F => (None, Break),
        0x6F => (None, Return),
        0x7F => (None, ReturnInterrupt),
        0x0D | 0x2D | 0x4D | 0x6D => (None, Push),
        0x8E | 0xAE | 0xCE | 0xEE => (None, Pop),
        0xEF | 0xFF => (None, Halt),
        // EI, DI, NOTC, DAS and DAA; XCN; MUL; DIV.
        0xA0 | 0xC0 | 0xED | 0xBE | 0xDF => (None, Implied(1)),
        0x9F => (None, Implied(3)),
        0xCF => (None, Implied(7)),
        0x9E => (None, Implied(10)),
        // The regular columns. Rows are by the high four bits.
        _ => match opcode & 0x1F {
            0x01 | 0x11 => (None, TableCall),
            0x02 | 0x12 => (Direct, Modify),
            0x03 | 0x13 => (Direct, TestBranch),
            0x10 => (None, Branch),
            0x04 => (Direct, Load),
            0x05 => (Absolute, Load),
            0x06 => (IndirectX, Load),
            0x07 => (IndexedIndirect, Load),
            0x08 => (Immediate, Load),
            0x14 => (DirectX, Load),
            0x15 => (AbsoluteX, Load),
            0x16 => (AbsoluteY, Load),
            0x17 => (IndirectIndexed, Load),
            0x09 => (DirectDirect, Combine),
            0x18 => (DirectImmediate, Combine),
            0x19 => (IndirectIndirect, Combine),
            0x0B => (Direct, Modify),
            0x1B => (DirectX, Modify),
            0x0C => (Absolute, Modify),
            // NOP and the flags (x0), and the registers (xC and xD).
            _ => (None, Implied(0)),
        },
    }
}
