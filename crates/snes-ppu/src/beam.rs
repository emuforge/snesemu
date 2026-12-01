//! Where the beam is, and how long lines and frames are.

/// Pixels in a line of the picture, in low resolution.
pub const WIDTH: usize = 256;

/// The dot at which the first pixel of a line comes out. fullsnes, "SNES Timing H/V
/// Events" has the picture at H=22 to 277, and SNESdev Wiki, "Timing" has it from clock
/// 88 to 1112, which is the same.
pub const FIRST_PIXEL_DOT: u16 = 22;

/// The kind of console, which sets how many lines there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// 60 Hz, with 262 lines.
    Ntsc,
    /// 50 Hz, with 312 lines.
    Pal,
}

impl Region {
    /// The lines of a frame without the extra one of interlace.
    pub(crate) fn lines(self) -> u16 {
        match self {
            Region::Ntsc => 262,
            Region::Pal => 312,
        }
    }
}

/// A moment in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beam {
    /// The line (the V counter), from 0.
    pub line: u16,
    /// Master clocks since the start of the line.
    pub clock: u16,
}

impl Beam {
    /// Makes a beam position.
    pub const fn new(line: u16, clock: u16) -> Self {
        Beam { line, clock }
    }

    /// The H counter, twice: bit 0 is set in the second half of a dot.
    ///
    /// A dot has 4 clocks, except that dots 323 and 327 have 6 (Super Famicom Development
    /// Wiki, "Timing", and the counts of latched values in fullsnes, "SNES Timing H/V
    /// Events"). SNESdev Wiki, "Timing" has four dots of 5 clocks instead. Both make 1364.
    /// All dots of a short line have 4 (the same pages).
    pub(crate) fn half_dot(self, short_line: bool) -> u16 {
        let clock = self.clock;
        match clock {
            _ if short_line => clock / 2,
            1292..1298 => 323 * 2 + u16::from(clock >= 1295),
            1298..1310 => (clock - 2) / 2,
            1310..1316 => 327 * 2 + u16::from(clock >= 1313),
            1316.. => (clock - 4) / 2,
            _ => clock / 2,
        }
    }

    /// The H counter, as the counter latch has it.
    pub(crate) fn dot(self, short_line: bool) -> u16 {
        self.half_dot(short_line) / 2
    }
}

/// How many pixels of a line have begun before `clock`. A pixel has the registers of the
/// moment at which its dot begins, so a write at that same clock still changes it.
pub(crate) fn pixels_begun(clock: u16) -> usize {
    let first = FIRST_PIXEL_DOT * 4;
    usize::from(clock.saturating_sub(first).div_ceil(4)).min(WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_of_line_has_its_dots() {
        for (clocks, short, last) in [(1364, false, 339), (1368, false, 340), (1360, true, 339)] {
            let mut dots = vec![0; last + 1];
            let mut previous = 0;
            for clock in 0..clocks {
                let half = Beam::new(0, clock).half_dot(short);
                assert!(half >= previous);
                previous = half;
                dots[usize::from(half / 2)] += 1;
            }
            for (dot, &clocks) in dots.iter().enumerate() {
                let long = !short && (dot == 323 || dot == 327);
                assert_eq!(clocks, if long { 6 } else { 4 }, "dot {dot}");
            }
        }
    }

    #[test]
    fn a_write_changes_the_pixels_that_begin_with_it_or_later() {
        assert_eq!(pixels_begun(0), 0);
        assert_eq!(pixels_begun(88), 0);
        assert_eq!(pixels_begun(89), 1);
        assert_eq!(pixels_begun(92), 1);
        assert_eq!(pixels_begun(93), 2);
        assert_eq!(pixels_begun(88 + 255 * 4), 255);
        assert_eq!(pixels_begun(88 + 255 * 4 + 1), 256);
        assert_eq!(pixels_begun(1363), 256);
    }
}
