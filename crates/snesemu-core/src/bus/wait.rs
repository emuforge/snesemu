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

use super::{
    Bus, KIND_CHIP, KIND_CHIP_NEW, KIND_CHIP_RAM, KIND_CHIP_ROM, KIND_MAIN, KIND_MASK, KIND_RAM,
    KIND_REGISTERS, KIND_ROM, KIND_ROM_PARTIAL, MAIN_MEMORY, OFFSET, PAGE_BITS, PAGES, START_MASK,
};

/// How long a recording can be.
const MOST_STEPS: usize = 192;
const MOST_WRITES: usize = 64;
/// How many bus cycles of a loop can be logged to prove a Super FX `$3030` wait is independent
/// of bits other than `GO`.
const MOST_LOG: usize = 64;
/// The longest single 65C816 cycle, in master clocks.
const LONGEST_CYCLE: u64 = 12;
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

/// Conditionally-still registers or chip memory read by a recorded loop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Watch {
    /// Recorded `$4212` (HVBJOY) timing bits `(vblank << 7) | (h_blank << 6) | pads_busy`.
    hvbjoy: Option<u8>,
    /// Read `$4210` (RDNMI) while `nmi_flag == false`.
    rdnmi: bool,
    /// Read SA-1 memory/register while `sa1.waits(clock)` was true.
    sa1_wait: bool,
    /// Read Super FX SFR low byte (`$3030`) while `GO == 1`, proven independent of other bits.
    gsu_status: bool,
    /// Also read Super FX SFR high byte (`$3031`) while `irq == false`.
    gsu_status_high: bool,
}

impl Watch {
    const fn any(self) -> bool {
        self.hvbjoy.is_some() || self.rdnmi || self.sa1_wait || self.gsu_status
    }
}

/// One bus cycle logged during recording for the Super FX `$3030`/`$3031` value-independence proof.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CycleLog {
    address: u32,
    value: u8,
    /// `0` = normal read, `1` = GSU SFR low byte (`$3030`), `2` = GSU SFR high byte (`$3031`).
    gsu_kind: u8,
}

/// A cached, proven Super FX `$3030`/`$3031` wait loop.
#[derive(Clone, Debug)]
struct GsuProof {
    first: Cpu,
    ignores_xysd: bool,
    steps: usize,
    inputs: Interrupts,
    open_bus: u8,
    has_high: bool,
    log: Vec<CycleLog>,
}

const MOST_GSU_PROOFS: usize = 32;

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
    log: Box<[CycleLog; MOST_LOG]>,
    gsu_proofs: Vec<GsuProof>,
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
            log: Box::new([CycleLog::default(); MOST_LOG]),
            gsu_proofs: Vec::new(),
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
        } else if let Some((count, inputs, watch)) = self.record(cpu, bus, frame) {
            self.skipped = 0;
            self.pass(cpu, bus, frame, count, inputs, watch);
        } else {
            self.skipped = (self.skipped * 2).clamp(1, MOST_SKIPPED);
            self.skip = self.skipped;
        }
    }

    /// Runs and records steps until the processor is as it was. If that is a wait, it gives how many
    /// steps that were, what the interrupts were in all of them, and any watched polling reads.
    fn record(
        &mut self,
        cpu: &mut Cpu,
        bus: &mut Bus,
        frame: u64,
    ) -> Option<(usize, Interrupts, Watch)> {
        if !bus.dma.leaves_memory() {
            return None;
        }
        let (first, inputs) = (*cpu, bus.inputs());
        let track_gsu = bus.chip.as_ref().is_some_and(crate::chip::Chip::is_super_fx);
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
            watch: Watch::default(),
            track_gsu,
            log: &mut self.log,
            logged: 0,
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
                if !recorder.left_memory() {
                    return None;
                }
                let watch = recorder.watch;
                let count = at + 1;
                let open_bus = recorder.open_bus;
                let logged = recorder.logged;
                let writes = recorder.count;
                if watch.rdnmi && recorder.bus.nmi_flag {
                    return None;
                }
                if watch.gsu_status {
                    if writes != 0 || logged > MOST_LOG {
                        return None;
                    }
                    if !self.check_gsu_proof(
                        first,
                        count,
                        inputs,
                        logged,
                        open_bus,
                        watch.gsu_status_high,
                    ) {
                        return None;
                    }
                }
                return Some((count, inputs, watch));
            }
            if cpu.next != Next::Instruction || recorder.bus.frames != frame {
                return None;
            }
        }
        None
    }

    /// Passes a wait after it was recorded.
    fn pass(
        &mut self,
        cpu: &mut Cpu,
        bus: &mut Bus,
        frame: u64,
        count: usize,
        inputs: Interrupts,
        watch: Watch,
    ) {
        let steps = &self.steps[..count];
        let pass = steps[count - 1];
        // The clocks, the cycles and the writes before a step.
        let before = |at: usize| match at {
            0 => (0, 0, 0),
            _ => (steps[at - 1].clocks, steps[at - 1].cycles, steps[at - 1].writes),
        };
        let has_watch = watch.any();
        let whole_only = watch.gsu_status;
        // The step that comes next.
        let mut at = 0;
        while bus.frames == frame && bus.inputs() == inputs && *cpu == steps[at].cpu {
            let limit = if !has_watch {
                bus.next
            } else {
                if watch.rdnmi && bus.nmi_flag {
                    break;
                }
                let mut limit = if watch.gsu_status {
                    let until = bus.gsu_still_until(watch.gsu_status_high);
                    if until == 0 {
                        break;
                    }
                    bus.next.min(until).saturating_sub(LONGEST_CYCLE)
                } else {
                    bus.next.saturating_sub(LONGEST_CYCLE)
                };
                if bus.clock < bus.next {
                    if let Some(bits) = watch.hvbjoy {
                        if bus.hvbjoy_bits_at(bus.clock) != bits {
                            break;
                        }
                        limit = limit.min(bus.hvbjoy_edge().saturating_sub(LONGEST_CYCLE));
                    }
                    if watch.rdnmi {
                        limit = limit.min(bus.nmi_at.saturating_sub(LONGEST_CYCLE));
                    }
                    if watch.sa1_wait {
                        let until = bus.chip.as_ref().map_or(0, |chip| chip.sa1_waits_until());
                        if bus.clock > until {
                            break;
                        }
                        limit = limit.min(until.saturating_add(1).saturating_sub(LONGEST_CYCLE));
                    }
                }
                limit
            };
            if bus.clock < limit {
                // How long it is until something is due, from the start of this time around. A step can be
                // passed if its last cycle starts before then.
                let (clocks, cycles, writes) = before(at);
                let due = limit - bus.clock + clocks;
                let times =
                    (due - 1).checked_sub(pass.last).map_or(0, |rest| rest / pass.clocks + 1);
                let to = if whole_only {
                    0
                } else {
                    // It can also be due in the last cycle of the last time around.
                    let due = due.saturating_sub(times * pass.clocks);
                    steps.partition_point(|step| step.last < due)
                };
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
            if whole_only {
                for _ in 0..count {
                    cpu.step(bus);
                    if bus.frames != frame {
                        return;
                    }
                }
            } else {
                cpu.step(bus);
                at = (at + 1) % count;
            }
        }
    }
    /// Checks (with a small exact cache) whether the recorded Super FX status loop in
    /// `self.log[..logged]` is proven independent of all SFR bits other than `GO` (and `irq == 0`).
    #[cold]
    #[inline(never)]
    fn check_gsu_proof(
        &mut self,
        first: Cpu,
        steps: usize,
        inputs: Interrupts,
        logged: usize,
        open_bus: u8,
        has_high: bool,
    ) -> bool {
        let log = &mut self.log[..logged];
        for entry in log.iter_mut() {
            if entry.gsu_kind != 0 {
                entry.value = 0;
            }
        }
        let masked = Cpu { x: 0, y: 0, s: 0, d: 0, ..first };
        for proof in &self.gsu_proofs {
            let cpu_ok =
                if proof.ignores_xysd { proof.first == masked } else { proof.first == first };
            if cpu_ok
                && proof.steps == steps
                && proof.inputs == inputs
                && proof.open_bus == open_bus
                && proof.has_high == has_high
                && proof.log.as_slice() == log
            {
                return true;
            }
        }
        if !proves_gsu_go_only(first, steps, inputs, log, open_bus, has_high) {
            return false;
        }
        let ignores_xysd = proves_ignores_xysd(first, steps, inputs, log, open_bus, has_high);
        if self.gsu_proofs.len() < MOST_GSU_PROOFS {
            self.gsu_proofs.push(GsuProof {
                first: if ignores_xysd { masked } else { first },
                ignores_xysd,
                steps,
                inputs,
                open_bus,
                has_high,
                log: log.to_vec(),
            });
        }
        true
    }
}

/// Checks whether a proven loop gives the exact same bus accesses, `open_bus`, and unchanged
/// `X`/`Y`/`S`/`D` at both extreme `(0, 0, 0, 0)` and `(max, max, max, max)` register values.
fn proves_ignores_xysd(
    first: Cpu,
    steps: usize,
    inputs: Interrupts,
    log: &[CycleLog],
    expected_open_bus: u8,
    has_high: bool,
) -> bool {
    let hi_xy = if first.p & 0x10 != 0 { 0x00FF } else { 0xFFFF };
    let lo_s = if first.e { 0x0100 } else { 0x0000 };
    let hi_s = if first.e { 0x01FF } else { 0xFFFF };
    let variants = [
        Cpu { x: 0, y: 0, s: lo_s, d: 0, ..first },
        Cpu { x: hi_xy, y: hi_xy, s: hi_s, d: 0xFFFF, ..first },
    ];
    let sfrs: &[(u8, u8)] =
        if has_high { &[(0x20, 0x00), (0x7E, 0x13)] } else { &[(0x20, 0), (0x7E, 0)] };
    for &start in &variants {
        for &(sfr_lo, sfr_hi) in sfrs {
            let mut cpu = start;
            let mut proof = ProofBus { log, idx: 0, inputs, sfr_lo, sfr_hi, open_bus: 0, ok: true };
            for _ in 0..steps {
                cpu.step(&mut proof);
                if !proof.ok {
                    return false;
                }
            }
            if cpu != start || proof.idx != log.len() || proof.open_bus != expected_open_bus {
                return false;
            }
        }
    }
    true
}

/// Proves that a recorded loop reading Super FX SFR low byte (`$3030`) and optionally high byte
/// (`$3031`) produces the exact same bus addresses, cycle count, final `Cpu` state, and final
/// `open_bus` for all possible SFR values while `GO` (bit 5) is set and `irq` is clear.
#[cold]
#[inline(never)]
fn proves_gsu_go_only(
    first: Cpu,
    steps: usize,
    inputs: Interrupts,
    log: &[CycleLog],
    expected_open_bus: u8,
    has_high: bool,
) -> bool {
    let highs = if has_high { 8 } else { 1 };
    for hi_bits in 0u8..highs {
        let sfr_hi = (hi_bits & 3) | ((hi_bits & 4) << 2);
        for lo_bits in 0u8..32 {
            let sfr_lo = 0x20 | ((lo_bits & 0x0F) << 1) | ((lo_bits & 0x10) << 2);
            let mut cpu = first;
            let mut proof = ProofBus { log, idx: 0, inputs, sfr_lo, sfr_hi, open_bus: 0, ok: true };
            for _ in 0..steps {
                cpu.step(&mut proof);
                if !proof.ok {
                    return false;
                }
            }
            if cpu != first || proof.idx != log.len() || proof.open_bus != expected_open_bus {
                return false;
            }
        }
    }
    true
}

struct ProofBus<'a> {
    log: &'a [CycleLog],
    idx: usize,
    inputs: Interrupts,
    sfr_lo: u8,
    sfr_hi: u8,
    open_bus: u8,
    ok: bool,
}

impl snes_65816::Bus for ProofBus<'_> {
    fn read(&mut self, address: u32) -> u8 {
        let Some(&entry) = self.log.get(self.idx) else {
            self.ok = false;
            return 0;
        };
        if entry.address != address {
            self.ok = false;
            return 0;
        }
        self.idx += 1;
        self.open_bus = match entry.gsu_kind {
            1 => self.sfr_lo,
            2 => self.sfr_hi,
            _ => entry.value,
        };
        self.open_bus
    }

    fn read_vector(&mut self, _: u32) -> u8 {
        self.ok = false;
        0
    }

    fn write(&mut self, _: u32, _: u8) {
        self.ok = false;
    }

    fn idle(&mut self) {
        let Some(&entry) = self.log.get(self.idx) else {
            self.ok = false;
            return;
        };
        if entry.address != u32::MAX {
            self.ok = false;
            return;
        }
        self.idx += 1;
    }

    fn interrupts(&mut self) -> Interrupts {
        self.inputs
    }

    fn acknowledge_nmi(&mut self) {
        self.ok = false;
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
    watch: Watch,
    track_gsu: bool,
    log: &'a mut [CycleLog; MOST_LOG],
    logged: usize,
}

impl Recorder<'_> {
    fn took(&mut self, clocks: u64) {
        self.last = self.clocks;
        self.clocks += clocks;
        self.cycles += 1;
    }

    /// Checks whether reading `address` at `read_clock` can be part of a passed wait, updating
    /// `self.watch` and `self.is_still`. Returns `1` for Super FX SFR low byte (`$3030`),
    /// `2` for SFR high byte (`$3031`), or `0` otherwise.
    #[inline]
    fn check_read(&mut self, address: u32, read_clock: u64) -> u8 {
        if !self.is_still {
            return 0;
        }
        let entry = self.bus.pages[(address >> PAGE_BITS) as usize & (PAGES - 1)];
        match entry & KIND_MASK {
            KIND_MAIN | KIND_ROM | KIND_RAM => 0,
            _ => self.check_read_other(entry, address, read_clock),
        }
    }

    #[inline(never)]
    fn check_read_other(&mut self, entry: u32, address: u32, read_clock: u64) -> u8 {
        match entry & KIND_MASK {
            KIND_ROM_PARTIAL => {
                if self.bus.cartridge.rom((entry & START_MASK) | (address & OFFSET)).is_none() {
                    self.is_still = false;
                }
                0
            }
            KIND_CHIP | KIND_CHIP_ROM | KIND_CHIP_RAM | KIND_CHIP_NEW => {
                let (rom, ram) = self.bus.cartridge.memories();
                if self.bus.chip.as_ref().is_some_and(|chip| chip.is_still(address, rom, ram)) {
                    0
                } else if self.cycles > 0
                    && read_clock < self.bus.next
                    && self
                        .bus
                        .chip
                        .as_ref()
                        .is_some_and(|chip| chip.is_sa1_still(address, read_clock, rom, ram))
                {
                    self.watch.sa1_wait = true;
                    0
                } else {
                    self.is_still = false;
                    0
                }
            }
            KIND_REGISTERS => {
                if self.cycles == 0 || read_clock >= self.bus.next {
                    self.is_still = false;
                    return 0;
                }
                let low = address as u16;
                match low {
                    0x4212 => {
                        let bits = self.bus.hvbjoy_bits_at(read_clock);
                        match self.watch.hvbjoy {
                            None => self.watch.hvbjoy = Some(bits),
                            Some(prev) if prev == bits => {}
                            _ => self.is_still = false,
                        }
                        0
                    }
                    0x4210 => {
                        if !self.bus.nmi_flag && read_clock < self.bus.nmi_at {
                            self.watch.rdnmi = true;
                        } else {
                            self.is_still = false;
                        }
                        0
                    }
                    _ if self.bus.has_chip_register(low) => {
                        let (rom, ram) = self.bus.cartridge.memories();
                        let reg_addr = u32::from(low);
                        if self
                            .bus
                            .chip
                            .as_ref()
                            .is_some_and(|chip| chip.is_sa1_still(reg_addr, read_clock, rom, ram))
                        {
                            self.watch.sa1_wait = true;
                            0
                        } else if let Some(byte) =
                            self.bus.chip.as_ref().and_then(|chip| chip.gsu_status_byte(reg_addr))
                        {
                            self.watch.gsu_status = true;
                            if byte == 1 {
                                self.watch.gsu_status_high = true;
                                2
                            } else {
                                1
                            }
                        } else {
                            self.is_still = false;
                            0
                        }
                    }
                    _ => {
                        self.is_still = false;
                        0
                    }
                }
            }
            _ => {
                self.is_still = false;
                0
            }
        }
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
        let clocks = self.bus.clocks(address);
        let gsu_kind = self.check_read(address, self.bus.clock + clocks);
        self.took(clocks);
        self.open_bus = self.bus.read(address);
        if self.track_gsu {
            if let Some(slot) = self.log.get_mut(self.logged) {
                *slot = CycleLog { address, value: self.open_bus, gsu_kind };
            }
            self.logged += 1;
            if gsu_kind == 1 && self.open_bus & 0x20 == 0 {
                self.is_still = false;
            }
        }
        self.open_bus
    }

    fn read_vector(&mut self, address: u32) -> u8 {
        self.is_still = false;
        self.bus.read_vector(address)
    }

    fn write(&mut self, address: u32, value: u8) {
        let entry = self.bus.pages[(address >> PAGE_BITS) as usize & (PAGES - 1)];
        match (entry & KIND_MASK, self.writes.get_mut(self.count)) {
            (KIND_MAIN, Some(write)) => {
                let at = ((entry & START_MASK) | (address & OFFSET)) as usize & (MAIN_MEMORY - 1);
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
        if self.track_gsu {
            if let Some(slot) = self.log.get_mut(self.logged) {
                *slot = CycleLog { address: u32::MAX, value: 0, gsu_kind: 0 };
            }
            self.logged += 1;
        }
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

    /// Writes to main memory, without time.
    fn write_again(&mut self, writes: &[Write]) {
        for write in writes {
            self.main[write.at] = write.value;
        }
    }
}
