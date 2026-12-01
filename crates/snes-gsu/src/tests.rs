//! Tests that need to see inside.

use crate::memory::Memory;
use crate::{Gsu, LONGEST, Model, execute};

#[test]
fn no_instruction_takes_longer_than_it_says() {
    let mut seed = 0x1234_5678_9abc_def1_u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32
    };
    let mut longest = 0;
    let mut ram = vec![1; 0x2_0000];
    let rom = vec![1; 0x8000];
    for n in 0..500_000_u64 {
        // A jump from a line that just began into the middle of another one, in RAM, with full
        // buffers, is as bad as it gets. The rest is random.
        let mut gsu = Gsu::new(Model::Gsu2);
        gsu.running = true;
        gsu.clock = 10_000;
        gsu.scmr = 0x18 | random() as u8 & 0x27;
        gsu.scmr |= if n % 2 == 0 { 3 } else { 0 };
        gsu.clsr = random() as u8 & 1;
        gsu.pbr = if random() % 4 == 0 { 0 } else { 0x70 };
        gsu.filling = random() as u16 & 0x1f0;
        gsu.filled = random() as u8 & 0xf;
        for register in &mut gsu.r {
            *register = random() as u16;
        }
        gsu.r[15] = random() as u16 & 0x3ff;
        gsu.pipe = match random() % 4 {
            0 => execute::CACHE,
            1 => 0x4c,
            _ => random() as u8,
        };
        gsu.prefix.alt = random() as u8 & 3;
        gsu.drawn = random() as u8;
        gsu.pixels_at = random() as u16 & 0xfff8;
        // What a full second cache and a full buffer can leave, with the buffer after the cache.
        let pace = gsu.pace();
        gsu.pixels_ready = gsu.clock + 16 * pace.access;
        gsu.store_ready = gsu.pixels_ready + 2 * pace.access;
        gsu.rom_ready = gsu.clock + pace.rom_buffer();

        let before = gsu.clock;
        let mut memory = Memory { rom: &rom, ram: &mut ram, pace, log: () };
        gsu.run(before + 1, &mut memory);
        assert!(gsu.clock >= before + pace.cycle);
        longest = longest.max(gsu.clock - before);
    }
    println!("the longest took {longest} clocks");
    assert!(longest <= LONGEST);
    assert!(longest > LONGEST / 2, "LONGEST could be shorter");
}
