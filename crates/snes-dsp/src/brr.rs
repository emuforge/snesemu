//! BRR decoding: four samples at a time, into a voice's ring of twelve.
//!
//! Rests on anomie's S-DSP document, "BRR Decoding", and fullsnes, "SNES APU DSP BRR
//! Samples", which agree.

/// A block's last group is followed by the sample's loop address.
pub(crate) const END: u8 = 1;
/// With [`END`], the voice goes on.
pub(crate) const LOOP: u8 = 2;

/// Decodes two bytes (four samples, the high nibble first) into `ring[at..at + 4]`. `at` is
/// 0, 4 or 8. The two samples before are those before `at` in the ring. After a key on, where
/// `at` is 0, they are at the ring's end, and can be another sound's.
#[inline]
pub(crate) fn decode(header: u8, bytes: [u8; 2], ring: &mut [i16; 12], at: usize) {
    let shift = header >> 4;
    let mut old = i32::from(ring[(at + 11) % 12]);
    let mut older = i32::from(ring[(at + 10) % 12]);
    let nibbles = i32::from(i16::from_be_bytes(bytes));
    for n in 0..4 {
        let nibble = (nibbles << (16 + 4 * n)) >> 28;
        // Shifts above 12 leave only the sign, at the place it has with 12.
        let input = if shift <= 12 { (nibble << shift) >> 1 } else { (nibble >> 3) << 11 };
        let sample = input
            + match (header >> 2) & 3 {
                0 => 0,
                1 => old + (-old >> 4),
                2 => 2 * old + ((-3 * old) >> 5) - older + (older >> 4),
                _ => 2 * old + ((-13 * old) >> 6) - older + ((3 * older) >> 4),
            };
        // Clamped to 16 bits, and then cut to 15, which can change the sign.
        let sample = ((crate::clamp16(sample) << 17) >> 17) as i16;
        ring[at + n] = sample;
        older = old;
        old = i32::from(sample);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decodes one group after the samples `older` and `old`.
    fn group(shift: u8, filter: u8, bytes: [u8; 2], older: i16, old: i16) -> [i16; 4] {
        let mut ring = [0; 12];
        (ring[2], ring[3]) = (older, old);
        decode(shift << 4 | filter << 2, bytes, &mut ring, 4);
        ring[4..8].try_into().unwrap()
    }

    #[test]
    fn filter_0_is_the_shifted_nibble_without_its_lowest_bit() {
        assert_eq!(group(0, 0, [0x17, 0x8F], 99, 99), [0, 3, -4, -1]);
        assert_eq!(group(1, 0, [0x17, 0x8F], 99, 99), [1, 7, -8, -1]);
        assert_eq!(group(12, 0, [0x17, 0x8F], 99, 99), [0x800, 0x3800, -0x4000, -0x800]);
    }

    #[test]
    fn shifts_above_12_leave_only_the_sign() {
        for shift in 13..16 {
            assert_eq!(group(shift, 0, [0x17, 0x8F], 0, 0), [0, 0, -0x800, -0x800]);
        }
    }

    #[test]
    fn filter_1_adds_15_16ths_of_the_sample_before() {
        // 1000 - 63 (-62.5 rounded down), 937 - 59, 878 - 55, 823 - 52.
        assert_eq!(group(0, 1, [0, 0], 0, 1000), [937, 878, 823, 771]);
        // -1000 + 62, -938 + 58, -880 + 55, -825 + 51.
        assert_eq!(group(0, 1, [0, 0], 0, -1000), [-938, -880, -825, -774]);
    }

    #[test]
    fn filter_2_uses_61_32nds_and_15_16ths() {
        // 2000 - 94 - 500 + 31 = 1437, and 2874 - 135 - 1000 + 62 = 1801.
        assert_eq!(group(0, 2, [0, 0], 500, 1000)[..2], [1437, 1801]);
    }

    #[test]
    fn filter_3_uses_115_64ths_and_13_16ths() {
        // 2000 - 204 - 500 + 93 = 1389, and 2778 - 283 - 1000 + 187 = 1682.
        assert_eq!(group(0, 3, [0, 0], 500, 1000)[..2], [1389, 1682]);
    }

    #[test]
    fn a_sample_is_clamped_to_16_bits_and_then_cut_to_15() {
        // 16383 - 1024 + 0x3800 is 29695, which is -3073 in 15 bits.
        assert_eq!(group(12, 1, [0x70, 0], 0, 0x3FFF)[0], -3073);
        // 32766 - 1536 + 16384 - 1024 + 0x3800 is clamped to 0x7FFF, which is -1.
        assert_eq!(group(12, 2, [0x70, 0], -0x4000, 0x3FFF)[0], -1);
        // The lowest that is possible is clamped to -0x8000, which is 0.
        assert_eq!(group(12, 2, [0x80, 0], 0x3FFF, -0x4000)[0], 0);
    }

    #[test]
    fn the_first_group_follows_the_end_of_the_ring() {
        let mut ring = [0; 12];
        ring[11] = 1000;
        decode(0x04, [0, 0], &mut ring, 0);
        assert_eq!(ring[..4], [937, 878, 823, 771]);
    }
}
