# Architecture

How snesemu is put together. **The parts are being built, so this is the design,** and
`status.md` says what is there.

## The parts

| Crate | What it has | What it needs from outside |
|---|---|---|
| `crates/snes-65816` | the 65C816, for the main processor and later the SA-1 | a bus. Each call is one of its cycles |
| `crates/snes-spc700` | the sound processor. It can stop after any cycle | a bus. Each call is one of its cycles |
| `crates/snes-dsp` | the S-DSP, one of a sample's 32 steps at a time | the sound RAM |
| `crates/snes-ppu` | both picture chips, with their memory, registers and the picture | where the beam is, at each access |
| `crates/snesemu-core` | the console: the clock, the bus, DMA, interrupts, cartridges, controllers, the sound processor's timers and ports, and our boot code | a game and the buttons |

`apps/snesemu` joins the core to forge's app. Both are MPL-2.0.

## Time

- **The main processor leads, in master clocks.** Each of its bus cycles takes 6, 8 or
  12. The core moves the clock on in that call, with what happens then, such as DRAM refresh, HDMA
  and interrupts.
- **Everything else is brought up to date only when something could tell.** The picture is,
  before a register that changes it is written or a counter is read. The sound side is, before one
  of its four ports is used. Both are at the end of a frame.
- **The sound processor stops after any cycle,** so it never runs past the time of the main
  processor's access. Each of its cycles is also one of the S-DSP's steps.
- **Late has to be the same as step by step.** Tests compare both.

## Doing nothing

What nesemu and mdemu found is part of the design from the start
([nesemu](https://github.com/emuforge/nesemu/blob/main/docs/performance.md),
[mdemu](https://github.com/emuforge/mdemu/blob/main/docs/performance.md)): **not doing work saves
the most, and making each step a little cheaper mostly does not help.**

- **One time to compare with.** A bus cycle adds its clocks and compares the sum with the time
  of the next event: refresh, HDMA, an interrupt, the automatic reading of controllers, or the
  line's end. Nothing else is looked at. Each part says when it could next be seen. That time can
  be too early, which only costs time. **It is never too late,** and whatever could bring it forward
  finds it again.
- **Memory has a table of pages,** with what is there and how long an access takes. Only registers
  go through code of their own.
- **The picture and the sound side catch up in one go,** over as many lines or cycles as there are.
  The S-DSP can also fall behind the sound processor, until one of them could see the other.
- **The sound processor's timers are worked out** from the time since they were last looked at, and
  do not count in each cycle.
- **Waits are to be passed at once,** on the main processor (for V-blank, a flag or an
  interrupt) and on the sound processor (for a port or a timer). When a program goes back
  with the same registers and memory, and nothing that it read can have changed, it will do the same
  until the next event. These are built after the exact core, which has to make them possible.
- **Frames can run without a picture or sound.** All that a game can see stays the same.
- **The exact way stays.** Each shortcut has a test that compares all state with it. What was
  found ahead is not saved or compared.
- Nothing is allocated once a game runs.

## State

All state is plain data, without references, threads or anything that is hidden on a stack. So
the console can be copied, compared and saved between any two steps.
