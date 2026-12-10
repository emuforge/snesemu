//! Whole instructions are the same as one cycle at a time.

use snes_spc700::{Bus, Spc700, flag};

/// Memory in which a read can change something, as with the timers.
#[derive(Clone, PartialEq, Debug)]
struct Memory {
    ram: Vec<u8>,
    calls: Vec<(char, u16, u8)>,
    reads: u8,
}

impl Bus for Memory {
    fn read(&mut self, addr: u16) -> u8 {
        self.reads = self.reads.wrapping_mul(5).wrapping_add(1);
        let value = match addr {
            0xFD..=0xFF => self.reads,
            _ => self.ram[usize::from(addr)],
        };
        self.calls.push(('R', addr, value));
        value
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.calls.push(('W', addr, value));
        self.ram[usize::from(addr)] = value;
    }
    fn idle(&mut self) {
        self.calls.push(('-', 0, 0));
    }
}

fn random(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

#[test]
fn a_whole_instruction_is_the_same_as_its_cycles_for_every_opcode() {
    let mut state = 0x9E37_79B9_7F4A_7C15;
    let mut longest = 0;
    for opcode in 0..=255u8 {
        for _ in 0..200 {
            let bytes = (0..0x2000).flat_map(|_| random(&mut state).to_le_bytes());
            let mut memory = Memory { ram: bytes.collect(), calls: Vec::new(), reads: 0 };
            let pc = random(&mut state) as u16;
            memory.ram[usize::from(pc)] = opcode;
            let mut cpu = Spc700::new(pc);
            [cpu.a, cpu.x, cpu.y, cpu.sp, cpu.psw, cpu.operand, cpu.data, _] =
                random(&mut state).to_le_bytes();
            // Both direct pages, so that the timers are read too.
            if random(&mut state).is_multiple_of(2) {
                cpu.psw &= !flag::P;
            }
            let (mut other, mut other_memory) = (cpu.clone(), memory.clone());
            cpu.instruction(&mut memory);
            let mut cycles = 0;
            while other_memory.calls.len() < memory.calls.len() {
                other.cycle(&mut other_memory);
                cycles += 1;
            }
            assert_eq!(cpu, other, "{opcode:02X}");
            assert_eq!(memory, other_memory, "{opcode:02X}");
            assert!(cpu.at_instruction_start() || cpu.is_halted(), "{opcode:02X}");
            let fetched = memory.calls[0].2;
            assert!(
                cycles <= u32::from(Spc700::max_cycles(fetched)),
                "{fetched:02X}: {cycles} > {}",
                Spc700::max_cycles(fetched)
            );
            longest = longest.max(cycles);
        }
    }
    assert_eq!(longest, Spc700::MOST_CYCLES);
}
