//! Which RAM the chip could use soon, so that it can get behind the SPC700.

use crate::brr;
use crate::dsp::*;

/// A set of the 256 pages of 256 bytes in RAM.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pages(
    /// One bit for each page. Page 0 is the lowest bit of the first one.
    pub [u64; 4],
);

impl Pages {
    /// Every page.
    pub const ALL: Self = Self([u64::MAX; 4]);
    /// No page.
    pub const NONE: Self = Self([0; 4]);

    /// If the page of this address is in the set.
    #[inline]
    pub const fn contains(&self, address: u16) -> bool {
        self.0[(address >> 14) as usize] >> (address >> 8 & 63) & 1 != 0
    }

    /// If a page is in both sets.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.0.iter().zip(other.0).any(|(own, other)| own & other != 0)
    }

    /// Adds the pages of `bytes` bytes, which can wrap at the end of RAM. `bytes` is not 0.
    fn add(&mut self, address: u16, bytes: usize) {
        let first = usize::from(address >> 8);
        let last = (usize::from(address) + bytes - 1) >> 8;
        for page in first..=last.min(first + 255) {
            self.0[page >> 6 & 3] |= 1 << (page & 63);
        }
    }
}

/// Which RAM the chip could use ([`Dsp::access`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// What the chip could read: a write here has to come after the chip caught up.
    pub reads: Pages,
    /// What the echo could write: a read or a write here has to come after the chip
    /// caught up.
    pub writes: Pages,
}

/// What the walk through the blocks of a voice needs.
struct Walk<'a> {
    ram: &'a [u8; RAM_SIZE],
    /// The address of the loop address, unless it is not certain which one will be used.
    loop_entry: Option<u16>,
    pages: Pages,
}

impl Walk<'_> {
    fn word(&self, address: u16) -> u16 {
        let byte = |address: u16| self.ram[usize::from(address)];
        u16::from_le_bytes([byte(address), byte(address.wrapping_add(1))])
    }

    /// Adds what is read for that many groups. When the voice is not idle (`heard`), that is also the
    /// header of the block after them. Gives false when it cannot be known.
    fn follow(
        &mut self,
        mut block: u16,
        offset: u8,
        mut loops: bool,
        mut groups: usize,
        heard: bool,
    ) -> bool {
        let mut left = usize::from(9 - offset) / 2;
        loop {
            if loops {
                let Some(entry) = self.loop_entry else { return false };
                self.pages.add(entry, 2);
                block = self.word(entry);
            }
            if groups == 0 {
                if heard {
                    self.pages.add(block, 1);
                }
                return true;
            }
            self.pages.add(block, 9);
            if groups < left {
                return true;
            }
            groups -= left;
            left = 4;
            loops = self.ram[usize::from(block)] & brr::END != 0;
            if !loops {
                block = block.wrapping_add(9);
            }
        }
    }
}

impl Dsp {
    /// Says which RAM the chip could use in the next `samples` samples (of 32 steps each, from
    /// the next step on). **It can be too much, and is never too little.** It is meant for
    /// some tens of samples, and takes longer for more.
    ///
    /// **It is true until one of these happens,** and then has to be found again:
    ///
    /// - The chip did that many samples.
    /// - A register was written, or the chip was reset.
    /// - Anything but the chip wrote to a page in [`Access::reads`].
    ///
    /// It follows the blocks that each voice would decode with its highest possible pitch,
    /// and their loops. A silent voice that will not decode anything reads nothing. All pages are in
    /// `reads` when the next block is not certain:
    ///
    /// - The voice would use a VxSRCN or DIR that was written and is not loaded yet.
    /// - The end bit of a block has changed since it was loaded for the group that is
    ///   decoded next.
    /// - The echo could write to a page that a voice reads.
    ///
    /// The echo's reads are always there, also when it cannot be heard, as its filter keeps
    /// them.
    pub fn access(&self, ram: &[u8; RAM_SIZE], samples: u32) -> Access {
        let samples = samples as usize;
        if samples == 0 {
            return Access::default();
        }
        let mut reads = Pages::NONE;
        for index in 0..8 {
            if !self.voice_access(index, ram, samples, &mut reads) {
                reads = Pages::ALL;
                break;
            }
        }
        let echo = self.echo_access(samples);
        let writes = if self.flags & FLG_NO_ECHO_WRITE == 0 || !self.echo.protected {
            echo
        } else {
            Pages::NONE
        };
        if reads.overlaps(&writes) {
            reads = Pages::ALL;
        }
        for (reads, echo) in reads.0.iter_mut().zip(echo.0) {
            *reads |= echo;
        }
        Access { reads, writes }
    }

    /// Adds what a voice could read. Gives false when that is not certain.
    fn voice_access(
        &self,
        index: usize,
        ram: &[u8; RAM_SIZE],
        samples: usize,
        pages: &mut Pages,
    ) -> bool {
        let voice = &self.voices[index];
        let own = &self.registers[index << 4..][..16];
        let keyed_on = (self.key_on | self.used_key_on) >> index & 1 != 0;

        // The highest pitch, with what was loaded and what will be.
        let high = own[PITCHH] & 0x3F;
        let mut pitch = u16::from_be_bytes([high, own[PITCHL].max(voice.pitch_low)]);
        if index > 0 && (self.pitch_modulation | self.registers[PMON]) >> index & 1 != 0 {
            pitch *= 2;
        }
        let pitch = usize::from(pitch.max(voice.pitch));
        // Each sample decodes at most one group. Each needs $4000, apart from the three
        // after a key on. The next one after these samples can already be read.
        let groups = |position: usize| ((position + samples * pitch) / 0x4000).min(samples + 1);
        let extra = if voice.start == PLAYING { 0 } else { 3 };
        let current = (groups(voice.position.into()) + extra).min(samples + 1);

        let entry = |loops| directory_entry(self.directory, voice.source, loops);
        let certain = self.directory == self.registers[DIR] && voice.source == own[SRCN];
        let mut walk = Walk { ram, loop_entry: certain.then(|| entry(true)), pages: *pages };
        // Between S3b and S4, the header was loaded, and the one in RAM can be another.
        let loaded =
            if index == 0 { self.step > 25 } else { usize::from(self.step) == index * 3 - 1 };
        let changed = (voice.header ^ ram[usize::from(voice.block)]) & brr::END != 0;
        if loaded && voice.decodes() && changed {
            return false;
        }
        let heard = !voice.is_idle();
        if !walk.follow(voice.block, voice.offset, voice.loops, current, heard) {
            return false;
        }
        if keyed_on || voice.start == KEYED_ON {
            if !certain {
                return false;
            }
            walk.pages.add(entry(false), 2);
            let groups = (groups(0) + 3).min(samples + 1);
            if !walk.follow(walk.word(entry(false)), 1, false, groups, true) {
                return false;
            }
        }
        *pages = walk.pages;
        true
    }

    /// The pages that the echo could read.
    fn echo_access(&self, samples: usize) -> Pages {
        let mut pages = Pages::NONE;
        // What was read in step 22 and 23 is written in steps 29 and 30.
        if self.step > 22 && self.step < 31 {
            pages.add(self.echo.address, 4);
        }
        let (offset, length) = (usize::from(self.echo.offset), usize::from(self.echo.length));
        let next_length = usize::from(self.registers[EDL] & 15) << 11;
        let bytes = (samples + 1) * 4;
        let longest = length.max(next_length).max(4);
        for page in [self.echo.page, self.registers[ESA]] {
            let start = u16::from_be_bytes([page, 0]);
            pages.add(start.wrapping_add(self.echo.offset), bytes.min(longest - offset));
            if offset + bytes >= length {
                pages.add(start, bytes.min(longest));
            }
        }
        pages
    }
}
