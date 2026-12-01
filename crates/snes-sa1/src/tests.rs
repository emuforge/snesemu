//! Random machines: the same in any pieces, with and without passing waits, and after copies and
//! savestates. And what [`Sa1::next_event`] gives is never too late.

use super::*;

/// Numbers that look random, and are the same each time (xorshift).
#[derive(Clone)]
struct Random(u64);

impl Random {
    /// They start in the same way for seeds that are close, so the first ones are not used.
    fn new(seed: u64) -> Self {
        let mut random = Self((seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        (0..8).for_each(|_| _ = random.next());
        random
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: u64) -> u64 {
        (self.next() >> 8) % limit
    }

    fn byte(&mut self) -> u8 {
        (self.next() >> 24) as u8
    }

    fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.below(choices.len() as u64) as usize]
    }
}

/// What the main processor does.
#[derive(Clone, Copy, Debug)]
enum Access {
    Read(u32),
    Write(u32, u8),
    Vector(u32),
    Uses(Uses),
}

#[derive(Clone, Debug, PartialEq)]
struct Machine {
    chip: Sa1,
    rom: Vec<u8>,
    ram: Vec<u8>,
}

impl Machine {
    fn run(&mut self, clock: u64) {
        self.chip.run_to(clock, &self.rom, &mut self.ram);
    }

    fn access(&mut self, access: Access, clock: u64) -> Option<u8> {
        let Self { chip, rom, ram } = self;
        match access {
            Access::Read(address) => chip.read(address, clock, rom, ram),
            Access::Vector(address) => chip.vector(address, clock, rom, ram),
            Access::Write(address, value) => {
                chip.write(address, value, clock, rom, ram);
                None
            }
            Access::Uses(uses) => {
                chip.set_main_uses(uses, clock, rom, ram);
                None
            }
        }
    }

    /// Runs up to a time in random pieces, or clock by clock.
    fn run_in_pieces(&mut self, clock: u64, random: &mut Random, longest: u64) {
        while self.chip.time() < clock {
            let piece = 1 + random.below(longest);
            self.run((self.chip.time() + piece).min(clock));
        }
    }
}

/// Some instructions that use the SA-1's hardware, or anything.
fn instruction(random: &mut Random, code: &mut Vec<u8>) {
    let mut store = |register: u16, value: u8| {
        let [low, high] = register.to_le_bytes();
        code.extend([0xA9, value, 0x8D, low, high]);
    };
    let [first, second] = [random.byte(), random.byte()];
    match random.below(20) {
        // An IRQ or a message for the main processor.
        0 => store(0x2209, first),
        // Interrupts on, and flags cleared.
        1 => store(0x220A, first & 0xF0),
        2 => store(0x220B, first | 0x60),
        // The timer, often with a small H.
        3 => {
            store(0x2210, first & 0x83);
            store(0x2212, second);
            store(0x2213, 0);
        }
        // A normal DMA of up to 127 bytes.
        4 => {
            store(0x2230, 0x80 | first & 0x47);
            store(0x2238, second & 0x7F);
            store(0x2239, 0);
            store(0x2236, first);
            store(0x2237, second);
        }
        // A conversion, of either type.
        5 => {
            store(0x2230, random.pick(&[0x30, 0xB0, 0xA0]));
            store(0x2231, first & 0x1F);
            store(0x2236, second);
        }
        6 => store(0x2240 | u16::from(first & 0xF) | 7, second),
        7 => store(0x2250 + u16::from(first % 12), second),
        8 => store(random.pick(&[0x2225, 0x2227, 0x222A, 0x223F]), first | 0x80),
        9 => store(0x2200 | u16::from(first & 0x7F), second),
        // LDA of a register, or of anything.
        10 => code.extend([0xAD, first % 16, 0x23]),
        11 => code.extend([0xAF, first, second, random.byte()]),
        // STA, INC and JSR (a,x) with memory or registers.
        12 => code.extend([0x8D, first, 0x30 | second & 7]),
        13 => code.extend([0xEE, first, 0x60 | second & 0x1F]),
        14 => code.extend([random.pick(&[0x22, 0xFC, 0x20]), first, 0x80 | second & 0x1F]),
        // REP, SEP, XCE, CLI, TCS and MVN.
        15 => code.extend([random.pick(&[0xC2, 0xE2]), first & 0x35]),
        16 => code.extend(random.pick(&[[0x18, 0xFB], [0x58, 0x58], [0x5B, 0x1B], [0x9A, 0xEA]])),
        17 => code.extend([0x54, random.pick(&[0x00, 0x40, 0x60]), random.pick(&[0, 0x40, 0x60])]),
        // WAI, in a short loop or not.
        18 => code.extend([0xCB, random.pick(&[0x80, 0xEA]), random.pick(&[0xFD, 0xEA])]),
        // Anything. STP is rare enough here.
        _ => code.extend([first, second]),
    }
}

/// A machine that can do anything. Its SA-1 is let go at clock 8.
fn machine(random: &mut Random) -> Machine {
    let region = random.pick(&[Region::Ntsc, Region::Pal]);
    machine_of(region, random)
}

fn machine_of(region: Region, random: &mut Random) -> Machine {
    let rom_size = random.pick(&[0x8000, 0xFFFF, 0x1_0000, 0x1_8000, 0x10_0000, 0x18_0001]);
    let ram_size = random.pick(&[0, 1, 0x7FF, 0x2000, 0x3001, 0x2_0000, 0x4_0000]);
    let mut rom = Vec::new();
    while rom.len() < 0x8000 {
        instruction(random, &mut rom);
    }
    rom.truncate(0x8000);
    // BRK and COP start somewhere in the program.
    for at in [0x7FE4, 0x7FE6, 0x7FF4] {
        rom[at + 1] = 0x80 | random.byte() & 0x3F;
    }
    rom.resize(rom_size, 0x1A);
    let ram = (0..ram_size).map(|_| random.byte()).collect();
    let mut machine = Machine { chip: Sa1::new(region), rom, ram };
    let i_ram: Vec<_> = (0..0x800).map(|_| random.byte()).collect();
    assert!(machine.chip.load_i_ram(&i_ram));
    for register in 0x2203..0x2209 {
        let value = 0x80 | random.byte() & 0x3F;
        machine.access(Access::Write(register, value), 0);
    }
    let writes = [(0x2201, 0xA0), (0x2226, 0x80), (0x2228, 0), (0x2229, 0xFF), (0x2200, 0)];
    for (register, value) in writes {
        machine.access(Access::Write(register, value), 8);
    }
    machine
}

fn access(random: &mut Random) -> Access {
    let [value, other] = [random.byte(), random.byte()];
    let low = u32::from(value) | u32::from(other) << 8;
    let memory = random.pick(&[0x3000 | low & 0x7FF, 0x6000 | low & 0x1FFF, 0x40_0000 | low]);
    match random.below(16) {
        // Control: mostly with the program running, and at times in its reset, or waiting.
        0 | 1 => Access::Write(0x2200, value & 0x9F),
        2 => Access::Write(0x2200, random.pick(&[0x20, 0x40, 0x60, 0x00])),
        3 => Access::Write(0x2201, random.pick(&[0x00, 0x20, 0x80, 0xA0])),
        4 | 5 => Access::Write(0x2202, value),
        6 => Access::Write(0x2200 | u32::from(value & 0x3F), other),
        7 => Access::Write(0x2231 + u32::from(value) % 7, other & 0x7F),
        8 | 9 => Access::Write(memory, random.byte()),
        10 => Access::Read(0x2300),
        11 => Access::Vector(0xFFE0 | low & 0xF),
        12 => Access::Uses(Uses { rom: low & 1 != 0, bw_ram: low & 2 != 0, i_ram: low & 4 != 0 }),
        13 => Access::Read(low | u32::from(random.byte()) << 16),
        _ => Access::Read(memory),
    }
}

/// Accesses with their times. Some come at the same time, and most soon after each other.
fn accesses(random: &mut Random, count: usize) -> Vec<(u64, Access)> {
    let mut clock = 8;
    let mut next = || {
        clock += random.pick(&[0, 1, 6, 8, 8, 8, 30, 100, 500, 3000]);
        (clock, access(random))
    };
    (0..count).map(|_| next()).collect()
}

/// How often the random machines were in states that need care.
#[derive(Debug, Default)]
struct Seen {
    ahead: u64,
    held_memory_or_register: u64,
    dma: u64,
    first_tile: u64,
    tiles: u64,
    waits: u64,
    stopped: u64,
    irqs: u64,
}

impl Seen {
    fn look(&mut self, chip: &Sa1) {
        let is_ahead = chip.processor_time() > chip.time();
        self.ahead += u64::from(is_ahead);
        self.held_memory_or_register += u64::from(chip.chip.held != Held::EMPTY);
        self.dma += u64::from(chip.chip.dma.transfer.is_some());
        let ready = chip.chip.dma.conversion.as_ref().map(|it| it.ready);
        self.first_tile += u64::from(ready.is_some_and(|ready| ready != NEVER));
        self.tiles += u64::from(ready == Some(NEVER));
        self.waits += u64::from(chip.cpu.next == Next::Wait && chip.chip.signals.runs());
        self.stopped += u64::from(chip.cpu.next == Next::Stopped || !chip.chip.signals.runs());
        self.irqs += u64::from(chip.irq());
        // Only the processor can be ahead, and not by a whole longest step.
        assert!(chip.processor_time() < chip.time() + LONGEST_STEP);
    }
}

#[test]
fn how_the_time_is_cut_into_calls_changes_nothing() {
    let mut seen = Seen::default();
    for seed in 0..1500 {
        let mut random = Random::new(seed);
        let machine = machine(&mut random);
        let accesses = accesses(&mut random, 60);
        let mut whole = machine.clone();
        // Clock by clock, and two with random pieces.
        let mut others = [1, 9, 700].map(|longest| (longest, machine.clone()));
        for &(clock, access) in &accesses {
            let value = whole.access(access, clock);
            // All are at this time, also those that did not have to catch up.
            let mut same = whole.clone();
            same.run(clock);
            seen.look(&same.chip);
            for (longest, other) in &mut others {
                other.run_in_pieces(clock, &mut random, *longest);
                assert_eq!(other.access(access, clock), value, "{seed} {clock} {access:?}");
                assert_eq!(other.chip.irq(), same.chip.irq());
                assert!(*other == same, "{seed} {clock} {access:?} {longest}");
            }
        }
    }
    println!("{seen:?}");
    let Seen { ahead, held_memory_or_register: held, dma, first_tile, tiles, waits, .. } = seen;
    for count in [ahead, held, dma, first_tile, tiles, waits, seen.stopped, seen.irqs] {
        assert!(count >= 100, "a state was not tested enough: {seen:?}");
    }
}

#[test]
fn passing_a_wait_gives_the_same_as_each_of_its_cycles() {
    let mut passed = 0;
    for seed in 0..1500 {
        let mut random = Random::new(seed + 10_000);
        let mut quick = machine(&mut random);
        let mut exact = quick.clone();
        for (clock, access) in accesses(&mut random, 60) {
            if quick.chip.cpu.next == Next::Wait && quick.chip.chip.clock < clock {
                passed += 1;
            }
            if clock > exact.chip.time() {
                exact.chip.run::<false>(clock, &exact.rom, &mut exact.ram);
            }
            quick.run(clock);
            assert!(quick == exact, "{seed} {clock}");
            assert_eq!(quick.access(access, clock), exact.access(access, clock));
            assert!(quick == exact, "{seed} {clock} {access:?}");
        }
    }
    println!("waits: {passed}");
    assert!(passed >= 100, "{passed}");
}

#[test]
fn the_next_event_is_never_too_late() {
    let (mut rises, mut later, mut none) = (0, 0, 0);
    for seed in 0..1500 {
        let mut random = Random::new(seed + 20_000);
        let mut machine = machine(&mut random);
        for (clock, access) in accesses(&mut random, 40) {
            machine.run(clock);
            machine.access(access, clock);
            if random.below(4) != 0 || machine.chip.irq() {
                continue;
            }
            // One only looks when it has to, as a core does. The other goes clock by clock.
            let (mut jumping, mut exact) = (machine.clone(), machine.clone());
            let end = machine.chip.time() + random.pick(&[100, 2000]);
            while jumping.chip.time() < end && !jumping.chip.irq() {
                let next = jumping.chip.next_event();
                assert!(next.is_none_or(|next| next > jumping.chip.time()), "{seed}");
                none += u64::from(next.is_none());
                let until = next.unwrap_or(end).min(end);
                later += u64::from(until > jumping.chip.processor_time() + LONGEST_STEP);
                jumping.run(until);
                // Up to there, nothing is seen. At that time it can be.
                while exact.chip.time() < until {
                    assert!(!exact.chip.irq(), "{seed}: it came before {until}");
                    exact.run(exact.chip.time() + 1);
                }
                assert!(jumping == exact, "{seed} {until}");
            }
            rises += u64::from(jumping.chip.irq());
        }
    }
    println!("rises: {rises}, long times: {later}, none: {none}");
    assert!(rises >= 100 && later >= 100 && none >= 100, "{rises} {later} {none}");
}

/// An instruction that reads what a program can wait for: one of a few bytes in memory, the flags, or
/// what depends on the time.
fn poll(random: &mut Random, code: &mut Vec<u8>) {
    let place = random.byte() & 3;
    match random.below(12) {
        0..=3 => code.extend([0xAD, place, 0x30]),
        4 => code.extend([0xA5, place]),
        5 | 6 => code.extend([0xAD, place, 0x60]),
        7 => code.extend([0xAF, place, 0x00, random.pick(&[0x40, 0x60, 0x80])]),
        8 | 9 => code.extend([0xAD, 0x01, 0x23]),
        // The timer's counters, and the arithmetic's results with the variable-length data.
        10 => code.extend([0xAD, 0x02 + place, 0x23]),
        _ => code.extend([0xAD, 0x06 + random.byte() % 8, 0x23]),
    }
}

/// A machine whose program often waits in a loop, of any kind.
fn waiting_machine(random: &mut Random) -> Machine {
    let mut machine = machine(random);
    let mut code = Vec::new();
    // An RTS, after something that jumps over it.
    code.extend([0x80, 0x01, 0x60]);
    while code.len() < 0x3F00 {
        match random.below(8) {
            0 => instruction(random, &mut code),
            // INC, and messages for the main processor.
            1 => code.extend([0xEE, random.byte() & 3, 0x30]),
            2 => code.extend([0xA9, random.byte() | 0x80, 0x8D, 0x09, 0x22]),
            // The timer by H, with its interrupt or without.
            3 => code.extend([0xA9, random.byte() & 0x83, 0x8D, 0x10, 0x22]),
            4 => code.extend([0xA9, random.byte(), 0x8D, 0x0A, 0x22]),
            5 => code.extend([random.pick(&[0x58, 0x78]), 0xA9, 0x60, 0x8D, 0x0B, 0x22]),
            _ => {}
        }
        let start = code.len();
        for _ in 0..1 + random.below(3) {
            poll(random, &mut code);
            match random.below(8) {
                0 => code.extend([0x29, random.byte()]),
                1 => code.extend([0xC9, random.byte() & 3]),
                // TAX, and INX at times, so that each round is another one.
                2 => code.push(random.pick(&[0xAA, 0xAA, 0xE8])),
                // JSR pushes.
                3 if random.below(3) == 0 => code.extend([0x20, 0x02, 0x80]),
                // A small loop within this one.
                4 if random.below(2) == 0 => code.extend([0xA2, 0x03, 0xCA, 0xD0, 0xFD]),
                _ => {}
            }
        }
        let back = start as i64 - (code.len() as i64 + 2);
        code.extend([random.pick(&[0xD0, 0xF0, 0xF0, 0x10, 0x30, 0x80, 0xB0]), back as u8]);
    }
    code.extend([0x4C, 0x00, 0x80]);
    machine.rom[..code.len()].copy_from_slice(&code);
    machine
}

/// What the main processor does while such a program runs.
fn small_access(random: &mut Random) -> Access {
    let place = u32::from(random.byte() & 3);
    let memory = random.pick(&[0x3000, 0x6000, 0x40_0000]) | place;
    match random.below(16) {
        0 => access(random),
        1 | 2 => Access::Write(memory, random.byte() & 0x83),
        3 => Access::Write(0x2200, random.byte() & 0x9F),
        4 => Access::Write(0x2202, 0xFF),
        5 => Access::Write(0x2201, random.pick(&[0x00, 0x80, 0xA0, 0xA0])),
        6 => Access::Vector(random.pick(&[0xFFEA, 0xFFEE])),
        7 => Access::Read(random.pick(&[0xFFEA, 0xFFEE, 0x8000])),
        8 | 9 => Access::Read(0x2300),
        10 => Access::Write(0x2202, 0xFF),
        _ => Access::Read(memory),
    }
}

#[test]
fn a_loop_that_waits_gives_the_same_as_each_of_its_steps() {
    let (mut peeks, mut long, mut waited, mut events, mut rises, mut ended) = (0, 0, 0, 0, 0, 0);
    for seed in 0..2600 {
        let mut random = Random::new(seed + 70_000);
        let mut quick = waiting_machine(&mut random);
        let mut exact = quick.clone();
        let mut clock = 8;
        for _ in 0..80 {
            clock += random.pick(&[0, 1, 6, 8, 8, 30, 100, 500, 3000]);
            let access = small_access(&mut random);
            if clock > exact.chip.time() {
                exact.chip.run::<false>(clock, &exact.rom, &mut exact.ram);
            }
            let waits = quick.chip.waits(clock);
            if waits {
                // It is left alone, and what can be seen is the same.
                long += u64::from(clock > quick.chip.processor_time() + LONGEST_STEP);
                assert_eq!(quick.chip.irq(), exact.chip.irq(), "{seed} {clock}");
                assert!(quick.chip.next_event().is_none_or(|next| next > clock), "{seed} {clock}");
                assert!(quick.ram == exact.ram, "{seed} {clock}");
            }
            let given = match access {
                Access::Read(address) if waits => {
                    peeks += 1;
                    quick.chip.peek(address, &quick.rom, &quick.ram)
                }
                _ => quick.access(access, clock),
            };
            assert_eq!(given, exact.access(access, clock), "{seed} {clock} {access:?}");
            ended += u64::from(waits && !quick.chip.waits(clock));
            if random.below(3) == 0 {
                quick.run(clock);
                assert!(quick == exact, "{seed} {clock} {access:?}");
                waited += u64::from(quick.chip.waits(clock + 1));
            }
            // Nothing comes before the next event. At its time it can. It is also right for a chip
            // that was left alone, but not for one that is only late.
            if !quick.chip.waits(clock) {
                quick.run(clock);
            }
            if random.below(8) != 0 || quick.chip.irq() {
                continue;
            }
            let (mut jumping, mut slow, mut now) = (quick.clone(), exact.clone(), clock);
            let end = clock + random.pick(&[100, 1000]);
            while now < end && !jumping.chip.irq() {
                let next = jumping.chip.next_event().unwrap_or(u64::MAX);
                events += u64::from(next > now + 200);
                let until = next.min(end).max(now + 1);
                while now < until {
                    assert!(!slow.chip.irq(), "{seed}: it came before {until}");
                    now += 1;
                    slow.chip.run::<false>(now, &slow.rom, &mut slow.ram);
                }
                jumping.run(until);
                assert!(jumping == slow, "{seed} {until}");
            }
            rises += u64::from(jumping.chip.irq());
        }
    }
    println!("{peeks} {long} {waited} {events} {rises} {ended}");
    for count in [peeks, long, waited, events, rises, ended] {
        assert!(count >= 100, "not tested enough: {count}");
    }
}

#[test]
fn the_rom_is_read_where_the_blocks_have_it_after_any_change() {
    let mut random = Random::new(80_000);
    let mut quick = 0;
    for size in [0, 1, 0xFFF, 0x1000, 0x7FFF, 0x8000, 0x1_8000, 0x18_0001, 0x30_0000] {
        let rom: Vec<u8> = (0..size).map(|_| random.byte()).collect();
        let mut machine = Machine { chip: Sa1::new(Region::Ntsc), rom, ram: Vec::new() };
        let mut saved = save(&mut machine.chip);
        let mut address = 0x8000;
        for clock in 0..40_000 {
            match random.below(120) {
                0..=5 => {
                    let register = 0x2220 + random.below(4) as u32;
                    machine.access(Access::Write(register, random.byte()), clock);
                }
                6 => machine.chip.reset(clock),
                7 => saved = save(&mut machine.chip),
                8 => load(&mut machine.chip, &saved).unwrap(),
                9..=20 => address = random.next() as u32 & 0xFF_FFFF,
                // Often the same page again.
                _ => address = address & !0x1FFF | random.below(0x2000) as u32,
            }
            if map::area(address) == Area::Rom {
                let map = &mut machine.chip.chip.map;
                let exact = map::rom_byte(&machine.rom, map.rom(address));
                quick += u64::from(map.page.has(address));
                assert_eq!(map.read_rom(address, &machine.rom), exact, "{size:X} {address:06X}");
            }
        }
    }
    assert!(quick > 5000, "{quick}");
}

#[test]
fn copies_at_any_time_go_on_in_the_same_way() {
    for seed in 0..500 {
        let mut random = Random::new(seed + 30_000);
        let mut machine = machine(&mut random);
        let accesses = accesses(&mut random, 60);
        let copied = random.below(60) as usize;
        let mut copy = None;
        for (index, &(clock, access)) in accesses.iter().enumerate() {
            if index == copied {
                // At a time between two accesses, if there is one.
                machine.run(clock.saturating_sub(random.below(8)));
                copy = Some(machine.clone());
            }
            machine.access(access, clock);
        }
        let mut copy = copy.expect("it was copied");
        for &(clock, access) in &accesses[copied..] {
            copy.access(access, clock);
        }
        assert!(copy == machine, "{seed}");
    }
}

#[test]
fn random_bytes_everywhere_never_panic_or_hang() {
    for seed in 0..1000 {
        let mut random = Random::new(seed + 40_000);
        let rom_size = random.pick(&[0, 1, 2, 0x7FFF, 0x8000, 0x2_0001]);
        let ram_size = random.pick(&[0, 1, 3, 0x1FFF, 0x4_0001]);
        // STP would end most of them at once.
        let mut byte = || match random.byte() {
            0xDB => 0xEA,
            byte => byte,
        };
        let rom = (0..rom_size).map(|_| byte()).collect();
        let ram = (0..ram_size).map(|_| byte()).collect();
        let mut machine = Machine { chip: Sa1::new(Region::Pal), rom, ram };
        let mut clock = 0;
        for _ in 0..200 {
            let value = random.byte();
            machine.access(Access::Write(0x2200 | random.below(0x100) as u32, value), clock);
            machine.access(access(&mut random), clock);
            machine.access(Access::Read(random.below(1 << 32) as u32), clock);
            machine.access(Access::Write(random.below(1 << 32) as u32, value), clock);
            clock += random.below(400);
            machine.run(clock);
            assert!(machine.chip.processor_time() < clock + LONGEST_STEP);
            if random.below(50) == 0 {
                machine.chip.reset(clock);
            }
            machine.access(Access::Write(0x2200, value & 0x9F), clock);
        }
    }
}

fn save(chip: &mut Sa1) -> Vec<u8> {
    let mut io = StateIo::save();
    chip.state(&mut io);
    io.into_bytes()
}

fn load(chip: &mut Sa1, state: &[u8]) -> Result<(), String> {
    let mut io = StateIo::load(state.to_vec());
    chip.state(&mut io);
    io.failed().map_or(Ok(()), |why| Err(why.to_owned()))
}

#[test]
fn a_loaded_chip_goes_on_as_the_one_that_was_saved() {
    let mut seen = Seen::default();
    for seed in 0..600 {
        let mut random = Random::new(seed + 50_000);
        // The region is not in a state.
        let region = random.pick(&[Region::Ntsc, Region::Pal]);
        let mut plain = machine_of(region, &mut random);
        // It has the state of something else.
        let mut other = machine_of(region, &mut random);
        other.run(3000);
        let accesses = accesses(&mut random, 60);
        let mut loaded: Option<[Machine; 2]> = None;
        for &(clock, access) in &accesses {
            // At any time between two accesses, if there is one.
            let at = clock.saturating_sub(random.below(8)).max(plain.chip.time());
            if random.below(3) == 0 {
                plain.run(at);
                if let Some(machines) = &mut loaded {
                    for machine in machines {
                        machine.run(at);
                        assert!(*machine == plain, "{seed} {at}");
                    }
                }
                seen.look(&plain.chip);
                let state = save(&mut plain.chip);
                loaded = Some([Sa1::new(region), other.chip.clone()].map(|mut chip| {
                    load(&mut chip, &state).unwrap();
                    Machine { chip, ..plain.clone() }
                }));
            }
            let value = plain.access(access, clock);
            for machine in loaded.iter_mut().flatten() {
                assert_eq!(machine.access(access, clock), value, "{seed} {clock} {access:?}");
                // What was found about loops is no part of a state, and can only make this later.
                let event = |machine: &Machine| {
                    let mut chip = machine.chip.clone();
                    chip.forget();
                    chip.next_event()
                };
                assert_eq!(event(machine), event(&plain));
                assert!(*machine == plain, "{seed} {clock} {access:?}");
            }
        }
        for machine in loaded.iter_mut().flatten() {
            machine.run(1_000_000);
            plain.run(1_000_000);
            assert!(*machine == plain, "{seed}");
        }
    }
    println!("{seen:?}");
    let Seen { ahead, held_memory_or_register: held, dma, first_tile, tiles, waits, .. } = seen;
    for count in [ahead, held, dma, first_tile, tiles, waits, seen.stopped, seen.irqs] {
        assert!(count >= 20, "a state was not tested enough: {seen:?}");
    }
}

#[test]
fn a_damaged_state_is_refused_or_runs_soon() {
    let (mut refused, mut not_now, mut ran) = (0, 0, 0);
    for seed in 0..40 {
        let mut random = Random::new(seed + 60_000);
        let mut machine = machine(&mut random);
        machine.run(30_000_000);
        for (clock, access) in accesses(&mut random, 30) {
            machine.access(access, 30_000_000 + clock);
        }
        let now = machine.chip.time();
        let state = save(&mut machine.chip);
        let mut other = machine.clone();
        // I-RAM can have any values.
        let places = (0..state.len()).filter(|&at| !(250..0x850).contains(&at) || at % 97 == 0);
        for at in places {
            assert!(load(&mut other.chip, &state[..at]).is_err(), "{at}");
            for value in [0, 1, 0x20, 0x7F, 0x80, 0xFF, random.byte()] {
                let mut damaged = state.clone();
                damaged[at] = value;
                if load(&mut other.chip, &damaged).is_err() {
                    refused += 1;
                } else if other.chip.time() != now {
                    not_now += 1;
                } else {
                    ran += 1;
                    let _ = other.chip.next_event();
                    other.run(now + 2000);
                    for access in [access(&mut random), Access::Write(0x2200, 0)] {
                        other.access(access, now + 2000);
                    }
                    other.run(now + 5000);
                    assert!(other.chip.processor_time() < now + 5000 + LONGEST_STEP);
                }
            }
        }
    }
    println!("{refused} {not_now} {ran}");
    assert!(refused > 1000 && not_now > 10 && ran > 1000, "{refused}, {not_now} and {ran}");
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    Sa1::new(Region::Ntsc).state(&mut io);
    assert_eq!(io.shape_hash(), 6798194276890793231);
}
