//! Savestates: all of the chip, with forge's [`Stateful`]. Whether the sound is on is a setting and not
//! in a state, and neither are the RAM and the samples that came out.

use forge_state::{StateIo, Stateful, state_struct};

use crate::dsp::{Dsp, ENVELOPE_RUNS, Echo, STEPS, Voice};
use crate::envelope::COUNTER_TOP;

state_struct!(Voice {
    ring,
    next_group,
    position,
    block,
    offset,
    loops,
    ended,
    start,
    envelope,
    source,
    adsr1,
    pitch_low,
    pitch,
    header,
    first_byte,
    output,
    next_outx,
    next_envx,
});

state_struct!(Echo {
    history,
    newest,
    filtered,
    address,
    offset,
    length,
    page,
    protected,
    mix,
    output,
});

/// Whether a sample has 15 bits.
fn is_sample(value: i16) -> bool {
    (-0x4000..0x4000).contains(&value)
}

impl Voice {
    /// Whether it can be like this. The rest can have any value.
    fn is_sane(&self) -> bool {
        matches!(self.next_group, 0 | 4 | 8)
            && self.position < 0x8000
            && matches!(self.offset, 1 | 3 | 5 | 7)
            && self.start <= ENVELOPE_RUNS
            && self.envelope.level < 0x800
            // Modulating doubles a pitch of 14 bits at most. The sum with a position has 16 bits.
            && self.pitch < 0x8000
            // This modulates the next voice, for which 15 bits are the most.
            && is_sample(self.output)
            && self.ring.iter().all(|&sample| is_sample(sample))
    }
}

impl Echo {
    /// The same. The place in the buffer is in front of its end, at the start of a sample.
    fn is_sane(&self) -> bool {
        let is_place = self.offset == 0 || self.offset < self.length;
        self.newest < 8
            && self.length & 0x7FF == 0
            && self.length < 0x8000
            && self.offset.is_multiple_of(4)
            && is_place
            && self.history.iter().flatten().all(|&sample| is_sample(sample))
    }
}

impl Stateful for Dsp {
    /// It is a section of its own. After it has failed, another state has to be loaded.
    ///
    /// **The main mix and the left sample are only there while the sound is on** ([`Dsp::set_sound`]),
    /// and only for the sample that is being made. A chip with its sound off leaves them out when
    /// it loads them.
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"SDSP", 1, |io, _| {
            let Self {
                registers,
                step,
                voices,
                echo,
                mix,
                left,
                counter,
                noise,
                flags,
                key_on,
                key_pass,
                used_key_on,
                used_key_off,
                next_endx,
                pitch_modulation,
                noise_enabled,
                echo_enabled,
                directory,
                sound,
                interpolation: _,
            } = self;
            registers.state(io);
            step.state(io);
            voices.state(io);
            echo.state(io);
            mix.state(io);
            left.state(io);
            counter.state(io);
            noise.state(io);
            flags.state(io);
            key_on.state(io);
            key_pass.state(io);
            used_key_on.state(io);
            used_key_off.state(io);
            next_endx.state(io);
            pitch_modulation.state(io);
            noise_enabled.state(io);
            echo_enabled.state(io);
            directory.state(io);
            if io.loading() {
                let sane = *step < STEPS
                    && voices.iter().all(Voice::is_sane)
                    && echo.is_sane()
                    && *counter <= COUNTER_TOP
                    && *noise < 0x8000;
                if !sane {
                    io.fail("the S-DSP has values that it cannot have");
                }
                let sound = *sound;
                self.set_sound(sound);
            }
        });
    }
}
