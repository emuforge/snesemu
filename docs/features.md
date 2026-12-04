# Features

snesemu has the
[base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base)
that every emuforge core has, and emulates the Super Nintendo Entertainment System's hardware. **State** is
*done*, *planned*, *to be surveyed*, or *not for this console* with the reason.

## The base

| Feature | State |
|---|---|
| One binary with standard wrapping: standalone, `--core`, C API and libretro | started: libretro, from forge, as a second library beside the program ([using it](using.md#in-a-libretro-front-end)), and `--core` and `--control`, from forge |
| A game from its file on the command line, and the base's options | started: in the app, from forge |
| The menu overlay, from forge: pause, savestates, controls, settings, reset and quit | started: in the app |
| Window and fullscreen, aspect ratio, VSync, frame rate on screen, screenshots | started: in the app, from forge |
| Sound and volume | started: in the app, and not listened to |
| Gamepads on every port, plugged in at any time, and the keyboard | started: in the app, from forge |
| Standard button mapping, with every control able to be mapped again | started: in the app, from forge |
| The console's own saves | started: the core has them, with the clock of a cartridge that has one. In the app, a save and that clock were still there after a restart |
| Ten savestate slots for each game, with pictures, and starting from a state | started: the core has savestates, with tests. In the app, one was saved, loaded, and loaded again after a restart. Not all slots were tried |
| Settings kept between runs, and changed while a game runs | started: in the app. The region waits for a reset, as it is which console it is |
| Rewind and fast forward, from forge | started: fast forward, in the app |
| What the base has for some consoles (3D picture options, widescreen, rumble, disc speed, CPU choice, host performance) | to be surveyed |

## The console's hardware

| Hardware | State |
|---|---|
| The usual file formats, with and without added headers | planned |
| NTSC and PAL | done |
| LoROM, HiROM and ExHiROM, with battery RAM | done. Where boards have the RAM is a guess |
| LoROM with 3 MB and a slot for a data pack | done, but the slot is always empty |
| ExLoROM | planned. The documents have no map for it |
| SA-1, Super FX, Cx4, S-DD1, SPC7110, OBC1 | there. `status.md` has what is a guess, and what was seen |
| DSP-1 | started: eight commands. Those for the ground in mode 7 are missing, and there is no description of them |
| DSP-2 to DSP-4 | started: in the app and the lab, with [StackBlender's chips](../ATTRIBUTION.md#the-chips-in-the-apps) |
| ST010 | started: the same, with its battery |
| ST011 and ST018 | to be surveyed: each runs a whole program for shogi, of which there is no description |
| Clocks: S-RTC, and the RTC-4513 beside the SPC7110 | there. They go on while the console is off |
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
