//! Pure-Rust MSU-1 hardware expansion (`$2000-$2007`) for `snesemu`.
//!
//! Implements the complete MSU-1 register interface (revision 2):
//!
//! - `$2000`: Read status (`data_busy`, `audio_busy`, `repeat`, `playing`, `track_missing`, rev 2)
//!   / Write data seek bits `0..7`.
//! - `$2001`: Read sequential data byte from `*.msu` / Write data seek bits `8..15`.
//! - `$2002..=$2007` (read): `"S-MSU1"` identification signature.
//! - `$2002..=$2003` (write): Data seek bits `16..31`; writing `$2003` commits the 32-bit seek.
//! - `$2004..=$2005` (write): 16-bit audio track number; writing `$2005` loads `*-<track>.pcm`.
//! - `$2006` (write): Audio volume (`0..=255`).
//! - `$2007` (write): Audio control (bit 0 = play, bit 1 = repeat, bit 2 = resume).
//!
//! Zero external dependencies, `#![forbid(unsafe_code)]`, and 100% `wasm32-unknown-unknown`
//! compatible via [`CompanionSource`].
#![forbid(unsafe_code)]

use std::sync::Arc;

/// MSU-1 identification string read from `$2002..=$2007`.
const IDENT: [u8; 6] = *b"S-MSU1";
/// PCM file header magic (`"MSU1"`).
const PCM_MAGIC: [u8; 4] = *b"MSU1";
/// PCM header size in bytes (4-byte magic + 4-byte little-endian loop point in stereo frames).
const PCM_HEADER_LEN: usize = 8;
/// Native MSU-1 PCM sample rate in Hz (16-bit signed little-endian stereo).
pub const PCM_RATE: u32 = 44_100;
/// MSU-1 revision bits reported in `$2000` bits `2..0`.
const REVISION: u8 = 0x02;

/// Status register bit: audio track is repeating.
const STATUS_REPEAT: u8 = 0x20;
/// Status register bit: audio track is playing.
const STATUS_PLAYING: u8 = 0x10;
/// Status register bit: requested audio track is missing or invalid.
const STATUS_TRACK_MISSING: u8 = 0x08;

/// Companion file provider backing `.msu` and `*-<track>.pcm` reads.
pub trait CompanionSource: Send + std::fmt::Debug {
    /// Reads a companion file by relative filename or basename (case-insensitive).
    fn read(&self, name: &str) -> Option<Arc<[u8]>>;
    /// Lists known companion filenames.
    fn list(&self) -> Vec<String>;
    /// Clones this source into a boxed trait object.
    fn clone_box(&self) -> Box<dyn CompanionSource>;
}

/// Simple in-memory [`CompanionSource`] useful for tests and embedded bundles.
#[derive(Clone, Debug, Default)]
pub struct MemorySource {
    files: Vec<(String, Arc<[u8]>)>,
}

impl MemorySource {
    /// Creates an in-memory companion source from `(name, bytes)` pairs.
    #[must_use]
    pub fn new(files: Vec<(String, Arc<[u8]>)>) -> Self {
        Self { files }
    }
}

impl CompanionSource for MemorySource {
    fn read(&self, name: &str) -> Option<Arc<[u8]>> {
        let base = basename(name);
        self.files
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name) || basename(n).eq_ignore_ascii_case(base))
            .map(|(_, bytes)| Arc::clone(bytes))
    }

    fn list(&self) -> Vec<String> {
        self.files.iter().map(|(n, _)| n.clone()).collect()
    }

    fn clone_box(&self) -> Box<dyn CompanionSource> {
        Box::new(self.clone())
    }
}

/// Loaded PCM track buffer (`"MSU1"` header stripped logically; raw bytes stay `Arc`-shared).
#[derive(Clone, Debug)]
struct PcmTrack {
    bytes: Arc<[u8]>,
    /// Number of stereo 16-bit sample frames (`(bytes.len() - 8) / 4`).
    total_frames: usize,
    /// Loop start frame index (clamped to `0..total_frames`).
    loop_frame: usize,
}

impl PcmTrack {
    fn parse(bytes: Arc<[u8]>) -> Option<Self> {
        if bytes.len() < PCM_HEADER_LEN || bytes[..4] != PCM_MAGIC {
            return None;
        }
        let total_frames = (bytes.len() - PCM_HEADER_LEN) / 4;
        let raw_loop = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        let loop_frame = if total_frames == 0 || raw_loop >= total_frames { 0 } else { raw_loop };
        Some(Self { bytes, total_frames, loop_frame })
    }

    #[inline]
    fn frame(&self, index: usize) -> (i32, i32) {
        let off = PCM_HEADER_LEN + index * 4;
        let l = i16::from_le_bytes([self.bytes[off], self.bytes[off + 1]]);
        let r = i16::from_le_bytes([self.bytes[off + 2], self.bytes[off + 3]]);
        (i32::from(l), i32::from(r))
    }
}

/// Complete MSU-1 expansion device state (`$2000-$2007` + 44.1 kHz stereo PCM mixer).
#[derive(Debug)]
pub struct Msu1 {
    source: Box<dyn CompanionSource>,
    /// Base filename stem used to locate `<stem>.msu` and `<stem>-<track>.pcm`.
    stem: Option<String>,
    /// Optional loaded `.msu` data stream.
    data: Option<Arc<[u8]>>,
    /// Staged 32-bit seek address (`$2000..=$2003`).
    data_seek: u32,
    /// Active byte read cursor inside `data`.
    data_offset: u32,
    /// Staged 16-bit track number (`$2004..=$2005`).
    audio_track_latch: u16,
    /// Currently selected track number.
    audio_track: u16,
    /// Currently loaded PCM track, if present and valid.
    pcm: Option<PcmTrack>,
    /// Current stereo frame position in 16.16 fixed point.
    pcm_pos_fp: u64,
    /// Saved resume state `(track, pos_fp)` for MSU-1 revision 2 resume bit.
    resume_state: Option<(u16, u64)>,
    /// Audio volume (`0..=255`).
    volume: u8,
    /// Audio playing flag (status bit 4).
    playing: bool,
    /// Audio repeat flag (status bit 5).
    repeat: bool,
    /// Track missing flag (status bit 3).
    track_missing: bool,
}

impl Clone for Msu1 {
    fn clone(&self) -> Self {
        Self {
            source: self.source.clone_box(),
            stem: self.stem.clone(),
            data: self.data.clone(),
            data_seek: self.data_seek,
            data_offset: self.data_offset,
            audio_track_latch: self.audio_track_latch,
            audio_track: self.audio_track,
            pcm: self.pcm.clone(),
            pcm_pos_fp: self.pcm_pos_fp,
            resume_state: self.resume_state,
            volume: self.volume,
            playing: self.playing,
            repeat: self.repeat,
            track_missing: self.track_missing,
        }
    }
}

impl Msu1 {
    /// Creates an MSU-1 device backed by `source` and optional `game_name` for stem discovery.
    ///
    /// Discovers `<stem>.msu` automatically when present in `source`. Also works for audio-only
    /// MSU-1 patches that supply only `<stem>-<n>.pcm` files without a `.msu` file.
    #[must_use]
    pub fn new(source: Box<dyn CompanionSource>, game_name: Option<&str>) -> Self {
        let listing = source.list();
        let msu_file = listing.iter().find(|n| has_ext(n, "msu")).cloned();
        let data = msu_file.as_deref().and_then(|name| source.read(name));
        let stem = msu_file
            .as_deref()
            .and_then(file_stem)
            .or_else(|| game_name.and_then(file_stem))
            .or_else(|| infer_pcm_stem(&listing))
            .map(str::to_owned);

        Self {
            source,
            stem,
            data,
            data_seek: 0,
            data_offset: 0,
            audio_track_latch: 0,
            audio_track: 0,
            pcm: None,
            pcm_pos_fp: 0,
            resume_state: None,
            volume: 0xFF,
            playing: false,
            repeat: false,
            track_missing: false,
        }
    }

    /// Returns `true` if either a `.msu` data file or at least one `.pcm` track exists in companions.
    #[must_use]
    pub fn has_media(&self) -> bool {
        self.data.is_some() || self.source.list().iter().any(|n| has_ext(n, "pcm"))
    }

    /// Resets MSU-1 registers and playback state (leaving loaded `.msu` media intact).
    pub fn reset(&mut self) {
        self.data_seek = 0;
        self.data_offset = 0;
        self.audio_track_latch = 0;
        self.audio_track = 0;
        self.pcm = None;
        self.pcm_pos_fp = 0;
        self.resume_state = None;
        self.volume = 0xFF;
        self.playing = false;
        self.repeat = false;
        self.track_missing = false;
    }

    /// Reads an MSU-1 register (`0..=7`, corresponding to `$2000..=$2007`).
    #[must_use]
    pub fn read(&mut self, reg: u8) -> u8 {
        match reg & 7 {
            0 => {
                let mut status = REVISION;
                if self.repeat {
                    status |= STATUS_REPEAT;
                }
                if self.playing {
                    status |= STATUS_PLAYING;
                }
                if self.track_missing {
                    status |= STATUS_TRACK_MISSING;
                }
                status
            }
            1 => {
                let byte = self
                    .data
                    .as_deref()
                    .and_then(|buf| buf.get(self.data_offset as usize))
                    .copied()
                    .unwrap_or(0);
                self.data_offset = self.data_offset.wrapping_add(1);
                byte
            }
            n @ 2..=7 => IDENT[usize::from(n - 2)],
            _ => 0,
        }
    }

    /// Writes an MSU-1 register (`0..=7`, corresponding to `$2000..=$2007`).
    pub fn write(&mut self, reg: u8, value: u8) {
        let v = u32::from(value);
        match reg & 7 {
            0 => self.data_seek = (self.data_seek & 0xFFFF_FF00) | v,
            1 => self.data_seek = (self.data_seek & 0xFFFF_00FF) | (v << 8),
            2 => self.data_seek = (self.data_seek & 0xFF00_FFFF) | (v << 16),
            3 => {
                self.data_seek = (self.data_seek & 0x00FF_FFFF) | (v << 24);
                self.data_offset = self.data_seek;
            }
            4 => self.audio_track_latch = (self.audio_track_latch & 0xFF00) | u16::from(value),
            5 => {
                self.audio_track_latch =
                    (self.audio_track_latch & 0x00FF) | (u16::from(value) << 8);
                self.load_track(self.audio_track_latch);
            }
            6 => self.volume = value,
            7 => {
                let play = value & 0x01 != 0;
                let repeat = value & 0x02 != 0;
                let resume = value & 0x04 != 0;
                if resume && !play && !self.track_missing {
                    self.resume_state = Some((self.audio_track, self.pcm_pos_fp));
                }
                if self.track_missing {
                    self.playing = false;
                    self.repeat = false;
                } else {
                    self.playing = play;
                    self.repeat = repeat;
                }
            }
            _ => {}
        }
    }

    fn load_track(&mut self, track: u16) {
        self.audio_track = track;
        self.playing = false;
        self.repeat = false;

        let bytes = self.find_track_bytes(track);
        match bytes.and_then(PcmTrack::parse) {
            Some(pcm) => {
                let resume_pos = self
                    .resume_state
                    .take()
                    .filter(|&(saved_track, _)| saved_track == track)
                    .map_or(0, |(_, pos)| {
                        let max_fp = (pcm.total_frames as u64) << 16;
                        if pos < max_fp { pos } else { 0 }
                    });
                self.pcm = Some(pcm);
                self.pcm_pos_fp = resume_pos;
                self.track_missing = false;
            }
            None => {
                self.pcm = None;
                self.pcm_pos_fp = 0;
                self.track_missing = true;
            }
        }
    }

    fn find_track_bytes(&self, track: u16) -> Option<Arc<[u8]>> {
        if let Some(stem) = &self.stem {
            let direct = format!("{stem}-{track}.pcm");
            if let Some(bytes) = self.source.read(&direct) {
                return Some(bytes);
            }
        }
        // Fallback: scan companion listing for any `*-<track>.pcm` suffix match.
        let suffix = format!("-{track}.pcm");
        for name in self.source.list() {
            if name.len() >= suffix.len()
                && name[name.len() - suffix.len()..].eq_ignore_ascii_case(&suffix)
                && let Some(bytes) = self.source.read(&name)
            {
                return Some(bytes);
            }
        }
        None
    }

    /// Mixes MSU-1 stereo 44.1 kHz PCM audio into interleaved L/R `samples` at `sample_rate` Hz.
    ///
    /// Performs zero work when audio is not playing or when no valid track is loaded.
    pub fn mix_audio(&mut self, samples: &mut [i16], sample_rate: u32) {
        if !self.playing || sample_rate == 0 || samples.is_empty() {
            return;
        }
        let Some(pcm) = &self.pcm else {
            self.playing = false;
            return;
        };
        if pcm.total_frames == 0 {
            self.playing = false;
            return;
        }

        let step_fp = (u64::from(PCM_RATE) << 16) / u64::from(sample_rate);
        let vol = i32::from(self.volume);
        let total_frames = pcm.total_frames;
        let loop_frame = pcm.loop_frame;

        for pair in samples.as_chunks_mut::<2>().0 {
            let idx = (self.pcm_pos_fp >> 16) as usize;
            if idx >= total_frames {
                if self.repeat {
                    self.pcm_pos_fp = (loop_frame as u64) << 16;
                } else {
                    self.playing = false;
                    break;
                }
            }
            let cur = (self.pcm_pos_fp >> 16) as usize;
            let frac = (self.pcm_pos_fp & 0xFFFF) as i32;
            let (l0, r0) = pcm.frame(cur);
            let next = if cur + 1 < total_frames {
                cur + 1
            } else if self.repeat {
                loop_frame
            } else {
                cur
            };
            let (l1, r1) = pcm.frame(next);

            if vol > 0 {
                let interp_l = l0 + (((l1 - l0) * frac) >> 16);
                let interp_r = r0 + (((r1 - r0) * frac) >> 16);
                let scaled_l = (interp_l * vol) / 255;
                let scaled_r = (interp_r * vol) / 255;
                pair[0] = (i32::from(pair[0]) + scaled_l)
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX))
                    as i16;
                pair[1] = (i32::from(pair[1]) + scaled_r)
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX))
                    as i16;
            }

            self.pcm_pos_fp = self.pcm_pos_fp.wrapping_add(step_fp);
            if (self.pcm_pos_fp >> 16) as usize >= total_frames {
                if self.repeat {
                    let over = self.pcm_pos_fp - ((total_frames as u64) << 16);
                    self.pcm_pos_fp = ((loop_frame as u64) << 16).wrapping_add(over);
                } else {
                    self.playing = false;
                    break;
                }
            }
        }
    }
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn has_ext(path: &str, ext: &str) -> bool {
    basename(path).rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case(ext))
}

fn file_stem(path: &str) -> Option<&str> {
    let base = basename(path);
    let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
    (!stem.is_empty()).then_some(stem)
}

fn infer_pcm_stem(listing: &[String]) -> Option<&str> {
    for name in listing {
        if has_ext(name, "pcm")
            && let Some(stem) = file_stem(name)
            && let Some((prefix, track_str)) = stem.rsplit_once('-')
            && !prefix.is_empty()
            && track_str.chars().all(|c| c.is_ascii_digit())
        {
            return Some(prefix);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_pcm(loop_frame: u32, frames: &[(i16, i16)]) -> Arc<[u8]> {
        let mut out = Vec::with_capacity(8 + frames.len() * 4);
        out.extend_from_slice(b"MSU1");
        out.extend_from_slice(&loop_frame.to_le_bytes());
        for &(l, r) in frames {
            out.extend_from_slice(&l.to_le_bytes());
            out.extend_from_slice(&r.to_le_bytes());
        }
        Arc::from(out)
    }

    #[test]
    fn identification_string_and_data_seek_streaming() {
        let msu_data = Arc::from(&[0x10, 0x20, 0x30, 0x40, 0x50][..]);
        let src = MemorySource::new(vec![("zelda.msu".into(), msu_data)]);
        let mut dev = Msu1::new(Box::new(src), Some("zelda.sfc"));
        assert!(dev.has_media());

        let id: [u8; 6] = std::array::from_fn(|i| dev.read((i + 2) as u8));
        assert_eq!(&id, b"S-MSU1");
        assert_eq!(dev.read(0), REVISION);

        // Seek to offset 2 (little-endian 32-bit committed on $2003).
        dev.write(0, 2);
        dev.write(1, 0);
        dev.write(2, 0);
        dev.write(3, 0);
        assert_eq!(dev.read(1), 0x30);
        assert_eq!(dev.read(1), 0x40);
        assert_eq!(dev.read(1), 0x50);
        // Past EOF reads 0.
        assert_eq!(dev.read(1), 0x00);
    }

    #[test]
    fn pcm_track_loading_mixing_looping_and_missing_track() {
        let track1 = make_pcm(1, &[(1000, -1000), (2000, -2000), (2000, -2000), (2000, -2000)]);
        let src = MemorySource::new(vec![("chrono-1.pcm".into(), track1)]);
        let mut dev = Msu1::new(Box::new(src), Some("chrono.sfc"));
        assert!(dev.has_media());

        // Missing track 9 sets track_missing and refuses play.
        dev.write(4, 9);
        dev.write(5, 0);
        assert_ne!(dev.read(0) & STATUS_TRACK_MISSING, 0);
        dev.write(7, 0x03);
        assert_eq!(dev.read(0) & STATUS_PLAYING, 0);

        // Load track 1, full volume, play + repeat.
        dev.write(4, 1);
        dev.write(5, 0);
        assert_eq!(dev.read(0) & STATUS_TRACK_MISSING, 0);
        dev.write(6, 255);
        dev.write(7, 0x03);
        assert_eq!(dev.read(0) & (STATUS_PLAYING | STATUS_REPEAT), STATUS_PLAYING | STATUS_REPEAT);

        let mut samples = vec![0i16; 32];
        dev.mix_audio(&mut samples, 32_000);
        assert!(samples[0] > 0 && samples[1] < 0);
        // Still playing because repeat is on.
        assert_ne!(dev.read(0) & STATUS_PLAYING, 0);

        // Disable repeat and advance past end: stops cleanly.
        dev.write(7, 0x01);
        let mut tail = vec![0i16; 64];
        dev.mix_audio(&mut tail, 32_000);
        assert_eq!(dev.read(0) & STATUS_PLAYING, 0);
    }

    #[test]
    fn volume_zero_leaves_audio_unchanged_and_resume_restores_position() {
        let frames: Vec<(i16, i16)> = (0..100).map(|i| (i * 100, -i * 100)).collect();
        let src = MemorySource::new(vec![("game-3.pcm".into(), make_pcm(0, &frames))]);
        let mut dev = Msu1::new(Box::new(src), Some("game.sfc"));

        dev.write(4, 3);
        dev.write(5, 0);
        dev.write(6, 0);
        dev.write(7, 0x01);
        let mut buf = [500i16; 20];
        dev.mix_audio(&mut buf, 32_000);
        assert_eq!(buf, [500i16; 20]);

        // Pause with resume bit (bit 2) set, reload same track, verify position is preserved.
        let pos_before = dev.pcm_pos_fp;
        assert!(pos_before > 0);
        dev.write(7, 0x04);
        dev.write(4, 3);
        dev.write(5, 0);
        assert_eq!(dev.pcm_pos_fp, pos_before);

        // Reset clears everything.
        dev.reset();
        assert_eq!(dev.read(0), REVISION);
        assert_eq!(dev.pcm_pos_fp, 0);
    }
}
