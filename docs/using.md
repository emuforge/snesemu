# Using snesemu

## Starting a game

Builds for Linux (x86-64), macOS (universal, macOS 12 or later), Android (arm64) and WebAssembly
are on the [releases page](https://github.com/emuforge/snesemu/releases), one for each
commit. On Linux, a download has to be made executable first:

```
chmod +x snesemu-*.AppImage
./snesemu-*.AppImage game.zip
```

Starting the app with no arguments opens the system's file picker to choose a game.

A game is a `.sfc` or `.smc` file, or a `.zip` file with one in it. It is only read. `snesemu --help` lists the
options, the keys and the gamepad's buttons. `F1`, `Escape` or a gamepad's guide button opens the menu, which has
the controls, the settings and the savestates.

A game's own saves, the savestates, the screenshots, `settings.txt` and `controls.txt` are in
`~/.local/share/snesemu` on Linux and `~/Library/Application Support/snesemu` on macOS. Use `--data-dir` for another folder.

## In a libretro front end

snesemu is also a libretro core, for RetroArch and other libretro front ends. It is the library beside the program
(`libsnesemu_libretro.so` on Linux), and this puts it, with its `.info`, in the front end's folder of cores:

```
snesemu --install-libretro ~/.config/retroarch/cores
```

There, the front end has the window, sound, gamepads and menu. **The core is the app's,** with the same chips in
cartridges, also the DSP-1 to DSP-4 and the ST010 ([License](#license)). Its setting, the region, is a core option,
and is used at the next reset. The RetroPad is the standard pad, by position, and has the same buttons as the
console's own pad: B at the bottom, A on the right, Y on the left, X at the top, and L and R. Ports 1 and 2 have a
pad. A game's own saves are in the front end's save folder, in `snesemu/saves`, as the app keeps them in its own
folder. Savestates are the front end's. The clock of a cartridge that has one starts from the computer's time, as in
the app.

The menu overlay, `settings.txt` and `controls.txt` are the app's, and are not used there.

## License

snesemu's own code is MPL-2.0. The app, its libretro core and the lab also have
[snes-nec-gpl](https://github.com/emuforge/snes-nec-gpl), which is GPL-3.0-or-later, so **each of them is
GPL-3.0-or-later as a whole** ([README](../README.md#license)).
