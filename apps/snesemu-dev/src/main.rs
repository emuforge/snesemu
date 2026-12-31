//! Runs the core without a window, for developers: to time it, and to compare two builds frame by
//! frame. forge's `tools/builds.py` uses it (`docs/development.md`). It only reads games.
#![forbid(unsafe_code)]

use std::io::{BufWriter, Write as _};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use forge_app::files;
use snesemu_core::cartridge::{Video, without_copier};
use snesemu_core::input::button;
use snesemu_core::{Console, Settings};

const USAGE: &str = "\
usage: snesemu-dev COMMAND GAME [options]

  run      time for each frame, as JSON, with what is left in memory (a hash)
  verify   hashes of each frame's memory, picture, sound and state, 8 bytes each, to --out
  reload   loads states in the middle, after something else was run, and compares what follows
  shot     pictures after the frames --at (with commas), to --out-N.ppm

  --plays N       N frames: Start and A in turn for 2,400 frames, and then mostly to the right
  --random N      N frames: Start at first, and then buttons that look random, and are the same
                  each time
  --idle N        N frames without any buttons, for intros and demos
  --start A-B     holds only Start from frame A to before frame B, as for a game that is paused
  --skip N        `run` does not time the first N frames
  --region KIND   ntsc or pal (default: what the game says)
  --exact         the picture is drawn dot by dot, with the slow code
  --times N       `run` runs this often (default 1)

It ends with status 3 when the core refuses the game.
";

/// The ends of the names of games' files.
const GAMES: &[&str] = &["sfc", "smc"];

/// The buttons of each frame, and how many frames there are.
struct Play {
    idle: bool,
    random: bool,
    start: std::ops::Range<usize>,
    frames: usize,
}

impl Play {
    fn step(&self, console: &mut Console, frame: usize) {
        let pad = match frame {
            _ if self.start.contains(&frame) => button::START,
            _ if self.idle => 0,
            _ if self.random => random(frame),
            _ => plays(frame),
        };
        console.run_frame([pad, 0]);
    }
}

/// The buttons that are held.
fn pad(held: &[(bool, u16)]) -> u16 {
    held.iter().filter(|(on, _)| *on).fold(0, |all, (_, bit)| all | bit)
}

/// What goes through many menus, and then through many games.
fn plays(frame: usize) -> u16 {
    let at = frame % 240;
    if frame < 2400 {
        return pad(&[(at < 8, button::START), ((120..128).contains(&at), button::A)]);
    }
    pad(&[
        (at < 170, button::RIGHT),
        ((180..200).contains(&at), button::DOWN),
        (at > 215, button::LEFT),
        (frame % 37 < 4, button::A),
        (frame % 53 < 12, button::B),
        (frame % 71 < 12, button::Y),
    ])
}

/// Start at first, and then buttons that are held for 8 frames.
fn random(frame: usize) -> u16 {
    if frame < 900 {
        return pad(&[(frame % 60 < 4, button::START)]);
    }
    let h = hash(7, &((frame / 8) as u64).to_le_bytes());
    let bit = |n: u32| h >> n & 1 != 0 && h >> (n + 8) & 1 != 0;
    pad(&[
        (bit(20), button::UP),
        (bit(21), button::DOWN),
        (bit(22), button::LEFT),
        (bit(23), button::RIGHT),
        (bit(24), button::A),
        (bit(25), button::B),
        (bit(26), button::X),
        (bit(27), button::Y),
        (bit(12), button::L),
        (bit(14), button::R),
    ])
}

/// A quick hash. It only tells whether something is the same.
fn hash(mut h: u64, data: &[u8]) -> u64 {
    let (words, rest) = data.as_chunks::<8>();
    for word in words {
        h = (h ^ u64::from_le_bytes(*word)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    }
    rest.iter().fold(h, |h, &byte| (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// The main memory, and the cartridge's that a battery keeps. The others are in the state.
fn memory(console: &Console) -> u64 {
    hash(hash(1, console.main_memory()), console.battery().unwrap_or_default())
}

fn picture(console: &Console) -> u64 {
    let picture = console.picture();
    let h = hash(1, &[picture.width.to_le_bytes(), picture.height.to_le_bytes()].concat());
    let rows = picture.pixels.chunks(picture.stride).take(picture.height);
    let dots = rows.flat_map(|row| &row[..picture.width]);
    hash(h, &dots.flat_map(|dot| dot.to_le_bytes()).collect::<Vec<u8>>())
}

fn sound(console: &Console) -> u64 {
    hash(1, &console.sound().iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>())
}

/// Seconds that this thread ran for, without the time when others had the CPU. Where the system
/// does not say that, it is the time that passed.
fn cpu(start: Instant) -> f64 {
    let ran = std::fs::read_to_string("/proc/thread-self/schedstat").ok();
    let ran = ran.and_then(|text| text.split(' ').next()?.parse::<f64>().ok());
    ran.map_or_else(|| start.elapsed().as_secs_f64(), |ns| ns / 1e9)
}

type New<'a> = dyn Fn() -> Result<Console, String> + 'a;

/// Goes back to a state in a console that has since run something else, and compares it with one
/// that never did. Says how many frames were compared.
///
/// What the battery keeps is not compared. Its RAM is in the state. With a clock, it also has the clock's
/// registers and the time that they were from, and loading a state takes both again (`Console::battery`).
fn reload(play: &Play, new: &New<'_>) -> Result<usize, String> {
    let (mut old, mut other) = (new()?, new()?);
    let (mut frame, mut checked) = (0, 0);
    while frame < play.frames {
        play.step(&mut old, frame);
        frame += 1;
        if frame % 500 != 400 {
            continue;
        }
        let state = old.save_state();
        (frame..frame + 45).for_each(|f| play.step(&mut other, f + 123));
        other.load_state(&state)?;
        for f in frame..(frame + 60).min(play.frames) {
            play.step(&mut old, f);
            play.step(&mut other, f);
            let all = |c: &mut Console| {
                [hash(1, c.main_memory()), picture(c), sound(c), hash(1, &c.save_state())]
            };
            if all(&mut old) != all(&mut other) {
                return Err(format!("frame {f} differs, after the state of frame {frame}"));
            }
            checked += 1;
        }
        frame = (frame + 60).min(play.frames);
    }
    Ok(checked)
}

fn run(args: &[String]) -> Result<(), String> {
    if matches!(args.first().map(String::as_str), Some("-h" | "--help" | "help")) {
        print!("{USAGE}");
        return Ok(());
    }
    let get = |name: &str| {
        let at = args.iter().position(|arg| arg == name)?;
        args.get(at + 1).map(String::as_str)
    };
    let number = |name: &str, otherwise: usize| {
        get(name).map_or(Ok(otherwise), |n| n.parse().map_err(|_| format!("{name} {n}?")))
    };
    let [command, game, ..] = args else { return Err(USAGE.into()) };
    let video = match get("--region") {
        None => None,
        Some("ntsc") => Some(Video::Ntsc),
        Some("pal") => Some(Video::Pal),
        Some(other) => return Err(format!("--region {other}?")),
    };
    let settings = Settings { video, ..Settings::default() };
    let exact = args.iter().any(|arg| arg == "--exact");
    let start = match get("--start") {
        None => 0..0,
        Some(text) => {
            let ends =
                text.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
            let (from, to) = ends.ok_or_else(|| format!("--start {text}?"))?;
            from..to
        }
    };
    let random = number("--random", 0)?;
    let idle = number("--idle", 0)?;
    let frames = match (idle, random) {
        (0, 0) => number("--plays", 0)?,
        (0, frames) | (frames, _) => frames,
    };
    let play = Play { idle: idle > 0, random: random > 0, start, frames };
    let out = || get("--out").ok_or("--out is needed");
    let file = files::read_game(Path::new(game), GAMES)?;
    let new = || {
        let console = Console::load_with(without_copier(&file), &settings, snes_nec_gpl::chips);
        let mut console = console.map_err(|e| format!("refused: {e}"))?;
        console.set_exact(exact);
        Ok(console)
    };
    match command.as_str() {
        "run" => {
            let skip = number("--skip", 0)?.min(frames);
            for _ in 0..number("--times", 1)? {
                let mut console = new()?;
                (0..skip).for_each(|frame| play.step(&mut console, frame));
                let start = Instant::now();
                let before = cpu(start);
                (skip..frames).for_each(|frame| play.step(&mut console, frame));
                let timed = frames - skip;
                let us = (cpu(start) - before) * 1e6 / timed.max(1) as f64;
                let ram = memory(&console);
                println!("{{\"frames\":{timed},\"us\":{us:.2},\"ram\":\"{ram:016x}\"}}");
            }
        }
        "verify" => {
            let file = std::fs::File::create(out()?).map_err(|e| e.to_string())?;
            let (mut file, mut console) = (BufWriter::new(file), new()?);
            for frame in 0..frames {
                play.step(&mut console, frame);
                let state = hash(1, &console.save_state());
                for h in [memory(&console), picture(&console), sound(&console), state] {
                    file.write_all(&h.to_le_bytes()).map_err(|e| e.to_string())?;
                }
            }
            file.flush().map_err(|e| e.to_string())?;
            println!("{frames} frames");
        }
        "reload" => println!("{} frames after loading were the same", reload(&play, &new)?),
        "shot" => {
            let at = get("--at").unwrap_or("0").split(',').map(str::parse);
            let at = at.collect::<Result<Vec<usize>, _>>().map_err(|e| format!("--at: {e}"))?;
            let mut console = new()?;
            for frame in 0..=at.iter().copied().max().unwrap_or(0) {
                play.step(&mut console, frame);
                if at.contains(&frame) {
                    let picture = console.picture();
                    let (width, height) = (picture.width, picture.height);
                    let mut data = format!("P6 {width} {height} 255\n").into_bytes();
                    for row in picture.pixels.chunks(picture.stride).take(height) {
                        for dot in &row[..width] {
                            let parts = [0, 5, 10].map(|shift| (dot >> shift & 0x1F) as u8);
                            data.extend(parts.map(|value| value << 3 | value >> 2));
                        }
                    }
                    std::fs::write(format!("{}-{frame:06}.ppm", out()?), data)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("snesemu-dev: {e}");
            if e.starts_with("refused: ") { ExitCode::from(3) } else { ExitCode::FAILURE }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_buttons_are_the_same_each_time_and_not_always_the_same() {
        assert_eq!(random(1234), random(1234));
        assert!((1000..1400).any(|frame| random(frame) != random(1000)));
        assert!((900..5000).all(|frame| random(frame) & button::START == 0));
    }

    #[test]
    fn a_game_goes_on_the_same_after_its_state_is_loaded() {
        // It counts in its memory: inc $10, and back
        let mut game = vec![0xEA; 0x8000];
        game[..4].copy_from_slice(&[0xE6, 0x10, 0x80, 0xFC]);
        game[0x7FC0..0x7FD5].copy_from_slice(b"A GAME OF OUR OWN    ");
        game[0x7FD5..0x7FDC].copy_from_slice(&[0x20, 0, 5, 0, 1, 0, 0]);
        game[0x7FDC..0x7FE0].copy_from_slice(&[0xFF, 0xFF, 0, 0]);
        game[0x7FFC..0x7FFE].copy_from_slice(&[0x00, 0x80]);
        let new = || Console::load(&game, &Settings::default()).map_err(|e| e.to_string());
        let play = Play { idle: false, random: true, start: 0..0, frames: 500 };
        assert_eq!(reload(&play, &new), Ok(60));
        let (mut console, before) = (new().unwrap(), memory(&new().unwrap()));
        play.step(&mut console, 0);
        assert_ne!(memory(&console), before);
    }
}
