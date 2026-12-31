# Using snesemu

How to run games, configure controls and settings, manage savestates, and use snesemu across
supported platforms and front ends.

## Starting a game

snesemu opens Super Nintendo / Super Famicom ROM images in `.sfc` or `.smc` format (with or without
512-byte copier headers), either directly or inside a `.zip` archive. Your ROM file is only read.

- **Graphical picker:** start `snesemu` with no arguments (from your desktop menu, Finder/Dock on
  macOS, or the app icon on Android/iOS) to open the system file picker.
- **Command line:**

```sh
snesemu path/to/game.sfc [options]
```

On Linux, make a downloaded AppImage executable first:

```sh
chmod +x snesemu-*.AppImage
./snesemu-*.AppImage path/to/game.zip
```

Common command-line options (shared across `forge-app` emulators):

| Option | Effect |
|---|---|
| `--data-dir DIR` | Override the data folder (saves, savestates, screenshots, settings) |
| `--fullscreen` | Start in fullscreen and save the setting |
| `--volume N` | Set output volume (`0` to `100`) for this run |
| `--state N\|FILE` | Start directly from savestate slot `0`..`9` or a `.state` file |
| `--log LEVEL` | Log verbosity: `off`, `error`, `warn`, `info` (default), `debug`, `trace` |
| `--frames N` | Exit after `N` frames (for automated runs) |
| `--screenshot-at N` | Save a screenshot at frame `N` |
| `--screenshot-dir DIR` | Directory for screenshots (default: `screenshots/` in the data folder) |
| `--control[=PATH]` | Open a local Unix control socket alongside the window |
| `--core` | Run headless-menu mode driven by JSON over stdin/stdout for a front end |
| `--install-desktop` | Install the Linux desktop entry and icon in `~/.local/share` |
| `--install-libretro DIR` | Copy the companion libretro core library and `.info` file into `DIR` |
| `--version`, `--help` | Print build version/commit or command-line help |

## Controls

Two standard SNES controllers are supported in the core, playable with USB/Bluetooth gamepads
(through `gilrs`) or the keyboard (port 1). Every binding can be customized from the menu's
**Controls** page and is saved to `controls.txt`.

### Emulator hotkeys

| Key / Input | Action |
|---|---|
| `F1`, `Escape`, or gamepad Guide button | Open or close the menu (pauses the game) |
| `F2` / `F4` | Save / load state in the current slot |
| `F6` / `F7` | Previous / next savestate slot (`0` to `9`) |
| `Tab` (hold) | Fast forward |
| `F11`, `Alt+Enter`, or double-click | Toggle fullscreen |
| `F12` | Save a JPEG screenshot |

### Default SNES controller mapping

Buttons are mapped by physical position to match the SNES controller layout:

| Gamepad (by position) | Keyboard | SNES controller |
|---|---|---|
| South / East / West / North | `Z` / `X` / `C` / `V` | B / A / Y / X |
| Left / Right shoulder | `1` / `2` | L / R |
| Start / Select | `Enter` / `Backspace` | Start / Select |
| D-pad or left stick | Arrow keys or `W A S D` | D-pad |

## Settings

The menu provides shared `forge-app` settings (Fullscreen, Aspect, VSync, Show FPS, Volume) plus
the SNES-specific settings below (defined in `apps/snesemu/src/lib.rs`). All optional extras
default to off (`0`) so stock hardware behavior is the default.

| Setting | Values (default first) | Applies |
|---|---|---|
| Region | `Auto`, `NTSC`, `PAL` | On reset |
| Square dots | `1:1`, `8:7` | Immediately |
| Overscan | `Off`, `8 px`, `12 px`, `16 px` | Immediately |
| Video filter | `Off`, `Color Bleed (Dither Blend)`, `Composite`, `S-Video`, `RGB` | Immediately |
| Hi-res blending | `Off`, `Merge`, `Blur` | Immediately |
| HD Mode 7 | `Off (1x)`, `2x`, `4x` | Immediately |
| Widescreen (16:9) | `Off`, `On` | Immediately |
| MSU-1 | `Off`, `On` | Immediately |
| Audio interpolation | `Gaussian (Hardware)`, `Linear`, `Cubic`, `None` | Immediately |
| CPU overclock | `Off (Stock)`, `Low`, `Medium`, `High`, `Very High` | Immediately |
| Super FX speed | `100% (Stock)`, `125%`, `150%`, `200%`, `300%`, `400%` | Immediately |
| No sprite limit | `Off`, `On` | Immediately |
| Turbo rate | `Off`, `Slow`, `Medium`, `Fast` | Immediately |
| Port 1 | `Standard Pad`, `Multitap`, `SNES Mouse`, `Super Scope` (on Controls page) | Immediately |
| Port 2 | `Standard Pad`, `Multitap`, `SNES Mouse`, `Super Scope` (on Controls page) | Immediately |
| RAM power-on | `All 0s`, `All 1s`, `Random` | On reset |

Notes on settings:

- **CPU overclock** inserts extra VBlank scanlines while scaling the SPC700 clock ratio so music
  pitch, tempo, and 32 kHz audio sample rate stay at 100% real time.
- **MSU-1** looks for companion `.msu` data and `-N.pcm` audio tracks alongside the ROM file.
- **Port 1 / Port 2** expose peripheral choices on the Controls page (and report mouse capture for
  SNES Mouse / Super Scope), while `snesemu-core` currently drives two standard controllers.

## Data directory and savestates

Default location: `$XDG_DATA_HOME/snesemu` (or `~/.local/share/snesemu`) on Linux,
`~/Library/Application Support/snesemu` on macOS, standard app data storage on Windows, and
app-private storage on Android and iOS. Use `--data-dir DIR` to override.

| Path | Contents |
|---|---|
| `settings.txt`, `controls.txt` | Saved menu settings and controller bindings (`name = value`) |
| `saves/<game id>.sav` | Cartridge battery-backed SRAM (plus S-RTC / RTC-4513 clock bytes where present) |
| `states/<game id>/` | Ten savestate slots (`slotN.state`, `slotN.bmp`) |
| `screenshots/` | Screenshots captured with `F12` |

See [Savestates](savestates.md) for the section format and compatibility rules.

## Platform notes and the emuforge ecosystem

- **Standalone app (`forge-app`):** Ships `forge-app`'s shared mini-frontend in-game pause menu
  (`F1` / `Escape`), automatically matching the OS locale across 16 languages, with DPI-aware
  landscape and portrait layouts, savestate slot cards with thumbnails, and full mouse, keyboard,
  gamepad, and touch navigation.
- **[emuforge frontend](https://emuforge.org/frontend/):** Multi-system app for Linux, macOS,
  Windows, Android, and iOS that downloads SHA-256-verified `forge-c` cores on demand and shares
  battery saves and savestates with standalone builds.
- **[emuserver](https://emuforge.org/server/):** Self-hosted personal game library server with
  in-browser play, server streaming, cross-device save and savestate sync, and pairing with the
  emuforge app.
- **[wasmemu](https://emuforge.org/web/):** Embeddable WebAssembly player (`<emuforge-player>`
  and `wasmemu-pack`) serving snesemu's `stable` and `nightly` cores at `wasmemu.emuforge.org` on
  `forge`'s shared `emuforge-worker.mjs` runtime and `wasmemu-ui.wasm` overlay.
- **Linux (x86-64 and arm64, glibc and musl):** Published as standalone `.AppImage` and `.tar.gz`
  packages, plus standalone libretro/core zips and lab tarballs. Wayland, X11, and Vulkan/GL are
  loaded from the host at run time.
- **macOS (universal arm64 + x86-64, macOS 12+):** Unpack `snesemu.app` from
  `snesemu-universal-macos.zip`. Pre-releases are ad-hoc signed; allow once in System Settings >
  Privacy & Security or remove the quarantine attribute with
  `xattr -dr com.apple.quarantine /Applications/snesemu.app`.
- **iOS (arm64):** Published as an unsigned/ad-hoc `.ipa` for sideloading (AltStore, SideStore,
  Sideloadly, TrollStore, Feather), plus `snesemu_core.framework` for multi-system front ends.
- **Windows (x86-64):** Portable `.zip` containing `snesemu.exe` (static MSVC CRT) and the
  companion `snesemu_libretro.dll`.
- **Android (arm64):** Install the signed `.apk`. Games are selected via Android's document picker.
- **WebAssembly (`wasm32`):** Zero-import browser Wasm module (`snesemu.wasm`, `snesemu.json`,
  `emuforge-wasm.mjs`, `emuforge-wasm.d.ts`) published in `snesemu-wasm32.zip` and served via
  `wasmemu.emuforge.org`.

## Libretro and `forge-c` front ends

`apps/snesemu-libretro` builds a single dynamic library that exports both the libretro API
(`retro_*`) and the emuforge C v0.2 ABI (`emuforge_*`) with embedded controller SVG/layout assets
and game identification.

To install the companion libretro library and `.info` file from a desktop package into RetroArch:

```sh
snesemu --install-libretro ~/.config/retroarch/cores
```

Standalone libretro archives are also published on the
[releases page](https://github.com/emuforge/snesemu/releases) for Linux (x86-64 and arm64, glibc
and musl), macOS (universal), Windows (x86-64), and Android (arm64), alongside the iOS
`snesemu_core.framework` (`forge-c`) archive.

In libretro mode, the front end owns the window, audio output, gamepads, savestates, and menu;
snesemu's menu settings are exposed as core options. Battery saves are stored in the front end's
save directory under `snesemu/saves`, and cartridge clocks initialize from host local time.

## License

snesemu's own code is licensed under MPL-2.0. The standalone app, libretro/`forge-c` library,
WebAssembly core, and lab include [snes-nec-gpl](https://github.com/emuforge/snes-nec-gpl)
(GPL-3.0-or-later) for the NEC DSP-1 through DSP-4 and ST010 coprocessors, so **each published
package is GPL-3.0-or-later as a whole** ([Attribution](../ATTRIBUTION.md)).
