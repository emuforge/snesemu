# Features

snesemu has the
[base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base)
that every emuforge core has, and emulates the Super Nintendo Entertainment System's hardware. **State** is
*done*, *planned*, *to be surveyed*, or *not for this console* with the reason.

## The base

| Feature | State |
|---|---|
| One binary with standard wrapping: standalone, `--core`, C API and libretro | planned |
| A game from its file on the command line, and the base's options | planned |
| The menu overlay, from forge: pause, savestates, controls, settings, reset and quit | planned |
| Window and fullscreen, aspect ratio, VSync, frame rate on screen, screenshots | planned |
| Sound and volume | planned |
| Gamepads on every port, plugged in at any time, and the keyboard | planned |
| Standard button mapping, with every control able to be mapped again | planned |
| The console's own saves | planned |
| Ten savestate slots for each game, with pictures, and starting from a state | planned |
| Settings kept between runs, and changed while a game runs | planned |
| Rewind and fast forward, from forge (a stepped core; otherwise *not for this console*) | planned |
| What the base has for some consoles (3D picture options, widescreen, rumble, disc speed, CPU choice, host performance) | to be surveyed |

## The console's hardware

| Hardware | State |
|---|---|
| The usual file formats, with and without added headers | planned |
| NTSC and PAL | done |
| LoROM, HiROM and ExHiROM, with battery RAM | done. Where boards have the RAM is a guess |
| ExLoROM, and cartridges with a slot for a data pack | planned |
| SA-1, Super FX, Cx4 | there. `status.md` has the games that do not work yet |
| DSP-1 | in part, and not joined to the core |
| DSP-2 to DSP-4, ST010, S-DD1, SPC7110, OBC1 | planned |
| ST011 and ST018 | to be surveyed: each runs a whole program for shogi, of which there is no description |
| Clocks: S-RTC, and the one beside the SPC7110 | planned |
| Super Game Boy, Satellaview, Sufami Turbo | to be surveyed |
| Pad | done |
| Multitap, mouse, Super Scope, Justifier | planned |
| Other devices | to be surveyed |

## Extras

Everything else is an
[extra](https://github.com/emuforge/harness/blob/main/guides/commandments.md#extras):
an optional crate that plugs in. The plug points that snesemu has are named here.
There are none yet. Playing back movies to test
the core is the lab's work.
