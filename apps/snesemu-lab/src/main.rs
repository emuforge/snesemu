//! The snesemu compatibility lab: forge's lab of stepped consoles, with what it needs to know of
//! the Super Nintendo. See `README.md`.
#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use forge_app::files;
use forge_sweep::{Buttons, Lab, Machine, NotStarted, Picture};
use snes_65816::Next;
use snesemu_core::cartridge::without_copier;
use snesemu_core::input::button;
use snesemu_core::{Console as Snes, Settings};

/// The ends of the names of games' files.
const GAMES: &[&str] = &["sfc", "smc"];

static LAB: Lab = Lab {
    emulator: "snesemu",
    system: "snes",
    commit: env!("LAB_COMMIT"),
    games: include_str!("../games.tsv"),
    kinds: GAMES,
    identify,
    start,
};

fn identify(path: &Path) -> Result<String, String> {
    Ok(files::game_id(without_copier(&files::read_game(path, GAMES)?)))
}

fn start(path: &Path) -> Result<Box<dyn Machine>, NotStarted> {
    let game = files::read_game(path, GAMES).map_err(|_| NotStarted::File)?;
    let console = Snes::load_with(&game, &Settings::default(), snes_nec_gpl::chips);
    Ok(Box::new(Console(console.map_err(|e| NotStarted::Game(e.to_string()))?)))
}

struct Console(Snes);

/// Which buttons of the pad those are: A goes on in most games, and B is the other one.
fn held(held: Buttons) -> u16 {
    let Buttons { start, yes, no, right, left, up, down } = held;
    [
        (start, button::START),
        (yes, button::A),
        (no, button::B),
        (right, button::RIGHT),
        (left, button::LEFT),
        (up, button::UP),
        (down, button::DOWN),
    ]
    .into_iter()
    .fold(0, |all, (on, bit)| if on { all | bit } else { all })
}

impl Machine for Console {
    fn rate(&self) -> f64 {
        let (frames, seconds) = self.0.frame_rate();
        frames as f64 / seconds as f64
    }

    fn run_frame(&mut self, buttons: Buttons) -> Result<(), String> {
        self.0.run_frame([held(buttons), 0]);
        match self.0.cpu().next {
            Next::Stopped => Err("the main processor stopped itself".into()),
            _ => Ok(()),
        }
    }

    fn picture(&self) -> Picture {
        let picture = self.0.picture();
        let rows = picture.pixels.chunks(picture.stride).take(picture.height);
        Picture {
            width: picture.width,
            height: picture.height,
            rgb: rows
                .flat_map(|row| &row[..picture.width])
                .flat_map(|&colour| [0, 5, 10].map(|shift| (colour >> shift & 0x1F) as u8))
                .map(|value| value << 3 | value >> 2)
                .collect(),
        }
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.0.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.0.load_state(state)
    }
}

fn main() -> ExitCode {
    forge_sweep::main(&LAB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_games_is_as_it_should_be() {
        forge_sweep::games::check(LAB.games).unwrap();
    }

    #[test]
    fn each_button_is_its_own() {
        let press = |change: fn(&mut Buttons)| {
            let mut buttons = Buttons::default();
            change(&mut buttons);
            held(buttons)
        };
        let all = [
            press(|b| b.start = true),
            press(|b| b.yes = true),
            press(|b| b.no = true),
            press(|b| b.right = true),
            press(|b| b.left = true),
            press(|b| b.up = true),
            press(|b| b.down = true),
        ];
        assert_eq!(all.map(u16::count_ones), [1; 7]);
        assert_eq!(all.into_iter().fold(0, |all, bit| all | bit).count_ones(), 7);
        assert_eq!(held(Buttons::default()), 0);
    }

    /// A game whose first instructions are these.
    fn game(program: &[u8]) -> Vec<u8> {
        let mut game = vec![0xEA; 0x8000];
        game[..program.len()].copy_from_slice(program);
        game[0x7FC0..0x7FD5].copy_from_slice(b"A GAME OF OUR OWN    ");
        game[0x7FD5..0x7FDC].copy_from_slice(&[0x20, 0, 5, 0, 1, 0, 0]);
        game[0x7FDC..0x7FE0].copy_from_slice(&[0xFF, 0xFF, 0, 0]);
        game[0x7FFC..0x7FFE].copy_from_slice(&[0x00, 0x80]);
        game
    }

    #[test]
    fn a_game_is_known_by_its_data_without_a_copiers_header_and_runs() {
        let folder = std::env::temp_dir().join(format!("snesemu-lab-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // sei, and a loop
        let made = game(&[0x78, 0x80, 0xFE]);
        let (plain, copied) = (folder.join("made.sfc"), folder.join("copied.smc"));
        std::fs::write(&plain, &made).unwrap();
        std::fs::write(&copied, [&[0; 512][..], &made].concat()).unwrap();
        assert_eq!(identify(&plain), Ok(files::game_id(&made)));
        assert_eq!(identify(&plain), identify(&copied));
        let mut console = start(&plain).unwrap_or_else(|_| panic!("it does not start"));
        console.run_frame(Buttons { start: true, ..Buttons::default() }).unwrap();
        let picture = console.picture();
        assert_eq!(picture.rgb.len(), picture.width * picture.height * 3);
        let state = console.save_state();
        console.run_frame(Buttons::default()).unwrap();
        assert!(console.save_state() != state);
        console.load_state(&state).unwrap();
        assert!(console.save_state() == state);
        assert!((59.0..61.0).contains(&console.rate()));
        // sei, stp
        std::fs::write(&plain, game(&[0x78, 0xDB])).unwrap();
        let mut console = start(&plain).unwrap_or_else(|_| panic!("it does not start"));
        assert!(console.run_frame(Buttons::default()).is_err());
        assert!(start(&folder.join("none.sfc")).is_err());
        let _ = std::fs::remove_dir_all(folder);
    }
}
