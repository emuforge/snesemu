# Super Nintendo Entertainment System games

snesemu plays Super Nintendo Entertainment System and Super Famicom games from `.sfc` and `.smc`
ROM files (with or without copier headers), directly or inside `.zip` archives. It supports NTSC
and PAL consoles, LoROM, HiROM, and ExHiROM boards with battery saves and real-time clocks, and
twelve cartridge enhancement chips: Super FX (GSU-1 and GSU-2), SA-1, Cx4, S-DD1, SPC7110 (with
RTC-4513), OBC1, S-RTC, and the NEC DSP-1 through DSP-4 and ST010 (via StackBlender's ported
crate in the apps).

It is early. Builds are published for Linux (x86-64 and arm64, glibc and musl), macOS (universal),
iOS (arm64), Windows (x86-64), Android (arm64), and WebAssembly, including standalone apps,
libretro / `forge-c` cores, and a browser Wasm core. [Status](status.md) says what is implemented
and where the known gaps are.

## Where it comes from

snesemu is our own implementation written from scratch in Rust from public documentation and
processor test suites, not a port of another emulator, with two narrow ported components:

- **SPC7110 mode 0 decompression and arithmetic coder** (`crates/snes-spc7110/src/mode0.rs`),
  ported from neviksti's public-domain `DecompTest.c` (building on work by Andreas Naive and
  others).
- **NEC DSP-1 through DSP-4 and ST010** in the apps, lab, libretro, and Wasm builds, ported from
  [StackBlender](https://stackblender.com)'s GPL-3.0-or-later C++ implementations in a separate
  repository ([snes-nec-gpl](https://github.com/emuforge/snes-nec-gpl)). Because of this crate,
  published packages are GPL-3.0-or-later as a whole while snesemu's own crates remain MPL-2.0.

snesemu rests on the research of Martin Korth (nocash, fullsnes), anomie and jwdonal, the SNESdev
Wiki and Super Famicom Development Wiki contributors, Bruce Clark, Kris Bleakley, Overload, Segher,
ikari_01, Andreas Naive, neviksti, Near, AWJ, Dark Force, The Dumper, kammedo, Charles MacDonald,
StackBlender, undisbeliever, SnesLab, and the SingleStepTests authors. Full credits and links are
in [Attribution](../ATTRIBUTION.md).

## What we added

- **Pure-Rust SNES hardware and cartridge chips.** A cycle-accurate 65C816 CPU, cycle-steppable
  SPC700 and S-DSP with our own sound boot program, scanline PPU with dot-exact verification mode,
  and dedicated crates for [Super FX](hw/super-fx.md), [SA-1](hw/sa-1.md), [Cx4](hw/cx4.md),
  [S-DD1](hw/s-dd1.md), [SPC7110](hw/spc7110.md), [OBC1 and S-RTC](hw/obc1-and-s-rtc.md), and a
  partial built-in [DSP-1](hw/dsp-1.md).
- **Real-time clocks that advance while powered off.** Cartridges with an S-RTC or RTC-4513 save
  their clock registers alongside their save RAM and advance by elapsed host time on reload
  ([Cartridges](hw/cartridges.md#a-battery-with-a-clock)).
- **Lazy catch-up with bit-identical verification.** The PPU, audio subsystem, and cartridge
  coprocessors catch up only when observable, scanline rendering skips unchanged lines, and polling
  loops are fast-forwarded. Measured in [Performance](performance.md), optimization passes roughly
  halved headless core execution time while producing bit-identical memory, pictures, sound, and
  savestates against earlier builds. Those timings measure fixed headless workloads and do not
  represent full playthroughs.
- **Default-built extras and multi-front-end support.** Optional extras for MSU-1 data and PCM
  audio streaming, HD Mode 7 upscaling (2x/4x) and 16:9 widescreen framing, NTSC/color-bleed and
  hi-res blending filters, overscan cropping, scanline CPU overclock (keeping SPC700 pitch and
  tempo at 100%), Super FX clock scaling, sprite-limit removal, S-DSP interpolation choices, and
  deterministic autofire, all off by default ([Features](features.md)). Live per-game test results
  are published in the
  [compatibility database](https://emuforge.org/emulators/snesemu/compatibility/).
