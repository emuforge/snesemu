//! Savestates: a CPU that is loaded goes on as the one that was saved.

use forge_state::{StateIo, Stateful};
use snes_65816::{Bus, Cpu, Interrupts, Next};

/// Numbers that look random, and are the same each time (xorshift).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }
}

/// 64 KB of memory in all banks, and interrupt inputs that change with the time.
#[derive(Clone, PartialEq)]
struct Machine {
    memory: Vec<u8>,
    time: u64,
    nmi: bool,
}

impl Machine {
    fn cycle(&mut self) {
        self.time += 1;
        self.nmi |= self.time.is_multiple_of(61);
    }
}

impl Bus for Machine {
    fn read(&mut self, address: u32) -> u8 {
        self.cycle();
        self.memory[address as usize & 0xFFFF]
    }

    fn write(&mut self, address: u32, value: u8) {
        self.cycle();
        self.memory[address as usize & 0xFFFF] = value;
    }

    fn idle(&mut self) {
        self.cycle();
    }

    fn interrupts(&mut self) -> Interrupts {
        Interrupts { nmi: self.nmi, irq: self.time / 32 % 7 == 3 }
    }

    fn acknowledge_nmi(&mut self) {
        self.nmi = false;
    }
}

fn save(cpu: &mut Cpu) -> Vec<u8> {
    let mut io = StateIo::save();
    cpu.state(&mut io);
    io.into_bytes()
}

fn load(cpu: &mut Cpu, state: &[u8]) -> Result<(), String> {
    let mut io = StateIo::load(state.to_vec());
    cpu.state(&mut io);
    io.failed().map_or(Ok(()), |why| Err(why.to_owned()))
}

/// Random memory with a CPU that has run in it for a while, and every state on the way.
fn run(random: &mut Random, steps: usize) -> (Vec<(Cpu, Vec<u8>)>, Cpu) {
    let memory = (0..0x1_0000).map(|_| match random.next() as u8 {
        // STP is rare enough, and these two change the modes more often.
        0xDB => 0xFB,
        0x42 => 0xC2,
        byte => byte,
    });
    let mut machine = Machine { memory: memory.collect(), time: 0, nmi: false };
    let mut cpu = Cpu::new();
    let mut states = Vec::new();
    for _ in 0..steps {
        let state = save(&mut cpu);
        states.push((cpu, state));
        cpu.step(&mut machine);
    }
    (states, cpu)
}

#[test]
fn a_loaded_cpu_goes_on_as_the_one_that_was_saved() {
    let mut random = Random(0x1234_5678_9ABC_DEF1);
    let mut seen = Vec::new();
    for _ in 0..40 {
        let memory: Vec<u8> = (0..0x1_0000).map(|_| random.next() as u8).collect();
        let mut machine = Machine { memory, time: 0, nmi: false };
        let mut cpu = Cpu::new();
        // It has the state of another program.
        let mut other = run(&mut random, 50).1;
        for _ in 0..300 {
            if !seen.contains(&cpu.next) {
                seen.push(cpu.next);
            }
            let state = save(&mut cpu);
            let mut new = Cpu::new();
            load(&mut new, &state).unwrap();
            load(&mut other, &state).unwrap();
            assert!(new == cpu && other == cpu, "{cpu:?}");
            for mut loaded in [new, other] {
                let (mut cpu, mut machines) = (cpu, [machine.clone(), machine.clone()]);
                for _ in 0..6 {
                    cpu.step(&mut machines[0]);
                    loaded.step(&mut machines[1]);
                    assert_eq!(loaded, cpu);
                }
                assert!(machines[0] == machines[1]);
            }
            // It goes on in other memory, and is then loaded again.
            other.pc ^= 0x1234;
            other.step(&mut machine.clone());
            cpu.step(&mut machine);
            if cpu.next == Next::Stopped {
                cpu.reset();
            }
        }
    }
    assert!(seen.len() >= 5, "only {seen:?}");
}

#[test]
fn a_damaged_state_is_refused_or_runs() {
    let mut random = Random(0x0F0F_1234_5555_AAA1);
    let (mut refused, mut ran) = (0, 0);
    let (states, _) = run(&mut random, 12);
    for (_, state) in states {
        for length in 0..state.len() {
            assert!(load(&mut Cpu::new(), &state[..length]).is_err(), "{length}");
        }
        for at in 0..state.len() {
            for value in 0..=255 {
                let mut damaged = state.clone();
                damaged[at] = value;
                let mut cpu = Cpu::new();
                if load(&mut cpu, &damaged).is_err() {
                    refused += 1;
                    continue;
                }
                ran += 1;
                let mut settled = cpu;
                settled.settle();
                assert_eq!(cpu, settled);
                if random.next().is_multiple_of(8) {
                    let memory = vec![value; 0x1_0000];
                    let mut machine = Machine { memory, time: 0, nmi: false };
                    (0..10).for_each(|_| cpu.step(&mut machine));
                }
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
    Cpu::new().state(&mut io);
    assert_eq!(io.shape_hash(), 17955601585490012743, "{}", io.shape());
}
