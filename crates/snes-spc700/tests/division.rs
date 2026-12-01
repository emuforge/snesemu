//! What SingleStepTests' cases decide about `DIV YA,X`, whose result no document describes when
//! the quotient does not fit in 9 bits.
//!
//! **This is a check that anyone can repeat, and not proof of what the chip does.** It tries each
//! way in a family of dividers that shift and subtract. Exactly one agrees with all cases, and it
//! is the crate's. Two limits stay:
//!
//! - The rule was known before this test was written, so the family was chosen with it in mind.
//!   Dividers of other kinds are not in it.
//! - The cases come from another emulator, and are no measurement of a chip.
//!
//! It needs the same data as `single_step.rs`, which says how to run it. Without it, only
//! the test of the family itself runs.

use snes_spc700::{Bus, Spc700};

/// What the bit that the remainder loses when it is shifted does to the comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lost {
    Nothing,
    /// The divisor is subtracted if either is true.
    Or,
    /// It turns the comparison around.
    Inverts,
    /// Nothing is subtracted if it is set.
    And,
    /// It is the highest bit of what is compared.
    Compared,
}

/// What happens before the eight steps, for the quotient's ninth bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum First {
    Nothing,
    SubtractsIfItFits,
    AlwaysSubtracts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Way {
    lost: Lost,
    /// How many bits the remainder has.
    width: u32,
    first: First,
    /// The divisor is only subtracted from something larger, and not from the same.
    strict: bool,
}

impl Way {
    fn all() -> Vec<Self> {
        let mut all = Vec::new();
        for lost in [Lost::Nothing, Lost::Or, Lost::Inverts, Lost::And, Lost::Compared] {
            for width in [8, 9, 10, 16] {
                for first in [First::Nothing, First::SubtractsIfItFits, First::AlwaysSubtracts] {
                    all.extend([false, true].map(|strict| Self { lost, width, first, strict }));
                }
            }
        }
        all
    }

    /// A and Y afterwards.
    fn divide(self, y: u8, a: u8, x: u8) -> (u8, u8) {
        let mask = (1 << self.width) - 1;
        let (x, mut rest, mut quotient) = (u32::from(x), u32::from(y), 0);
        let fits = |value: u32| if self.strict { value > x } else { value >= x };
        if match self.first {
            First::Nothing => false,
            First::SubtractsIfItFits => rest >= x,
            First::AlwaysSubtracts => true,
        } {
            rest = rest.wrapping_sub(x) & mask;
        }
        for bit in (0..8).rev() {
            let lost = rest >> (self.width - 1) & 1 != 0;
            let shifted = rest << 1 | u32::from(a) >> bit & 1;
            rest = shifted & mask;
            let subtract = match self.lost {
                Lost::Nothing => fits(rest),
                Lost::Or => fits(rest) || lost,
                Lost::Inverts => fits(rest) != lost,
                Lost::And => fits(rest) && !lost,
                Lost::Compared => fits(shifted),
            };
            if subtract {
                rest = rest.wrapping_sub(x) & mask;
            }
            quotient = quotient << 1 | u32::from(subtract);
        }
        (quotient as u8, rest as u8)
    }
}

/// The way that the crate divides.
const CRATES: Way =
    Way { lost: Lost::Inverts, width: 8, first: First::SubtractsIfItFits, strict: false };

/// Whether the quotient fits in 9 bits. Then it is ordinary division.
fn is_ordinary(y: u8, a: u8, x: u8) -> bool {
    let dividend = u32::from(y) << 8 | u32::from(a);
    dividend.checked_div(x.into()).is_some_and(|quotient| quotient <= 511)
}

struct Ram([u8; 2]);

impl Bus for Ram {
    fn read(&mut self, address: u16) -> u8 {
        // `DIV YA,X`, and then NOPs
        if address == 0 { self.0[0] } else { self.0[1] }
    }
    fn write(&mut self, _: u16, _: u8) {}
    fn idle(&mut self) {}
}

#[test]
fn the_crate_divides_in_the_way_that_is_called_its_own_here() {
    for (y, a, x) in (0..=255).step_by(5).flat_map(|y| {
        (0..=255).step_by(7).flat_map(move |a| (0..=255).step_by(3).map(move |x| (y, a, x)))
    }) {
        let mut cpu = Spc700::new(0);
        (cpu.y, cpu.a, cpu.x) = (y, a, x);
        let mut ram = Ram([0x9E, 0x00]);
        cpu.cycle(&mut ram);
        while !cpu.at_instruction_start() {
            cpu.cycle(&mut ram);
        }
        assert_eq!((cpu.a, cpu.y), CRATES.divide(y, a, x), "{y:02X}{a:02X} / {x:02X}");
    }
}

#[test]
fn exactly_one_way_in_the_family_agrees_with_all_cases_and_it_is_the_crates() {
    let Some(folder) = std::env::var_os("SNES_TESTS") else {
        println!("SNES_TESTS is not set, so this compared nothing");
        return;
    };
    let path = std::path::Path::new(&folder).join("spc700/v1/9e.json");
    let text = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let cases: Vec<serde_json::Value> = serde_json::from_slice(&text).expect("a file of cases");
    let cases: Vec<[u8; 5]> = cases
        .iter()
        .map(|case| {
            let value = |when: &str, name: &str| case[when][name].as_u64().expect("a byte") as u8;
            let [y, a, x] = ["y", "a", "x"].map(|name| value("initial", name));
            [y, a, x, value("final", "a"), value("final", "y")]
        })
        .collect();
    let (ordinary, large): (Vec<_>, Vec<_>) =
        cases.into_iter().partition(|&[y, a, x, ..]| is_ordinary(y, a, x));
    assert_eq!((ordinary.len(), large.len()), (766, 234));

    let agree = |way: Way, cases: &[[u8; 5]]| {
        cases.iter().filter(|&&[y, a, x, q, r]| way.divide(y, a, x) == (q, r)).count()
    };
    let ways = Way::all();
    assert_eq!(ways.len(), 120);
    let (mut all, mut only_ordinary) = (Vec::new(), Vec::new());
    for way in ways {
        match (agree(way, &ordinary), agree(way, &large)) {
            (766, 234) => all.push(way),
            (766, large) => only_ordinary.push(large),
            _ => {}
        }
    }
    assert_eq!(all, [CRATES]);
    // The ordinary cases leave 17 more, and the large ones decide clearly.
    assert_eq!((only_ordinary.len(), only_ordinary.iter().max()), (17, Some(&3)));
    println!("1 of 120 ways agrees with all 1,000 cases. 17 others agree with the ordinary ones");
}
