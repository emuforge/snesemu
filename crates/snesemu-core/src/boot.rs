//! The program that the sound processor starts with: our own, in place of the console maker's. It
//! takes a program from the main processor through the four ports, and starts it.
//!
//! What it has to do is the upload protocol, as it is described in words on the SNESdev Wiki
//! (<https://snes.nesdev.org/wiki/Booting_the_SPC700> and <https://snes.nesdev.org/wiki/S-SMP>,
//! "IPL Boot ROM"). "Port n" is $F4 + n here, and $2140 + n for the main processor:
//!
//! 1. The stack is at $EF, and $0000 to $00EF are cleared. (Here, $0000 is not, as each command writes it
//!    before anything could see it.)
//! 2. Ports 0 and 1 show $AA and $BB, and the main processor answers with $CC in port 0.
//! 3. **A command:** ports 2 and 3 have an address, which stays in $0000 and $0001. Port 0 is
//!    echoed. If port 1 has 0, the program at the address starts.
//! 4. **Otherwise, a block:** it begins when port 0 is 0. Each byte is in port 1, with its number in
//!    port 0. The number is the low byte of where it goes from the address on, and 256 bytes
//!    are followed by the next. The byte is stored, and then its number is echoed. A number that is
//!    ahead of the one that is waited for is the next command.
//!
//! A byte takes about 520 master clocks by the wiki's S-SMP page, which is about 25 cycles. The
//! loop below takes 25 when the next byte is already there.
//!
//! - **"Ahead" is not defined across 255 and 0** in those pages. Here it is when the difference, as a
//!   signed byte, is above 0, and that is a guess.
//! - **How long it takes before $AA and $BB are there** is not documented either. Here it is how long
//!   the program below takes.
//! - **Games go back into it at three places,** to upload again. Of 3,093 retail files that were run for
//!   2,400 frames, with simple presses, 388 did, and six of them at both $FFC0 and $FFC2. What was looked
//!   at is where they enter it, and the registers then. Where they go:
//!   - $FFC0, in 375 files. The documents say this too.
//!   - $FFC2, in 9 files of 6 games. They all have $EF in X, so the two bytes before it load that.
//!   - $FFC9, in 10 files of 6 games, such as ESPN Baseball Tonight and Young Merlin. Their stack pointer is $FB.
//!     ESPN Baseball Tonight then uploads a `ret` and starts it, to return to where it was. So from there on the
//!     stack pointer must not change, and it is set in the 9 bytes before that. **That the direct page is
//!     cleared there too, and not after it, is a guess.** No game that was looked at shows it: in the
//!     log of both sides' ports, $AA and $BB came soon after $FFC9, but they came from this program's own
//!     first version, which was entered in the middle of its setup there.
//! - P was clear each time. From $FFC9 on, it is cleared all the same, as the ports are in $00xx. Clearing the
//!   direct page needs it clear before.
//! - Bytes are stored with normal writes, so a block can also be for the ports, as for $F2 and $F3.

/// What is at $FFC0 to $FFFF while the boot program is shown.
pub const PROGRAM: [u8; 64] = [
    // $FFC0: X is the stack's place, and the last byte to clear.
    0xCD, 0xEF, //       mov x, #$ef
    // $FFC2: games come here with $EF in X.
    0xE8, 0x00, //       mov a, #0
    0xBD, //             mov sp, x
    // $00 is written by each command, before anything can see it.
    0xC6, //             mov (x), a       <- $FFC5
    0x1D, //             dec x
    0xD0, 0xFC, //       bne $ffc5
    // $FFC9: games come here to keep their stack and the direct page. It has to be $00xx.
    0x20, //             clrp
    0x8F, 0xAA, 0xF4, // mov $f4, #$aa
    0x8F, 0xBB, 0xF5, // mov $f5, #$bb
    0x78, 0xCC, 0xF4, // cmp $f4, #$cc    <- $FFD0
    0xD0, 0xFB, //       bne $ffd0
    // $FFD5: a command. What is in port 1 is read before the echo, as it can change after that.
    0xBA, 0xF6, //       movw ya, $f6
    0xDA, 0x00, //       movw $00, ya
    0xF8, 0xF5, //       mov x, $f5
    0xFA, 0xF4, 0xF4, // mov $f4, $f4     (this leaves the flags alone)
    0xD0, 0x03, //       bne $ffe3
    0x1F, 0x00, 0x00, // jmp [$0000+x]    (X is 0)
    // $FFE3: a block. Its first byte has the number 0, which is then in Y.
    0xEB, 0xF4, //       mov y, $f4
    0xD0, 0xFC, //       bne $ffe3
    0x7E, 0xF4, //       cmp y, $f4       <- $FFE7
    0xD0, 0x0D, //       bne $fff8
    0xE4, 0xF5, //       mov a, $f5
    0xD7, 0x00, //       mov [$00]+y, a
    0xCB, 0xF4, //       mov $f4, y
    0xFC, //             inc y
    0xD0, 0xF3, //       bne $ffe7
    0xAB, 0x01, //       inc $01
    0x2F, 0xEF, //       bra $ffe7
    // $FFF8: it is another number. It is the last one again, or one that is ahead.
    0x10, 0xED, //       bpl $ffe7
    0x2F, 0xD9, //       bra $ffd5
    0x00, 0x00, //       not used
    // $FFFE: where the sound processor starts.
    0xC0, 0xFF,
];

#[cfg(test)]
mod tests {
    use super::PROGRAM;
    use snes_spc700::{Bus, Spc700, flag};

    /// The sound processor's side, with only RAM, the program and the ports.
    struct Sound {
        ram: Vec<u8>,
        to_sound: [u8; 4],
        to_main: [u8; 4],
        written: Vec<(u16, u8)>,
    }

    impl Bus for Sound {
        fn read(&mut self, addr: u16) -> u8 {
            match addr {
                0xF4..=0xF7 => self.to_sound[usize::from(addr - 0xF4)],
                0xFFC0.. => PROGRAM[usize::from(addr - 0xFFC0)],
                _ => self.ram[usize::from(addr)],
            }
        }

        fn write(&mut self, addr: u16, value: u8) {
            self.written.push((addr, value));
            match addr {
                0xF4..=0xF7 => self.to_main[usize::from(addr - 0xF4)] = value,
                _ => self.ram[usize::from(addr)] = value,
            }
        }

        fn idle(&mut self) {}
    }

    /// Both sides. The main processor's does what the protocol says, and no more.
    struct Console {
        cpu: Spc700,
        sound: Sound,
        cycles: u64,
    }

    impl Console {
        fn new() -> Self {
            let sound = Sound {
                ram: vec![0x55; 0x10000],
                to_sound: [0; 4],
                to_main: [0; 4],
                written: Vec::new(),
            };
            let reset = u16::from_le_bytes([PROGRAM[0x3E], PROGRAM[0x3F]]);
            Self { cpu: Spc700::new(reset), sound, cycles: 0 }
        }

        fn cycle(&mut self) {
            self.cpu.cycle(&mut self.sound);
            self.cycles += 1;
        }

        fn run_until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
            let end = self.cycles + 10_000;
            while !done(self) {
                assert!(self.cycles < end, "{what} did not happen, at {:04X}", self.cpu.pc);
                self.cycle();
            }
        }

        fn ready(&mut self) {
            self.run_until("ready", |c| c.sound.to_main[..2] == [0xAA, 0xBB]);
        }

        fn command(&mut self, address: u16, kind: u8, signal: u8) {
            let [low, high] = address.to_le_bytes();
            self.sound.to_sound = [self.sound.to_sound[0], kind, low, high];
            self.sound.to_sound[0] = signal;
            self.run_until("the echo of a command", |c| c.sound.to_main[0] == signal);
        }

        /// Sends a block, and gives what port 0 has to be more than for the next command.
        fn block(&mut self, data: &[u8]) -> u8 {
            for (n, &byte) in data.iter().enumerate() {
                let number = n as u8;
                self.sound.to_sound[1] = byte;
                self.sound.to_sound[0] = number;
                self.run_until("the echo of a byte", |c| c.sound.to_main[0] == number);
                // It is not taken twice while the main processor is slow.
                (0..100).for_each(|_| self.cycle());
            }
            (data.len() - 1) as u8
        }

        fn started(&mut self, at: u16) {
            self.run_until("the start", |c| c.cpu.at_instruction_start() && c.cpu.pc == at);
        }
    }

    /// The number for a command after a block: at least 2 more, and not 0.
    fn after(last: u8) -> u8 {
        match last.wrapping_add(2) {
            0 => 1,
            signal => signal,
        }
    }

    fn data(len: usize) -> Vec<u8> {
        (0..len).map(|n| (n * 7 + n / 256 * 31 + 1) as u8).collect()
    }

    #[test]
    fn it_clears_the_direct_page_up_to_ef_and_nothing_after_it() {
        let mut console = Console::new();
        console.ready();
        // A command writes $00 before anything can see it, as other tests show.
        assert!(console.sound.ram[1..0xF0].iter().all(|&byte| byte == 0));
        assert!(console.sound.ram[0x100..].iter().all(|&byte| byte == 0x55));
        assert_eq!(console.cpu.sp, 0xEF);
        assert!(console.sound.written.iter().all(|&(at, _)| at < 0xF0 || at == 0xF4 || at == 0xF5));
    }

    #[test]
    fn it_waits_for_cc_and_for_nothing_else() {
        let mut console = Console::new();
        console.ready();
        for value in (0..=0xFF).filter(|&value| value != 0xCC) {
            console.sound.to_sound = [value, 1, 0, 2];
            (0..50).for_each(|_| console.cycle());
            assert_eq!(console.sound.to_main[..2], [0xAA, 0xBB], "{value:02X}");
        }
    }

    #[test]
    fn blocks_of_each_length_around_a_page_arrive_and_the_program_starts() {
        for len in [1, 2, 126, 127, 128, 129, 130, 253, 254, 255, 256, 257, 258, 512, 513, 1000] {
            for address in [0x0200, 0x02FF, 0x1234] {
                let mut console = Console::new();
                let sent = data(len);
                console.ready();
                console.command(address, 1, 0xCC);
                let last = console.block(&sent);
                console.command(0x4321, 0, after(last));
                console.started(0x4321);
                let start = usize::from(address);
                assert_eq!(console.sound.ram[start..start + len], sent, "{len} at {address:04X}");
                assert_eq!(console.sound.ram[start - 1], 0x55);
                assert_eq!(console.sound.ram[start + len], 0x55, "{len} at {address:04X}");
                assert_eq!(console.sound.ram[..2], [0x21, 0x43]);
                assert!(console.sound.ram[2..0xF0].iter().all(|&byte| byte == 0));
                assert_eq!((console.cpu.sp, console.sound.to_main[1]), (0xEF, 0xBB));
            }
        }
    }

    #[test]
    fn a_block_can_follow_another_after_any_length() {
        for len in 1..=600 {
            let mut console = Console::new();
            let (first, second) = (data(len), data(3));
            console.ready();
            console.command(0x0300, 1, 0xCC);
            let last = console.block(&first);
            console.command(0x8000, 0x7F, after(last));
            let last = console.block(&second);
            console.command(0x8000, 0, after(last));
            console.started(0x8000);
            assert_eq!(console.sound.ram[0x300..0x300 + len], first, "{len}");
            assert_eq!(console.sound.ram[0x8000..0x8003], second, "{len}");
        }
    }

    #[test]
    fn a_block_can_write_the_ports_of_the_sound_chip() {
        let mut console = Console::new();
        console.ready();
        console.command(0x00F2, 1, 0xCC);
        let last = console.block(&[0x6C, 0x20]);
        assert!(console.sound.written.ends_with(&[
            (0xF2, 0x6C),
            (0xF4, 0),
            (0xF3, 0x20),
            (0xF4, 1)
        ]));
        console.command(0x0200, 0, after(last));
        console.started(0x0200);
    }

    #[test]
    fn a_game_can_start_it_again_with_anything_in_the_registers_and_ports() {
        let mut console = Console::new();
        console.cpu.psw = flag::P | flag::C | flag::Z | flag::N;
        (console.cpu.a, console.cpu.x, console.cpu.y, console.cpu.sp) = (0x12, 0x34, 0x56, 0x78);
        console.sound.to_sound = [0x99, 0x88, 0x77, 0x66];
        console.ready();
        console.command(0x0200, 1, 0xCC);
        let last = console.block(&data(300));
        console.command(0x0200, 0, after(last));
        console.started(0x0200);
        assert_eq!(console.sound.ram[0x200..0x200 + 300], data(300));
    }

    /// A game that goes to $FFC9 sends a `ret`, and starts it to get back to where it was.
    #[test]
    fn from_ffc9_on_the_stack_and_the_direct_page_stay_as_they_are() {
        let mut console = Console::new();
        console.ready();
        console.sound.ram[..0xF0].fill(0x77);
        // Its call is on its own stack.
        console.sound.ram[0x1FC..0x1FE].copy_from_slice(&[0x34, 0x12]);
        console.cpu = Spc700::new(0xFFC9);
        console.cpu.sp = 0xFB;
        (console.sound.to_sound, console.sound.to_main) = ([0; 4], [0; 4]);
        let before = console.cycles;
        console.ready();
        assert!(console.cycles - before < 30, "it has nothing to clear");
        console.command(0x0050, 1, 0xCC);
        let last = console.block(&[0x6F]);
        console.command(0x0050, 0, after(last));
        console.started(0x1234);
        assert_eq!(console.cpu.sp, 0xFD);
        assert_eq!(console.sound.ram[2..0x50], [0x77; 0x4E]);
        assert_eq!(console.sound.ram[0x51..0xF0], [0x77; 0x9F]);
    }

    /// Games that go to $FFC2 have $EF in X.
    #[test]
    fn from_ffc2_on_it_starts_as_ever_when_x_is_ef() {
        let mut console = Console::new();
        console.sound.ram[..0x100].fill(0x77);
        console.cpu = Spc700::new(0xFFC2);
        (console.cpu.x, console.cpu.sp) = (0xEF, 0xFE);
        console.ready();
        assert_eq!(console.cpu.sp, 0xEF);
        console.command(0x0200, 1, 0xCC);
        let last = console.block(&data(300));
        console.command(0x0200, 0, after(last));
        console.started(0x0200);
        assert_eq!(console.sound.ram[..2], [0x00, 0x02]);
        assert!(console.sound.ram[2..0xF0].iter().all(|&byte| byte == 0));
        assert_eq!(console.sound.ram[0xF8], 0x77);
    }

    #[test]
    fn a_byte_that_is_already_there_takes_25_cycles() {
        let mut console = Console::new();
        console.ready();
        console.command(0x0200, 1, 0xCC);
        console.sound.to_sound[0] = 0;
        let mut echoed = Vec::new();
        // The next number is there as soon as the last one is echoed.
        while echoed.len() < 100 {
            let written = console.sound.written.len();
            console.cycle();
            if let Some(&(0xF4, number)) = console.sound.written.get(written) {
                echoed.push(console.cycles);
                console.sound.to_sound[0] = number.wrapping_add(1);
            }
        }
        assert!(echoed.windows(2).all(|pair| pair[1] - pair[0] == 25), "{echoed:?}");
    }
}
