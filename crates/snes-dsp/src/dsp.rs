//! The chip: its registers, voices and echo, and what each of the 32 steps does.

use crate::brr;
use crate::clamp16;
use crate::envelope::{self, Envelope, Stage};
use crate::gauss;

/// The size of the RAM that the DSP shares with the SPC700.
pub const RAM_SIZE: usize = 0x10000;
/// The steps in a sample, which are also the SPC700 cycles in it.
pub const STEPS: u8 = 32;

/// How the exact steps use RAM, so that a test can record it.
pub(crate) trait Memory {
    fn get(&mut self, address: u16) -> u8;
    fn set(&mut self, address: u16, value: u8);
}

impl Memory for [u8; RAM_SIZE] {
    #[inline(always)]
    fn get(&mut self, address: u16) -> u8 {
        self[usize::from(address)]
    }
    #[inline(always)]
    fn set(&mut self, address: u16, value: u8) {
        self[usize::from(address)] = value;
    }
}

// Registers of a voice: the low four bits.
pub(crate) const VOLL: usize = 0;
pub(crate) const VOLR: usize = 1;
pub(crate) const PITCHL: usize = 2;
pub(crate) const PITCHH: usize = 3;
pub(crate) const SRCN: usize = 4;
pub(crate) const ADSR1: usize = 5;
pub(crate) const ADSR2: usize = 6;
pub(crate) const GAIN: usize = 7;
pub(crate) const ENVX: usize = 8;
pub(crate) const OUTX: usize = 9;

// The others.
pub(crate) const MVOLL: usize = 0x0C;
pub(crate) const EVOLL: usize = 0x2C;
pub(crate) const KON: usize = 0x4C;
pub(crate) const KOFF: usize = 0x5C;
pub(crate) const FLG: usize = 0x6C;
pub(crate) const ENDX: usize = 0x7C;
pub(crate) const EFB: usize = 0x0D;
pub(crate) const PMON: usize = 0x2D;
pub(crate) const NON: usize = 0x3D;
pub(crate) const EON: usize = 0x4D;
pub(crate) const DIR: usize = 0x5D;
pub(crate) const ESA: usize = 0x6D;
pub(crate) const EDL: usize = 0x7D;
pub(crate) const FIR: usize = 0x0F;

pub(crate) const FLG_RESET: u8 = 0x80;
pub(crate) const FLG_MUTE: u8 = 0x40;
pub(crate) const FLG_NO_ECHO_WRITE: u8 = 0x20;

pub(crate) const LEFT: usize = 0;
pub(crate) const RIGHT: usize = 1;

/// Where a voice is after a key on. anomie's document numbers the samples from 0, the one in
/// which the voice is keyed on.
pub(crate) type Start = u8;
pub(crate) const PLAYING: Start = 0;
/// Sample 0: what was played before ends.
pub(crate) const KEYED_ON: Start = 1;
/// Sample 1: the start address is loaded, and nothing is decoded.
pub(crate) const LOADS_ADDRESS: Start = 2;
/// Samples 2 to 4: a group is decoded in each.
pub(crate) const FIRST_GROUP: Start = 3;
pub(crate) const LAST_GROUP: Start = 5;
/// Sample 5: the envelope runs, and the position stays. Sample 6 is the first that is heard.
pub(crate) const ENVELOPE_RUNS: Start = 6;

/// One of the eight voices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Voice {
    /// Three groups of four decoded samples, each with 15 bits.
    pub(crate) ring: [i16; 12],
    /// Where the next group goes (0, 4 or 8), which is where the oldest is.
    pub(crate) next_group: u8,
    /// How far the voice is from the oldest sample, in 1/4096 of a sample: below $8000.
    pub(crate) position: u16,
    /// The address of the current block.
    pub(crate) block: u16,
    /// Where the next two bytes are in the block: 1, 3, 5 or 7.
    pub(crate) offset: u8,
    /// S2 loads the loop address next.
    pub(crate) loops: bool,
    /// The last block's end was reached in this sample, for ENDX.
    pub(crate) ended: bool,
    pub(crate) start: Start,
    pub(crate) envelope: Envelope,

    // What was loaded in one step for a later one.
    pub(crate) source: u8,
    pub(crate) adsr1: u8,
    pub(crate) pitch_low: u8,
    pub(crate) pitch: u16,
    pub(crate) header: u8,
    pub(crate) first_byte: u8,

    /// The sample after the envelope: 15 bits.
    pub(crate) output: i16,
    /// What VxOUTX and VxENVX will hold when they can be read. A write to the register
    /// changes this too.
    pub(crate) next_outx: u8,
    pub(crate) next_envx: u8,
}

impl Voice {
    const fn new() -> Self {
        Self {
            ring: [0; 12],
            next_group: 0,
            position: 0,
            block: 0,
            offset: 1,
            loops: false,
            ended: false,
            start: PLAYING,
            envelope: Envelope::new(),
            source: 0,
            adsr1: 0,
            pitch_low: 0,
            pitch: 0,
            header: 0,
            first_byte: 0,
            output: 0,
            next_outx: 0,
            next_envx: 0,
        }
    }

    /// The sample at the current position, from the four around it.
    #[inline]
    fn interpolated(&self, mode: gauss::Interpolation) -> i32 {
        let first = usize::from(self.next_group) + usize::from(self.position >> 12);
        let sample = |n| {
            // At most 8 + 7 + 3, so that it wraps once.
            let index = first + n;
            self.ring[if index < 12 { index } else { index - 12 }]
        };
        let fraction = usize::from(self.position >> 4 & 0xFF);
        gauss::interpolate_with(mode, [sample(0), sample(1), sample(2), sample(3)], fraction)
    }

    /// If it stays silent until it is keyed on.
    #[inline]
    pub(crate) fn is_idle(&self) -> bool {
        self.envelope.level == 0 && self.envelope.stage == Stage::Release && self.start == PLAYING
    }

    /// If S4 decodes a group, as it is known in S3b. (A key on in between can only prevent it.)
    #[inline]
    pub(crate) fn decodes(&self) -> bool {
        self.position >= 0x4000 || (FIRST_GROUP..=LAST_GROUP).contains(&self.start)
    }

    /// Decodes the next group, and goes to the next block after its last one.
    #[inline]
    pub(crate) fn decode(&mut self, ram: &mut impl Memory) {
        let second = ram.get(self.block.wrapping_add(u16::from(self.offset) + 1));
        let at = usize::from(self.next_group);
        brr::decode(self.header, [self.first_byte, second], &mut self.ring, at);
        self.next_group = if at == 8 { 0 } else { self.next_group + 4 };
        self.offset += 2;
        if self.offset > 7 {
            self.offset = 1;
            if self.header & brr::END != 0 {
                self.loops = true;
                self.ended = true;
            } else {
                self.block = self.block.wrapping_add(9);
            }
        }
    }
}

/// The echo buffer's position and the FIR filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Echo {
    /// The last eight samples read for each side, with 15 bits.
    pub(crate) history: [[i16; 8]; 2],
    /// Where the newest ones are.
    pub(crate) newest: u8,
    /// The filter's sum for each side, and from step 25 its result: 16 bits.
    pub(crate) filtered: [i16; 2],
    /// Where this sample is in RAM.
    pub(crate) address: u16,
    /// Bytes from the start of the buffer.
    pub(crate) offset: u16,
    /// The buffer's length in bytes, or 0 for one sample.
    pub(crate) length: u16,
    /// ESA, as it was loaded.
    pub(crate) page: u8,
    /// FLG's echo bit, as it was loaded for the next write.
    pub(crate) protected: bool,
    /// The sum of the voices that EON selects, with 16 bits.
    pub(crate) mix: [i16; 2],
    /// What is written to the buffer.
    pub(crate) output: [i16; 2],
}

/// The S-DSP. It is plain data, so a copy that is taken between any two steps goes on
/// as the original does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dsp {
    /// What reads give. What the chip uses differs for KON, FLG, ENDX, VxENVX and VxOUTX.
    pub(crate) registers: [u8; 0x80],
    /// The step that comes next.
    pub(crate) step: u8,
    pub(crate) voices: [Voice; 8],
    pub(crate) echo: Echo,
    /// The sum of all voices, with 16 bits.
    pub(crate) mix: [i16; 2],
    /// The left sample that goes out, until the right one is there.
    pub(crate) left: i16,
    pub(crate) counter: u16,
    /// 15 bits.
    pub(crate) noise: u16,
    /// FLG, as the chip uses it.
    pub(crate) flags: u8,
    /// Voices that KON was written for, and that were not cleared yet.
    pub(crate) key_on: u8,
    /// If this pass over the voices uses `used_key_on` and `used_key_off`. A pass
    /// starts in step 30.
    pub(crate) key_pass: bool,
    pub(crate) used_key_on: u8,
    pub(crate) used_key_off: u8,
    /// What ENDX will hold when it can be read. A write to it changes this too.
    pub(crate) next_endx: u8,

    // Registers, as they were loaded.
    pub(crate) pitch_modulation: u8,
    pub(crate) noise_enabled: u8,
    pub(crate) echo_enabled: u8,
    pub(crate) directory: u8,

    /// A setting, and no part of the chip.
    pub(crate) sound: bool,
    /// Optional BRR sample interpolation override (not saved).
    pub(crate) interpolation: gauss::Interpolation,
}

impl Default for Dsp {
    fn default() -> Self {
        Self::new()
    }
}

impl Dsp {
    /// A chip that was just turned on. The registers read as 0, which is a guess.
    pub const fn new() -> Self {
        Self {
            registers: [0; 0x80],
            step: 0,
            voices: [const { Voice::new() }; 8],
            echo: Echo {
                history: [[0; 8]; 2],
                newest: 0,
                filtered: [0; 2],
                address: 0,
                offset: 0,
                length: 0,
                page: 0,
                protected: true,
                mix: [0; 2],
                output: [0; 2],
            },
            mix: [0; 2],
            left: 0,
            counter: 0,
            noise: 0x4000,
            flags: FLG_RESET | FLG_MUTE | FLG_NO_ECHO_WRITE,
            key_on: 0,
            // So that the second sample is the first to load KON and KOFF.
            key_pass: true,
            used_key_on: 0,
            used_key_off: 0,
            next_endx: 0,
            pitch_modulation: 0,
            noise_enabled: 0,
            echo_enabled: 0,
            directory: 0,
            sound: true,
            interpolation: gauss::Interpolation::Gaussian,
        }
    }

    /// Sets the voice sample interpolation mode (defaults to hardware [`gauss::Interpolation::Gaussian`]).
    pub fn set_interpolation(&mut self, mode: gauss::Interpolation) {
        self.interpolation = mode;
    }

    /// Turns the sound on or off. It is on at first, and a reset keeps it.
    ///
    /// Without sound, the voices are not mixed, and no samples come out. **All that a program
    /// can see is the same:** every register, the echo in RAM, and when they change. When it is
    /// turned on again within a sample, that sample has only the voices that were
    /// mixed after that.
    pub fn set_sound(&mut self, sound: bool) {
        self.sound = sound;
        if !sound {
            self.mix = [0; 2];
            self.left = 0;
        }
    }

    /// Resets the chip. The registers keep what they hold, except for ENDX, VxENVX and
    /// VxOUTX, which are 0. FLG works as if it was $E0, and reads as before.
    pub fn reset(&mut self) {
        let mut registers = self.registers;
        registers[ENDX] = 0;
        for voice in registers.as_chunks_mut::<16>().0 {
            (voice[ENVX], voice[OUTX]) = (0, 0);
        }
        *self =
            Self { registers, sound: self.sound, interpolation: self.interpolation, ..Self::new() };
    }

    /// The step that [`Dsp::step`] does next, from 0 to 31.
    pub fn next_step(&self) -> u8 {
        self.step
    }

    /// Reads a register. Those at $80 and above are the same as $80 below.
    pub fn read(&self, register: u8) -> u8 {
        self.registers[usize::from(register & 0x7F)]
    }

    /// If the chip changes this register by itself: ENDX, VxENVX or VxOUTX. The others stay as they
    /// were written, so the chip can be behind when they are read.
    pub const fn is_status(register: u8) -> bool {
        let register = register as usize & 0x7F;
        register == ENDX || matches!(register & 15, ENVX | OUTX)
    }

    /// If this write could do anything, also when the chip is behind. Many programs write the same
    /// values again and again. That does something for KON, which keys on again, and for the registers that the
    /// chip changes.
    pub fn write_matters(&self, register: u8, value: u8) -> bool {
        match self.registers.get(usize::from(register)) {
            None => false,
            Some(_) if usize::from(register) == KON || Self::is_status(register) => true,
            // FLG does not work as it is read until it is written.
            Some(_) if usize::from(register) == FLG && self.flags != value => true,
            Some(&old) => old != value,
        }
    }

    /// Writes a register. A write to one at $80 or above does nothing.
    ///
    /// A write to ENDX clears all of it, whatever the value is. Writes to ENDX, VxENVX and
    /// VxOUTX stay until the chip sets them again. One that comes after the chip prepared a
    /// new value, but before it can be read, replaces it.
    pub fn write(&mut self, register: u8, value: u8) {
        let index = usize::from(register);
        if index >= self.registers.len() {
            return;
        }
        self.registers[index] = value;
        match index {
            KON => self.key_on = value,
            FLG => self.flags = value,
            ENDX => {
                self.registers[ENDX] = 0;
                self.next_endx = 0;
            }
            _ if index & 15 == ENVX => self.voices[index >> 4].next_envx = value,
            _ if index & 15 == OUTX => self.voices[index >> 4].next_outx = value,
            _ => {}
        }
    }

    /// Does the next step. Step 27 finishes a sample, and gives its left and right
    /// side.
    ///
    /// Without sound ([`Dsp::set_sound`]), it always gives `None`.
    #[inline]
    pub fn step(&mut self, ram: &mut [u8; RAM_SIZE]) -> Option<(i16, i16)> {
        self.exact_step(ram)
    }

    #[inline]
    pub(crate) fn exact_step(&mut self, ram: &mut impl Memory) -> Option<(i16, i16)> {
        let step = self.step;
        self.step = (step + 1) % STEPS;
        match step {
            0 => {
                self.voice_5(0);
                self.voice_2(1, ram);
            }
            1 => {
                self.voice_6(0);
                self.voice_3(1, ram);
            }
            2 | 5 | 8 | 11 | 14 => {
                let voice = usize::from(step) / 3;
                self.voice_7(voice);
                self.voice_4(voice + 1, ram);
                self.voice_1(voice + 3);
            }
            3 | 6 | 9 | 12 | 15 | 18 => {
                let voice = usize::from(step) / 3 - 1;
                self.voice_8(voice);
                self.voice_5(voice + 1);
                self.voice_2(voice + 2, ram);
            }
            4 | 7 | 10 | 13 | 16 | 19 => {
                let voice = usize::from(step) / 3 - 1;
                self.voice_9(voice);
                self.voice_6(voice + 1);
                self.voice_3(voice + 2, ram);
            }
            17 => {
                self.voice_1(0);
                self.voice_7(5);
                self.voice_4(6, ram);
            }
            20 => {
                self.voice_1(1);
                self.voice_7(6);
                self.voice_4(7, ram);
            }
            21 => {
                self.voice_2(0, ram);
                self.voice_8(6);
                self.voice_5(7);
            }
            22 => {
                self.voice_3a(0);
                self.voice_9(6);
                self.voice_6(7);
                self.echo.address = u16::from_be_bytes([self.echo.page, 0]);
                self.echo.address = self.echo.address.wrapping_add(self.echo.offset);
                self.echo.newest = (self.echo.newest + 1) % 8;
                self.echo_read(LEFT, ram);
                self.echo.filtered = [0; 2];
                self.fir(0);
            }
            23 => {
                self.voice_7(7);
                self.echo_read(RIGHT, ram);
                self.fir(1);
                self.fir(2);
            }
            24 => {
                self.voice_8(7);
                self.fir(3);
                self.fir(4);
                self.fir(5);
            }
            25 => {
                self.voice_3b(0, ram);
                self.voice_9(7);
                self.fir(6);
                self.fir_last();
            }
            26 => {
                self.left = self.output(LEFT);
                let feedback = i32::from(self.registers[EFB] as i8);
                for side in [LEFT, RIGHT] {
                    let echo = volume(i32::from(self.echo.filtered[side]), feedback);
                    let mix = clamp16(i32::from(self.echo.mix[side]) + echo);
                    self.echo.output[side] = (mix & !1) as i16;
                    self.echo.mix[side] = 0;
                }
            }
            27 => {
                let right = self.output(RIGHT);
                self.pitch_modulation = self.registers[PMON];
                let left = std::mem::take(&mut self.left);
                self.echo.filtered = [0; 2];
                return self.sound.then_some((left, right));
            }
            28 => {
                self.noise_enabled = self.registers[NON];
                self.echo_enabled = self.registers[EON];
                self.directory = self.registers[DIR];
                self.echo.protected = self.flags & FLG_NO_ECHO_WRITE != 0;
            }
            29 => {
                self.counter = envelope::next_counter(self.counter);
                self.echo_write(LEFT, ram);
                if self.echo.offset == 0 {
                    self.echo.length = u16::from(self.registers[EDL] & 15) << 11;
                }
                self.echo.page = self.registers[ESA];
                self.echo.protected = self.flags & FLG_NO_ECHO_WRITE != 0;
                if !self.key_pass {
                    // The next step loads KON again, 64 cycles after the last time.
                    self.key_on &= !self.used_key_on;
                }
            }
            30 => {
                self.key_pass = !self.key_pass;
                if self.key_pass {
                    self.used_key_on = self.key_on;
                    self.used_key_off = self.registers[KOFF];
                }
                self.voice_3c(0);
                self.echo_write(RIGHT, ram);
                self.echo.output = [0; 2];
                self.echo.offset += 4;
                if self.echo.offset >= self.echo.length {
                    self.echo.offset = 0;
                }
                if envelope::fires(self.counter, self.flags & 31) {
                    let bit = (self.noise ^ self.noise >> 1) & 1;
                    self.noise = self.noise >> 1 | bit << 14;
                }
            }
            _ => {
                self.voice_4(0, ram);
                self.voice_1(2);
            }
        }
        None
    }

    fn register(&self, voice: usize, register: usize) -> u8 {
        self.registers[voice << 4 | register]
    }

    #[inline]
    fn voice_1(&mut self, voice: usize) {
        self.voices[voice].source = self.register(voice, SRCN);
    }

    #[inline]
    fn voice_2(&mut self, voice: usize, ram: &mut impl Memory) {
        let pitch_low = self.register(voice, PITCHL);
        let adsr1 = self.register(voice, ADSR1);
        let directory = self.directory;
        let voice = &mut self.voices[voice];
        voice.pitch_low = pitch_low;
        voice.adsr1 = adsr1;
        // The sample after the one in which the voice was keyed on, and so on.
        voice.start = match voice.start {
            PLAYING | ENVELOPE_RUNS => PLAYING,
            start => start + 1,
        };
        let loads_start = voice.start == LOADS_ADDRESS;
        if loads_start || voice.loops {
            let entry = directory_entry(directory, voice.source, !loads_start);
            voice.block = read16(ram, entry);
            voice.offset = 1;
            voice.loops = false;
        }
    }

    #[inline]
    fn voice_3(&mut self, voice: usize, ram: &mut impl Memory) {
        self.voice_3a(voice);
        self.voice_3b(voice, ram);
        self.voice_3c(voice);
    }

    #[inline]
    fn voice_3a(&mut self, voice: usize) {
        let high = self.register(voice, PITCHH) & 0x3F;
        let mut pitch = u16::from_be_bytes([high, self.voices[voice].pitch_low]);
        if voice > 0 && self.pitch_modulation >> voice & 1 != 0 {
            pitch = crate::modulated(pitch, self.voices[voice - 1].output);
        }
        self.voices[voice].pitch = pitch;
    }

    #[inline]
    fn voice_3b(&mut self, voice: usize, ram: &mut impl Memory) {
        let voice = &mut self.voices[voice];
        // The chip can read both always. Where nothing would use them, they are not read
        // here, so that RAM that cannot matter can change. The end bits do nothing to an idle voice.
        let decodes = voice.decodes();
        if decodes || !voice.is_idle() {
            voice.header = ram.get(voice.block);
        }
        if decodes {
            voice.first_byte = ram.get(voice.block.wrapping_add(voice.offset.into()));
        }
    }

    #[inline]
    fn voice_3c(&mut self, index: usize) {
        let bit = 1 << index;
        let mode = self.interpolation;
        let voice = &mut self.voices[index];
        // Without an envelope, the sample is 0 whatever is played.
        voice.output = if voice.envelope.level == 0 {
            0
        } else {
            let sample = if self.noise_enabled & bit != 0 {
                i32::from((self.noise << 1) as i16 >> 1)
            } else {
                voice.interpolated(mode)
            };
            ((sample * i32::from(voice.envelope.level)) >> 11) as i16
        };

        let ends = voice.header & (brr::END | brr::LOOP) == brr::END;
        if self.flags & FLG_RESET != 0 || (ends && voice.start != LOADS_ADDRESS) {
            voice.envelope.stop();
        }
        if self.key_pass {
            if self.used_key_off & bit != 0 {
                voice.envelope.stage = Stage::Release;
            }
            if self.used_key_on & bit != 0 {
                voice.envelope.key_on();
                voice.start = KEYED_ON;
            }
        }
        if matches!(voice.start, PLAYING | ENVELOPE_RUNS) {
            let second = if voice.adsr1 & 0x80 != 0 { ADSR2 } else { GAIN };
            let second = self.registers[index << 4 | second];
            voice.envelope.update(voice.adsr1, second, self.counter);
        }
    }

    #[inline]
    fn voice_4(&mut self, index: usize, ram: &mut impl Memory) {
        self.mix_voice(index, LEFT);
        let voice = &mut self.voices[index];
        voice.ended = false;
        match voice.start {
            PLAYING | KEYED_ON => {
                if voice.position >= 0x4000 {
                    voice.position -= 0x4000;
                    voice.decode(ram);
                }
                if voice.start == PLAYING {
                    voice.position = (voice.position + voice.pitch).min(0x7FFF);
                } else {
                    voice.position = 0;
                    voice.next_group = 0;
                }
            }
            FIRST_GROUP..=LAST_GROUP => voice.decode(ram),
            _ => {}
        }
        // Nothing uses these any more. Without this, they would depend on what was read.
        (voice.header, voice.first_byte) = (0, 0);
    }

    #[inline]
    fn voice_5(&mut self, index: usize) {
        self.mix_voice(index, RIGHT);
        let voice = &self.voices[index];
        let bit = 1 << index;
        self.next_endx = self.registers[ENDX];
        if voice.start == KEYED_ON {
            self.next_endx &= !bit;
        } else if voice.ended {
            self.next_endx |= bit;
        }
    }

    #[inline]
    fn voice_6(&mut self, voice: usize) {
        let voice = &mut self.voices[voice];
        voice.next_outx = (voice.output >> 7) as u8;
    }

    #[inline]
    fn voice_7(&mut self, voice: usize) {
        self.registers[ENDX] = self.next_endx;
        let voice = &mut self.voices[voice];
        voice.next_envx = (voice.envelope.level >> 4) as u8;
    }

    #[inline]
    fn voice_8(&mut self, voice: usize) {
        self.registers[voice << 4 | OUTX] = self.voices[voice].next_outx;
    }

    #[inline]
    fn voice_9(&mut self, voice: usize) {
        self.registers[voice << 4 | ENVX] = self.voices[voice].next_envx;
    }

    /// Adds a voice to one side of the main mix (with sound), and of the echo's if EON
    /// selects it.
    #[inline]
    fn mix_voice(&mut self, voice: usize, side: usize) {
        let by = i32::from(self.register(voice, [VOLL, VOLR][side]) as i8);
        // fullsnes, "Output Mixer": the product of the 15-bit sample has 16 bits.
        let sample = (i32::from(self.voices[voice].output) * by) >> 6;
        if self.sound {
            self.mix[side] = clamp16(i32::from(self.mix[side]) + sample) as i16;
        }
        if self.echo_enabled >> voice & 1 != 0 {
            self.echo.mix[side] = clamp16(i32::from(self.echo.mix[side]) + sample) as i16;
        }
    }

    /// Makes one side of the sample that goes out.
    #[inline]
    fn output(&mut self, side: usize) -> i16 {
        if !self.sound {
            return 0;
        }
        let main = i32::from(self.registers[MVOLL + side * 16] as i8);
        let echo = i32::from(self.registers[EVOLL + side * 16] as i8);
        let sample = volume(i32::from(self.mix[side]), main)
            + volume(i32::from(self.echo.filtered[side]), echo);
        self.mix[side] = 0;
        if self.flags & FLG_MUTE != 0 { 0 } else { clamp16(sample) as i16 }
    }

    /// Where one side of this echo sample is.
    fn echo_address(&self, side: usize) -> u16 {
        self.echo.address.wrapping_add(side as u16 * 2)
    }

    #[inline]
    fn echo_read(&mut self, side: usize, ram: &mut impl Memory) {
        let sample = read16(ram, self.echo_address(side)) as i16 >> 1;
        self.echo.history[side][usize::from(self.echo.newest)] = sample;
    }

    #[inline]
    fn echo_write(&mut self, side: usize, ram: &mut impl Memory) {
        if !self.echo.protected {
            let address = self.echo_address(side);
            let [low, high] = self.echo.output[side].to_le_bytes();
            ram.set(address, low);
            ram.set(address.wrapping_add(1), high);
        }
    }

    /// One side's product for a coefficient, with 16 bits. FIR0 is for the oldest sample,
    /// and FIR7 for the newest.
    #[inline]
    fn fir_product(&self, side: usize, tap: usize) -> i16 {
        let sample = self.echo.history[side][(usize::from(self.echo.newest) + 1 + tap) % 8];
        let by = self.registers[tap << 4 | FIR] as i8;
        ((i32::from(sample) * i32::from(by)) >> 6) as i16
    }

    /// Adds the product of one of FIR0 to FIR6 for both sides. The sums wrap.
    #[inline]
    fn fir(&mut self, tap: usize) {
        for side in [LEFT, RIGHT] {
            let product = self.fir_product(side, tap);
            self.echo.filtered[side] = self.echo.filtered[side].wrapping_add(product);
        }
    }

    /// Adds the product of FIR7, which is clamped, and drops the lowest bit.
    #[inline]
    fn fir_last(&mut self) {
        for side in [LEFT, RIGHT] {
            let sum = self.echo.filtered[side].saturating_add(self.fir_product(side, 7));
            self.echo.filtered[side] = sum & !1;
        }
    }
}

/// Multiplies a 16-bit sample by a volume. Only -32,768 by -128 does not fit in 16 bits, and
/// wraps.
#[inline]
pub(crate) fn volume(sample: i32, by: i32) -> i32 {
    i32::from(((sample * by) >> 7) as i16)
}

/// Where a source's start address is, or its loop address.
#[inline]
pub(crate) fn directory_entry(directory: u8, source: u8, loops: bool) -> u16 {
    u16::from_be_bytes([directory, 0]).wrapping_add(u16::from(source) << 2).wrapping_add(if loops {
        2
    } else {
        0
    })
}

/// Reads two bytes, with the low one first. The second one can be at the start of RAM.
#[inline]
pub(crate) fn read16(ram: &mut impl Memory, address: u16) -> u16 {
    u16::from_le_bytes([ram.get(address), ram.get(address.wrapping_add(1))])
}
