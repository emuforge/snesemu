//! Doing many steps in one call, with the same result as one at a time.
//!
//! Nothing can access the chip or its RAM during a call. So what happens in a block of
//! whole samples can be done in another order: all of a voice's samples, then the next
//! voice's, then the mix, and then the echo. A block starts with step 0.
//!
//! **The exact steps are used instead** when something could change within a block:
//!
//! - while a voice is keyed on, until its first sample that is heard
//! - until a register that was written is loaded, and all that KOFF or FLG's reset bit does is done
//! - for a block in which a voice reads what the echo writes
//!
//! What is worked out in a block is only what something can see in or after it. The rest is
//! the last one or two samples of a voice, for VxOUTX.

use crate::brr;
use crate::clamp16;
use crate::dsp::*;
use crate::envelope::{self, Stage};
use crate::gauss;

/// The most samples in a block. With more, the arrays cost more than they save when the
/// chip often catches up by a few samples.
pub(crate) const BLOCK: usize = 64;

/// The bytes that the echo writes in a block.
#[derive(Clone, Copy)]
struct Written {
    start: u16,
    /// 0 when it writes nothing.
    bytes: u16,
}

impl Written {
    /// If any of the `count` bytes from `address` on, which can wrap, is written.
    #[inline]
    fn touches(self, address: u16, count: u16) -> bool {
        self.bytes != 0
            && (address.wrapping_sub(self.start) < self.bytes
                || self.start.wrapping_sub(address) < count)
    }
}

/// What a voice did in a block.
struct Played {
    /// The sample in which the end of its BRR sample silences it, or the block's length.
    stops: usize,
    /// It passed an end in any sample but the last one. `Voice::ended` has the last one.
    ended: bool,
    /// It read what the echo writes.
    conflict: bool,
}

/// What all voices need to play a block.
struct Block<'a> {
    ram: &'a mut [u8; RAM_SIZE],
    directory: u8,
    written: Written,
    samples: usize,
    interpolation: gauss::Interpolation,
}

impl Block<'_> {
    /// Moves a voice through the block, without its envelope. `raw` gets its samples from
    /// `first` on. `modulator` is the output of the voice before, if that changes the pitch.
    #[inline]
    fn play(
        &mut self,
        voice: &mut Voice,
        base: u16,
        modulator: Option<&[i16; BLOCK]>,
        first: usize,
        raw: &mut [i16; BLOCK],
    ) -> Played {
        let samples = self.samples;
        let mut played = Played { stops: samples, ended: false, conflict: false };
        let idle = voice.is_idle();
        let mut new_block = true;
        let needs_window = first < samples;
        let mut window = if needs_window { voice.window() } else { [0; 12] };
        let pitch = |sample: usize| match modulator {
            Some(modulator) => crate::modulated(base, modulator[sample]),
            None => base,
        };
        let mut sample = 0;
        while sample < samples {
            // Each turn starts with one sample's S2, and the one before can have ended a block.
            played.ended |= sample != 0 && voice.ended;
            voice.ended = false;
            if voice.loops {
                let entry = directory_entry(self.directory, voice.source, true);
                played.conflict |= self.written.touches(entry, 2);
                voice.block = read16(self.ram, entry);
                voice.loops = false;
            }
            if new_block && !idle {
                played.conflict |= self.written.touches(voice.block, 1);
                let header = self.ram[usize::from(voice.block)];
                if header & (brr::END | brr::LOOP) == brr::END {
                    played.stops = played.stops.min(sample);
                }
            }
            new_block = false;
            if voice.position >= 0x4000 {
                if sample >= first {
                    raw[sample] = interpolated(&window, voice.position, self.interpolation);
                }
                played.conflict |= self.written.touches(voice.block, 9);
                let first_byte = voice.block.wrapping_add(voice.offset.into());
                voice.header = self.ram[usize::from(voice.block)];
                voice.first_byte = self.ram[usize::from(first_byte)];
                voice.decode(self.ram);
                if needs_window {
                    window = voice.window();
                }
                new_block = voice.offset == 1;
                voice.position = (voice.position - 0x4000 + pitch(sample)).min(0x7FFF);
                sample += 1;
            } else if modulator.is_none() && sample < first {
                // All samples up to the next group, or to the first that is needed.
                let next = match base {
                    0 => samples,
                    _ => usize::from((0x4000 - voice.position).div_ceil(base)),
                };
                let count = next.min(first - sample);
                voice.position += count as u16 * base;
                sample += count;
            } else if modulator.is_none() {
                let mut pos = voice.position;
                while sample < samples && pos < 0x4000 {
                    raw[sample] = interpolated(&window, pos, self.interpolation);
                    pos = (pos + base).min(0x7FFF);
                    sample += 1;
                }
                voice.position = pos;
            } else {
                while sample < samples && voice.position < 0x4000 {
                    if sample >= first {
                        raw[sample] = interpolated(&window, voice.position, self.interpolation);
                    }
                    voice.position = (voice.position + pitch(sample)).min(0x7FFF);
                    sample += 1;
                }
            }
        }
        voice.pitch = pitch(samples - 1);
        (voice.header, voice.first_byte) = (0, 0);
        played
    }
}

impl Voice {
    /// The twelve samples, with the oldest first.
    #[inline]
    fn window(&self) -> [i16; 12] {
        let [a, b, c, d, e, f, g, h, i, j, k, l] = self.ring;
        match self.next_group {
            0 => self.ring,
            4 => [e, f, g, h, i, j, k, l, a, b, c, d],
            _ => [i, j, k, l, a, b, c, d, e, f, g, h],
        }
    }
}

#[inline]
fn interpolated(window: &[i16; 12], position: u16, mode: gauss::Interpolation) -> i16 {
    let first = usize::from(position >> 12 & 7);
    let samples = [window[first], window[first + 1], window[first + 2], window[first + 3]];
    gauss::interpolate_with(mode, samples, usize::from(position >> 4 & 0xFF)) as i16
}

/// Adds a voice to one side of a mix.
#[inline]
fn add(output: &[i16], by: u8, mix: &mut [i16]) {
    let by = i32::from(by as i8);
    for (mix, &output) in mix.iter_mut().zip(output) {
        *mix = mix.saturating_add(((i32::from(output) * by) >> 6) as i16);
    }
}

impl Dsp {
    /// Does that many steps. It is the same as that many calls of [`Dsp::step`], to the last
    /// bit, and can start and end with any step. `out` gets each sample's left and right
    /// side.
    ///
    /// Whole samples from step 0 to step 31 are faster than the steps around them.
    pub fn run(
        &mut self,
        mut steps: u32,
        ram: &mut [u8; RAM_SIZE],
        out: &mut impl FnMut(i16, i16),
    ) {
        while steps != 0 {
            // Up to the next step 0, where a block can start.
            let mut exact = steps.min(u32::from(STEPS - self.step));
            if self.step == 0 && steps >= u32::from(STEPS) {
                let samples = (steps / u32::from(STEPS)).min(BLOCK as u32) as usize;
                match self.run_block(samples, ram, out) {
                    Ok(samples) => {
                        steps -= samples as u32 * u32::from(STEPS);
                        continue;
                    }
                    Err(samples) => exact = samples as u32 * u32::from(STEPS),
                }
            }
            for _ in 0..exact {
                if let Some((left, right)) = self.step(ram) {
                    out(left, right);
                }
            }
            steps -= exact;
        }
    }

    /// If nothing but the voices, the noise and the echo move on from here: no register was
    /// written that is not loaded yet, and nothing is left to do for KON, KOFF and FLG. What
    /// each sample loads before it uses it does not matter.
    fn is_settled(&self) -> bool {
        let stopped = if self.flags & FLG_RESET != 0 { 0xFF } else { 0 };
        self.key_on | self.used_key_on == 0
            && self.used_key_off == self.registers[KOFF]
            && self.pitch_modulation == self.registers[PMON]
            && self.noise_enabled == self.registers[NON]
            && self.echo_enabled == self.registers[EON]
            && self.directory == self.registers[DIR]
            && self.echo.page == self.registers[ESA]
            // Only voices 1 and 2 have loaded VxSRCN for the coming sample.
            && (1..3).all(|voice| self.voices[voice].source == self.registers[voice << 4 | SRCN])
            && self.voices.iter().enumerate().all(|(index, voice)| {
                voice.start == PLAYING
                    && (self.used_key_off >> index & 1 == 0
                        || voice.envelope.stage == Stage::Release)
                    && (stopped == 0 || voice.is_idle())
            })
    }

    /// Does up to `samples` whole samples, and gives their number. Otherwise it changes
    /// nothing, and gives the number to do exactly.
    pub(crate) fn run_block(
        &mut self,
        samples: usize,
        ram: &mut [u8; RAM_SIZE],
        out: &mut impl FnMut(i16, i16),
    ) -> Result<usize, usize> {
        debug_assert!(self.step == 0 && (1..=BLOCK).contains(&samples));
        if !self.is_settled() {
            return Err(1);
        }
        // The block ends where the echo buffer starts again, so that no entry is used
        // twice. With only one entry, the echo goes sample by sample, if it writes it.
        let writes = self.flags & FLG_NO_ECHO_WRITE == 0;
        let length = match self.echo.offset {
            0 => u16::from(self.registers[EDL] & 15) << 11,
            _ => self.echo.length,
        };
        let moves = length > 4;
        let samples = match moves {
            true => samples.min(usize::from((length - self.echo.offset) / 4)),
            false => samples,
        };
        let echo_start = u16::from_be_bytes([self.echo.page, 0]).wrapping_add(self.echo.offset);
        let bytes = match (writes, moves) {
            (false, _) => 0,
            (true, true) => samples as u16 * 4,
            (true, false) => 4,
        };

        // What can be seen of each part.
        let audible = self.sound && self.flags & FLG_MUTE == 0;
        let hears_mix = audible && self.registers[MVOLL] | self.registers[MVOLL + 16] != 0;
        let hears_echo = audible && self.registers[EVOLL] | self.registers[EVOLL + 16] != 0;
        let feedback = self.registers[EFB] as i8;
        let filters = hears_echo || (writes && feedback != 0);

        // Voices 1 to 7 use the noise and the counter as they are when a sample starts.
        // Voice 0 does so in step 30: after the counter moved, and before the noise does.
        let mut noise = self.noise;
        let mut noises = [0i16; BLOCK];
        let rate = self.flags & 31;
        if rate != 0 || self.noise_enabled != 0 {
            let need_array = self.noise_enabled != 0;
            let mut sample = 0;
            while sample < samples {
                let counter = envelope::counter_after(self.counter, sample + 1);
                let same = envelope::samples_until(counter, rate).saturating_add(1);
                let same = same.min(samples - sample);
                if need_array {
                    noises[sample..sample + same].fill((noise << 1) as i16 >> 1);
                }
                sample += same;
                let counter = envelope::counter_after(self.counter, sample);
                if envelope::fires(counter, rate) {
                    noise = noise >> 1 | ((noise ^ noise >> 1) & 1) << 14;
                }
            }
        }

        let saved_voices = if bytes != 0 { Some(self.voices.clone()) } else { None };
        let mut endx = self.registers[ENDX];
        let mut outx = [0u8; 8];
        let mut envx = [0u8; 8];
        let mut mix = [[0i16; BLOCK]; 2];
        let mut echo_mix = [[0i16; BLOCK]; 2];
        let mut output = [0i16; BLOCK];
        let mut raw = [0i16; BLOCK];
        let mut levels = [0u16; BLOCK];
        let mut pending = (0, 0);
        let written = Written { start: echo_start, bytes };
        let mut block = Block {
            ram,
            directory: self.directory,
            written,
            samples,
            interpolation: self.interpolation,
        };
        for index in 0..8 {
            let voice = &mut self.voices[index];
            let bit = 1 << index;
            let own = &self.registers[index << 4..][..16];
            let (volume_left, volume_right) = (own[VOLL], own[VOLR]);
            let base = u16::from_be_bytes([own[PITCHH] & 0x3F, own[PITCHL]]);
            let adsr1 = own[ADSR1];
            let second = own[if adsr1 & 0x80 != 0 { ADSR2 } else { GAIN }];
            let before_ended = voice.ended;
            let (old_output, idle) = (voice.output, voice.is_idle());
            // S1 comes before S2 loads a loop address with it. For voices 1 and 2, the first S1
            // was before the block, with the same value.
            voice.source = own[SRCN];

            // The output of the voice before is in `output`. Voice 1 uses voice 0's from the
            // sample before, which is already moved by one below.
            let modulator = (index > 0 && self.pitch_modulation & bit != 0).then_some(output);
            let mixed = volume_left | volume_right != 0;
            let in_mix = hears_mix && mixed;
            let in_echo = writes && mixed && self.echo_enabled & bit != 0;
            let modulates = index < 7 && self.pitch_modulation >> index & 2 != 0;
            let first = if in_mix || in_echo || modulates { 0 } else { samples.saturating_sub(2) };
            let is_noise = self.noise_enabled & bit != 0;

            if is_noise {
                raw[..samples].copy_from_slice(&noises[..samples]);
            }
            let plays_from = if idle || is_noise { samples } else { first };
            let played = block.play(voice, base, modulator.as_ref(), plays_from, &mut raw);
            if played.conflict {
                if let Some(saved) = saved_voices {
                    self.voices = saved;
                }
                return Err(samples);
            }

            if !idle {
                let counter = envelope::counter_after(self.counter, usize::from(index == 0));
                let (before, after) = levels[..samples].split_at_mut(played.stops);
                voice.envelope.fill(adsr1, second, counter, before);
                if let Some((first_after, rest_after)) = after.split_first_mut() {
                    *first_after = voice.envelope.level;
                    voice.envelope.stop();
                    rest_after.fill(0);
                }
                for ((&r, &level), out_slot) in raw[first..samples]
                    .iter()
                    .zip(&levels[first..samples])
                    .zip(&mut output[first..samples])
                {
                    *out_slot = ((i32::from(r) * i32::from(level)) >> 11) as i16;
                }
            } else {
                output[..samples].fill(0);
            }
            let last = output[samples - 1];
            voice.output = last;
            voice.pitch_low = own[PITCHL];
            voice.adsr1 = adsr1;

            // Voice 0's S5 to S9 are in the sample after its S1 to S4.
            let level = if index == 0 {
                output.copy_within(0..samples - 1, 1);
                output[0] = old_output;
                pending = (last, volume_left);
                if idle { 0 } else { levels[samples - 1] }
            } else {
                voice.envelope.level
            };
            let ended = played.ended || if index == 0 { before_ended } else { voice.ended };
            if ended {
                endx |= bit;
            }
            voice.next_outx = (output[samples - 1] >> 7) as u8;
            voice.next_envx = (level >> 4) as u8;
            outx[index] = voice.next_outx;
            envx[index] = voice.next_envx;

            // Voice 0's left side of the first sample is in the mix already.
            let skip = usize::from(index == 0);
            if index == 0 {
                mix[LEFT][0] = self.mix[LEFT];
                echo_mix[LEFT][0] = self.echo.mix[LEFT];
            }
            let silent = idle && (index != 0 || old_output == 0);
            for (wanted, mix) in [(in_mix, &mut mix), (in_echo, &mut echo_mix)] {
                if wanted && !silent {
                    if volume_left != 0 {
                        add(&output[skip..samples], volume_left, &mut mix[LEFT][skip..samples]);
                    }
                    if volume_right != 0 {
                        add(&output[..samples], volume_right, &mut mix[RIGHT][..samples]);
                    }
                }
            }
        }

        // From here on, nothing can stop the block.
        self.registers[ENDX] = endx;
        for index in 0..8 {
            self.registers[index << 4 | OUTX] = outx[index];
            self.registers[index << 4 | ENVX] = envx[index];
        }
        self.next_endx = endx;
        self.noise = noise;
        self.counter = envelope::counter_after(self.counter, samples);
        self.key_pass ^= samples % 2 != 0;
        self.echo.length = length;

        // Writes what the echo makes of one side of a sample.
        let write = |ram: &mut [u8; RAM_SIZE], entry: usize, side: usize, mix: i16, filtered| {
            let echo = volume(i32::from(filtered), feedback.into());
            let value = (clamp16(i32::from(mix) + echo) & !1) as i16;
            let address = echo_start.wrapping_add((entry * 4 + side * 2) as u16);
            let [low, high] = value.to_le_bytes();
            ram[usize::from(address)] = low;
            ram[usize::from(address.wrapping_add(1))] = high;
        };
        let mut filtered = [[0i16; BLOCK]; 2];
        if writes && !moves {
            // Each sample reads what the one before wrote, and both sides are read first.
            let mut one = [[0i16; BLOCK]; 2];
            for sample in 0..samples {
                self.echo_samples(1, echo_start, false, filters, ram, &mut one);
                for side in [LEFT, RIGHT] {
                    let value = one[side][0];
                    filtered[side][sample] = value;
                    write(ram, 0, side, echo_mix[side][sample], value);
                }
            }
        } else {
            self.echo_samples(samples, echo_start, moves, filters, ram, &mut filtered);
            if writes {
                for side in [LEFT, RIGHT] {
                    let made = echo_mix[side][..samples].iter().zip(&filtered[side][..samples]);
                    for (entry, (&mix, &filtered)) in made.enumerate() {
                        write(ram, entry, side, mix, filtered);
                    }
                }
            }
        }
        if self.sound {
            if audible {
                let main_l = i32::from(self.registers[MVOLL] as i8);
                let main_r = i32::from(self.registers[MVOLL + 16] as i8);
                let echo_l = i32::from(self.registers[EVOLL] as i8);
                let echo_r = i32::from(self.registers[EVOLL + 16] as i8);
                for sample in 0..samples {
                    let left = clamp16(
                        volume(mix[LEFT][sample].into(), main_l)
                            + volume(filtered[LEFT][sample].into(), echo_l),
                    ) as i16;
                    let right = clamp16(
                        volume(mix[RIGHT][sample].into(), main_r)
                            + volume(filtered[RIGHT][sample].into(), echo_r),
                    ) as i16;
                    out(left, right);
                }
            } else {
                for _ in 0..samples {
                    out(0, 0);
                }
            }
        }

        // Voice 0's left side was mixed in step 31, for the sample after the block.
        let (output, volume_left) = pending;
        let mut first = [0];
        add(&[output], volume_left, &mut first);
        self.mix[LEFT] = if self.sound { first[0] } else { 0 };
        self.echo.mix[LEFT] = if self.echo_enabled & 1 != 0 { first[0] } else { 0 };

        self.echo.protected = !writes;
        let end = if moves { self.echo.offset + samples as u16 * 4 } else { 0 };
        self.echo.address = match moves {
            true => echo_start.wrapping_add(samples as u16 * 4 - 4),
            false => echo_start,
        };
        self.echo.offset = if end >= length { 0 } else { end };
        Ok(samples)
    }

    /// Reads the block's echo samples, and gives what the FIR filter makes of them if
    /// `filters` is set, and otherwise 0. The buffer either moves on with each sample, or
    /// has only one entry.
    fn echo_samples(
        &mut self,
        samples: usize,
        start: u16,
        moves: bool,
        filters: bool,
        ram: &mut [u8; RAM_SIZE],
        filtered: &mut [[i16; BLOCK]; 2],
    ) {
        let newest = usize::from(self.echo.newest);
        // Without the filter, only the last eight are kept.
        let first = if filters { 0 } else { samples.saturating_sub(8) };
        for side in [LEFT, RIGHT] {
            // The seven before the block, with the oldest first, and then the block's.
            let mut inputs = [0i16; BLOCK + 7];
            let history = &mut self.echo.history[side];
            for (index, input) in inputs[..7].iter_mut().enumerate() {
                *input = history[(newest + 2 + index) % 8];
            }
            for sample in first..samples {
                let entry = if moves { sample * 4 } else { 0 };
                let address = start.wrapping_add((entry + side * 2) as u16);
                inputs[7 + sample] = read16(ram, address) as i16 >> 1;
            }
            for sample in samples.saturating_sub(8)..samples {
                history[(newest + 1 + sample) % 8] = inputs[7 + sample];
            }
            if filters {
                let out = &mut filtered[side][..samples];
                out.fill(0);
                for tap in 0..7 {
                    let by = i32::from(self.registers[tap << 4 | FIR] as i8);
                    if by == 0 {
                        continue;
                    }
                    for (sum, &x) in out.iter_mut().zip(&inputs[tap..tap + samples]) {
                        *sum = sum.wrapping_add(((i32::from(x) * by) >> 6) as i16);
                    }
                }
                let by = i32::from(self.registers[7 << 4 | FIR] as i8);
                if by == 0 {
                    for sum in out.iter_mut() {
                        *sum &= !1;
                    }
                } else {
                    for (sum, &x) in out.iter_mut().zip(&inputs[7..7 + samples]) {
                        *sum = sum.saturating_add(((i32::from(x) * by) >> 6) as i16) & !1;
                    }
                }
            }
        }
        self.echo.newest = ((newest + samples) % 8) as u8;
    }
}
