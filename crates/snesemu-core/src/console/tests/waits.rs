//! Programs that wait in many ways, beside the same ones without passing anything.

use super::*;

/// What the programs use in main memory: what they wait for, which the NMI counts up, and so does
/// the IRQ with the second one and HDMA with the third; what it was before; and places to work in.
const FLAGS: [u8; 3] = [0x10, 0x11, 0x12];
const BEFORE: u8 = 0x20;
const WORK: u8 = 0x22;
/// Where the programs are in main memory, when they are not in the ROM.
const IN_MEMORY: u16 = 0x2000;
const NMI_HANDLER: usize = 0x200;
const IRQ_HANDLER: usize = 0x280;

/// Something to do while waiting. Most of it leaves memory as it was. `at` is where the code starts.
fn filler(random: &mut Random, at: u16, code: &mut Vec<u8>) {
    let count = 1 + random.byte() % 6;
    match random.below(40) {
        0..5 => code.push(0xEA),
        // XBA, XBA
        5..8 => code.extend([0xEB, 0xEB]),
        // PHA, PLA
        8..11 => code.extend([0x48, 0x68]),
        // JSR to the RTS at the start
        11..15 => {
            let [low, high] = at.to_le_bytes();
            code.extend([0x20, low, high]);
        }
        // INC and DEC, 8 or 16 bits
        15..19 => code.extend([0xE6, WORK, 0xC6, WORK]),
        19..22 => code.extend([0xC2, 0x20, 0xE6, WORK, 0xC6, WORK, 0xE2, 0x20]),
        // LDX #count, DEX, BNE
        22..25 => code.extend([0xA2, count, 0xCA, 0xD0, 0xFD]),
        // LDA #count, STA WORK, DEC WORK, BNE
        25..29 => code.extend([0xA9, count, 0x85, WORK, 0xC6, WORK, 0xD0, 0xFC]),
        // STX WORK, from main memory, the ROM, and where the stack is
        29..32 => code.extend([0x86, WORK, 0xAF, count, 0x30, 0x7E]),
        32..34 => code.extend([0xAD, count, 0x80]),
        34 => code.extend([0xAD, 0xF0, 0x1F]),
        // WAI
        35 => code.push(0xCB),
        // What is no wait: a counter, the time, and open bus
        36 => code.extend([0xE6, WORK + 1]),
        37 => code.extend([0xAD, 0x12, 0x42, 0x85, WORK]),
        38 => code.extend([0xAD, 0x37, 0x21]),
        _ => code.extend([0xAD, count, 0x50]),
    }
}

/// Waits until a flag changes, and does some more.
fn wait(random: &mut Random, at: u16, code: &mut Vec<u8>) {
    let flag = random.pick(&FLAGS);
    // Without IRQs, or with one that stays.
    let held = random.once_in(4);
    if held {
        code.push(0x78);
    }
    if random.once_in(8) {
        // An IRQ that comes elsewhere
        store(code, 0x4207, random.byte());
        store(code, 0x4209, random.byte());
    }
    // LDA flag, STA BEFORE
    code.extend([0xA5, flag, 0x85, BEFORE]);
    let start = code.len();
    for _ in 0..random.below(6) {
        filler(random, at, code);
    }
    if random.once_in(4) {
        code.push(0xCB);
    }
    // LDA flag, CMP BEFORE, BNE after the JMP, JMP
    code.extend([0xA5, flag, 0xC5, BEFORE, 0xD0, 0x03]);
    let [low, high] = (at + start as u16).to_le_bytes();
    code.extend([0x4C, low, high]);
    if held {
        code.push(0x58);
    }
    // INC, and what the next waits find
    code.extend([0xE6, 0x30 + random.byte() % 8]);
}

/// A handler that keeps where the picture is when it comes.
fn handler(code: &mut Vec<u8>, flags: &[u8]) {
    // PHA, LDA $2137, LDA $213C, CLC, ADC $40, STA $40, LDA $213D, EOR $41, STA $41
    code.extend([0x48, 0xAD, 0x37, 0x21, 0xAD, 0x3C, 0x21, 0x18, 0x65, 0x40, 0x85, 0x40]);
    code.extend([0xAD, 0x3D, 0x21, 0x45, 0x41, 0x85, 0x41, 0xAD, 0x10, 0x42, 0xAD, 0x11, 0x42]);
    for &flag in flags {
        code.extend([0xE6, flag]);
    }
}

fn waiting(random: &mut Random, kind: Kind, video: Video) -> Console {
    let in_rom = random.once_in(2);
    let at = if in_rom { 0x8100 } else { IN_MEMORY };
    // The RTS that is called, then CLI. NMI, IRQs at some place, and the pads.
    let mut code = vec![0xA5, 0x31, 0x60, 0x58];
    let [h, v] = [random.byte(), random.byte()];
    for (register, value) in [(0x4207, h), (0x4208, h & 1), (0x4209, v), (0x420A, 0)] {
        store(&mut code, register, value);
    }
    // HDMA that only changes the picture, or that writes to the third flag, in both ways.
    let hdma = random.below(5);
    let (control, port) = match hdma {
        0 | 1 => (random.pick(&[0x00, 0x01, 0x02, 0x03]), random.pick(&[0x21, 0x32, 0x0D])),
        2 => (0x00, 0x80),
        3 => (random.pick(&[0xC0, 0xC2]), random.pick(&[0x3F, 0x34, 0x80])),
        _ => (0x01, 0x7F),
    };
    for (register, value) in (0x4370..).zip([control, port, 0, 0, 0x7F, 0, 0, 0x7E]) {
        store(&mut code, register, value);
    }
    store(&mut code, 0x420C, if random.once_in(4) { 0 } else { 0x80 });
    store(&mut code, 0x420D, random.byte() & 1);
    store(&mut code, 0x2100, 0x0F);
    store(&mut code, 0x4200, random.pick(&[0x81, 0x80, 0x91, 0xA1, 0xB1, 0xB0]));
    let again = code.len();
    for _ in 0..12 {
        wait(random, at, &mut code);
    }
    let [low, high] = (at + again as u16).to_le_bytes();
    code.extend([0x4C, low, high]);

    let mut file = game(random, kind);
    let is_hirom =
        matches!(kind, Kind::Plain(Map::HiRom) | Kind::Dsp1 | Kind::Spc7110 | Kind::Srtc);
    let upper = if is_hirom { 0x8000 } else { 0 };
    let bank = &mut file[upper..upper + 0x8000];
    if in_rom {
        bank[0x100..][..code.len()].copy_from_slice(&code);
        // The JML at the end of what starts the console.
        bank[12..15].copy_from_slice(&[0x03, 0x81, 0x00]);
    } else {
        bank[12..15].copy_from_slice(&[0x03, 0x20, 0x7E]);
    }
    let settings = Settings { video: Some(video), memory: 0, time: TIME };
    let mut console = Console::load_with(&file, &settings, others).expect("a game");

    let mut nmi = Vec::new();
    handler(&mut nmi, &FLAGS);
    // The port for main memory starts at the third flag again.
    for (register, value) in [(0x2181, FLAGS[2]), (0x2182, 0), (0x2183, 0)] {
        store(&mut nmi, register, value);
    }
    nmi.extend([0x68, 0x40]);
    let mut irq = Vec::new();
    handler(&mut irq, &FLAGS[1..2]);
    irq.extend([0x68, 0x40]);

    let memory = console.bus.main_memory_mut();
    memory[0x100..0x104].copy_from_slice(&[0x40; 4]);
    for (jump, handler) in [(0x108, NMI_HANDLER), (0x10C, IRQ_HANDLER)] {
        let [low, high] = (handler as u16).to_le_bytes();
        memory[jump..][..3].copy_from_slice(&[0x4C, low, high]);
    }
    memory[NMI_HANDLER..][..nmi.len()].copy_from_slice(&nmi);
    memory[IRQ_HANDLER..][..irq.len()].copy_from_slice(&irq);
    memory[usize::from(IN_MEMORY)..][..code.len()].copy_from_slice(&code);
    // HDMA's table. Entries that are indirect write to the third flag.
    let lines = random.byte();
    if control & 0x40 != 0 {
        memory[0x1_0000..0x1_0007].copy_from_slice(&[lines | 1, FLAGS[2], 0, 0x91, FLAGS[2], 0, 0]);
    } else {
        memory[0x1_0000..0x1_0100].fill_with(|| random.byte() & random.byte() | 1);
    }
    console
}

/// Runs both for some frames, also from places in the middle and from states. Says how many cycles
/// were passed.
fn check_waits(kind: Kind, video: Video, seed: u64) -> [u64; 2] {
    let mut random = Random(seed);
    let mut console = waiting(&mut random, kind, video);
    let mut exact = console.clone();
    exact.waits.off = true;
    for frame in 0..12 {
        let pads = held(&mut random);
        console.run_frame(pads);
        exact.run_frame(pads);
        assert!(look_the_same(&console, &exact), "{kind:?} {video:?} {seed:X}, frame {frame}");
        let same = console.save_state() == exact.save_state();
        assert!(same, "{kind:?} {video:?} {seed:X}, frame {frame}");
        if random.once_in(4) {
            let steps = random.below(5000);
            (0..steps).for_each(|_| console.step());
            (0..steps).for_each(|_| exact.step());
        }
        if random.once_in(6) {
            // It remembers what was before the state.
            let state = exact.save_state();
            console.run_frame(pads);
            console.load_state(&state).expect("a state");
        }
        if random.once_in(12) {
            console.reset();
            exact.reset();
        }
    }
    assert_eq!(exact.waits.passed, [0; 2]);
    console.waits.passed
}

#[test]
fn passing_waits_gives_the_same_as_running_them() {
    for (number, kind) in (1..).zip(KINDS) {
        let mut passed = [0; 2];
        for seed in 1..=24 {
            let video = if seed % 4 == 0 { Video::Pal } else { Video::Ntsc };
            let seed = number << 32 | seed;
            let [wai, loops] = check_waits(kind, video, seed);
            passed = [passed[0] + wai, passed[1] + loops];
        }
        assert!(passed.iter().all(|&cycles| cycles > 100_000), "{kind:?}: {passed:?}");
    }
}
