//! What fullsnes says of each register, "OBC1 I/O Ports".

use forge_state::{StateIo, Stateful};
use snes_obc1::{Obc1, RAM};

/// Writes a register, as the game has it.
fn set(chip: &mut Obc1, ram: &mut [u8], register: usize, value: u8) {
    chip.write(register - 0x6000, value, ram);
}

#[test]
fn each_sprite_has_its_four_bytes_in_either_table() {
    let (mut chip, mut ram) = (Obc1::new(), vec![0; RAM]);
    for (base, start) in [(0, 0x7C00), (1, 0x7800), (0xFE, 0x7C00)] {
        set(&mut chip, &mut ram, 0x7FF5, base);
        for sprite in 0..128_usize {
            // The highest bit does not choose one.
            set(&mut chip, &mut ram, 0x7FF6, sprite as u8 | (sprite as u8 & 1) << 7);
            for byte in 0..4 {
                let value = (sprite * 4 + byte) as u8 ^ base;
                set(&mut chip, &mut ram, 0x7FF0 + byte, value);
                assert_eq!(ram[start - 0x6000 + sprite * 4 + byte], value);
                assert_eq!(chip.read(0x1FF0 + byte, &ram), value);
            }
        }
    }
}

#[test]
fn only_the_two_bits_of_a_sprite_change_and_a_read_gives_their_byte() {
    let (mut chip, mut ram) = (Obc1::new(), vec![0; RAM]);
    for (base, start) in [(0, 0x1E00), (1, 0x1A00)] {
        set(&mut chip, &mut ram, 0x7FF5, base);
        for sprite in 0..128_usize {
            let at = start + sprite / 4;
            for before in [0x00, 0xFF, 0x1B] {
                for bits in 0..=0xFF {
                    ram[at] = before;
                    set(&mut chip, &mut ram, 0x7FF6, sprite as u8);
                    set(&mut chip, &mut ram, 0x7FF4, bits);
                    let shift = sprite % 4 * 2;
                    let others = !(3 << shift) as u8;
                    assert_eq!(ram[at] & others, before & others, "sprite {sprite}");
                    assert_eq!(ram[at] >> shift & 3, bits & 3, "sprite {sprite}");
                    assert_eq!(chip.read(0x1FF4, &ram), ram[at]);
                }
            }
            ram.fill(0);
        }
    }
}

#[test]
fn all_other_bytes_are_ram() {
    let (mut chip, mut ram) = (Obc1::new(), vec![0; RAM]);
    for at in (0..0x1FF0).chain(0x1FF8..RAM) {
        chip.write(at, (at % 251) as u8, &mut ram);
    }
    for at in (0..0x1FF0).chain(0x1FF8..RAM) {
        assert_eq!((ram[at], chip.read(at, &ram)), ((at % 251) as u8, (at % 251) as u8));
    }
    // A cartridge whose header has no RAM must not stop anything.
    chip.write(0x1FF4, 1, &mut []);
    chip.write(0x0123, 1, &mut []);
    assert_eq!((chip.read(0x1FF4, &[]), chip.read(0x1FF0, &[])), (0, 0));
}

#[test]
fn a_state_has_all_of_it_and_a_reset_none() {
    let (mut chip, mut ram) = (Obc1::new(), vec![0; RAM]);
    for (register, value) in [(0x7FF5, 0x01), (0x7FF6, 0x85), (0x7FF7, 0x0A)] {
        set(&mut chip, &mut ram, register, value);
        assert_eq!(chip.read(register - 0x6000, &ram), value);
    }
    let mut io = StateIo::save();
    chip.state(&mut io);
    let mut other = Obc1::new();
    let mut io = StateIo::load(io.into_bytes());
    other.state(&mut io);
    assert_eq!((io.failed(), other), (None, chip));
    chip.reset();
    assert_eq!(chip, Obc1::new());
    // If it changes, the section needs a new version, and the old one still has to be read.
    let mut io = StateIo::probe();
    chip.state(&mut io);
    assert_eq!(io.shape_hash(), 12959929984126981878, "{}", io.shape());
}
