# Status

What snesemu implements today, what remains against the emuforge commandments, and where the known
gaps and guesses are. See [ROADMAP.md](../ROADMAP.md) for upcoming milestones. Live per-game test
results are published in the
[compatibility database](https://emuforge.org/emulators/snesemu/compatibility/), never in these
pages.

**snesemu is early software.** No game has been played to its end by a human yet, and hardware
output has not been listened to or compared directly against real console captures.

## The console

| Subsystem | Status |
|---|---|
| Main processor (65C816) | All instructions implemented and cycle-checked against SingleStepTests (`crates/snes-65816`). One emulation-mode `(d,X)` pointer page-wrapping edge case differs between documents and remains open. |
| Sound processor (SPC700) | All instructions implemented and cycle-steppable (`crates/snes-spc700`), checked against SingleStepTests (one documented cycle placement difference in `[dp]+Y` loads matching Bleakley's table). |
| S-DSP | All 8 voices, BRR decoding, ADSR/GAIN envelopes, pitch modulation, noise, and echo implemented at documented register steps (`crates/snes-dsp`). Gaussian interpolation uses a B-spline approximation rather than the exact hardware LUT. |
| Sound boot program | Our own replacement (`crates/snesemu-core/src/boot.rs`) supporting `$FFC0`, `$FFC2`, and `$FFC9` re-entry points. |
| Picture (PPU) | All BG modes (0-7), sprites, windows, color math, mosaic, hi-res, and interlace, with both fast scanline rendering and a dot-exact verification mode (`crates/snes-ppu`). |
| Bus, DMA, HDMA, interrupts, timing | Implemented with documented master-clock timings, DRAM refresh, NMI/IRQ, and hardware multiplier/divider (`crates/snesemu-core/src/bus.rs`, `dma.rs`). |
| Cartridges | LoROM, HiROM, ExHiROM, and 3 MiB LoROM with data-pack slot (slot always empty), with battery RAM and auto region detection (`crates/snesemu-core/src/cartridge.rs`). ExLoROM is not implemented. |
| Savestates | Full-machine versioned `forge-state` sections covering console, PPU, audio, and every implemented coprocessor ([Savestates](savestates.md)). |
| Controllers | Two standard SNES pads implemented in `snesemu-core`. Multitap, SNES Mouse, Super Scope, and Justifier protocols are not yet implemented in the core. |

### Chips in cartridges

| Chip | Status |
|---|---|
| Cx4 | Implemented in `crates/snes-cx4`. |
| Super FX (GSU-1 / GSU-2) | Implemented in `crates/snes-gsu` with lookahead execution; instruction/memory cycle timings are partly estimates. |
| SA-1 | Implemented in `crates/snes-sa1` with BW-RAM protection, character conversion, DMA, and arithmetic. Bus contention stalls against the main CPU are not modeled. |
| DSP-1 to DSP-4, ST010 | Full support in apps, libretro, Wasm, and lab via [snes-nec-gpl](https://github.com/emuforge/snes-nec-gpl) (StackBlender's ported chips); chips currently respond immediately without cycle latency. Standalone `crates/snes-dsp1` implements a partial subset of DSP-1 commands only. |
| S-DD1 | Implemented in `crates/snes-sdd1`; DMA timing and bus snooping details are partly estimates. |
| SPC7110 and RTC-4513 | Implemented in `crates/snes-spc7110` including modes 0-2 decompression, math unit, banking, and persistent real-time clock. Mode 1/2 skip-byte edge cases remain partly guesses. |
| OBC1 | Implemented in `crates/snes-obc1` (OAM helper). |
| S-RTC | Implemented in `crates/snes-srtc` with persistent elapsed time across power cycles; undocumented command bytes remain unknown. |
| ST011, ST018 | Not implemented and not planned (proprietary shogi engine firmware with no public specification). |

## The app

| Target / Tool | Status |
|---|---|
| Standalone app (`apps/snesemu`) | Runs on Linux (x86-64/arm64, glibc and musl), macOS (universal), iOS (arm64), Windows (x86-64), and Android (arm64) via `forge-app`. Supports `forge-app`'s shared 16-language mini-frontend pause menu, settings, controls, ten savestate slots with thumbnails, fast forward, battery saves, RTC sync, `--core`, `--control`, and default-built extras (MSU-1, HD Mode 7/widescreen, NTSC/hi-res filters, overscan, scanline overclock, Super FX speed, no sprite limit, audio interpolation, autofire). |
| Libretro + `forge-c` core (`apps/snesemu-libretro`) | Dual-exports libretro (`retro_*`) and `forge-c` v0.2 (`emuforge_*`) with embedded controller assets and game identification; published for Linux, macOS, Windows, Android, and iOS (`snesemu_core.framework`). |
| WebAssembly core (`apps/snesemu-wasm`) | Zero-import browser Wasm build with native `.sfc`/`.smc`/`.zip` loading. |
| Developer tool (`apps/snesemu-dev`) | Headless `run`, `verify`, `reload`, and `shot` commands with `--exact` reference comparison. |
| Compatibility lab (`apps/snesemu-lab`) | Automated headless library runner and screenshot capture feeding the compatibility database. |

## Commandments not kept yet

Against [the ten commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md):

| Commandment | What remains |
|---|---|
| 1, 2 (Single binary packaging) | Standalone, `--core`, and `--control` are in one binary, and `apps/snesemu-libretro` dual-exports both libretro and `forge-c` v0.2, but desktop platforms still ship the dynamic library beside the executable rather than as a single file. |
| 5 (Rewind) | Fast forward is implemented in `forge-app`; an interactive rewind buffer in the standalone app is not yet implemented. |
| 8 (Standard speed benchmark) | Automated cross-emulator benchmark standard is not yet finalized in `forge`. |

## Known gaps and guesses

- **Human verification:** No full playthrough, audio quality evaluation, gamepad hardware pass, or
  Wayland-specific manual pass has been signed off yet.
- **Unimplemented peripherals and add-ons:** Multitap, SNES Mouse, Super Scope, Justifier,
  ExLoROM, Super Game Boy, Satellaview, Sufami Turbo, ST011, and ST018.
- **Audio approximation:** S-DSP Gaussian interpolation uses a B-spline approximation; S-SMP clock
  uses a fixed nominal 1.024 MHz ratio for determinism; `TEST` register wait-state bits are not
  modeled.
- **Mid-scanline PPU timing:** Mid-scanline register writes take effect at the current dot, which
  is an approximation for background fetch pipelines.
- **Coprocessor timing and heuristics:** Super FX and S-DD1 cycle timings, SA-1 main-CPU memory
  contention, NEC DSP/ST010 execution latency (currently instant), DSP-4 vs DSP-1 header detection,
  SPC7110 mode 1/2 skip counts, and cartridge SRAM mapping on ambiguous boards contain documented
  estimates (each marked in code comments and `docs/hw/`).
- **Sound boot ROM re-entry:** Leaving direct page intact on `$FFC9` re-entry is inferred from
  observed game behavior rather than hardware disassembly.
