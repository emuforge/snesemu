//! Fetching code, from the ROM, the RAM or the code cache.
//!
//! (fullsnes, "GSU-n Code-Cache".) The cache has 32 lines of 16 bytes, for the 512 bytes from
//! CBR on. A byte's place in it is the lowest 9 bits of its address. While code runs
//! in a line that is not loaded, each byte that is fetched is put into it too. At a jump:
//!
//! - If a line is partly loaded, the rest of it is loaded first. **A guess:** that is also so
//!   when the jump stays in that line or leaves the cached area. Any fetch that does not follow
//!   the last one counts as a jump.
//! - If the target is in a line that is not loaded, the bytes before it in that line are
//!   loaded first.
//!
//! **Guesses:** CACHE, LJMP and STOP leave a line that is partly loaded empty.

use crate::Gsu;
use crate::execute;
use crate::map::{Bus, bus};
use crate::memory::{Log, Memory};

impl Gsu {
    /// Fetches the byte at R15, and lets its time pass.
    #[inline(always)]
    pub(crate) fn fetch<L: Log>(&mut self, memory: &mut Memory<'_, L>) -> u8 {
        let address = self.r[15];
        if address.wrapping_sub(memory.fast_base) < memory.fast_len {
            self.clock += memory.pace.cycle;
            self.cache[address as usize & 0x1ff]
        } else {
            self.fetch_slowly(address, memory)
        }
    }

    /// Whether an address is in a line that is loaded.
    #[inline]
    pub(crate) fn is_cached(&self, address: u16) -> bool {
        address.wrapping_sub(self.cbr) < 0x200 && self.lines & line(address) != 0
    }

    /// Sets `memory.fast_base` and `memory.fast_len` to the contiguous run of loaded cache lines
    /// containing `address`. Caller must ensure `self.filled == 0 && self.is_cached(address)`.
    #[inline]
    pub(crate) fn update_fast_cache<L: Log>(&self, address: u16, memory: &mut Memory<'_, L>) {
        // Damaged loaded states can have unaligned `cbr`/`filling`; fall back to `fetch_slowly`.
        if self.cbr & 0xf != 0 || self.filled != 0 || !self.is_cached(address) {
            return;
        }
        let k = (address.wrapping_sub(self.cbr) >> 4) as u32;
        let rot = self.lines.rotate_right((self.cbr >> 4) as u32 & 0x1f);
        debug_assert!(k < 32 && rot & (1 << k) != 0);
        let up = (rot >> k).trailing_ones();
        let down = (rot << (31 - k)).leading_ones();
        let start = k + 1 - down;
        let count = down - 1 + up;
        memory.fast_base = self.cbr.wrapping_add((start as u16) << 4);
        memory.fast_len = (count as u16) << 4;
    }

    #[inline(never)]
    fn fetch_slowly<L: Log>(&mut self, address: u16, memory: &mut Memory<'_, L>) -> u8 {
        memory.fast_len = 0;
        if self.filled != 0 && address != self.filling.wrapping_add(self.filled.into()) {
            while self.filled != 0 {
                let next = self.filling.wrapping_add(self.filled.into());
                let value = self.read_code(next, memory);
                self.fill(value);
            }
        }
        if address.wrapping_sub(self.cbr) >= 0x200 {
            return self.read_code(address, memory);
        }
        if self.lines & line(address) != 0 {
            self.clock += memory.pace.cycle;
            self.update_fast_cache(address, memory);
            return self.cache[address as usize & 0x1ff];
        }
        if self.filled == 0 {
            self.begin_line(address, memory);
        }
        let value = self.read_code(address, memory);
        self.fill(value);
        if self.filled == 0 {
            self.update_fast_cache(address, memory);
        }
        value
    }

    /// Loads the bytes of a line that are before an address.
    fn begin_line<L: Log>(&mut self, address: u16, memory: &Memory<'_, L>) {
        self.filling = address & 0xfff0;
        for before in self.filling..address {
            let value = self.read_code(before, memory);
            self.fill(value);
        }
    }

    /// Puts the next byte into the line that is being loaded.
    fn fill(&mut self, value: u8) {
        self.cache[self.filling as usize & 0x1f0 | self.filled as usize & 0xf] = value;
        self.filled += 1;
        if self.filled == 16 {
            self.filled = 0;
            self.lines |= line(self.filling);
        }
    }

    /// Reads a byte of code from the ROM or the RAM, after the buffer that uses it.
    fn read_code<L: Log>(&mut self, address: u16, memory: &Memory<'_, L>) -> u8 {
        let address = u32::from(self.pbr) << 16 | u32::from(address);
        match bus(address) {
            Bus::Rom(_) => self.wait_for_rom(),
            Bus::Ram(_) => self.wait_for_ram(),
            Bus::Nothing => {}
        }
        self.clock += memory.pace.access;
        memory.read(address)
    }

    /// CACHE: the cached area starts at the line that R15 is in. If it did already,
    /// nothing changes. The byte at R15 was fetched before, so it is put into the line
    /// without any time.
    pub(crate) fn move_cache<L: Log>(&mut self, memory: &mut Memory<'_, L>) {
        let address = self.r[15];
        if self.cbr != address & 0xfff0 {
            memory.fast_len = 0;
            self.empty_cache(address);
            self.begin_line(address, memory);
            self.fill(self.pipe);
        }
    }

    /// Empties the cache. Its area starts at the line that an address is in.
    pub(crate) fn empty_cache(&mut self, address: u16) {
        self.cbr = address & 0xfff0;
        self.lines = 0;
        self.filled = 0;
    }

    /// Whether the next instruction needs a bus that SCMR does not give the GSU. Then the GSU
    /// waits (fullsnes, "GSU-n Bitmap I/O Ports", SCMR).
    ///
    /// **A simplification:** an instruction only starts when it has all that it needs, so it never
    /// waits halfway. When a bus is taken during an instruction, that instruction still
    /// ends.
    pub(crate) fn blocked(&self) -> bool {
        let opcode = self.pipe;
        let code = match bus(u32::from(self.pbr) << 16) {
            Bus::Rom(_) => self.ron(),
            Bus::Ram(_) => self.ran(),
            Bus::Nothing => true,
        };
        if !code {
            let address = self.r[15];
            let follows = address == self.filling.wrapping_add(self.filled.into());
            if self.filled != 0 && !follows {
                return true;
            }
            if (0..=execute::operands(opcode))
                .any(|next| !self.is_cached(address.wrapping_add(next.into())))
            {
                return true;
            }
            if opcode == execute::CACHE && self.cbr != address & 0xfff0 && address & 0xf != 0 {
                return true;
            }
        }
        !self.ran() && self.uses_ram() || !self.ron() && self.rom_waiting && self.uses_rom_buffer()
    }
}

/// The bit in `lines` of the line that an address is in.
#[inline]
fn line(address: u16) -> u32 {
    1 << (address >> 4 & 0x1f)
}
