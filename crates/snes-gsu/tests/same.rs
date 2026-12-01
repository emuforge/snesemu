//! Running it late or ahead, in any pieces, from a copy or from a loaded state, is the same as clock
//! by clock. And whatever runs, it never panics or hangs.

mod common;

use common::{Cart, Random, random_program};
use forge_state::{StateIo, Stateful};
use snes_gsu::{Ahead, Gsu, Model};

const SIZES: [usize; 9] = [0, 1, 3, 100, 0x2000, 0x8000, 0xc123, 0x1_0000, 0x2_0000];

/// Something that the main processor does.
#[derive(Clone, Copy, Debug)]
enum Access {
    Read(u32),
    Write(u32, u8),
}

/// A cartridge with a random program in the ROM, the RAM and the cache.
fn cart(random: &mut Random) -> Cart {
    let model = [Model::Mario, Model::Gsu1, Model::Gsu2][random.below(3) as usize];
    cart_with(model, random)
}

fn cart_with(model: Model, random: &mut Random) -> Cart {
    let mut cart = Cart::new(model);
    let rom = [0, 1, 777, 0x8000, 0x1_8000, 0x2_0000][random.below(6) as usize];
    let ram = SIZES[random.below(9) as usize];
    cart.rom = random_program(random, rom);
    cart.ram = random_program(random, ram);
    for (at, byte) in random_program(random, 0x200).into_iter().enumerate() {
        cart.write(0x3100 + at as u32, byte);
    }
    for n in 0..15 {
        cart.set(n, random.next() as u16);
    }
    // Mostly with its interrupt on.
    cart.write(0x3037, if random.once_in(8) { 0x80 } else { 0x20 & random.byte() });
    cart.write(0x3039, random.byte());
    cart.write(0x3038, random.byte());
    cart
}

/// What a main processor may do next. It often starts the GSU again, so that it seldom
/// stands still.
fn access(random: &mut Random, running: bool) -> Vec<Access> {
    use Access::{Read, Write};
    let buses = if random.once_in(3) { random.byte() & 0x18 } else { 0x18 };
    let scmr = Write(0x303a, random.byte() & 0x27 | buses);
    if !running {
        let bank = [0x00, 0x00, 0x01, 0x41, 0x70, 0x71, 0x60][random.below(7) as usize];
        let page = [0x00, 0x00, 0x01, 0x80, 0x90][random.below(5) as usize];
        return vec![
            Read(0x3031),
            scmr,
            Write(0x3034, bank),
            Write(0x301e, random.byte()),
            Write(0x301f, page),
        ];
    }
    vec![match random.below(12) {
        0 => scmr,
        1 => Write(0x3030, random.byte() & 0x1e | if random.once_in(2) { 0x20 } else { 0 }),
        2..=4 => Read(0x3030),
        5..=6 => Read(0x3031),
        7 => Write(0x3000 + random.below(0x500) as u32, random.byte()),
        _ => Read(0x3000 + random.below(0x500) as u32),
    }]
}

/// Does it, and says what was read.
fn apply(cart: &mut Cart, access: Access) -> Option<u8> {
    match access {
        Access::Read(address) => cart.read(address),
        Access::Write(address, value) => {
            cart.write(address, value);
            None
        }
    }
}

/// How long it takes until the next access. Short and long times are both frequent.
fn pause(random: &mut Random) -> u64 {
    let most = [4, 40, 400, 4000][random.below(4) as usize];
    random.below(most)
}

#[test]
fn any_pieces_and_copies_are_the_same_as_clock_by_clock() {
    let mut random = Random(0x7777_1234_abcd_0001);
    let mut ran = 0;
    for _ in 0..300 {
        let mut exact = cart(&mut random);
        let mut late = exact.clone();
        for _ in 0..40 {
            let end = exact.now + pause(&mut random);
            while exact.now < end {
                exact.run_to(exact.now + 1);
                ran += u64::from(exact.gsu.running());
            }
            while random.once_in(2) && late.now < end {
                late.run_to(late.now + random.below(end - late.now + 1));
                // Going on from a copy, and an older time, change nothing.
                late = late.clone();
                let now = late.now;
                late.gsu.run_to(now / 2, &late.rom, &mut late.ram);
            }
            late.run_to(end);
            assert!(exact == late);
            for access in access(&mut random, exact.gsu.running()) {
                let found = [&mut exact, &mut late].map(|cart| apply(cart, access));
                assert_eq!(found[0], found[1], "{access:x?}");
            }
            assert!(exact == late);
        }
    }
    println!("{ran} clocks were compared while the GSU ran");
    assert!(ran > 1_000_000);
}

#[test]
fn nothing_can_be_seen_before_the_next_event() {
    let mut random = Random(0x5151_9999_0000_0003);
    let (mut interrupts, mut waits, mut exact_stops) = (0, 0, 0);
    for _ in 0..2000 {
        let mut cart = cart(&mut random);
        for _ in 0..10 {
            let end = cart.now + pause(&mut random);
            let mut before = cart.gsu.irq();
            let mut event = cart.gsu.next_event();
            waits += u32::from(event.is_none() && cart.gsu.running());
            while cart.now < end {
                cart.run_to(cart.now + 1);
                if cart.gsu.irq() != before {
                    let time = event.expect("there was no event");
                    assert!(time <= cart.now, "the event is too late");
                    exact_stops += u32::from(time == cart.now);
                    interrupts += 1;
                    before = cart.gsu.irq();
                    event = cart.gsu.next_event();
                } else if event.is_some_and(|time| time <= cart.now) {
                    // Nothing happened, so there has to be a later one.
                    event = cart.gsu.next_event();
                    assert!(event.is_none_or(|time| time > cart.now));
                }
            }
            for access in access(&mut random, cart.gsu.running()) {
                apply(&mut cart, access);
            }
        }
    }
    println!("{interrupts} interrupts, {exact_stops} at the event; {waits} times without an event");
    assert!(interrupts > 1000 && waits > 100);
    // Asked again each time, the last event before an interrupt is always the exact one.
    assert_eq!(interrupts, exact_stops);
}

#[test]
fn looking_ahead_changes_nothing_and_is_never_too_late() {
    let mut random = Random(0x2468_1357_0f0f_0005);
    let (mut undone, mut long, mut stops) = (0, 0, 0);
    for round in 0..600 {
        let mut plain = cart(&mut random);
        let mut other = plain.clone();
        let mut ahead = Ahead::new();
        for _ in 0..30 {
            let end = plain.now + pause(&mut random) * (1 + random.below(3));
            let limit = if random.once_in(4) { plain.now + pause(&mut random) } else { u64::MAX };
            loop {
                let now = other.now;
                let found = ahead.look(&mut other.gsu, now, limit, &other.rom, &mut other.ram);
                // The same calls again have the same answer.
                let again = ahead.look(&mut other.gsu, now, limit, &other.rom, &mut other.ram);
                assert_eq!(found, again);
                if let Some(time) = found {
                    assert!(time > now);
                    long += u32::from(time > now + 64);
                }
                let next = found.map_or(end, |time| time.min(end));
                // Until then, nothing of the plain one changes that needs no `settle`.
                if let Some(quiet) = next.checked_sub(1).filter(|&quiet| quiet > plain.now) {
                    let (irq, running) = (plain.gsu.irq(), plain.gsu.running());
                    let has = (plain.gsu.has_rom(), plain.gsu.has_ram());
                    plain.run_to(quiet);
                    if found.is_some() {
                        assert_eq!(plain.gsu.running(), running, "it stopped too early");
                        assert_eq!((plain.gsu.has_rom(), plain.gsu.has_ram()), has);
                    }
                    assert_eq!(plain.gsu.irq(), irq);
                    assert_eq!(other.gsu.irq(), irq);
                }
                plain.run_to(next);
                other.now = next;
                stops += u32::from(plain.gsu.irq());
                if next == end {
                    break;
                }
            }
            undone += u32::from(other.gsu != plain.gsu || other.ram != plain.ram);
            ahead.settle(&mut other.gsu, end, &other.rom, &mut other.ram);
            assert!(plain == other, "round {round}");
            for access in access(&mut random, plain.gsu.running()) {
                let found = [&mut plain, &mut other].map(|cart| apply(cart, access));
                assert_eq!(found[0], found[1]);
            }
        }
    }
    println!("{undone} times undone, {long} looks over 64 clocks, {stops} times with an interrupt");
    assert!(undone > 1000 && long > 1000 && stops > 100);
}

#[test]
fn the_status_and_what_it_has_are_known_at_any_time_while_it_is_ahead() {
    let mut random = Random(0x1122_3344_5566_000d);
    // How often the status was known, and not; with what bits; and what `reach` was used for.
    let (mut known, mut unknown, mut ones, mut reached, mut stops) = (0, 0, 0, [0; 2], 0);
    for round in 0..600 {
        let mut plain = cart(&mut random);
        let mut other = plain.clone();
        let mut ahead = Ahead::new();
        for _ in 0..30 {
            let end = plain.now + pause(&mut random) * (1 + random.below(3));
            let mut event = Some(plain.now);
            while plain.now < end {
                if event.is_some_and(|time| time <= plain.now) {
                    let Cart { gsu, rom, ram, now, .. } = &mut other;
                    event = ahead.look(gsu, plain.now, plain.now + 2000, rom, ram);
                    *now = plain.now;
                }
                // Not later than the event, as a core does that first.
                let most = [1, 3, 30, 300][random.below(4) as usize];
                let now = (plain.now + 1 + random.below(most)).min(event.unwrap_or(end)).min(end);
                plain.run_to(now);
                other.now = now;
                match random.below(8) {
                    0 => {
                        let Cart { gsu, rom, ram, .. } = &mut other;
                        ahead.reach(gsu, now, rom, ram);
                        let has =
                            |gsu: &Gsu| (gsu.running(), gsu.has_rom(), gsu.has_ram(), gsu.irq());
                        assert_eq!(has(&other.gsu), has(&plain.gsu), "{round} {now}");
                        reached[usize::from(plain.gsu.running())] += 1;
                        stops += u32::from(plain.gsu.irq());
                        event = other.gsu.next_event();
                    }
                    1..=6 => {
                        // The other registers are never given.
                        let address = 0x3000 + random.below(0x500) as u32;
                        let address = if random.once_in(3) { address } else { 0x3030 };
                        match ahead.status(&other.gsu, address, now) {
                            Some(status) => {
                                known += 1;
                                ones |= u32::from(status);
                                let read = plain.clone().read(address);
                                assert_eq!(Some(status), read, "{round} {now} {address:x}");
                            }
                            None => unknown += 1,
                        }
                    }
                    _ => {}
                }
            }
            if random.once_in(2) {
                ahead.settle(&mut other.gsu, end, &other.rom, &mut other.ram);
                assert!(plain == other, "{round}");
                for access in access(&mut random, plain.gsu.running()) {
                    let found = [&mut plain, &mut other].map(|cart| apply(cart, access));
                    assert_eq!(found[0], found[1]);
                }
            }
        }
    }
    println!("{known} known with {ones:x}, {unknown} not, {reached:?} reached, {stops} interrupts");
    assert!(known > 10_000 && ones == 0x7e && unknown > 1000);
    assert!(reached[0] > 1000 && reached[1] > 1000 && stops > 100);
}

#[test]
fn looking_ahead_reaches_the_end_of_a_long_program() {
    // IWT R12,#5000, CACHE, MOVE R13,R15, LOOP, NOP, STOP
    let mut cart = Cart::with(&[0xfc, 0x88, 0x13, 0x02, 0x2f, 0x1d, 0x3c, 0x01, 0x00]);
    cart.set(15, 0x8000);
    let mut exact = cart.clone();
    let time = exact.finish();
    assert!(time > 20_000);

    let mut ahead = Ahead::new();
    let mut looks = 0;
    let mut now = 0;
    while let Some(next) = ahead.look(&mut cart.gsu, now, u64::MAX, &cart.rom, &mut cart.ram) {
        assert!(cart.gsu.running() && !cart.gsu.irq());
        looks += 1;
        now = next;
        if now == time {
            break;
        }
    }
    cart.now = now;
    ahead.settle(&mut cart.gsu, now, &cart.rom, &mut cart.ram);
    assert!(cart == exact);
    println!("{looks} looks for {time} clocks");
    assert!(looks < 60);
}

#[test]
fn looking_ahead_stops_when_it_could_not_undo_more() {
    // STW (R1) and INC R1 twice, 60,000 times: a lot more than fits. R0 is not 0, so that each
    // one changes the RAM, which is empty.
    let body = [0x31, 0xd1, 0xd1];
    let mut program = vec![0x02, 0xfc, 0x60, 0xea, 0x2f, 0x1d];
    program.extend(body);
    program.extend([0x3c, 0x01, 0x00]);
    let mut cart = Cart::with(&program);
    cart.set(0, 0x5aa5);
    cart.set(15, 0x8000);
    let mut plain = cart.clone();
    let mut ahead = Ahead::new();
    // It is first asked after a long time, so it may look as far.
    let now = 200_000;
    plain.run_to(now);
    let found = ahead.look(&mut cart.gsu, now, u64::MAX, &cart.rom, &mut cart.ram).unwrap();
    assert!(found > now + 4000 && found < now + 20_000, "{found}");
    cart.now = now;
    assert!(cart.ram != plain.ram);
    ahead.settle(&mut cart.gsu, now, &cart.rom, &mut cart.ram);
    assert!(cart == plain);
}

#[test]
fn a_replaced_gsu_is_kept_after_forget() {
    let mut cart = Cart::with(&[0x02, 0x05, 0xfe, 0xd1]);
    cart.set(15, 0x8000);
    let mut ahead = Ahead::new();
    ahead.look(&mut cart.gsu, 5000, u64::MAX, &cart.rom, &mut cart.ram);
    let other = Cart::with(&[0x00]);
    cart.gsu = other.gsu.clone();
    cart.ram = other.ram.clone();
    ahead.forget(5000);
    ahead.settle(&mut cart.gsu, 5001, &cart.rom, &mut cart.ram);
    assert!(cart.gsu == other.gsu && cart.ram == other.ram);
}

#[test]
fn random_bytes_never_panic_or_hang() {
    let mut random = Random(0x1357_2468_ffff_0007);
    for _ in 0..400 {
        let mut cart = cart(&mut random);
        if random.once_in(2) {
            // Not chosen at all.
            cart.rom.iter_mut().for_each(|byte| *byte = random.byte());
        }
        for _ in 0..20 {
            cart.run_to(cart.now + 5000);
            for access in access(&mut random, cart.gsu.running()) {
                apply(&mut cart, access);
            }
            // Any address can come up.
            let address = random.next() as u32;
            cart.read(address);
            cart.write(address, random.byte());
            cart.gsu.next_event();
        }
    }
}

fn save(gsu: &mut Gsu) -> Vec<u8> {
    let mut io = StateIo::save();
    gsu.state(&mut io);
    io.into_bytes()
}

fn load(gsu: &mut Gsu, state: &[u8]) -> Result<(), String> {
    let mut io = StateIo::load(state.to_vec());
    gsu.state(&mut io);
    io.failed().map_or(Ok(()), |why| Err(why.to_owned()))
}

#[test]
fn a_loaded_gsu_fits_its_time_and_goes_on_as_the_one_that_was_saved() {
    let mut random = Random(0x1357_0246_8ace_0009);
    let (mut running, mut stopping, mut waiting) = (0, 0, 0);
    for round in 0..300 {
        let model = [Model::Mario, Model::Gsu1, Model::Gsu2][round % 3];
        let mut plain = cart_with(model, &mut random);
        // It has the state of something else.
        let mut other = cart_with(model, &mut random);
        other.set(15, 0x8000);
        for _ in 0..30 {
            plain.run_to(plain.now + pause(&mut random));
            for access in access(&mut random, plain.gsu.running()) {
                apply(&mut plain, access);
            }
            // Some are saved at once, some in the middle of what that started, and some just
            // before its end, where that comes soon.
            if random.once_in(2) {
                plain.run_to(plain.now + pause(&mut random));
                let mut ahead = plain.clone();
                let events = (0..200).map_while(|_| {
                    let time = ahead.gsu.next_event()?;
                    ahead.run_to(time);
                    Some(time)
                });
                let last = events.last().filter(|_| plain.gsu.running());
                if let Some(time) = last.filter(|_| !ahead.gsu.running()) {
                    plain.run_to(time - 1);
                    stopping += 1;
                }
            }
            running += u32::from(plain.gsu.running());
            waiting += u32::from(plain.gsu.next_event().is_none() && plain.gsu.running());

            let state = save(&mut plain.gsu);
            let mut new = Cart { gsu: Gsu::new(model), ..plain.clone() };
            other = Cart { gsu: other.gsu, ..plain.clone() };
            let mut carts = [&mut new, &mut other];
            for cart in &mut carts {
                load(&mut cart.gsu, &state).unwrap();
                assert!(cart.gsu.fits(cart.now), "{round}: {:?} at {}", cart.gsu, cart.now);
                assert!(**cart == plain, "{round}");
            }
            let mut plain = plain.clone();
            for _ in 0..3 {
                let time = plain.now + pause(&mut random);
                let accesses = access(&mut random, plain.gsu.running());
                plain.run_to(time);
                carts.iter_mut().for_each(|cart| cart.run_to(time));
                for access in accesses {
                    let read = apply(&mut plain, access);
                    for cart in &mut carts {
                        assert_eq!(apply(cart, access), read);
                        assert!(**cart == plain, "{round}: {access:x?}");
                    }
                }
            }
        }
    }
    println!("{running} ran, {stopping} were about to end, and {waiting} waited");
    assert!(running > 3000 && stopping > 100 && waiting > 100);
}

#[test]
fn a_damaged_state_is_refused_or_runs_soon() {
    let mut random = Random(0x2222_4444_8888_000b);
    let (mut refused, mut not_now, mut ran) = (0, 0, 0);
    for _ in 0..20 {
        let mut cart = cart(&mut random);
        cart.run_to(50_000_000);
        for _ in 0..4 {
            for access in access(&mut random, cart.gsu.running()) {
                apply(&mut cart, access);
            }
            cart.run_to(cart.now + pause(&mut random) / 8);
        }
        let state = save(&mut cart.gsu);
        let mut other = cart.clone();
        for at in 0..state.len() {
            assert!(load(&mut other.gsu, &state[..at]).is_err(), "{at}");
            for value in [0, 1, 0x10, 0x7f, 0x80, 0xff, random.byte()] {
                let mut damaged = state.clone();
                damaged[at] = value;
                if load(&mut other.gsu, &damaged).is_err() {
                    refused += 1;
                } else if !other.gsu.fits(cart.now) {
                    not_now += 1;
                } else {
                    ran += 1;
                    other.gsu.next_event();
                    other.run_to(cart.now + 3000);
                    other.gsu.next_event();
                    other.read(0x3031);
                    other.write(0x3030, 0x20);
                    other.run_to(cart.now + 6000);
                }
            }
        }
    }
    assert!(refused > 1000 && not_now > 100 && ran > 1000, "{refused}, {not_now} and {ran}");
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    Gsu::new(Model::Gsu2).state(&mut io);
    assert_eq!(io.shape_hash(), 14443817083060659448);
}
