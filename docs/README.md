# snesemu

snesemu is a Super Nintendo Entertainment System (SNES / Super Famicom) emulator core written in
pure Rust, part of [emuforge](https://emuforge.org).

These pages are built from the `docs/` folder of
[the repository](https://github.com/emuforge/snesemu) at `main`. Per-game test results live in the
[compatibility database](https://emuforge.org/emulators/snesemu/compatibility/), never in these
pages.

## Ecosystem

snesemu runs standalone and across the broader [emuforge](https://emuforge.org) ecosystem:

- **Standalone app:** uses `forge-app`'s shared mini-frontend in-game pause menu with 16 languages
  matching the OS locale automatically, DPI-aware landscape and portrait layouts, savestate slot
  cards with thumbnails, and mouse, keyboard, gamepad, and touch navigation.
- **[emuforge frontend](https://emuforge.org/frontend/):** one multi-system app for Linux, macOS,
  Windows, Android, and iOS that downloads SHA-256-verified `forge-c` cores on demand and shares
  battery saves and savestates with standalone builds.
- **[emuserver](https://emuforge.org/server/):** self-hosted personal game library server with
  in-browser play, server streaming, cross-device save and savestate sync, and pairing with the
  emuforge app.
- **[wasmemu](https://emuforge.org/web/):** embeddable WebAssembly player (`<emuforge-player>`
  and `wasmemu-pack`) serving snesemu's `stable` and `nightly` browser cores at
  `wasmemu.emuforge.org` using `forge`'s shared `emuforge-worker.mjs` runtime and `wasmemu-ui.wasm`
  overlay.

## Using and building

- **[Using snesemu](using.md)**: running games, controls, menu settings, extras, data directory,
  platform notes, and libretro / `forge-c` usage.
- **[Status](status.md)**: implemented console hardware, cartridge coprocessors, apps and front
  ends, commandments remaining, and known gaps and guesses.
- **[Features](features.md)**: emuforge base features, SNES hardware coverage, and optional extras.
- **[Development](development.md)**: building, `tools/check.sh`, SingleStepTests, `snesemu-dev`,
  `snesemu-lab`, and Android/Wasm builds.
- **[Releasing](releasing.md)**: CI workflows, published artifacts for each platform, build
  attestation, and local release builds.
- **[Releases](releases.md)**: versioned release notes and milestone summaries.

## Design

- **[Architecture](architecture.md)**: crates, clocks, cycle and frame ordering, subsystem
  interactions, lazy catch-up, and state design.
- **[Performance](performance.md)**: hot-path optimizations across CPU, PPU, SPC700/S-DSP, and
  coprocessors, bit-identical equivalence checks, and benchmark methodology.
- **[Savestates](savestates.md)**: `forge-state` file wrapper, ordered section table, coprocessor
  sections, validation rules, and versioning.
- **[How it was made](how-it-was-made.md)**: owner decisions, agent work, build order, hardware
  verification, and caveats.

## Hardware and formats

- **[The hardware](hw/README.md)**: system overview linking the
  [65C816 CPU](hw/cpu.md), [DMA and HDMA](hw/dma.md), [PPU](hw/picture.md),
  [SPC700 and S-DSP](hw/sound.md), [cartridges](hw/cartridges.md), [controllers](hw/controllers.md),
  and cartridge coprocessors ([Cx4](hw/cx4.md), [Super FX](hw/super-fx.md), [SA-1](hw/sa-1.md),
  [DSP-1](hw/dsp-1.md), [S-DD1](hw/s-dd1.md), [SPC7110](hw/spc7110.md), and
  [OBC1 and S-RTC](hw/obc1-and-s-rtc.md)).

snesemu's own code is licensed under MPL-2.0. The standalone app, libretro/`forge-c` library, Wasm
core, and lab link [snes-nec-gpl](https://github.com/emuforge/snes-nec-gpl) (GPL-3.0-or-later) for
the DSP-1 through DSP-4 and ST010 coprocessors, making published packages GPL-3.0-or-later as a
whole. Full credits are in [Attribution](../ATTRIBUTION.md). No game or proprietary ROM data is
included.
