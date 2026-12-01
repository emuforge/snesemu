//! A chip as another crate could have it. **It is no real one:** it is busy after each write, and then
//! changes its value and its memory.

use super::*;
use forge_state::Stateful as _;

/// How long it is busy.
const BUSY: u64 = 500;

#[derive(Clone, Debug)]
struct Other {
    id: &'static str,
    value: u8,
    /// Until when it is busy, and what it was given.
    work: Option<(u64, u8)>,
    memory: Vec<u8>,
}

impl NecChip for Other {
    fn id(&self) -> &'static str {
        self.id
    }

    fn copy(&self) -> Box<dyn NecChip> {
        Box::new(self.clone())
    }

    fn read(&mut self, port: Port, clock: u64) -> u8 {
        self.run_to(clock);
        match port {
            Port::Data => self.value,
            Port::Status => u8::from(self.work.is_none()) << 7,
            Port::Memory(at) => self.memory[usize::from(at)],
        }
    }

    fn write(&mut self, port: Port, value: u8, clock: u64) {
        self.run_to(clock);
        match port {
            Port::Data => self.work = Some((clock + BUSY, value)),
            Port::Status => {}
            Port::Memory(at) => self.memory[usize::from(at)] = value,
        }
    }

    fn run_to(&mut self, clock: u64) {
        if let Some((_, value)) = self.work.take_if(|work| work.0 <= clock) {
            self.value = self.value.wrapping_mul(5).wrapping_add(value);
            if let Some(byte) = self.memory.first_mut() {
                *byte = self.value;
            }
        }
    }

    fn reset(&mut self, _clock: u64) {
        (self.value, self.work) = (0, None);
    }

    fn state(&mut self, io: &mut StateIo) {
        let (mut time, mut value) = self.work.unwrap_or((0, 0));
        self.value.state(io);
        time.state(io);
        value.state(io);
        self.memory.iter_mut().for_each(|byte| byte.state(io));
        self.work = (time != 0).then_some((time, value));
    }

    fn fits(&self, clock: u64) -> bool {
        self.work.is_none_or(|(time, _)| time > clock && time <= clock.saturating_add(BUSY))
    }

    fn battery(&self) -> Option<&[u8]> {
        (!self.memory.is_empty()).then_some(&*self.memory)
    }

    fn load_battery(&mut self, kept: &[u8]) {
        self.memory.copy_from_slice(kept);
    }

    fn unknown(&self) -> Option<String> {
        Some("not a real one".into())
    }
}

fn make(which: Nec, id: &'static str) -> Option<Box<dyn NecChip>> {
    let size = match which {
        Nec::Dsp2 => 0,
        Nec::St010 => 0x1000,
        _ => return None,
    };
    Some(Box::new(Other { id, value: 0, work: None, memory: vec![0xFF; size] }))
}

/// What that crate has. It has no DSP-1, which is then the core's own.
pub(crate) fn others(which: Nec, _: Video) -> Option<Box<dyn NecChip>> {
    make(which, "other 1")
}

/// Its next version.
pub(crate) fn newer(which: Nec, _: Video) -> Option<Box<dyn NecChip>> {
    make(which, "other 2")
}

/// One that also has a DSP-1.
pub(crate) fn all(_: Nec, video: Video) -> Option<Box<dyn NecChip>> {
    others(Nec::Dsp2, video)
}
