//! The volume envelope of a voice, and the global counter that times it and the noise.
//!
//! Rests on anomie's S-DSP document ("Counters", and VxADSR1 to VxGAIN in "S-DSP
//! Registers"), and the SNESdev Wiki, "DSP envelopes". fullsnes, "SNES APU DSP ADSR/Gain
//! Envelope", agrees where nothing else is said.

use forge_state::{state_enum, state_struct};

/// The counter goes down from here to 0.
pub(crate) const COUNTER_TOP: u16 = 0x77FF;

/// How many samples there are between the events of a rate. Each group of three rates has
/// half the periods of the one before. Rate 0 has no events, and its 1 is not used.
const PERIODS: [u16; 32] = {
    let mut periods = [1; 32];
    let mut rate = 1;
    while rate < 31 {
        periods[rate] = [2048, 1536, 1280][(rate - 1) % 3] >> ((rate - 1) / 3);
        rate += 1;
    }
    periods
};

/// What is added to the counter for rates 1, 4, 7 and so on, then 2, 5, 8 and then 3, 6, 9.
const OFFSETS: [u16; 3] = [0, 1040, 536];

/// The counter in the sample after this one.
pub(crate) fn next_counter(counter: u16) -> u16 {
    if counter == 0 { COUNTER_TOP } else { counter - 1 }
}

/// If something with this rate happens in the sample that has this counter.
#[inline]
pub(crate) fn fires(counter: u16, rate: u8) -> bool {
    let rate = usize::from(rate & 31);
    rate != 0 && (counter + OFFSETS[(rate - 1) % 3]).is_multiple_of(PERIODS[rate])
}

/// The counter that many samples later.
#[inline]
pub(crate) fn counter_after(counter: u16, samples: usize) -> u16 {
    let turn = usize::from(COUNTER_TOP) + 1;
    ((usize::from(counter) + turn - samples % turn) % turn) as u16
}

/// How many samples there are before the one with the rate's next event, where 0 means
/// that the one with this counter has it. The counter's turn is a multiple of each period, so
/// this stays right when it starts again.
#[inline]
pub(crate) fn samples_until(counter: u16, rate: u8) -> usize {
    match usize::from(rate & 31) {
        0 => usize::MAX,
        rate => usize::from((counter + OFFSETS[(rate - 1) % 3]) % PERIODS[rate]),
    }
}

/// What an envelope is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Attack,
    Decay,
    Sustain,
    Release,
}
state_enum!(Stage { Attack, Decay, Sustain, Release });

/// The envelope of one voice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Envelope {
    pub stage: Stage,
    /// 11 bits.
    pub level: u16,
    /// The last level that was calculated, before it was clamped and also when the counter
    /// did not let it be used. The next step of "bent increase" depends on it.
    calculated: i32,
}
state_struct!(Envelope { stage, level, calculated });

impl Envelope {
    pub const fn new() -> Self {
        Self { stage: Stage::Release, level: 0, calculated: 0 }
    }

    /// Starts the attack. That this clears the last calculated level is a guess.
    pub fn key_on(&mut self) {
        *self = Self { stage: Stage::Attack, level: 0, calculated: 0 };
    }

    /// Silences the voice at once.
    pub fn stop(&mut self) {
        self.stage = Stage::Release;
        self.level = 0;
    }

    /// The rate that is used now, and the level that is calculated with it, before it
    /// is clamped. Not for the release.
    #[inline]
    fn next(&self, adsr1: u8, second: u8) -> (u8, i32) {
        let level = i32::from(self.level);
        let exponential = level - ((level - 1) >> 8) - 1;
        if adsr1 & 0x80 != 0 {
            match self.stage {
                Stage::Attack if adsr1 & 15 == 15 => (31, level + 1024),
                Stage::Attack => ((adsr1 & 15) * 2 + 1, level + 32),
                Stage::Decay => (((adsr1 >> 4) & 7) * 2 + 16, exponential),
                _ => (second & 31, exponential),
            }
        } else if second & 0x80 == 0 {
            (31, i32::from(second) << 4)
        } else {
            let next = match (second >> 5) & 3 {
                0 => level - 32,
                1 => exponential,
                2 => level + 32,
                // Compared without a sign, so that a level below 0 counts as high. fullsnes
                // says so too, but there the level is first cut to 11 bits. That can
                // only differ for one sample after a level above $7FF.
                _ => level + if (self.calculated as u32) < 0x600 { 32 } else { 8 },
            };
            (second & 31, next)
        }
    }

    /// Does one sample's update. `second` is VxADSR2 when bit 7 of `adsr1` is set, and
    /// otherwise VxGAIN. Its upper three bits are the sustain level in both cases.
    #[inline]
    pub fn update(&mut self, adsr1: u8, second: u8, counter: u16) {
        if self.stage == Stage::Release {
            self.level = self.level.saturating_sub(8);
            return;
        }
        let (rate, next) = self.next(adsr1, second);
        self.calculated = next;
        // The stages go by what was calculated, also when the counter does not let it be
        // used and when VxGAIN is in charge. So an attack that is at $7E0 ends in
        // the next sample, as fullsnes says. Levels below 0 end it too. That the sustain
        // level is compared without cutting the calculated level to 11 bits is a guess.
        match self.stage {
            Stage::Decay if next >> 8 == i32::from(second >> 5) => self.stage = Stage::Sustain,
            Stage::Attack if next as u32 > 0x7FF => self.stage = Stage::Decay,
            _ => {}
        }
        if fires(counter, rate) {
            self.level = next.clamp(0, 0x7FF) as u16;
        }
    }

    /// Does one update for each of `levels`, and puts the level from before each in it.
    /// `counter` is the first one's.
    ///
    /// An update only depends on the envelope, the registers and if the rate's event happens.
    /// So once one without an event changed nothing, no other does until the next event.
    /// If one with an event changed nothing, none ever does.
    pub fn fill(&mut self, adsr1: u8, second: u8, counter: u16, levels: &mut [u16]) {
        let mut done = 0;
        while done < levels.len() {
            levels[done] = self.level;
            let before = self.clone();
            self.update(adsr1, second, counter_after(counter, done));
            done += 1;
            if *self == before {
                let rest = levels.len() - done;
                let same = if self.stage == Stage::Release {
                    rest
                } else {
                    let (rate, _) = self.next(adsr1, second);
                    if fires(counter_after(counter, done - 1), rate) {
                        rest
                    } else {
                        samples_until(counter_after(counter, done), rate).min(rest)
                    }
                };
                levels[done..done + same].fill(self.level);
                done += same;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(stage: Stage, level: u16) -> Envelope {
        Envelope { stage, level, calculated: level.into() }
    }

    /// How many samples an envelope takes until `done`, where the first step comes one
    /// period after the start.
    fn samples(
        mut envelope: Envelope,
        [adsr1, second]: [u8; 2],
        rate: u8,
        done: impl Fn(&Envelope) -> bool,
    ) -> u32 {
        let mut counter = 0;
        while !fires(counter, rate) {
            counter = next_counter(counter);
        }
        let mut samples = 0;
        while !done(&envelope) {
            counter = next_counter(counter);
            envelope.update(adsr1, second, counter);
            samples += 1;
        }
        samples
    }

    /// Compares with a time in milliseconds from the SNESdev Wiki, "DSP envelopes". It has
    /// two digits, and some are cut instead of rounded: 1 of the last digit is allowed.
    fn assert_time(samples: u32, published: f64, what: &str) {
        let time = f64::from(samples) / 32.0;
        let unit = 10f64.powf(published.log10().floor() - 1.0);
        assert!((time - published).abs() <= unit, "{what}: {time} ms, published {published}");
    }

    #[test]
    fn the_periods_are_those_that_are_published() {
        // fullsnes, "ADSR/Gain (and Noise) Rates", counted in events.
        let published = [
            2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48,
            40, 32, 24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
        ];
        assert!((0..0x7800).all(|counter| !fires(counter, 0)));
        for (rate, period) in (1..).zip(published) {
            let events = (0..0x7800).filter(|&counter| fires(counter, rate)).count();
            assert_eq!(events * period, 0x7800, "rate {rate}");
        }
    }

    #[test]
    fn rates_have_the_published_offsets() {
        assert!(fires(0, 1) && fires(2048, 1));
        assert!(fires(1536 - 1040, 2) && !fires(0, 2));
        assert!(fires(1280 - 536, 3) && !fires(0, 3));
        assert!(fires(768 - (1040 - 768), 5) && !fires(0, 5));
        assert_eq!(next_counter(0), 0x77FF);
        assert_eq!(next_counter(0x77FF), 0x77FE);
    }

    #[test]
    fn the_attack_takes_the_published_times() {
        let published =
            [4100., 2600., 1500., 1000., 640., 380., 260., 160., 96., 64., 40., 24., 16., 10., 6.];
        for (attack, published) in (0..).zip(published) {
            let rate = attack * 2 + 1;
            let decays = |e: &Envelope| e.stage == Stage::Decay;
            let samples = samples(at(Stage::Attack, 0), [0x80 | attack, 0xE0], rate, decays);
            // The published times are those of 64 steps. The stage ends one sample after
            // step 63, which gives $7E0.
            let period = u32::from(PERIODS[usize::from(rate)]);
            assert_eq!(samples, 63 * period + u32::from(period > 1));
            assert_time(64 * period, published, &format!("attack {attack}"));
        }
    }

    #[test]
    fn attack_15_is_at_the_top_after_two_samples() {
        let mut envelope = at(Stage::Attack, 0);
        envelope.update(0x8F, 0xE0, 1);
        assert_eq!((envelope.level, envelope.stage), (0x400, Stage::Attack));
        envelope.update(0x8F, 0xE0, 0);
        assert_eq!((envelope.level, envelope.stage), (0x7FF, Stage::Decay));
    }

    /// The wiki's times of the exponential decrease, for rates 1 to 31.
    const EXPONENTIAL: [f64; 31] = [
        38000., 28000., 24000., 19000., 14000., 12000., 9400., 7100., 5900., 4700., 3500., 2900.,
        2400., 1800., 1500., 1200., 880., 740., 590., 440., 370., 290., 220., 180., 150., 110.,
        92., 74., 55., 37., 18.,
    ];
    /// The wiki says that these times are from $7FF to 0. Its own formula, which is also
    /// anomie's and fullsnes's, takes 695 steps for that. All 31 times are 588 to 590 steps,
    /// when they are rounded to two digits. After 589 steps, the level is 106 (5%).
    const TIMED_LEVEL: u16 = 106;

    #[test]
    fn decay_sustain_and_exponential_gain_have_the_published_formula_and_rates() {
        let run = |stage, registers, rate, level| {
            samples(at(stage, 0x7FF), registers, rate, |e| e.level <= level)
        };
        for (rate, published) in (1..).zip(EXPONENTIAL) {
            let period = u32::from(PERIODS[usize::from(rate)]);
            for registers in [[0x80, rate], [0, 0xA0 | rate]] {
                assert_eq!(run(Stage::Sustain, registers, rate, 0), 695 * period);
                let timed = run(Stage::Sustain, registers, rate, TIMED_LEVEL);
                assert_eq!(timed, 589 * period);
                assert_time(timed, published, &format!("rate {rate}"));
            }
        }
        for (decay, published) in (0..).zip([1200., 740., 440., 290., 180., 110., 74., 37.]) {
            let rate = decay * 2 + 16;
            let period = u32::from(PERIODS[usize::from(rate)]);
            // Sustain level 0 and the same rate: one slope from the top to 0.
            let registers = [0x80 | decay << 4, rate];
            assert_eq!(run(Stage::Decay, registers, rate, 0), 695 * period);
            let timed = run(Stage::Decay, registers, rate, TIMED_LEVEL);
            assert_time(timed, published, &format!("decay {decay}"));
        }
    }

    #[test]
    fn linear_gain_takes_the_published_times() {
        let published = [
            4100., 3100., 2600., 2000., 1500., 1300., 1000., 770., 640., 510., 380., 320., 260.,
            190., 160., 130., 96., 80., 64., 48., 40., 32., 24., 20., 16., 12., 10., 8., 6., 4.,
            2.,
        ];
        for (rate, published) in (1..).zip(published) {
            let down = samples(at(Stage::Sustain, 0x7FF), [0, 0x80 | rate], rate, |e| e.level == 0);
            let up = samples(at(Stage::Sustain, 0), [0, 0xC0 | rate], rate, |e| e.level == 0x7FF);
            assert_eq!(down, up);
            assert_time(down, published, &format!("linear rate {rate}"));
        }
    }

    #[test]
    fn bent_gain_takes_the_published_times() {
        let published = [
            7200., 5400., 4600., 3500., 2600., 2300., 1800., 1300., 1100., 900., 670., 560., 450.,
            340., 280., 220., 170., 140., 110., 84., 70., 56., 42., 35., 28., 21., 18., 14., 11.,
            7., 3.5,
        ];
        for (rate, published) in (1..).zip(published) {
            let period = u32::from(PERIODS[usize::from(rate)]);
            let up = samples(at(Stage::Sustain, 0), [0, 0xE0 | rate], rate, |e| e.level == 0x7FF);
            // 48 steps of 32 and 64 steps of 8 take 112 periods. The wiki's times are not all
            // of one number of steps (rate 3 has 115, and rate 8 has 108), so that
            // they are only compared to within 3%, or 1 of the last digit.
            let time = f64::from(112 * period) / 32.0;
            let unit = 10f64.powf(f64::log10(published).floor() - 1.0);
            assert!(
                (time - published).abs() <= unit.max(published * 0.03),
                "rate {rate}: {time} ms, published {published}"
            );
            // With an even period, 4 steps of 8 replace the last one of 32 (the next test).
            match period {
                1 => assert_eq!(up, 112),
                _ if period % 2 == 0 => assert_eq!(up, 115 * period),
                _ => assert!((112 * period..=115 * period).contains(&up)),
            }
        }
    }

    #[test]
    fn bent_gain_goes_by_the_level_calculated_in_the_sample_before() {
        let mut envelope = at(Stage::Sustain, 0x5E0);
        // Counter 1 is not one for rate 1, so that the level stays.
        for calculated in [0x600, 0x5E8, 0x600, 0x5E8] {
            envelope.update(0, 0xE1, 1);
            assert_eq!((envelope.level, envelope.calculated), (0x5E0, calculated));
        }
        // A level below 0 counts as high: the step is 8.
        let mut envelope = at(Stage::Sustain, 0);
        envelope.update(0, 0x9F, 1);
        assert_eq!((envelope.level, envelope.calculated), (0, -32));
        envelope.update(0, 0xFF, 1);
        assert_eq!(envelope.level, 8);
    }

    #[test]
    fn the_stages_change_by_the_calculated_level_also_with_gain() {
        // The attack ends one sample after $7E0, though rate 1 has no step then.
        let mut envelope = at(Stage::Attack, 0x7E0);
        envelope.update(0x80, 0xE0, 1);
        assert_eq!((envelope.stage, envelope.level), (Stage::Decay, 0x7E0));
        // Linear decrease below 0 ends the attack too.
        let mut envelope = at(Stage::Attack, 0x10);
        envelope.update(0, 0x9F, 1);
        assert_eq!((envelope.stage, envelope.level), (Stage::Decay, 0));
        // With gain, the sustain level is the upper three bits of VxGAIN (here 5).
        let mut envelope = at(Stage::Decay, 0x5FF);
        envelope.update(0, 0xA1, 1);
        assert_eq!((envelope.stage, envelope.level), (Stage::Sustain, 0x5FF));
        // With ADSR, the decay ends at the boundary, (3 + 1) * $100.
        let mut envelope = at(Stage::Decay, 0x400);
        envelope.update(0x80, 0x60, 1);
        assert_eq!((envelope.stage, envelope.level), (Stage::Sustain, 0x400));
    }

    #[test]
    fn direct_gain_is_16_times_its_value_and_release_takes_8_from_every_sample() {
        let mut envelope = at(Stage::Attack, 0x123);
        envelope.update(0, 0x7F, 1);
        assert_eq!(envelope.level, 0x7F0);
        envelope.stage = Stage::Release;
        for left in (0..0x7F0 / 8).rev() {
            envelope.update(0, 0x7F, 1);
            assert_eq!(envelope.level, left * 8);
        }
        envelope.level = 5;
        envelope.update(0x8F, 0xFF, 0);
        assert_eq!(envelope.level, 0);
    }
}
