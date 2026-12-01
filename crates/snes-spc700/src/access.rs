//! The cycles after an instruction's address is found.
//!
//! Each arm is one [`Access`], and each step in it is one cycle, as Bleakley's table has them.

use crate::{Access, Bus, Spc700, decode, flag};

impl Spc700 {
    /// Does one cycle of the access. Returns whether it was the instruction's last.
    #[inline]
    pub(crate) fn access_cycle(&mut self, bus: &mut impl Bus) -> bool {
        let step = self.step;
        match decode::TABLE[self.opcode as usize].1 {
            Access::Implied(idle) => {
                if step == 0 {
                    self.dummy_fetch(bus);
                } else {
                    bus.idle();
                }
                if step < idle {
                    return false;
                }
                self.implied();
            }
            Access::Load => {
                let value = bus.read(self.addr);
                self.load(value);
            }
            Access::LoadIncrement => {
                if step == 0 {
                    self.data = bus.read(self.addr);
                    return false;
                }
                bus.idle();
                self.a = self.data;
                self.x = self.x.wrapping_add(1);
                self.set_nz(self.a);
            }
            Access::Store => {
                if step == 0 {
                    bus.read(self.addr);
                    return false;
                }
                bus.write(self.addr, self.stored());
            }
            Access::StoreIncrement => {
                if step == 0 {
                    bus.idle();
                    return false;
                }
                bus.write(self.addr, self.a);
                self.x = self.x.wrapping_add(1);
            }
            Access::StoreOperand => bus.write(self.addr, self.operand),
            Access::Modify => {
                if step == 0 {
                    self.data = bus.read(self.addr);
                    return false;
                }
                let value = self.modify(self.data);
                bus.write(self.addr, value);
            }
            Access::TestAndModify => match step {
                0 => {
                    self.data = bus.read(self.addr);
                    return false;
                }
                // That the first read's value is used, and not this one's, is a guess. They differ
                // only where a read changes what is there, such as a timer's counter.
                1 => {
                    bus.read(self.addr);
                    return false;
                }
                _ => {
                    // N and Z are as for `CMP A,!abs`, without C (fullsnes, "Special ALU
                    // Operations", and the Wiki).
                    self.set_nz(self.a.wrapping_sub(self.data));
                    let set = self.opcode == 0x0E;
                    let value = if set { self.data | self.a } else { self.data & !self.a };
                    bus.write(self.addr, value);
                }
            },
            Access::Combine => {
                if step == 0 {
                    self.data = bus.read(self.addr);
                    return false;
                }
                let compare = self.opcode >> 5 == 3;
                let value = self.alu(self.data, self.operand);
                if compare {
                    bus.idle();
                } else {
                    bus.write(self.addr, value);
                }
            }
            Access::BitToCarry => {
                if step == 0 {
                    self.data = bus.read(self.addr);
                    // Only OR1 (0A and 2A) and EOR1 (8A) have the idle cycle (Bleakley, note 3).
                    if matches!(self.opcode, 0x0A | 0x2A | 0x8A) {
                        return false;
                    }
                } else {
                    bus.idle();
                }
                self.bit_to_carry();
            }
            Access::CarryToBit => match step {
                0 => {
                    self.data = bus.read(self.addr);
                    return false;
                }
                1 => {
                    bus.idle();
                    return false;
                }
                _ => {
                    let bit = 1 << (self.operand & 7);
                    let carry = self.psw & flag::C != 0;
                    let value = if carry { self.data | bit } else { self.data & !bit };
                    bus.write(self.addr, value);
                }
            },
            Access::LoadWord => match step {
                0 => {
                    self.operand = bus.read(self.addr);
                    return false;
                }
                1 => {
                    bus.idle();
                    return false;
                }
                _ => {
                    let high = bus.read(self.word_high());
                    self.load_word(u16::from_le_bytes([self.operand, high]));
                }
            },
            Access::CompareWord => {
                if step == 0 {
                    self.operand = bus.read(self.addr);
                    return false;
                }
                let high = bus.read(self.word_high());
                self.compare_word(u16::from_le_bytes([self.operand, high]));
            }
            Access::StoreWord => match step {
                0 => {
                    bus.read(self.addr);
                    return false;
                }
                1 => {
                    bus.write(self.addr, self.a);
                    return false;
                }
                _ => bus.write(self.word_high(), self.y),
            },
            Access::StepWord => {
                let up = self.opcode == 0x3A;
                match step {
                    0 => {
                        self.data = bus.read(self.addr);
                        return false;
                    }
                    1 => {
                        let low = self.data;
                        self.operand = if up { low.wrapping_add(1) } else { low.wrapping_sub(1) };
                        bus.write(self.addr, self.operand);
                        return false;
                    }
                    2 => {
                        self.data = bus.read(self.word_high());
                        return false;
                    }
                    _ => {
                        let high = match (up, self.operand) {
                            (true, 0x00) => self.data.wrapping_add(1),
                            (false, 0xFF) => self.data.wrapping_sub(1),
                            _ => self.data,
                        };
                        bus.write(self.word_high(), high);
                        self.set_nz16(u16::from_le_bytes([self.operand, high]));
                    }
                }
            }
            Access::Branch => {
                let taken = self.condition();
                return self.branch(bus, step, taken);
            }
            Access::TestBranch => match step {
                0 => {
                    self.data = bus.read(self.addr);
                    return false;
                }
                1 => {
                    bus.idle();
                    return false;
                }
                _ => {
                    let taken = self.test();
                    return self.branch(bus, step - 2, taken);
                }
            },
            Access::CountMemory => match step {
                0 => {
                    self.data = bus.read(self.addr).wrapping_sub(1);
                    return false;
                }
                1 => {
                    bus.write(self.addr, self.data);
                    return false;
                }
                _ => return self.branch(bus, step - 2, self.data != 0),
            },
            Access::CountY => match step {
                0 => {
                    self.dummy_fetch(bus);
                    return false;
                }
                1 => {
                    bus.idle();
                    self.y = self.y.wrapping_sub(1);
                    return false;
                }
                _ => return self.branch(bus, step - 2, self.y != 0),
            },
            Access::Jump => {
                let value = self.fetch(bus);
                if step == 0 {
                    self.operand = value;
                    return false;
                }
                self.pc = u16::from_le_bytes([self.operand, value]);
            }
            Access::JumpIndirect => return self.jump_through(bus, step),
            Access::Call => match step {
                0 | 3 => {
                    bus.idle();
                    return false;
                }
                1 | 2 => {
                    self.push_pc(bus, step == 1);
                    return false;
                }
                _ => {
                    bus.idle();
                    self.pc = self.addr;
                }
            },
            Access::PageCall => match step {
                0 => {
                    self.operand = self.fetch(bus);
                    return false;
                }
                1 => {
                    bus.idle();
                    return false;
                }
                2 | 3 => {
                    self.push_pc(bus, step == 2);
                    return false;
                }
                _ => {
                    bus.idle();
                    self.pc = 0xFF00 | u16::from(self.operand);
                }
            },
            Access::TableCall => match step {
                0 => {
                    self.dummy_fetch(bus);
                    return false;
                }
                1 => {
                    bus.idle();
                    return false;
                }
                2 | 3 => {
                    self.push_pc(bus, step == 2);
                    return false;
                }
                4 => {
                    bus.idle();
                    // TCALL 0 uses $FFDE, and each next one the word before (fullsnes).
                    self.addr = 0xFFDE - 2 * u16::from(self.opcode >> 4);
                    return false;
                }
                _ => return self.jump_through(bus, step - 5),
            },
            Access::Break => match step {
                0 => {
                    self.dummy_fetch(bus);
                    return false;
                }
                1 | 2 => {
                    self.push_pc(bus, step == 1);
                    return false;
                }
                3 => {
                    self.push(bus, self.psw);
                    return false;
                }
                4 => {
                    bus.idle();
                    // B is set after the flags were written (fullsnes, "Flags").
                    self.psw = (self.psw | flag::B) & !flag::I;
                    self.addr = 0xFFDE;
                    return false;
                }
                _ => return self.jump_through(bus, step - 5),
            },
            Access::Return => match step {
                0 => {
                    self.dummy_fetch(bus);
                    return false;
                }
                1 => {
                    bus.idle();
                    return false;
                }
                _ => return self.pop_pc(bus, step - 2),
            },
            Access::ReturnInterrupt => match step {
                0 => {
                    self.dummy_fetch(bus);
                    return false;
                }
                1 => {
                    bus.idle();
                    return false;
                }
                2 => {
                    self.psw = self.pop(bus);
                    return false;
                }
                _ => return self.pop_pc(bus, step - 3),
            },
            Access::Push => match step {
                0 => {
                    self.dummy_fetch(bus);
                    return false;
                }
                1 => {
                    let value = match self.opcode {
                        0x0D => self.psw,
                        0x2D => self.a,
                        0x4D => self.x,
                        _ => self.y,
                    };
                    self.push(bus, value);
                    return false;
                }
                _ => bus.idle(),
            },
            Access::Pop => match step {
                0 => {
                    self.dummy_fetch(bus);
                    return false;
                }
                1 => {
                    bus.idle();
                    return false;
                }
                _ => {
                    let value = self.pop(bus);
                    match self.opcode {
                        0x8E => self.psw = value,
                        0xAE => self.a = value,
                        0xCE => self.x = value,
                        _ => self.y = value,
                    }
                }
            },
            // `step` goes from 255 to 0, which are odd and even, so the pair goes on.
            Access::Halt => {
                if step & 1 == 0 {
                    self.dummy_fetch(bus);
                } else {
                    bus.idle();
                }
                return false;
            }
        }
        true
    }

    /// Fetches the offset, and ends there if the branch is not taken. If it is, two idle cycles
    /// follow.
    #[inline]
    fn branch(&mut self, bus: &mut impl Bus, step: u8, taken: bool) -> bool {
        match step {
            0 => {
                self.operand = self.fetch(bus);
                !taken
            }
            1 => {
                bus.idle();
                false
            }
            _ => {
                bus.idle();
                self.pc = self.pc.wrapping_add_signed(i16::from(self.operand as i8));
                true
            }
        }
    }

    /// Reads the program counter from the word at `addr`, the low byte first.
    #[inline]
    fn jump_through(&mut self, bus: &mut impl Bus, step: u8) -> bool {
        if step == 0 {
            self.operand = bus.read(self.addr);
            return false;
        }
        let high = bus.read(self.addr.wrapping_add(1));
        self.pc = u16::from_le_bytes([self.operand, high]);
        true
    }

    /// Writes the program counter's high or low byte to the stack. It is the address of the next
    /// instruction itself (fullsnes, "Normal Jumps/Calls").
    #[inline]
    fn push_pc(&mut self, bus: &mut impl Bus, high: bool) {
        let [low_byte, high_byte] = self.pc.to_le_bytes();
        self.push(bus, if high { high_byte } else { low_byte });
    }

    /// Reads the program counter from the stack, the low byte first.
    #[inline]
    fn pop_pc(&mut self, bus: &mut impl Bus, step: u8) -> bool {
        let value = self.pop(bus);
        if step == 0 {
            self.operand = value;
            return false;
        }
        self.pc = u16::from_le_bytes([self.operand, value]);
        true
    }

    /// Where the high byte of a word in the direct page is. It is in the same page, also when the
    /// low byte is at its end (the tests).
    #[inline]
    fn word_high(&self) -> u16 {
        self.addr & 0xFF00 | u16::from((self.addr as u8).wrapping_add(1))
    }
}
