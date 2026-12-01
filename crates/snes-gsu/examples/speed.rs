//! Times the GSU, on one core of this computer, for 10 emulated seconds of each program
//! (about a minute in all):
//!
//! ```sh
//! cargo run --release -p snes-gsu --locked --example speed
//! ```
//!
//! The programs are made up, loop, and are no measurement of games:
//!
//! - **cache:** arithmetic, moves and a branch, all from the code cache.
//! - **ROM:** the same without CACHE, so that each byte is fetched from the ROM.
//! - **PLOT:** rows of pixels with 16 colours, from the cache. Four of the five
//!   instructions in its inner loop are PLOT, and the other one is LOOP.
//! - **data:** GETB, STW and LDW, from the cache.
//!
//! Instructions are counted from the program: each loop has a known number, and a prefix
//! counts as one. The number of loops comes from a register that counts them.
//!
//! Then it compares ways to find STOP's interrupt, with the first program: one call for
//! all of the time, [`Gsu::next_event`] each time, and [`Ahead`]. The last two are also
//! timed with a main processor that reads SFR every 30 clocks.
//!
//! **Only compare times on the same computer and in the same run.** It prints a hash of
//! the state at the end, and two versions that do the same have the same one. It is made from
//! the names of the fields too, so it changes when they do.

use std::hint::black_box;
use std::time::{Duration, Instant};

use snes_gsu::{Ahead, Gsu, Model};

const SECOND: u64 = 21_477_272;
const ROUNDS: usize = 5;

struct Program {
    name: &'static str,
    /// What runs at $8000.
    code: Vec<u8>,
    /// How many instructions each loop has. Every loop adds 1 to R9.
    instructions: u64,
    fast: bool,
}

#[derive(Clone)]
struct Cart {
    gsu: Gsu,
    rom: Vec<u8>,
    ram: Vec<u8>,
}

fn cart(program: &Program) -> Cart {
    let mut rom: Vec<u8> = (0..0x10_0000_u32).map(|n| ((n * 37) >> 3) as u8).collect();
    rom[..program.code.len()].copy_from_slice(&program.code);
    let mut ram = vec![0; 0x1_0000];
    let mut gsu = Gsu::new(Model::Gsu2);
    // The GSU has both buses, with 16 colours and 192 lines, and starts at $8000.
    for (address, value) in [
        (0x303a, 0x39),
        (0x3039, program.fast.into()),
        (0x3012, 0),
        (0x3013, 0),
        (0x301e, 0x00),
        (0x301f, 0x80),
    ] {
        gsu.write(address, value, 0, &rom, &mut ram);
    }
    Cart { gsu, rom, ram }
}

/// A loop: some code before it, its body, and a BRA back to its start with INC R9 as the delay
/// slot.
fn looped(start: &[u8], body: &[u8]) -> Vec<u8> {
    let back = -(body.len() as i32 + 2);
    [start, body, &[0x05, back as u8, 0xd9]].concat()
}

/// FNV-1a over what can be seen of a state.
fn hash(cart: &Cart) -> u64 {
    let text = format!("{:?}", cart.gsu);
    let bytes = text.bytes().chain(cart.ram.iter().copied());
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// The shortest of some rounds, and what the last one left.
fn time(program: &Program, mut run: impl FnMut(&mut Cart)) -> (Duration, Cart) {
    let mut best = Duration::MAX;
    let mut last = None;
    for _ in 0..ROUNDS {
        let mut cart = cart(program);
        let start = Instant::now();
        run(black_box(&mut cart));
        best = best.min(start.elapsed());
        last = Some(cart);
    }
    (best, last.unwrap())
}

fn main() {
    #[rustfmt::skip]
    let arithmetic = [
        0x21, 0x52,         // WITH R1, ADD R2
        0xb1, 0x13, 0x63,   // FROM R1, TO R3, SUB R3
        0x3e, 0x53,         // ALT2, ADD #3
        0x96, 0xc3,         // ASR, OR R3
        0x22, 0x14,         // MOVE R4,R2
        0xd2, 0x82,         // INC R2, MULT R2
        0xa5, 0x11,         // IBT R5,#$11
        0x4d, 0x97,         // SWAP, ROR
    ];
    // 17 bytes are 16 instructions. BRA and INC R9 are 2 more.
    let arithmetic_count = 16 + 2;
    #[rustfmt::skip]
    let plot = [
        0xa1, 0x00,         // IBT R1,#0
        0xac, 0x40,         // IBT R12,#64
        0xd2,               // INC R2
        0xb2, 0x4e,         // FROM R2, COLOR
        0x2f, 0x1d,         // MOVE R13,R15
        0x4c, 0x4c, 0x4c,   // PLOT, 3 times
        0x3c, 0x4c,         // LOOP, and one more PLOT
    ];
    // 7 before the 64 turns of 5.
    let plot_count = 7 + 64 * 5 + 2;
    #[rustfmt::skip]
    let data = [
        0xde, 0x13, 0xef,   // INC R14, TO R3, GETB
        0x53, 0x32,         // ADD R3, STW (R2)
        0xd2, 0xd2,         // INC R2, twice
        0x14, 0x45,         // TO R4, LDW (R5)
        0xd5, 0xd5,         // INC R5, twice
    ];
    let data_count = 11 + 2;

    // CACHE, then CMODE with POR as 1, so that colour 0 is drawn too.
    let cache = [0x02, 0xa0, 0x01, 0x3d, 0x4e];
    let programs = [false, true].map(|fast| {
        let speed = |slow, quick| if fast { quick } else { slow };
        [
            Program {
                name: speed("cache, 10.7 MHz", "cache, 21.4 MHz"),
                code: looped(&cache, &arithmetic),
                instructions: arithmetic_count,
                fast,
            },
            Program {
                name: speed("ROM, 10.7 MHz", "ROM, 21.4 MHz"),
                code: looped(&cache[1..], &arithmetic),
                instructions: arithmetic_count,
                fast,
            },
            Program {
                name: speed("PLOT, 10.7 MHz", "PLOT, 21.4 MHz"),
                code: looped(&cache, &plot),
                instructions: plot_count,
                fast,
            },
            Program {
                name: speed("data, 10.7 MHz", "data, 21.4 MHz"),
                code: looped(&cache, &data),
                instructions: data_count,
                fast,
            },
        ]
    });

    let seconds = 10;
    let end = seconds * SECOND;
    println!("{:17} {:>9} {:>14} {:>12}  hash", "program", "time (s)", "million/s", "x real time");
    for program in programs.iter().flatten() {
        // R9 has 16 bits, so it is read before it can wrap.
        let mut loops = 0;
        let (best, cart) = time(program, |cart| {
            loops = 0;
            cart.gsu.run_to(end, &cart.rom, &mut cart.ram);
        });
        // Count in a copy that is stopped in between, and not timed.
        let mut counted = self::cart(program);
        let mut last = 0;
        let mut now = 0;
        while now < end {
            now = (now + 50_000).min(end);
            counted.gsu.run_to(now, &counted.rom, &mut counted.ram);
            let mut copy = counted.clone();
            copy.gsu.write(0x3030, 0, now, &copy.rom, &mut copy.ram);
            let read = |copy: &mut Cart, address| {
                copy.gsu.read(address, now, &copy.rom, &mut copy.ram).unwrap()
            };
            let found = u16::from_le_bytes([read(&mut copy, 0x3012), read(&mut copy, 0x3013)]);
            loops += u64::from(found.wrapping_sub(last));
            last = found;
        }
        assert!(counted.gsu == cart.gsu && counted.ram == cart.ram);
        let count = loops * program.instructions;
        println!(
            "{:17} {:>9.3} {:>14.1} {:>12.1}  {:016x}",
            program.name,
            best.as_secs_f64(),
            count as f64 / best.as_secs_f64() / 1e6,
            seconds as f64 / best.as_secs_f64(),
            hash(&cart)
        );
    }

    println!(
        "\nfinding the interrupt, for {} (seconds for {seconds} emulated)",
        programs[0][0].name
    );
    let program = &programs[0][0];
    let (once, expect) = time(program, |cart| cart.gsu.run_to(end, &cart.rom, &mut cart.ram));
    let (events, found) = time(program, |cart| {
        while let Some(time) = cart.gsu.next_event().filter(|&time| time < end) {
            cart.gsu.run_to(time, &cart.rom, &mut cart.ram);
        }
        cart.gsu.run_to(end, &cart.rom, &mut cart.ram);
    });
    assert!(found.gsu == expect.gsu);
    let (looking, found) = time(program, |cart| {
        let mut ahead = Ahead::new();
        let mut now = 0;
        // As if a frame's end limited it.
        while let Some(time) = ahead
            .look(&mut cart.gsu, now, now + 357_368, &cart.rom, &mut cart.ram)
            .filter(|&time| time < end)
        {
            now = time;
        }
        ahead.settle(&mut cart.gsu, end, &cart.rom, &mut cart.ram);
    });
    assert!(found.gsu == expect.gsu);
    println!("one call             {:.3}", once.as_secs_f64());
    println!("next_event each time {:.3}", events.as_secs_f64());
    println!("Ahead, undisturbed   {:.3}", looking.as_secs_f64());

    let mut polled = [Duration::ZERO; 2];
    let mut states = Vec::new();
    for (looks, polled) in polled.iter_mut().enumerate() {
        let (best, cart) = time(program, |cart| {
            let mut ahead = Ahead::new();
            let (mut now, mut poll) = (0, 30);
            while now < end {
                let next = if looks == 1 {
                    ahead.look(&mut cart.gsu, now, u64::MAX, &cart.rom, &mut cart.ram)
                } else {
                    cart.gsu.run_to(now, &cart.rom, &mut cart.ram);
                    cart.gsu.next_event()
                };
                now = next.unwrap_or(poll).min(poll).min(end);
                if now == poll {
                    if looks == 1 {
                        ahead.settle(&mut cart.gsu, now, &cart.rom, &mut cart.ram);
                    }
                    black_box(cart.gsu.read(0x3030, now, &cart.rom, &mut cart.ram));
                    poll += 30;
                }
            }
            ahead.settle(&mut cart.gsu, end, &cart.rom, &mut cart.ram);
        });
        *polled = best;
        states.push(cart.gsu);
    }
    assert!(states[0] == states[1]);
    println!("next_event and SFR every 30 clocks {:.3}", polled[0].as_secs_f64());
    println!("Ahead and SFR every 30 clocks      {:.3}", polled[1].as_secs_f64());
}
