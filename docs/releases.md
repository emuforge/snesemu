# Releases

Versioned release notes for snesemu. Live per-game test results are maintained separately in the
[compatibility database](https://emuforge.org/emulators/snesemu/compatibility/).

## 0.1.2

Shared `forge` platform upgrades across standalone, mobile, and WebAssembly builds, binary smoke
checks, and ecosystem documentation updates.

### Platform and ecosystem (`forge` `33bd5a5`)

- **Shared mini-frontend pause menu:** Standalone builds use `forge-app`'s shared in-game pause
  menu with 16 languages matching the OS locale automatically, DPI-aware landscape and portrait
  layouts, savestate slot cards with thumbnails, and mouse, keyboard, gamepad, and touch
  navigation.
- **Cross-platform savestates (`forge-state` / `EMUFORG`):** Updated shared savestate packaging for
  interoperability across standalone builds, the [emuforge frontend](https://emuforge.org/frontend/),
  [emuserver](https://emuforge.org/server/), and [wasmemu](https://emuforge.org/web/).
- **Android ADPF performance hints:** Reports frame timing to Android's Performance Hint Manager
  for steadier frame pacing on mobile devices.
- **WebAssembly and `wasmemu`:** Uses `forge`'s shared `emuforge-worker.mjs` runtime with a 180 ms
  audio latency cap and `wasmemu-ui.wasm` overlay, with automatic `stable` and `nightly` channel
  publishing to `wasmemu.emuforge.org`.
- **Verification and documentation:** Added binary smoke checks (`bins`) to `tools/check.sh`,
  fixed `snesemu-dev --help` / `-h` / `help` to print usage to stdout and exit 0, and updated
  repository documentation for the full emuforge ecosystem (`emuforge` frontend, `emuserver`, and
  `wasmemu`).

## 0.1.1

The same emulation as 0.1.0, with the newer shared app and core interface from `forge`.

- **Smaller downloads:** the Linux programs, libraries and AppImages have no debug information. CI keeps
  it apart, for reading crash reports.
- **Every button has a default key,** also one that a gamepad does not have.
- **For front ends:** core interface 0.3. A page is told the exact shape of the picture, so a game in a
  browser looks as it does in the app.
- **The app** looks at gamepads less often while there is none, which uses less of the processor.

## 0.1.0 - Alpha baseline

First standardized 0.1.0 alpha baseline release of snesemu. snesemu is still early software: core
console hardware and twelve cartridge coprocessors are implemented and verified with unit tests and
automated tooling, while full human playthroughs, audio listening verification, and peripheral
protocols remain in progress.

### Supported consoles and formats

- **Consoles:** Super Nintendo Entertainment System (NTSC) and Super Famicom / PAL SNES (auto
  detected from cartridge header or overridden in settings).
- **Game formats:** `.sfc` and `.smc` ROM images (with or without 512-byte copier headers), loaded
  directly or from `.zip` archives.
- **Cartridge boards:** LoROM, HiROM, ExHiROM, and 3 MiB LoROM with data-pack slot (slot reads
  empty), with battery-backed SRAM and real-time clock persistence.

### Published platforms and packaging

Built and attested by CI (see [Releasing](releasing.md) for exact filenames and verification):

- **Linux (`x86_64` and `aarch64`, glibc 2.28+ and Alpine musl):** standalone `.AppImage` and
  `.tar.gz`, `snesemu-lab` tarball, and libretro/`forge-c` core zip.
- **macOS (`universal` arm64 + x86-64, macOS 12+):** `snesemu.app` zip and universal
  libretro/`forge-c` core zip.
- **iOS (`arm64`):** unsigned/ad-hoc `.ipa` for sideloading and `snesemu_core.framework`
  (`forge-c`) zip.
- **Windows (`x86_64`):** portable `.zip` with static MSVC CRT and standalone libretro/`forge-c`
  core zip.
- **Android (`arm64`):** signed `.apk` and libretro/`forge-c` core zip.
- **WebAssembly (`wasm32`):** zero-import browser Wasm bundle (`snesemu.wasm`, metadata JSON, and
  JS/TS bindings).

### Implemented hardware and features

- **Console core (`crates/`):** cycle-accurate 65C816 main CPU, cycle-steppable SPC700 audio CPU
  and S-DSP with our own sound boot program (`$FFC0`/`$FFC2`/`$FFC9` entry points), full-mode PPU
  (BG modes 0-7, sprites, windows, color math, mosaic, hi-res, interlace, plus dot-exact reference
  mode), DMA/HDMA, and two standard controllers.
- **Cartridge coprocessors:** Super FX (GSU-1/GSU-2), SA-1, Cx4, S-DD1, SPC7110 (with RTC-4513),
  OBC1, S-RTC, partial built-in DSP-1, plus full NEC DSP-1 through DSP-4 and ST010 support in apps,
  libretro, Wasm, and lab via [snes-nec-gpl](https://github.com/emuforge/snes-nec-gpl).
- **Performance optimizations:** lazy catch-up for PPU, audio, and coprocessors, dirty-state PPU
  tracking, packed 8 KiB bus page tables, BRR/S-DSP block optimizations, and wait-loop skipping,
  verified bit-identically against exact/earlier builds ([Performance](performance.md)).
- **App, front ends, and extras:** `forge-app` standalone menu with ten savestate slots and
  thumbnails, fast forward, `--core` / `--control` modes, dual-exported libretro + `forge-c` v0.2
  core with controller assets, and default-built extras (off by default): MSU-1 data/PCM streaming,
  HD Mode 7 (2x/4x) and 16:9 widescreen, NTSC/color-bleed and hi-res blending filters, overscan
  cropping, scanline CPU overclock (preserving 100% SPC700 pitch and tempo), Super FX clock
  scaling, sprite-limit removal, S-DSP interpolation modes, and deterministic autofire.

### Known limitations

- No full human playthrough or audio listening sign-off has been completed yet.
- Multitap, SNES Mouse, Super Scope, Justifier, ExLoROM, Super Game Boy, Satellaview, Sufami
  Turbo, ST011, and ST018 are not implemented in the core yet (Port 1/2 peripheral options are
  present in the app menu only).
- S-DSP Gaussian interpolation uses a B-spline approximation rather than the exact hardware lookup
  table.
- Standalone rewind buffer is not yet implemented in `forge-app`.
- Published packages are GPL-3.0-or-later as a whole due to `snes-nec-gpl`, while snesemu's own
  crates remain MPL-2.0.

### Links

- [Using snesemu](using.md) | [Status](status.md) | [Features](features.md) |
  [Architecture](architecture.md) | [Savestates](savestates.md) | [Releasing](releasing.md) |
  [Attribution](../ATTRIBUTION.md)
- [Compatibility database](https://emuforge.org/emulators/snesemu/compatibility/)

## 0.0.1

Early pre-baseline tag exporting the `forge-c` v0.2 ABI and embedded SNES controller SVG/layout
assets alongside the libretro core, following Windows x86-64 support, native Wasm file loading,
default-built MSU-1 and HD Mode 7/widescreen extras, and SPC700 pitch-preserving CPU scanline
overclock.
