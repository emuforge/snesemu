# Features

snesemu implements the
[emuforge base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base)
and emulates the Super Nintendo Entertainment System hardware. **State** is *done*, *started*,
*planned*, *to be surveyed*, or *not for this console*.

## The base

| Feature | State |
|---|---|
| Standard wrapping: standalone, `--core`, `--control`, `forge-c` v0.2 C API, libretro, and WebAssembly | started: standalone, `--core`, and `--control` in `apps/snesemu`; dual-exported libretro + `forge-c` v0.2 in `apps/snesemu-libretro` ([Using snesemu](using.md#libretro-and-forge-c-front-ends)); zero-import browser core in `apps/snesemu-wasm` |
| Game loading from command line, file picker, and ZIP archives | done (via `forge-app` and `forge-wasm`) |
| Menu overlay: pause, savestates, controls, settings, reset, and quit | done (via `forge-app`) |
| Window and fullscreen, aspect ratio (`1:1` / `8:7`), VSync, FPS counter, screenshots | done (via `forge-app`) |
| Sound and volume | started: 32 kHz stereo output via `forge-app`, not yet audio-verified by human listening |
| Gamepads on every port, hotplug, and keyboard | done (via `forge-app` / `gilrs`) |
| Standard button mapping with full remapping | done (via `forge-app`, plus embedded SNES controller SVG/layout assets in `forge-c`) |
| Battery-backed SRAM saves and cartridge real-time clocks | done: SRAM plus S-RTC and RTC-4513 elapsed-time persistence |
| Ten savestate slots with thumbnails and `--state` boot | done: versioned `forge-state` sections across console and all coprocessors ([Savestates](savestates.md)) |
| Persistent settings applied live or on reset | done (see [Settings](using.md#settings)) |
| Fast forward and rewind | started: fast forward (`Tab`) works in standalone; interactive rewind buffer in `forge-app` is planned |

## The console's hardware

| Hardware | State |
|---|---|
| `.sfc` and `.smc` ROMs, with or without 512-byte copier headers, and `.zip` | done |
| NTSC and PAL consoles (auto-detected or selected) | done |
| LoROM, HiROM, and ExHiROM with battery RAM | done (ambiguous board RAM placement uses documented heuristics) |
| 3 MiB LoROM with data-pack slot | started: ROM map works; data-pack slot always reads empty |
| ExLoROM | planned |
| SA-1, Super FX (GSU-1 / GSU-2), Cx4, S-DD1, SPC7110, OBC1 | done (known timing/heuristic caveats listed in [Status](status.md)) |
| DSP-1 | started: partial standalone implementation in `crates/snes-dsp1`; full support in apps/libretro/Wasm/lab via `snes-nec-gpl` |
| DSP-2, DSP-3, DSP-4, ST010 | done in apps, libretro, Wasm, and lab via [snes-nec-gpl](../ATTRIBUTION.md#the-chips-in-the-apps) |
| ST011 and ST018 | not planned (undocumented proprietary shogi engine firmware) |
| Real-time clocks: S-RTC and SPC7110 RTC-4513 | done (advance across power-off) |
| Super Game Boy, Satellaview, Sufami Turbo | to be surveyed |
| Standard SNES pads (2 ports) | done |
| Multitap, SNES Mouse, Super Scope, Justifier | planned (port selector exposed in app Controls menu; core protocols not yet implemented) |

## Extras

Optional crates that plug into `apps/snesemu` while leaving `crates/snesemu-core` pure. All extras
are compiled in by default and **default to off** so stock hardware behavior is always the baseline:

| Extra | Crate / Feature | What it does |
|---|---|---|
| MSU-1 | `extras/msu1` (`msu1`) | Registers at `$2000-$2007` for companion `.msu` data streaming and 44.1 kHz stereo `.pcm` audio mixing |
| HD Mode 7 and Widescreen | `extras/hd-mode7` (`hd-mode7`) | Per-scanline Mode 7 trace upscaling (`2x`, `4x`) and optional `16:9` widescreen framing |
| Overscan crop | `forge-extra-overscan` (`overscan`) | Live overscan cropping (`8 px`, `12 px`, `16 px`) |
| Video filters and hi-res blending | `forge-extra-ntsc` (`ntsc`) | Color Bleed (Dither Blend), Composite, S-Video, and RGB filters plus 512 px hi-res Merge/Blur blending |
| Speed and sprite-limit extras | `forge-extra-speed` (`speed`) | Extra-VBlank CPU overclock (keeping SPC700 pitch/tempo at 100%), Super FX clock scaling (`125%` to `400%`), and 32-sprite/34-tile limit removal |
| Audio interpolation | `audio_interp` | Selectable S-DSP interpolation: Gaussian (Hardware), Linear, Cubic, or None |
| Deterministic autofire | `forge-extra-autofire` (`autofire`) | Frame-counted rapid-fire (`Slow`, `Medium`, `Fast`) on B/A/Y/X |
