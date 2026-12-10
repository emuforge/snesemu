//! The instructions.
//!
//! (fullsnes, "GSU-n CPU MOV Opcodes", "CPU ALU Opcodes" and "CPU JMP and Prefix Opcodes".)
//!
//! While an instruction runs, the byte after it is fetched. So R15 is the address of that
//! byte, and it is run even when the instruction jumps. This is the delay slot. If that is an
//! instruction with operands, they come from where the jump goes.

use crate::memory::{Log, Memory};
use crate::{Gsu, Prefix};

pub(crate) const STOP: u8 = 0x00;
pub(crate) const NOP: u8 = 0x01;
pub(crate) const CACHE: u8 = 0x02;

const ALT1: u8 = 1;
const ALT2: u8 = 2;
const ALT3: u8 = 3;

/// How many bytes follow an opcode. No prefix changes this.
pub(crate) const fn operands(opcode: u8) -> u8 {
    match opcode {
        0x05..=0x0f | 0xa0..=0xaf => 1,
        0xf0..=0xff => 2,
        _ => 0,
    }
}

/// What opcodes do, so that finding it takes only one jump. The names are those of the first instruction
/// in [`Gsu::step`].
#[derive(Clone, Copy)]
enum Kind {
    Stop,
    Nop,
    Cache,
    Lsr,
    Rol,
    Branch,
    To,
    With,
    Store,
    Loop,
    Alt,
    Load,
    Plot,
    Swap,
    Colour,
    Not,
    Add,
    Subtract,
    Merge,
    And,
    Multiply,
    StoreBack,
    Link,
    Sex,
    Asr,
    Ror,
    Jump,
    Lob,
    LongMultiply,
    ByteOperand,
    From,
    Hib,
    Or,
    Inc,
    Getc,
    Dec,
    Getb,
    WordOperand,
}

const KINDS: [Kind; 256] = {
    let mut kinds = [Kind::Nop; 256];
    let mut opcode = 0;
    while opcode < 256 {
        kinds[opcode] = match opcode as u8 {
            STOP => Kind::Stop,
            NOP => Kind::Nop,
            CACHE => Kind::Cache,
            0x03 => Kind::Lsr,
            0x04 => Kind::Rol,
            0x05..=0x0f => Kind::Branch,
            0x10..=0x1f => Kind::To,
            0x20..=0x2f => Kind::With,
            0x30..=0x3b => Kind::Store,
            0x3c => Kind::Loop,
            0x3d..=0x3f => Kind::Alt,
            0x40..=0x4b => Kind::Load,
            0x4c => Kind::Plot,
            0x4d => Kind::Swap,
            0x4e => Kind::Colour,
            0x4f => Kind::Not,
            0x50..=0x5f => Kind::Add,
            0x60..=0x6f => Kind::Subtract,
            0x70 => Kind::Merge,
            0x71..=0x7f => Kind::And,
            0x80..=0x8f => Kind::Multiply,
            0x90 => Kind::StoreBack,
            0x91..=0x94 => Kind::Link,
            0x95 => Kind::Sex,
            0x96 => Kind::Asr,
            0x97 => Kind::Ror,
            0x98..=0x9d => Kind::Jump,
            0x9e => Kind::Lob,
            0x9f => Kind::LongMultiply,
            0xa0..=0xaf => Kind::ByteOperand,
            0xb0..=0xbf => Kind::From,
            0xc0 => Kind::Hib,
            0xc1..=0xcf => Kind::Or,
            0xd0..=0xde => Kind::Inc,
            0xdf => Kind::Getc,
            0xe0..=0xee => Kind::Dec,
            0xef => Kind::Getb,
            0xf0..=0xff => Kind::WordOperand,
        };
        opcode += 1;
    }
    kinds
};

const STEP_PLAIN: u8 = 0;
const STEP_STATUS: u8 = 1;
const STEP_STOP: u8 = 2;

impl Gsu {
    /// Runs instructions that start before `end`, until one is STOP or the log has no room.
    /// If the GSU waits for a bus, time passes until `end`.
    pub(crate) fn run<L: Log>(&mut self, end: u64, memory: &mut Memory<'_, L>) {
        if self.stopping {
            return;
        }
        if self.filled == 0 && self.is_cached(self.r[15]) {
            self.update_fast_cache(self.r[15], memory);
        }
        if self.ron() && self.ran() {
            self.run_inner::<L, true>(end, memory);
        } else {
            self.run_inner::<L, false>(end, memory);
        }
    }

    fn run_inner<L: Log, const BUSES: bool>(&mut self, end: u64, memory: &mut Memory<'_, L>) {
        while self.clock < end && memory.log.has_room() {
            if !BUSES && self.blocked() {
                self.clock = end;
                return;
            }
            let began = self.clock;
            let outcome = self.step(memory);
            if outcome != STEP_PLAIN {
                memory.log.did(began, self);
                if outcome == STEP_STOP {
                    break;
                }
            }
        }
    }

    /// Ends STOP when its time has come: GO is cleared, and the interrupt flag is set, also when
    /// CFGR keeps it from the main processor.
    ///
    /// **Guesses:** the byte after STOP, which was fetched, is never run, also when SFR starts
    /// the GSU again. R15 is the one after it, as fullsnes says. What the buffers still write
    /// is written.
    pub(crate) fn end_stop(&mut self, clock: u64) {
        if self.stopping && self.clock <= clock {
            self.halt();
            self.irq = true;
        }
    }

    /// Clears GO.
    pub(crate) fn halt(&mut self) {
        self.running = false;
        self.stopping = false;
        self.pipe = NOP;
        self.prefix = Prefix::default();
        self.filled = 0;
    }

    /// Runs one instruction. Each prefix is one. Returns `STEP_PLAIN` if neither SFR's low-byte
    /// flags nor the ROM buffer state changed, `STEP_STATUS` if either may have changed, or
    /// `STEP_STOP` for STOP.
    #[inline(always)]
    fn step<L: Log>(&mut self, memory: &mut Memory<'_, L>) -> u8 {
        let opcode = self.pipe;
        self.pipe = self.fetch(memory);

        let cycle = memory.pace.cycle;
        // All instructions but prefixes and branches end all prefixes.
        let prefix = std::mem::take(&mut self.prefix);
        let Prefix { source: from, target, alt, with } = prefix;
        let source = self.register(from);
        let n = opcode & 0xf;
        let mut outcome = if L::TRACK_PREFIX && (prefix.alt != 0 || prefix.with) {
            STEP_STATUS
        } else {
            STEP_PLAIN
        };

        // No arm has a condition, so this is one jump. The same with opcodes was a few comparisons and
        // then a jump, and took 9% more time in all of a game.
        match KINDS[opcode as usize] {
            Kind::Stop => {
                self.stopping = true;
                self.r[15] = self.r[15].wrapping_add(1);
                return STEP_STOP;
            }
            Kind::Nop => {}
            Kind::Cache => self.move_cache(memory),
            // LSR
            Kind::Lsr => {
                self.carry = source & 1 != 0;
                self.result(target, source >> 1, memory);
                outcome = STEP_STATUS;
            }
            // ROL
            Kind::Rol => {
                let value = source << 1 | u16::from(self.carry);
                self.carry = source & 0x8000 != 0;
                self.result(target, value, memory);
                outcome = STEP_STATUS;
            }
            // BRA, BGE, BLT, BNE, BEQ, BPL, BMI, BCC, BCS, BVC, BVS
            Kind::Branch => {
                self.prefix = prefix;
                let distance = self.operand(memory) as i8;
                let taken = match opcode {
                    0x05 => true,
                    0x06 => self.sign == self.overflow,
                    0x07 => self.sign != self.overflow,
                    0x08 => !self.zero,
                    0x09 => self.zero,
                    0x0a => !self.sign,
                    0x0b => self.sign,
                    0x0c => !self.carry,
                    0x0d => self.carry,
                    0x0e => !self.overflow,
                    _ => self.overflow,
                };
                if taken {
                    self.jump(self.r[15].wrapping_add_signed(distance.into()));
                }
            }
            // MOVE, after WITH, and TO
            Kind::To => {
                if with {
                    self.set(n, source, memory);
                    if n == 14 {
                        outcome = STEP_STATUS;
                    }
                } else {
                    self.prefix = Prefix { target: n, ..prefix };
                }
            }
            // WITH
            Kind::With => {
                self.prefix = Prefix { source: n, target: n, with: true, alt };
                if L::TRACK_PREFIX {
                    outcome = STEP_STATUS;
                }
            }
            // STW, STB
            Kind::Store => {
                let address = self.register(n);
                if alt & ALT1 == 0 {
                    self.store_word(address, source, memory);
                } else {
                    self.begin_store(address, 1, memory);
                    memory.write_ram(self.ram_offset(address), source as u8);
                }
            }
            // LOOP
            Kind::Loop => {
                let count = self.register(12).wrapping_sub(1);
                self.set(12, count, memory);
                self.sign_and_zero(count);
                if count != 0 {
                    self.jump(self.register(13));
                }
                outcome = STEP_STATUS;
            }
            // ALT1, ALT2, ALT3. They are added to what is there.
            Kind::Alt => {
                self.prefix = Prefix { alt: alt | (n - 0xc), ..prefix };
                if L::TRACK_PREFIX {
                    outcome = STEP_STATUS;
                }
            }
            // LDW, LDB
            Kind::Load => {
                let address = self.register(n);
                let value = if alt & ALT1 == 0 {
                    self.load_word(address, memory)
                } else {
                    self.ram_address = address;
                    self.wait_for_ram();
                    self.clock += memory.pace.access + cycle;
                    memory.read_ram(self.ram_offset(address)).into()
                };
                self.set(target, value, memory);
                if target == 14 {
                    outcome = STEP_STATUS;
                }
            }
            // PLOT, RPIX. fullsnes does not know if RPIX ever sets the sign. The whole result is
            // below $100, so it does not here. (A guess.)
            Kind::Plot => {
                if alt & ALT1 == 0 {
                    self.plot(memory);
                } else {
                    let value = self.read_pixel(memory).into();
                    self.result(target, value, memory);
                    outcome = STEP_STATUS;
                }
            }
            // SWAP
            Kind::Swap => {
                self.result(target, source.swap_bytes(), memory);
                outcome = STEP_STATUS;
            }
            // COLOR, CMODE
            Kind::Colour => {
                if alt & ALT1 == 0 {
                    self.set_colour(source as u8);
                } else {
                    self.por = source as u8 & 0x1f;
                }
            }
            // NOT
            Kind::Not => {
                self.result(target, !source, memory);
                outcome = STEP_STATUS;
            }
            // ADD, ADC
            Kind::Add => {
                let carry = alt & ALT1 != 0 && self.carry;
                let value = self.add(source, self.number(n, alt), carry);
                self.set(target, value, memory);
                outcome = STEP_STATUS;
            }
            // SUB, SBC, SUB #n and CMP, which is SUB without its result. Only SUB has a #n.
            Kind::Subtract => {
                let right = if alt == ALT2 { n.into() } else { self.register(n) };
                let no_borrow = alt != ALT1 || self.carry;
                let value = self.add(source, !right, no_borrow);
                if alt != ALT3 {
                    self.set(target, value, memory);
                }
                outcome = STEP_STATUS;
            }
            // MERGE. Zero means that some of the bits are set.
            Kind::Merge => {
                let value = self.register(7) & 0xff00 | self.register(8) >> 8;
                self.sign = value & 0x8080 != 0;
                self.overflow = value & 0xc0c0 != 0;
                self.carry = value & 0xe0e0 != 0;
                self.zero = value & 0xf0f0 != 0;
                self.set(target, value, memory);
                outcome = STEP_STATUS;
            }
            // AND, BIC
            Kind::And => {
                let right = self.number(n, alt);
                let right = if alt & ALT1 == 0 { right } else { !right };
                self.result(target, source & right, memory);
                outcome = STEP_STATUS;
            }
            // MULT, UMULT
            Kind::Multiply => {
                let right = self.number(n, alt) as u8;
                let left = source as u8;
                let value = if alt & ALT1 == 0 {
                    (i16::from(left as i8) * i16::from(right as i8)) as u16
                } else {
                    u16::from(left) * u16::from(right)
                };
                self.clock += if self.multiplies_fast() { 0 } else { cycle };
                self.result(target, value, memory);
                outcome = STEP_STATUS;
            }
            // SBK. **Guesses:** all loads and stores remember their address, and RAMBR is
            // as it is now. fullsnes says "probably" for the first, and that the second is unknown.
            Kind::StoreBack => self.store_word(self.ram_address, source, memory),
            // LINK
            Kind::Link => self.set(11, self.r[15].wrapping_add(n.into()), memory),
            // SEX
            Kind::Sex => {
                self.result(target, source as i8 as u16, memory);
                outcome = STEP_STATUS;
            }
            // ASR, DIV2
            Kind::Asr => {
                self.carry = source & 1 != 0;
                let half = (source as i16 >> 1) as u16;
                let value = if alt & ALT1 != 0 && source == 0xffff { 0 } else { half };
                self.result(target, value, memory);
                outcome = STEP_STATUS;
            }
            // ROR
            Kind::Ror => {
                let value = source >> 1 | u16::from(self.carry) << 15;
                self.carry = source & 1 != 0;
                self.result(target, value, memory);
                outcome = STEP_STATUS;
            }
            // JMP, LJMP
            Kind::Jump => {
                if alt & ALT1 == 0 {
                    self.jump(self.register(n));
                } else {
                    self.pbr = self.register(n) as u8;
                    memory.fast_len = 0;
                    self.empty_cache(source);
                    self.jump(source);
                }
            }
            // LOB, whose sign is bit 7
            Kind::Lob => {
                let value = source & 0xff;
                self.set(target, value, memory);
                self.sign = value & 0x80 != 0;
                self.zero = value == 0;
                outcome = STEP_STATUS;
            }
            // FMULT, LMULT
            Kind::LongMultiply => {
                let product = i32::from(source as i16) * i32::from(self.register(6) as i16);
                let high = (product >> 16) as u16;
                self.clock += cycle * if self.multiplies_fast() { 3 } else { 7 };
                // **Guesses:** the carry is the highest bit that the result leaves out, as if the
                // product were shifted by 16. LMULT has the same flags. fullsnes only says
                // which flags change.
                self.carry = product & 0x8000 != 0;
                self.sign_and_zero(high);
                if alt & ALT1 != 0 {
                    // With Dreg = R4, the high word stays.
                    self.set(4, product as u16, memory);
                    self.set(target, high, memory);
                } else if target != 4 {
                    // FMULT "reportedly" leaves R4 as it is.
                    self.set(target, high, memory);
                }
                outcome = STEP_STATUS;
            }
            // IBT, LMS, SMS
            Kind::ByteOperand => {
                let operand = self.operand(memory);
                self.move_memory(n, alt, u16::from(operand) * 2, operand as i8 as u16, memory);
                if n == 14 {
                    outcome = STEP_STATUS;
                }
            }
            // MOVES, after WITH, and FROM
            Kind::From => {
                if with {
                    let value = self.register(n);
                    self.overflow = value & 0x80 != 0;
                    self.result(target, value, memory);
                    outcome = STEP_STATUS;
                } else {
                    self.prefix = Prefix { source: n, ..prefix };
                }
            }
            // HIB, whose sign is bit 7
            Kind::Hib => {
                let value = source >> 8;
                self.set(target, value, memory);
                self.sign = value & 0x80 != 0;
                self.zero = value == 0;
                outcome = STEP_STATUS;
            }
            // OR, XOR
            Kind::Or => {
                let right = self.number(n, alt);
                let value = if alt & ALT1 == 0 { source | right } else { source ^ right };
                self.result(target, value, memory);
                outcome = STEP_STATUS;
            }
            // INC
            Kind::Inc => {
                self.result(n, self.register(n).wrapping_add(1), memory);
                outcome = STEP_STATUS;
            }
            // GETC, RAMB, ROMB
            Kind::Getc => match alt {
                // It waits for the RAM buffer, so that this still goes to the old bank.
                ALT2 => {
                    self.clock = self.clock.max(self.store_ready);
                    self.rambr = source as u8 & 1;
                }
                // It waits for the ROM buffer, which keeps the byte of the old bank.
                ALT3 => {
                    self.wait_for_rom();
                    self.rombr = source as u8;
                }
                _ => {
                    let value = self.rom_buffer(memory);
                    self.set_colour(value);
                }
            },
            // DEC
            Kind::Dec => {
                self.result(n, self.register(n).wrapping_sub(1), memory);
                outcome = STEP_STATUS;
            }
            // GETB, GETBH, GETBL, GETBS. **The other byte is Sreg's.** fullsnes says that it is
            // Dreg's, but games show that it is not. With Dreg's, Dirt Racer, Dirt Trax FX, Doom
            // and Yoshi's Island stop early or show a blank screen. With Sreg's, all four go on, and
            // the pictures of Star Fox, Vortex and Winter Gold stay as many. It was the only
            // difference between these runs.
            Kind::Getb => {
                let value = self.rom_buffer(memory);
                let value = match alt {
                    ALT1 => u16::from(value) << 8 | source & 0xff,
                    ALT2 => source & 0xff00 | u16::from(value),
                    ALT3 => value as i8 as u16,
                    _ => value.into(),
                };
                self.set(target, value, memory);
                if target == 14 {
                    outcome = STEP_STATUS;
                }
            }
            // IWT, LM, SM
            Kind::WordOperand => {
                let low = self.operand(memory);
                let value = u16::from_le_bytes([low, self.operand(memory)]);
                self.move_memory(n, alt, value, value, memory);
                if n == 14 {
                    outcome = STEP_STATUS;
                }
            }
        }

        self.r[15] = self.r[15].wrapping_add(1);
        outcome
    }

    /// The next byte of an instruction. The one after it is fetched.
    #[inline]
    fn operand<L: Log>(&mut self, memory: &mut Memory<'_, L>) -> u8 {
        let value = self.pipe;
        self.r[15] = self.r[15].wrapping_add(1);
        self.pipe = self.fetch(memory);
        value
    }

    #[inline]
    fn register(&self, n: u8) -> u16 {
        self.r[n as usize & 0xf]
    }

    /// The right side of an operation that has a form with a number: ALT2 and ALT3.
    #[inline]
    fn number(&self, n: u8, alt: u8) -> u16 {
        if alt & ALT2 != 0 { n.into() } else { self.register(n) }
    }

    /// Goes on somewhere else after the next byte. [`Gsu::step`] adds 1 to R15 at its end.
    #[inline]
    fn jump(&mut self, address: u16) {
        self.r[15] = address.wrapping_sub(1);
    }

    /// Writes to a register. R15 jumps, and R14 makes the ROM buffer read.
    #[inline]
    fn set<L: Log>(&mut self, n: u8, value: u16, memory: &Memory<'_, L>) {
        self.r[n as usize & 0xf] = value;
        if n >= 14 {
            if n == 15 {
                self.jump(value);
            } else if n == 14 {
                self.read_rom_buffer(memory.pace.rom_buffer());
            }
        }
    }

    /// As [`Gsu::set`], and the sign and zero flags are the value's.
    #[inline]
    fn result<L: Log>(&mut self, n: u8, value: u16, memory: &Memory<'_, L>) {
        self.set(n, value, memory);
        self.sign_and_zero(value);
    }

    #[inline]
    fn sign_and_zero(&mut self, value: u16) {
        self.sign = value & 0x8000 != 0;
        self.zero = value == 0;
    }

    /// Adds, with all flags. A subtraction adds the inverse, and a carry means no borrow.
    #[inline]
    fn add(&mut self, left: u16, right: u16, carry: bool) -> u16 {
        let sum = u32::from(left) + u32::from(right) + u32::from(carry);
        let value = sum as u16;
        self.carry = sum > 0xffff;
        self.overflow = !(left ^ right) & (left ^ value) & 0x8000 != 0;
        self.sign_and_zero(value);
        value
    }

    /// Whether MULT, FMULT and so on use the fast multiplier. MC1 has none.
    ///
    /// **A guess:** at 21.4 MHz, where it must not be used, it still works.
    fn multiplies_fast(&self) -> bool {
        self.cfgr & 0x20 != 0 && !matches!(self.model, crate::Model::Mario)
    }

    /// The last part of the instructions with operands: a value goes into a register (IBT and
    /// IWT), or a register comes from RAM (LMS and LM), or goes there (SMS and SM).
    #[inline]
    fn move_memory<L: Log>(
        &mut self,
        n: u8,
        alt: u8,
        address: u16,
        value: u16,
        memory: &mut Memory<'_, L>,
    ) {
        if alt & ALT1 != 0 {
            let value = self.load_word(address, memory);
            // LM and LMS take one cycle more than LDW does.
            self.clock += memory.pace.cycle;
            self.set(n, value, memory);
        } else if alt & ALT2 != 0 {
            self.store_word(address, self.register(n), memory);
        } else {
            self.set(n, value, memory);
        }
    }

    /// Where an address is in the RAM, with RAMBR.
    #[inline]
    fn ram_offset(&self, address: u16) -> usize {
        (self.rambr as usize) << 16 | address as usize
    }

    /// Reads a word. Its high byte is at the address with bit 0 changed, so that the bytes
    /// of a word at an odd address are swapped.
    #[inline]
    fn load_word<L: Log>(&mut self, address: u16, memory: &Memory<'_, L>) -> u16 {
        self.ram_address = address;
        self.wait_for_ram();
        self.clock += 2 * memory.pace.access;
        let low = memory.read_ram(self.ram_offset(address));
        u16::from_le_bytes([low, memory.read_ram(self.ram_offset(address ^ 1))])
    }

    /// Writes a word. Its high byte goes where [`Gsu::load_word`] reads it.
    #[inline]
    fn store_word<L: Log>(&mut self, address: u16, value: u16, memory: &mut Memory<'_, L>) {
        self.begin_store(address, 2, memory);
        let [low, high] = value.to_le_bytes();
        memory.write_ram(self.ram_offset(address), low);
        memory.write_ram(self.ram_offset(address ^ 1), high);
    }

    /// Waits until the RAM buffer is empty, and lets it write some bytes after the second pixel
    /// cache.
    ///
    /// **The RAM has them now,** and only their time is kept, as for [pixels](crate::pixels).
    #[inline]
    fn begin_store<L: Log>(&mut self, address: u16, bytes: u64, memory: &Memory<'_, L>) {
        self.ram_address = address;
        self.clock = self.clock.max(self.store_ready);
        self.store_ready = self.clock.max(self.pixels_ready) + bytes * memory.pace.access;
    }

    /// Waits until all has been written to the RAM.
    #[inline]
    pub(crate) fn wait_for_ram(&mut self) {
        self.clock = self.clock.max(self.store_ready).max(self.pixels_ready);
    }

    /// Waits until the ROM buffer has its byte.
    #[inline]
    pub(crate) fn wait_for_rom(&mut self) {
        self.clock = self.clock.max(self.rom_ready);
    }

    /// The byte in the ROM buffer, after waiting for it.
    #[inline]
    fn rom_buffer<L: Log>(&mut self, memory: &Memory<'_, L>) -> u8 {
        self.wait_for_rom();
        // ROMBR is for the ROM only. **A guess:** other banks are 0.
        if self.rom_address < 0x60_0000 { memory.read(self.rom_address) } else { 0 }
    }

    /// The ROM buffer reads from ROMBR and R14 ("GSU-n Other Caches").
    ///
    /// **A guess:** without the ROM, it waits, and the GSU goes on until it needs the byte.
    /// If it is already reading, it starts again.
    #[inline]
    fn read_rom_buffer(&mut self, time: u64) {
        self.rom_address = u32::from(self.rombr) << 16 | u32::from(self.r[14]);
        self.rom_waiting = !self.ron();
        self.rom_ready = self.clock + if self.rom_waiting { 0 } else { time };
    }

    /// Whether the next instruction uses the RAM for data.
    pub(crate) fn uses_ram(&self) -> bool {
        match self.pipe {
            0x30..=0x3b | 0x40..=0x4b | 0x90 => true,
            0xa0..=0xaf | 0xf0..=0xff => self.prefix.alt != 0,
            0x4c => self.prefix.alt & ALT1 != 0 || self.plot_uses_ram(),
            _ => false,
        }
    }

    /// Whether the next instruction waits for the ROM buffer: GETB, GETC and ROMB.
    pub(crate) fn uses_rom_buffer(&self) -> bool {
        self.pipe == 0xef || self.pipe == 0xdf && self.prefix.alt != ALT2
    }
}
