//! snesemu's standalone mode. The app is forge's: this says what the Super Nintendo is, and joins
//! its core to it.
//!
//! It is a library so that Android, and a front end with several cores in it, can load it: the
//! desktop's `main` (`main.rs`) and Android's `android_main` both start forge-app with
//! [`EMULATOR`], and a front end takes the core as [`CORE`].
#![deny(unsafe_code)]

#[cfg(feature = "msu1")]
use std::sync::Arc;

use forge_app::clock::local_time;
use forge_app::screen::Screen;
#[cfg(feature = "msu1")]
use forge_app::standalone::CompanionFiles;
use forge_app::standalone::{
    Button, Console, Core, Emulator, Opens, PLAYERS, Setting, Start, Values,
};
#[cfg(feature = "autofire")]
use forge_extra_autofire::{Autofire, TurboRate};
#[cfg(feature = "ntsc")]
use forge_extra_ntsc::{NtscFilter, NtscMode};
#[cfg(feature = "overscan")]
use forge_extra_overscan::OverscanPreset;
#[cfg(feature = "speed")]
use forge_extra_speed::{PercentOverclock, ScanlineOverclock};
#[cfg(feature = "audio_interp")]
use snesemu_core::Interpolation;
use snesemu_core::cartridge::{Video, without_copier};
use snesemu_core::input::button as pad;
use snesemu_core::{Console as Snes, Settings};
#[cfg(feature = "hd-mode7")]
use snesemu_hd_mode7::{HdMode7, HdScale};
#[cfg(feature = "msu1")]
use snesemu_msu1::{CompanionSource, Msu1};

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

const PORT_CHOICES: &[&str] = &["Standard Pad", "Multitap", "SNES Mouse", "Super Scope"];

const fn setting(
    name: &'static str,
    label: &'static str,
    values: Values,
    default: i32,
    at_reset: bool,
    on_controls: bool,
) -> Setting {
    Setting { name, label, values, default, at_reset, on_controls, excludes: "", per_game: false }
}

// Flat settings indices ordered from most-used player settings at the top to advanced at bottom.
const REGION: usize = 0;
const DOTS: usize = 1;

#[cfg(feature = "overscan")]
const OVERSCAN: usize = 2;
const AFTER_OVERSCAN: usize = 2 + cfg!(feature = "overscan") as usize;

#[cfg(feature = "ntsc")]
const NTSC_FILTER: usize = AFTER_OVERSCAN;
#[cfg(feature = "ntsc")]
const HIRES_BLEND: usize = AFTER_OVERSCAN + 1;
const AFTER_NTSC: usize = AFTER_OVERSCAN + 2 * (cfg!(feature = "ntsc") as usize);

#[cfg(feature = "hd-mode7")]
const HD_MODE7: usize = AFTER_NTSC;
#[cfg(feature = "hd-mode7")]
const WIDESCREEN: usize = AFTER_NTSC + 1;
const AFTER_HD_MODE7: usize = AFTER_NTSC + 2 * (cfg!(feature = "hd-mode7") as usize);

#[cfg(feature = "msu1")]
const MSU1: usize = AFTER_HD_MODE7;
const AFTER_MSU1: usize = AFTER_HD_MODE7 + cfg!(feature = "msu1") as usize;

#[cfg(feature = "audio_interp")]
const AUDIO_INTERP: usize = AFTER_MSU1;
const AFTER_AUDIO_INTERP: usize = AFTER_MSU1 + cfg!(feature = "audio_interp") as usize;

#[cfg(feature = "speed")]
const CPU_OVERCLOCK: usize = AFTER_AUDIO_INTERP;
#[cfg(feature = "speed")]
const SUPERFX_SPEED: usize = AFTER_AUDIO_INTERP + 1;
#[cfg(feature = "speed")]
const NO_SPRITE_LIMIT: usize = AFTER_AUDIO_INTERP + 2;
const AFTER_SPEED: usize = AFTER_AUDIO_INTERP + 3 * (cfg!(feature = "speed") as usize);

#[cfg(feature = "autofire")]
const TURBO_RATE: usize = AFTER_SPEED;
const AFTER_AUTOFIRE: usize = AFTER_SPEED + cfg!(feature = "autofire") as usize;

const PORT_1: usize = AFTER_AUTOFIRE;
const PORT_2: usize = PORT_1 + 1;
const RAM_POWER_STATE: usize = PORT_2 + 1;

static SETTINGS: &[Setting] = &[
    setting("region", "Region", Values::Choice(&["Auto", "NTSC", "PAL"]), 0, true, false),
    setting("dots", "Square dots", Values::Choice(&["1:1", "8:7"]), 0, false, false),
    #[cfg(feature = "overscan")]
    setting(
        "overscan",
        "Overscan",
        Values::Choice(forge_extra_overscan::SNES_CHOICES),
        0,
        false,
        false,
    ),
    #[cfg(feature = "ntsc")]
    setting(
        "ntsc_filter",
        "Video filter",
        Values::Choice(NtscMode::BLEED_CHOICES),
        0,
        false,
        false,
    ),
    #[cfg(feature = "ntsc")]
    setting(
        "hires_blend",
        "Hi-res blending",
        Values::Choice(&["Off", "Merge", "Blur"]),
        0,
        false,
        false,
    ),
    #[cfg(feature = "hd-mode7")]
    setting(
        "hd_mode7",
        "HD Mode 7",
        Values::Choice(snesemu_hd_mode7::SCALE_CHOICES),
        0,
        false,
        false,
    ),
    #[cfg(feature = "hd-mode7")]
    setting("widescreen", "Widescreen (16:9)", Values::Toggle, 0, false, false),
    #[cfg(feature = "msu1")]
    setting("msu1", "MSU-1", Values::Toggle, 0, false, false),
    #[cfg(feature = "audio_interp")]
    setting(
        "audio_interpolation",
        "Audio interpolation",
        Values::Choice(&["Gaussian (Hardware)", "Linear", "Cubic", "None"]),
        0,
        false,
        false,
    ),
    #[cfg(feature = "speed")]
    setting(
        "cpu_overclock",
        "CPU overclock",
        Values::Choice(&forge_extra_speed::SCANLINE_CHOICES),
        0,
        false,
        false,
    ),
    #[cfg(feature = "speed")]
    setting(
        "superfx_speed",
        "Super FX speed",
        Values::Choice(&forge_extra_speed::PERCENT_CHOICES),
        0,
        false,
        false,
    ),
    #[cfg(feature = "speed")]
    setting("no_sprite_limit", "No sprite limit", Values::Toggle, 0, false, false),
    #[cfg(feature = "autofire")]
    setting("turbo_rate", "Turbo rate", Values::Choice(&TurboRate::CHOICES), 0, false, false),
    setting("port_1", "Port 1", Values::Choice(PORT_CHOICES), 0, false, true),
    setting("port_2", "Port 2", Values::Choice(PORT_CHOICES), 0, false, true),
    setting(
        "ram_power_state",
        "RAM power-on",
        Values::Choice(&["All 0s", "All 1s", "Random"]),
        0,
        true,
        false,
    ),
];

/// What forge-app runs.
pub static EMULATOR: Emulator = Emulator {
    name: "snesemu",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("EMUFORGE_BUILD_COMMIT"),
    files: &["sfc", "smc"],
    buttons: &BUTTONS,
    own_screen: false,
    settings: SETTINGS,
    help: "\
Keys: arrows or W A S D, Z (B), X (A), C (Y), V (X), 1 (L), 2 (R), Enter (start),
      Backspace (select)
Gamepad: D-pad or left stick, bottom button (B), right (A), left (Y), top (X),
      shoulders (L and R), start, select",
    load: |game, start| Ok(Box::new(Game::load(game, start)?)),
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

/// Builds the optional custom 128 KiB initial main RAM for `ram_power_state`.
fn initial_ram(mode: i32, game: &[u8]) -> (u8, Option<Box<[u8; 0x2_0000]>>) {
    match mode {
        1 => (0xFF, None),
        2 => {
            let mut state = 0xcbf2_9ce4_8422_2325u64;
            for &b in game.iter().take(4096) {
                state ^= u64::from(b);
                state = state.wrapping_mul(0x0100_0000_01b3);
            }
            let mut ram = Box::new([0u8; 0x2_0000]);
            for chunk in ram.as_chunks_mut::<8>().0 {
                state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut z = state;
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                *chunk = (z ^ (z >> 31)).to_le_bytes();
            }
            (0, Some(ram))
        }
        _ => (0x00, None),
    }
}

/// Blends 512px SNES hi-res / pseudo-hi-res horizontal pairs in place.
#[cfg(feature = "ntsc")]
fn apply_hires_blend(rgba: &mut [u8], width: usize, height: usize, mode: u8) {
    if mode == 0 || width <= 256 || height == 0 {
        return;
    }
    let row_bytes = width * 4;
    if rgba.len() < row_bytes * height {
        return;
    }
    match mode {
        // Merge: average each (2x, 2x+1) pair cleanly to blend pseudo-hi-res transparency.
        1 => {
            for y in 0..height {
                let row = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
                for pair in row.as_chunks_mut::<8>().0 {
                    for c in 0..3 {
                        let avg = ((u16::from(pair[c]) + u16::from(pair[4 + c]) + 1) >> 1) as u8;
                        pair[c] = avg;
                        pair[4 + c] = avg;
                    }
                    pair[3] = 255;
                    pair[7] = 255;
                }
            }
        }
        // Blur: smooth [1, 2, 1] / 4 horizontal tent filter across hi-res columns.
        _ => {
            let mut scratch = vec![0u8; row_bytes];
            for y in 0..height {
                let row = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
                scratch.copy_from_slice(row);
                for x in 0..width {
                    let i = x * 4;
                    let l = if x > 0 { i - 4 } else { i };
                    let r = if x + 1 < width { i + 4 } else { i };
                    for c in 0..3 {
                        let sum = u16::from(scratch[l + c])
                            + (u16::from(scratch[i + c]) << 1)
                            + u16::from(scratch[r + c]);
                        row[i + c] = ((sum + 2) >> 2) as u8;
                    }
                    row[i + 3] = 255;
                }
            }
        }
    }
}

#[cfg(feature = "msu1")]
#[derive(Clone, Debug)]
struct ForgeCompanionSource(CompanionFiles);

#[cfg(feature = "msu1")]
impl CompanionSource for ForgeCompanionSource {
    fn read(&self, name: &str) -> Option<Arc<[u8]>> {
        self.0.read(name)
    }

    fn list(&self) -> Vec<String> {
        self.0.list()
    }

    fn clone_box(&self) -> Box<dyn CompanionSource> {
        Box::new(self.clone())
    }
}

#[cfg(feature = "msu1")]
#[derive(Clone, Debug)]
struct Msu1Adapter(Msu1);

#[cfg(feature = "msu1")]
impl snesemu_core::msu1::Msu1Device for Msu1Adapter {
    fn read(&mut self, reg: u8) -> u8 {
        self.0.read(reg)
    }

    fn write(&mut self, reg: u8, value: u8) {
        self.0.write(reg, value);
    }

    fn reset(&mut self) {
        self.0.reset();
    }

    fn mix_audio(&mut self, samples: &mut [i16], sample_rate: u32) {
        self.0.mix_audio(samples, sample_rate);
    }

    fn clone_box(&self) -> Box<dyn snesemu_core::msu1::Msu1Device> {
        Box::new(self.clone())
    }
}

struct Game {
    console: Snes,
    /// The game without a copier's header, which its id is made from.
    data: Vec<u8>,
    wide_dots: bool,
    ports: [u8; 2],
    #[cfg(feature = "msu1")]
    companions: CompanionFiles,
    #[cfg(feature = "msu1")]
    game_name: Option<String>,
    #[cfg(feature = "msu1")]
    msu1_enabled: bool,
    #[cfg(feature = "hd-mode7")]
    hd_mode7: HdMode7,
    #[cfg(feature = "hd-mode7")]
    hd_buf: Vec<u8>,
    #[cfg(feature = "overscan")]
    overscan: OverscanPreset,
    #[cfg(feature = "overscan")]
    crop_buf: Vec<u8>,
    #[cfg(feature = "ntsc")]
    ntsc_mode: NtscMode,
    #[cfg(feature = "ntsc")]
    ntsc: NtscFilter,
    #[cfg(feature = "ntsc")]
    hires_blend: u8,
    #[cfg(feature = "speed")]
    extra_scanlines: u16,
    #[cfg(feature = "speed")]
    resampled_sound: Vec<i16>,
    #[cfg(feature = "autofire")]
    turbo_rate: TurboRate,
    #[cfg(feature = "autofire")]
    autofire: Autofire,
    /// Lazily allocated scratch buffer used only when video post-processing is active.
    rgba_buf: Vec<u8>,
}

impl Game {
    fn load(game: &[u8], start: &Start) -> Result<Self, String> {
        let settings = start.settings();
        let val = |idx: usize| settings.get(idx).copied().unwrap_or(SETTINGS[idx].default);
        let video = match val(REGION) {
            1 => Some(Video::Ntsc),
            2 => Some(Video::Pal),
            _ => None,
        };
        let (memory, custom_ram) = initial_ram(val(RAM_POWER_STATE), game);
        let core_settings = Settings { video, memory, time: local_time() };
        let console = Snes::load_with_ram(game, &core_settings, snes_nec_gpl::chips, custom_ram)
            .map_err(|e| e.to_string())?;
        let mut loaded = Self {
            console,
            data: without_copier(game).to_vec(),
            wide_dots: false,
            ports: [0; 2],
            #[cfg(feature = "msu1")]
            companions: start.companions().clone(),
            #[cfg(feature = "msu1")]
            game_name: start.game_name().map(str::to_owned),
            #[cfg(feature = "msu1")]
            msu1_enabled: false,
            #[cfg(feature = "hd-mode7")]
            hd_mode7: HdMode7::new(),
            #[cfg(feature = "hd-mode7")]
            hd_buf: Vec::new(),
            #[cfg(feature = "overscan")]
            overscan: OverscanPreset::Off,
            #[cfg(feature = "overscan")]
            crop_buf: Vec::new(),
            #[cfg(feature = "ntsc")]
            ntsc_mode: NtscMode::Off,
            #[cfg(feature = "ntsc")]
            ntsc: NtscFilter::new(),
            #[cfg(feature = "ntsc")]
            hires_blend: 0,
            #[cfg(feature = "speed")]
            extra_scanlines: 0,
            #[cfg(feature = "speed")]
            resampled_sound: Vec::new(),
            #[cfg(feature = "autofire")]
            turbo_rate: TurboRate::Off,
            #[cfg(feature = "autofire")]
            autofire: Autofire::new(),
            rgba_buf: Vec::new(),
        };
        for (idx, setting) in SETTINGS.iter().enumerate() {
            if !setting.at_reset {
                loaded.set(idx, val(idx));
            }
        }
        Ok(loaded)
    }

    fn needs_post_video(&self) -> bool {
        #[cfg(feature = "overscan")]
        if !self.overscan.is_off() {
            return true;
        }
        #[cfg(feature = "ntsc")]
        if !self.ntsc_mode.is_off() || self.hires_blend != 0 {
            return true;
        }
        #[cfg(feature = "hd-mode7")]
        if self.hd_mode7.is_active() {
            return true;
        }
        false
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

    fn uses_mouse(&self) -> bool {
        self.ports.iter().any(|&p| p == 2 || p == 3)
    }

    fn run_frame(&mut self, held: [u16; PLAYERS]) {
        #[cfg(feature = "autofire")]
        let held = if !self.turbo_rate.is_off() {
            // Rapid-fire on B, A, Y, X (bits 0..=3) when held.
            const TURBO_MASK: u16 = 0b0000_1111;
            let f = self.autofire.frame();
            let pressed = self.turbo_rate.is_pressed_on_frame(f);
            self.autofire.load_state(f.wrapping_add(1));
            if pressed { held } else { held.map(|pad| pad & !TURBO_MASK) }
        } else {
            held
        };
        self.console.run_frame([held_buttons(held[0]), held_buttons(held[1])]);

        #[cfg(feature = "speed")]
        if self.extra_scanlines > 0 {
            let raw = self.console.sound();
            let src_frames = raw.len() / 2;
            let target_frames = (f64::from(Snes::SOUND_RATE) / self.frame_rate()).round() as usize;
            if src_frames > 0 && target_frames > 0 {
                self.resampled_sound.clear();
                self.resampled_sound.reserve(target_frames * 2);
                for i in 0..target_frames {
                    let idx = ((i * src_frames) / target_frames).min(src_frames - 1) * 2;
                    self.resampled_sound.push(raw[idx]);
                    self.resampled_sound.push(raw[idx + 1]);
                }
            }
        }
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        let picture = self.console.picture();
        if !self.needs_post_video() {
            // Zero-cost fast path: each dot is written once, straight to the screen.
            let into = screen.pixels(picture.width as u32, picture.height as u32);
            let rows = picture.pixels.chunks(picture.stride);
            for (row, out) in rows.zip(into.chunks_exact_mut(picture.width * 4)) {
                for (&colour, out) in row.iter().zip(out.as_chunks_mut::<4>().0) {
                    *out = rgba_of(colour);
                }
            }
            return Ok(());
        }

        let base_w = picture.width;
        let base_h = picture.height;
        self.rgba_buf.resize(base_w * base_h * 4, 0);
        let rows = picture.pixels.chunks(picture.stride);
        for (row, out) in rows.zip(self.rgba_buf.chunks_exact_mut(base_w * 4)) {
            for (&colour, out) in row.iter().zip(out.as_chunks_mut::<4>().0) {
                *out = rgba_of(colour);
            }
        }

        #[cfg(feature = "ntsc")]
        apply_hires_blend(&mut self.rgba_buf, base_w, base_h, self.hires_blend);

        #[cfg(feature = "hd-mode7")]
        let (width, height, scale, active_buf) = if let Some((hd_w, hd_h)) = self.hd_mode7.render(
            &self.rgba_buf,
            base_w,
            base_h,
            picture.interlaced,
            self.console.mode7_trace(),
            self.console.vram_words(),
            self.console.cgram_colours(),
            &mut self.hd_buf,
        ) {
            (hd_w, hd_h, self.hd_mode7.scale().factor(), &mut self.hd_buf)
        } else {
            (base_w, base_h, 1usize, &mut self.rgba_buf)
        };
        #[cfg(not(feature = "hd-mode7"))]
        let (width, height, scale, active_buf) = (base_w, base_h, 1usize, &mut self.rgba_buf);

        #[cfg(feature = "ntsc")]
        self.ntsc.apply_rgba(active_buf, width, height, self.ntsc_mode);

        #[cfg(feature = "overscan")]
        if !self.overscan.is_off() {
            let mut crop = self.overscan.crop();
            let v_scale = scale * if picture.interlaced { 2 } else { 1 };
            crop.top *= v_scale;
            crop.bottom *= v_scale;
            crop.left *= scale;
            crop.right *= scale;
            let (cw, ch) = forge_extra_overscan::crop_rgba(
                active_buf,
                width,
                height,
                crop,
                &mut self.crop_buf,
            );
            if cw > 0 && ch > 0 {
                screen.pixels(cw as u32, ch as u32).copy_from_slice(&self.crop_buf);
                return Ok(());
            }
        }
        #[cfg(not(feature = "overscan"))]
        let _ = scale;

        screen.pixels(width as u32, height as u32).copy_from_slice(active_buf);
        Ok(())
    }

    fn square(&self) -> f64 {
        let picture = self.console.picture();
        #[cfg(feature = "overscan")]
        let height = if !self.overscan.is_off() {
            let mut crop = self.overscan.crop();
            if picture.interlaced {
                crop.top *= 2;
                crop.bottom *= 2;
            }
            let clamped = forge_extra_overscan::clamp_crop(picture.width, picture.height, crop);
            picture.height - clamped.top - clamped.bottom
        } else {
            picture.height
        };
        #[cfg(not(feature = "overscan"))]
        let height = picture.height;
        let dot = if self.wide_dots { 8.0 / 7.0 } else { 1.0 };
        let base = square(picture.width, picture.interlaced, height) * dot;
        #[cfg(feature = "hd-mode7")]
        {
            self.hd_mode7.aspect_ratio(base)
        }
        #[cfg(not(feature = "hd-mode7"))]
        {
            base
        }
    }

    fn preferred_shape(&self) -> Option<f64> {
        #[cfg(feature = "hd-mode7")]
        {
            self.hd_mode7.preferred_shape()
        }
        #[cfg(not(feature = "hd-mode7"))]
        {
            None
        }
    }

    fn sound(&self) -> &[i16] {
        #[cfg(feature = "speed")]
        if self.extra_scanlines > 0 && !self.resampled_sound.is_empty() {
            return &self.resampled_sound;
        }
        self.console.sound()
    }

    fn sound_rate(&self) -> f64 {
        Snes::SOUND_RATE.into()
    }

    fn frame_rate(&self) -> f64 {
        let (frames, seconds) = self.console.frame_rate();
        frames as f64 / seconds as f64
    }

    fn set(&mut self, setting: usize, value: i32) {
        match setting {
            DOTS => self.wide_dots = value == 1,
            PORT_1 => self.ports[0] = value.clamp(0, 3) as u8,
            PORT_2 => self.ports[1] = value.clamp(0, 3) as u8,
            #[cfg(feature = "overscan")]
            OVERSCAN => {
                self.overscan =
                    OverscanPreset::from_snes_index(usize::try_from(value).unwrap_or(0));
            }
            #[cfg(feature = "ntsc")]
            NTSC_FILTER => {
                self.ntsc_mode = NtscMode::from_bleed_index(usize::try_from(value).unwrap_or(0));
                if self.ntsc_mode.is_off() {
                    self.ntsc.reset();
                }
            }
            #[cfg(feature = "ntsc")]
            HIRES_BLEND => self.hires_blend = value.clamp(0, 2) as u8,
            #[cfg(feature = "hd-mode7")]
            HD_MODE7 => {
                self.hd_mode7.set_scale(HdScale::from_index(usize::try_from(value).unwrap_or(0)));
                self.console.set_mode7_trace(self.hd_mode7.is_active());
            }
            #[cfg(feature = "hd-mode7")]
            WIDESCREEN => {
                self.hd_mode7.set_widescreen(value != 0);
                self.console.set_mode7_trace(self.hd_mode7.is_active());
            }
            #[cfg(feature = "msu1")]
            MSU1 => {
                let on = value != 0;
                if on != self.msu1_enabled {
                    self.msu1_enabled = on;
                    if on {
                        let source = Box::new(ForgeCompanionSource(self.companions.clone()));
                        let dev = Msu1::new(source, self.game_name.as_deref());
                        self.console.set_msu1(Some(Box::new(Msu1Adapter(dev))));
                    } else {
                        self.console.set_msu1(None);
                    }
                }
            }
            #[cfg(feature = "audio_interp")]
            AUDIO_INTERP => {
                let mode = match value {
                    1 => Interpolation::Linear,
                    2 => Interpolation::Cubic,
                    3 => Interpolation::None,
                    _ => Interpolation::Gaussian,
                };
                self.console.set_audio_interpolation(mode);
            }
            #[cfg(feature = "speed")]
            CPU_OVERCLOCK => {
                let oc = ScanlineOverclock::from_index(usize::try_from(value).unwrap_or(0));
                self.extra_scanlines = oc.extra_scanlines();
                self.console.set_extra_scanlines(self.extra_scanlines);
                if self.extra_scanlines == 0 {
                    self.resampled_sound.clear();
                }
            }
            #[cfg(feature = "speed")]
            SUPERFX_SPEED => {
                let pct = PercentOverclock::from_index(usize::try_from(value).unwrap_or(0));
                self.console.set_superfx_speed(pct.percent());
            }
            #[cfg(feature = "speed")]
            NO_SPRITE_LIMIT => self.console.set_no_sprite_limit(value != 0),
            #[cfg(feature = "autofire")]
            TURBO_RATE => {
                self.turbo_rate = TurboRate::from_index(usize::try_from(value).unwrap_or(0));
                if self.turbo_rate.is_off() {
                    self.autofire.reset();
                }
            }
            _ => {}
        }
    }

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

    fn system_ram(&mut self) -> Option<&mut [u8]> {
        Some(self.console.main_memory_mut())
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
    fn setting_indices_match_their_entries_and_all_extras_default_to_off() {
        assert_eq!(SETTINGS[REGION].name, "region");
        assert_eq!(SETTINGS[DOTS].name, "dots");
        assert_eq!(SETTINGS[PORT_1].name, "port_1");
        assert_eq!(SETTINGS[PORT_2].name, "port_2");
        assert!(SETTINGS[PORT_1].on_controls);
        assert!(SETTINGS[PORT_2].on_controls);
        assert_eq!(SETTINGS[RAM_POWER_STATE].name, "ram_power_state");
        assert_eq!(SETTINGS.len(), RAM_POWER_STATE + 1);
        for s in SETTINGS {
            assert_eq!(s.default, 0, "{} must default to 0", s.name);
        }
        #[cfg(feature = "overscan")]
        assert_eq!(SETTINGS[OVERSCAN].name, "overscan");
        #[cfg(feature = "ntsc")]
        {
            assert_eq!(SETTINGS[NTSC_FILTER].name, "ntsc_filter");
            assert_eq!(SETTINGS[HIRES_BLEND].name, "hires_blend");
        }
        #[cfg(feature = "hd-mode7")]
        {
            assert_eq!(SETTINGS[HD_MODE7].name, "hd_mode7");
            assert_eq!(SETTINGS[WIDESCREEN].name, "widescreen");
        }
        #[cfg(feature = "msu1")]
        assert_eq!(SETTINGS[MSU1].name, "msu1");
        #[cfg(feature = "audio_interp")]
        assert_eq!(SETTINGS[AUDIO_INTERP].name, "audio_interpolation");
        #[cfg(feature = "speed")]
        {
            assert_eq!(SETTINGS[CPU_OVERCLOCK].name, "cpu_overclock");
            assert_eq!(SETTINGS[SUPERFX_SPEED].name, "superfx_speed");
            assert_eq!(SETTINGS[NO_SPRITE_LIMIT].name, "no_sprite_limit");
        }
        #[cfg(feature = "autofire")]
        assert_eq!(SETTINGS[TURBO_RATE].name, "turbo_rate");
    }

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

    #[cfg(feature = "ntsc")]
    #[test]
    fn hires_merge_blends_alternating_512px_columns() {
        let mut buf = Vec::with_capacity(512 * 4);
        for x in 0..512 {
            let v = if x % 2 == 0 { 0 } else { 200 };
            buf.extend_from_slice(&[v, v, v, 255]);
        }
        apply_hires_blend(&mut buf, 512, 1, 1);
        for px in buf.as_chunks::<4>().0 {
            assert_eq!(px, &[100, 100, 100, 255]);
        }
    }

    #[test]
    fn toggling_every_setting_live_never_panics() {
        // Minimal 32 KiB LoROM with valid header and reset vector pointing to an infinite loop.
        let mut rom = vec![0xEAu8; 0x8000];
        // $8000: BRA $8000 (0x80, 0xFE)
        rom[0] = 0x80;
        rom[1] = 0xFE;
        // LoROM header at $7FC0: map mode 0x20, ROM-only type 0x00, 32 KiB, 0 RAM, NTSC, reset $8000
        rom[0x7FD5] = 0x20;
        rom[0x7FD6] = 0x00;
        rom[0x7FD7] = 0x05;
        rom[0x7FD8] = 0x00;
        rom[0x7FD9] = 0x01;
        rom[0x7FDC] = 0xFF;
        rom[0x7FDD] = 0xFF;
        rom[0x7FDE] = 0x00;
        rom[0x7FDF] = 0x00;
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;

        let mut game = Game::load(&rom, &Start::for_tests(&[])).expect("minimal LoROM loads");
        game.run_frame([0; PLAYERS]);
        for (idx, setting) in SETTINGS.iter().enumerate() {
            let max = match setting.values {
                Values::Toggle => 1,
                Values::Choice(list) => list.len().saturating_sub(1) as i32,
                Values::Range(_, hi, _, _) => hi,
                Values::Files(_) => 0,
            };
            for v in (0..=max).chain(std::iter::once(0)) {
                game.set(idx, v);
                game.run_frame([0; PLAYERS]);
                let _ = game.sound();
            }
        }
    }
}
