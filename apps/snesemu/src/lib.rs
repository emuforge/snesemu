//! snesemu's standalone mode. The app is forge's: this says what the Super Nintendo is, and joins
//! its core to it.
//!
//! It is a library so that Android, and a front end with several cores in it, can load it: the
//! desktop's `main` (`main.rs`) and Android's `android_main` both start forge-app with
//! [`EMULATOR`], and a front end takes the core as [`CORE`].
#![deny(unsafe_code)]

use forge_app::clock::local_time;
use forge_app::screen::Screen;
use forge_app::standalone::{Button, Console, Core, Emulator, Opens, PLAYERS, Setting, Values};
use snesemu_core::cartridge::{Video, without_copier};
use snesemu_core::input::button as pad;
use snesemu_core::{Console as Snes, Settings};

const fn button(name: &'static str, pad: &'static str) -> Button {
    Button { name, pad }
}

/// By position, as on the console's own controller.
static BUTTONS: [Button; 12] = [
    button("b", "south"),
    button("a", "east"),
    button("y", "west"),
    button("x", "north"),
    button("l", "l1"),
    button("r", "r1"),
    button("select", "select"),
    button("start", "start"),
    button("up", "up"),
    button("down", "down"),
    button("left", "left"),
    button("right", "right"),
];

/// What each of them is for the core, in the same order.
const BITS: [u16; 12] = [
    pad::B,
    pad::A,
    pad::Y,
    pad::X,
    pad::L,
    pad::R,
    pad::SELECT,
    pad::START,
    pad::UP,
    pad::DOWN,
    pad::LEFT,
    pad::RIGHT,
];

static SETTINGS: [Setting; 1] = [Setting {
    name: "region",
    label: "Region",
    values: Values::Choice(&["Auto", "NTSC", "PAL"]),
    default: 0,
    // It is which console it is.
    at_reset: true,
    on_controls: false,
    excludes: "",
    per_game: false,
}];

/// What forge-app runs.
pub static EMULATOR: Emulator = Emulator {
    name: "snesemu",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("EMUFORGE_BUILD_COMMIT"),
    files: &["sfc", "smc"],
    buttons: &BUTTONS,
    own_screen: false,
    settings: &SETTINGS,
    help: "\
Keys: arrows or W A S D, Z (B), X (A), C (Y), V (X), 1 (L), 2 (R), Enter (start),
      Backspace (select)
Gamepad: D-pad or left stick, bottom button (B), right (A), left (Y), top (X),
      shoulders (L and R), start, select",
    load: |game, settings| Ok(Box::new(Game::load(game, settings)?)),
};

/// A picture's shape with square dots. High resolution has narrow dots, and interlace low ones.
fn square(width: usize, interlaced: bool, height: usize) -> f64 {
    let width = if width > 256 { width / 2 } else { width };
    let height = if interlaced { height / 2 } else { height };
    width as f64 / height as f64
}

fn held_buttons(held: u16) -> u16 {
    BITS.iter()
        .enumerate()
        .fold(0, |all, (at, bit)| if held & 1 << at != 0 { all | bit } else { all })
}

/// A colour with 5 bits each of red, green and blue as 8 bits each, with the highest three again as the lowest.
/// All three are done at once, as this is for each dot of each frame.
#[inline]
fn rgba_of(colour: u16) -> [u8; 4] {
    let colour = u32::from(colour);
    let apart = colour & 0x1F | (colour & 0x3E0) << 3 | (colour & 0x7C00) << 6;
    (apart << 3 | apart >> 2 & 0x07_0707 | 0xFF00_0000).to_le_bytes()
}

struct Game {
    console: Snes,
    /// The game without a copier's header, which its id is made from.
    data: Vec<u8>,
}

impl Game {
    fn load(game: &[u8], settings: &[i32]) -> Result<Self, String> {
        let video = match settings[0] {
            1 => Some(Video::Ntsc),
            2 => Some(Video::Pal),
            _ => None,
        };
        let settings = Settings { video, time: local_time(), ..Settings::default() };
        let console =
            Snes::load_with(game, &settings, snes_nec_gpl::chips).map_err(|e| e.to_string())?;
        Ok(Self { console, data: without_copier(game).to_vec() })
    }
}

impl Console for Game {
    fn data(&self) -> Vec<u8> {
        self.data.clone()
    }

    fn about(&self) -> (&'static str, String) {
        let region = match self.console.video() {
            Video::Ntsc => "NTSC",
            Video::Pal => "PAL",
        };
        ("Region", region.into())
    }

    fn run_frame(&mut self, held: [u16; PLAYERS]) {
        self.console.run_frame([held_buttons(held[0]), held_buttons(held[1])]);
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        let picture = self.console.picture();
        // Each dot is written once, where the screen wants it.
        let into = screen.pixels(picture.width as u32, picture.height as u32);
        let rows = picture.pixels.chunks(picture.stride);
        for (row, out) in rows.zip(into.chunks_exact_mut(picture.width * 4)) {
            for (&colour, out) in row.iter().zip(out.as_chunks_mut().0) {
                *out = rgba_of(colour);
            }
        }
        Ok(())
    }

    fn square(&self) -> f64 {
        let picture = self.console.picture();
        square(picture.width, picture.interlaced, picture.height)
    }

    fn sound(&self) -> &[i16] {
        self.console.sound()
    }

    fn sound_rate(&self) -> f64 {
        Snes::SOUND_RATE.into()
    }

    fn frame_rate(&self) -> f64 {
        let (frames, seconds) = self.console.frame_rate();
        frames as f64 / seconds as f64
    }

    fn set(&mut self, _setting: usize, _value: i32) {}

    fn save_state(&mut self) -> Vec<u8> {
        self.console.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.console.load_state(state)
    }

    fn battery(&self) -> Option<&[u8]> {
        self.console.battery()
    }

    fn load_battery(&mut self, kept: &[u8]) -> bool {
        self.console.load_battery(kept)
    }
}

/// The core as a front end takes it: a game is a file that is read whole.
pub static CORE: Core = Core { emulator: &EMULATOR, opens: Opens::Files };

/// What the desktop knows the app by: its id, its icon and its desktop entry (forge-app's
/// `desktop`). A front end can show the icon too.
pub const DESKTOP: forge_app::desktop::App = forge_app::desktop::App {
    id: "snesemu",
    icon: Some(include_bytes!("../../../packaging/linux/snesemu.png")),
    entry: Some(include_str!("../../../packaging/linux/snesemu.desktop")),
};

/// Does all that the desktop app does.
#[cfg(not(target_os = "android"))]
pub fn main() -> std::process::ExitCode {
    forge_app::desktop::set(DESKTOP);
    forge_app::standalone::main(&EMULATOR)
}

/// Where Android starts the app (forge-app's NativeActivity). A front end with several cores in
/// one library has its own, and turns this one off (the `activity` feature).
#[cfg(all(target_os = "android", feature = "activity"))]
#[allow(unsafe_code, reason = "the activity finds the app by this name")]
#[unsafe(no_mangle)]
fn android_main(app: forge_app::standalone::AndroidApp) {
    forge_app::standalone::android_main(&EMULATOR, app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_the_same_shape_in_each_resolution() {
        let shape = square(256, false, 224);
        assert_eq!(square(512, false, 224), shape);
        assert_eq!(square(512, true, 448), shape);
    }

    #[test]
    fn each_colour_has_its_5_bits_and_the_highest_3_of_them_again() {
        for colour in 0..=0x7FFF {
            let parts = [0, 5, 10].map(|shift| (colour >> shift & 0x1F) as u8);
            let [red, green, blue] = parts.map(|value| value << 3 | value >> 2);
            assert_eq!(rgba_of(colour), [red, green, blue, 0xFF], "{colour:04X}");
        }
    }

    #[test]
    fn each_button_is_its_own_on_the_controller() {
        let all = (0..12).fold(0, |all, at| {
            let bit = held_buttons(1 << at);
            assert!(bit.is_power_of_two() && all & bit == 0, "{}", BUTTONS[at].name);
            all | bit
        });
        assert_eq!((all, held_buttons(0xFFFF)), (pad::ALL, pad::ALL));
    }
}
