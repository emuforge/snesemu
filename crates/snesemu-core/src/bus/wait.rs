//! Passing waits of the main processor: nothing is run that would only do the same again.
//!
//! **Until the next time at which something is due** ([`Bus::begin`]), no cycle does more than take its
//! clocks. So while the processor does the same again and again, only time moves on. Two kinds of
//! waits are passed:
//!
//! - **WAI** is one internal cycle of 6 clocks again and again, as long as neither interrupt is there.
//! - **A loop.** When the processor is as it was before, the next time around is run as ever, and
//!   recorded. It is a wait if the processor and main memory are as before it at its end, and
//!   if it only used memory that nothing else can change ([`Bus::is_still`]). It can write to
//!   main memory, as calls do, or a game that goes through its tasks. Then each step of it does the same
//!   the next time, and takes the same clocks, unless something is due.
//!
//! **A step in which something could be due is run as ever,** with the processor and main memory as
//! they are then. So refresh, HDMA, the end of a frame and interrupts come at their own cycles. The wait
//! goes on if the processor is then as it was recorded, and both interrupts are as they were.
//!
//! **Nothing of this is state.** What is remembered from before only says when to record. A
//! recording is only used right after it was made. So a loaded state, a reset or new buttons
//! cannot make it wrong.

use snes_65816::{Cpu, Interrupts, Next};

use super::{Bus, MAIN_MEMORY, OFFSET, PAGE_BITS, PAGES, Place};

/// How long a recording can be.
const MOST_STEPS: usize = 192;
const MOST_WRITES: usize = 64;
/// The most times that the processor goes back in its program before another moment is remembered. It
/// is also how often it can do so within a loop that is found.
const MOST_BACK: u32 = 32;
/// The most loops that are not recorded after one that was no wait.
const MOST_SKIPPED: u32 = 64;

/// A step of a recording. The sums are from the recording's start.
#[derive(Clone, Copy, Debug)]
struct Step {
    /// The processor before it.
    cpu: Cpu,
    /// The clocks at the start of its last cycle and at its end, without what came between cycles.
    last: u64,
    clocks: u64,
    /// The cycles and the writes at its end.
    cycles: u64,
    writes: usize,
    /// The last byte that it left on the bus.
    open_bus: u8,
}

/// A write to main memory.
#[derive(Clone, Copy, Debug)]
struct Write {
    at: usize,
    before: u8,
    value: u8,
}

/// What finds waits, and the last recording.
#[derive(Clone, Debug)]
pub(crate) struct Waits {
    /// For tests and tools: nothing is passed.
    pub(crate) off: bool,
    /// A moment at which the processor had gone back in its program. Since then, it did so `back`
    /// times, and the moment is remembered until it did so `limit` times.
    seen: Cpu,
    back: u32,
    limit: u32,
    /// How many loops are not recorded, and how many it was the last time.
    skip: u32,
    skipped: u32,
    steps: Box<[Step; MOST_STEPS]>,
    writes: Box<[Write; MOST_WRITES]>,
    /// The cycles that were passed, for tests: of WAI, and of loops.
    pub(crate) passed: [u64; 2],
}

impl Waits {
    pub(crate) fn new() -> Self {
        let cpu = Cpu::new();
        let step = Step { cpu, last: 0, clocks: 0, cycles: 0, writes: 0, open_bus: 0 };
        Self {
            off: false,
            seen: cpu,
            back: 0,
            limit: 1,
            skip: 0,
            skipped: 0,
            steps: Box::new([step; MOST_STEPS]),
            writes: Box::new([Write { at: 0, before: 0, value: 0 }; MOST_WRITES]),
            passed: [0; 2],
        }
    }

    /// Runs steps until a picture is finished, when `frame` of them were before.
    pub(crate) fn run(&mut self, cpu: &mut Cpu, bus: &mut Bus, frame: u64) {
        while bus.frames == frame {
            let pc = cpu.pc;
            cpu.step(bus);
            // No loop goes only to higher addresses, whatever its banks are, and WAI stays where it is.
            if cpu.pc <= pc && !self.off {
                self.went_back(cpu, bus, frame);
            }
        }
    }

    #[inline(never)]
    fn went_back(&mut self, cpu: &mut Cpu, bus: &mut Bus, frame: u64) {
        if bus.frames != frame {
            // No step follows in this frame.
        } else if cpu.next != Next::Instruction {
            if cpu.next == Next::Wait {
                self.passed[0] += bus.pass_wai();
            }
        } else if *cpu != self.seen {
            self.back += 1;
            if self.back >= self.limit {
                // It is found after at most about twice as many as are in the loop.
                self.limit = if self.limit < MOST_BACK { self.limit * 2 } else { 1 };
                (self.seen, self.back) = (*cpu, 0);
            }
        } else if self.skip != 0 {
            self.skip -= 1;
        } else if let Some((count, inputs)) = self.record(cpu, bus, frame) {
            self.skipped = 0;
            self.pass(cpu, bus, frame, count, inputs);
        } else {
            self.skipped = (self.skipped * 2).clamp(1, MOST_SKIPPED);
            self.skip = self.skipped;
        }
    }

    /// Runs and records steps until the processor is as it was. If that is a wait, it gives how many
    /// steps that were, and what the interrupts were in all of them.
    fn record(&mut self, cpu: &mut Cpu, bus: &mut Bus, frame: u64) -> Option<(usize, Interrupts)> {
        if !bus.dma.leaves_memory() {
            return None;
        }
        let (first, inputs) = (*cpu, bus.inputs());
        let mut recorder = Recorder {
            bus,
            writes: &mut self.writes,
            count: 0,
            clocks: 0,
            last: 0,
            cycles: 0,
            open_bus: 0,
            inputs,
            is_still: true,
        };
        for (at, step) in self.steps.iter_mut().enumerate() {
            let before = *cpu;
            cpu.step(&mut recorder);
            if !recorder.is_still {
                return None;
            }
            *step = Step {
                cpu: before,
                last: recorder.last,
                clocks: recorder.clocks,
                cycles: recorder.cycles,
                writes: recorder.count,
                open_bus: recorder.open_bus,
            };
            if *cpu == first {
                return recorder.left_memory().then_some((at + 1, inputs));
            }
            if cpu.next != Next::Instruction || recorder.bus.frames != frame {
                return None;
            }
        }
        None
    }

    /// Passes a wait after it was recorded.
    fn pass(&mut self, cpu: &mut Cpu, bus: &mut Bus, frame: u64, count: usize, inputs: Interrupts) {
        let steps = &self.steps[..count];
        let pass = steps[count - 1];
        // The clocks, the cycles and the writes before a step.
        let before = |at: usize| match at {
            0 => (0, 0, 0),
            _ => (steps[at - 1].clocks, steps[at - 1].cycles, steps[at - 1].writes),
        };
        // The step that comes next.
        let mut at = 0;
        while bus.frames == frame && bus.inputs() == inputs && *cpu == steps[at].cpu {
            if bus.clock < bus.next {
                // How long it is until something is due, from the start of this time around. A step can be
                // passed if its last cycle starts before then.
                let (clocks, cycles, writes) = before(at);
                let due = bus.next - bus.clock + clocks;
                let times =
                    (due - 1).checked_sub(pass.last).map_or(0, |rest| rest / pass.clocks + 1);
                // It can also be due in the last cycle of the last time around.
                let due = due.saturating_sub(times * pass.clocks);
                let to = steps.partition_point(|step| step.last < due);
                if times != 0 || to != at {
                    let (to_clocks, to_cycles, to_writes) = before(to);
                    if times == 0 {
                        bus.write_again(&self.writes[writes..to_writes]);
                    } else {
                        // What is between was undone by each time around.
                        bus.write_again(&self.writes[writes..pass.writes]);
                        bus.write_again(&self.writes[..to_writes]);
                    }
                    let cycles = times * pass.cycles + to_cycles - cycles;
                    bus.clock += times * pass.clocks + to_clocks - clocks;
                    bus.cycles += cycles;
                    // Each step first reads its opcode, so nothing from before it is left.
                    bus.open_bus = steps[if to == 0 { count } else { to } - 1].open_bus;
                    *cpu = steps[to].cpu;
                    at = to;
                    self.passed[1] += cycles;
                }
            }
            cpu.step(bus);
            at = (at + 1) % count;
        }
    }
}

/// The bus for a time around that is recorded. Everything happens as without it.
struct Recorder<'a> {
    bus: &'a mut Bus,
    writes: &'a mut [Write; MOST_WRITES],
    count: usize,
    clocks: u64,
    last: u64,
    cycles: u64,
    open_bus: u8,
    inputs: Interrupts,
    /// Whether it can still be a wait.
    is_still: bool,
}

impl Recorder<'_> {
    fn took(&mut self, clocks: u64) {
        self.last = self.clocks;
        self.clocks += clocks;
        self.cycles += 1;
    }

    /// Whether main memory is as it was before all the writes.
    fn left_memory(&self) -> bool {
        let writes = &self.writes[..self.count];
        writes.iter().enumerate().all(|(index, write)| {
            let is_first = writes[..index].iter().all(|earlier| earlier.at != write.at);
            !is_first || self.bus.main[write.at] == write.before
        })
    }
}

impl snes_65816::Bus for Recorder<'_> {
    fn read(&mut self, address: u32) -> u8 {
        self.is_still &= self.bus.is_still(address);
        self.took(self.bus.clocks(address));
        self.open_bus = self.bus.read(address);
        self.open_bus
    }

    fn read_vector(&mut self, address: u32) -> u8 {
        self.is_still = false;
        self.bus.read_vector(address)
    }

    fn write(&mut self, address: u32, value: u8) {
        let place = self.bus.places[(address >> PAGE_BITS) as usize % PAGES];
        match (place, self.writes.get_mut(self.count)) {
            (Place::Main(start), Some(write)) => {
                let at = (start + (address & OFFSET)) as usize % MAIN_MEMORY;
                *write = Write { at, before: self.bus.main[at], value };
                self.count += 1;
            }
            _ => self.is_still = false,
        }
        self.took(self.bus.clocks(address));
        self.open_bus = value;
        self.bus.write(address, value);
    }

    fn idle(&mut self) {
        self.took(6);
        self.bus.idle();
    }

    fn interrupts(&mut self) -> Interrupts {
        let inputs = self.bus.interrupts();
        self.is_still &= inputs == self.inputs;
        inputs
    }

    fn acknowledge_nmi(&mut self) {
        self.is_still = false;
        self.bus.acknowledge_nmi();
    }
}

impl Bus {
    /// Both interrupts as they were when the last event came.
    fn inputs(&self) -> Interrupts {
        Interrupts { nmi: self.nmi_latch, irq: self.irq_flag || self.chip_irq }
    }

    /// Passes the cycles of WAI before which nothing is due, and says how many there were.
    fn pass_wai(&mut self) -> u64 {
        if self.clock >= self.next || self.inputs() != Interrupts::default() {
            return 0;
        }
        let cycles = (self.next - self.clock).div_ceil(6);
        self.clock += cycles * 6;
        self.cycles += cycles;
        cycles
    }

    /// Whether only the processor, or DMA that writes to memory, can change what is at an address, and
    /// reading it changes nothing.
    fn is_still(&mut self, address: u32) -> bool {
        match self.places[(address >> PAGE_BITS) as usize % PAGES] {
            Place::Main(_) | Place::Ram(_) => true,
            Place::Rom(start) => self.cartridge.rom(start + (address & OFFSET)).is_some(),
            Place::Chip | Place::ChipRom(_) | Place::ChipRam(_) | Place::ChipNew => {
                let (rom, ram) = self.cartridge.memories();
                self.chip.as_ref().is_some_and(|chip| chip.is_still(address, rom, ram))
            }
            Place::Registers | Place::Open => false,
        }
    }

    /// Writes to main memory, without time.
    fn write_again(&mut self, writes: &[Write]) {
        for write in writes {
            self.main[write.at] = write.value;
        }
    }
}
