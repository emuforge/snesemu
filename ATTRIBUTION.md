# Attribution

**snesemu is our own implementation, written from public documentation and tests,** and not a port of
an emulator. **One small part is ported,** and named below. This code is MPL-2.0 (`COPYING`). The apps also have
chips under the GPL, by StackBlender, which are [named below](#the-chips-in-the-apps). It is not called a clean
room: AI agents wrote it with a person, and what
they learned in their training cannot be ruled out. The way it is made is in
[the harness](https://github.com/emuforge/harness/blob/main/guides/from-scratch.md).

It rests on the research of many people. They have no part in snesemu: please report its
problems here, and not to them.

## Not used

- The source of any other emulator of this console, for the code in this repository. The apps have [chips that are ported](#the-chips-in-the-apps).
- The console maker's manuals and development kits, which are confidential.
- The sound processor's boot ROM, the programs and data in cartridges' chips, and
  disassemblies of any of them.

## What is ported

**The SPC7110's decompression in mode 0, and the arithmetic coder with its table, which all three modes
use** (`crates/snes-spc7110/src/mode0.rs`), are a port of **neviksti's** `DecompTest.c`, which he linked on 2008-07-11 in <https://forums.nesdev.org/viewtopic.php?t=4106>. On
2008-07-14 he wrote there of his decompressor: "Do with it as you please." His words in full, the file that was
used and what came from it are in `crates/snes-spc7110/ATTRIBUTION.md`. It builds on the work of **Andreas
Naive** and others in that thread. His later files, for modes 1 and 2, were not used. The rest
of these two modes is our own, from fullsnes' description.

## The chips in the apps

**The DSP-1, DSP-2, DSP-3, DSP-4 and ST010 in the app and the lab are the work of
[StackBlender](https://stackblender.com).** They are in a crate of its own, [snes-nec-gpl](https://github.com/emuforge/snes-nec-gpl). It
is a Rust port of StackBlender's C++ chips, copyright StackBlender LLC, under the GNU General Public License, version 3 or
later. [Its credits](https://github.com/emuforge/snes-nec-gpl/blob/main/ATTRIBUTION.md) name each project and commit, what was changed,
and what StackBlender says about how the chips were made. It calls that "clean room". We did not check that, and do not call the port one.
StackBlender has no part in snesemu: please report problems here. Thank you for working out what these chips do, and for publishing it as free software.

**With this crate, what is built from `apps/` is GPL-3.0-or-later as a whole** (`licenses/GPL-3.0.txt`). The code in this repository stays
MPL-2.0. `crates/` does not depend on that crate. Those who wrote the port did not write code here, and those who write code here do not
read it. What lies between them is `nec.rs` in the core. The partial DSP-1 in `crates/snes-dsp1` was written before, from public documents.

## Documentation

Our thanks to everybody who found out how this console works and wrote it down. The comments of
each module name what each rule rests on, and where documents differ. The ones that are used the most:

- **fullsnes** by Martin Korth (nocash), <https://problemkaputt.de/fullsnes.htm>: nearly every part. **All of the OBC1 and the S-RTC rest on it,**
  and so do the SPC7110's modes 1 and 2, and the map of cartridges with a slot for a data pack.
- **The Super Famicom Development Wiki,** <https://wiki.superfamicom.org/>, which is based on
  **anomie's** documents: timing, DMA, the registers, the picture, and the SA-1.
- **The SNESdev Wiki,** <https://snes.nesdev.org/wiki/>: timing, registers, the sound processor and its
  upload protocol, the S-DSP, cartridges, and the DSP-1's commands.
- **anomie's S-DSP document,** with jwdonal's updates:
  <https://gist.github.com/nyanpasu64/a0d916ce6924912a7116682bf778e9a0>.
- **The W65C816S data sheet** of the Western Design Center, and **Bruce Clark's** pages on the
  65C816, <http://www.6502.org/tutorials/65c816opcodes.html>.
- **Kris Bleakley's "SPC700 Commands",** for the sound processor's cycles.
- **For the Cx4:** Overload and Segher's "Capcom CX4", and ikari_01's notes and measurements,
  <https://forums.nesdev.org/viewtopic.php?t=14647>.
- **For the S-DD1: Andreas Naive's** description of its algorithm, with its tables, which he worked out from
  the chip, <https://wiki.superfamicom.org/s-dd1>. He credits Dark Force, The Dumper and Dejap. And what **Near**
  and **AWJ** measured and concluded about its memory map and its DMA, in the SNESdev forums.
- **For the SPC7110:** <https://wiki.superfamicom.org/spc7110> by **Dark Force, The Dumper and kammedo**. **Charles
  MacDonald** looked at its memory map on a console. **neviksti** measured how it is read. For its clock,
  **Epson's** data sheet of the RTC-4513.
- **For brightness and mosaic:** undisbeliever's and SnesLab's pages on them.

**What games do** is a source too, from outside: where they go back into the sound boot program
(`crates/snesemu-core/src/boot.rs`), which register the Super FX's GETBH and GETBL use, what TIMEUP shows,
when the SA-1's BW-RAM is protected, where the DSP-1 is in large LoROM cartridges, and that the SPC7110's data port gives nothing at first.
The games with an SPC7110 have a test for the chip. It was run, and only what it read and wrote was looked at.

## Test data

These are used to test the processors, and are not in this repository:

- **SingleStepTests' 65816 tests,** <https://github.com/SingleStepTests/65816>, MIT, at
  `307c63f5673c8c6b861c52f71ddb89212a227480`.
- **SingleStepTests' SPC700 tests,** <https://github.com/SingleStepTests/spc700>, MIT, at
  `67d15f492b2740964abd4efd1229e0ec9c342228`.

## Crates

The tests use `serde` and `serde_json` (MIT or Apache-2.0). For savestates, the core uses forge's `forge-state`.
It uses no other crate that is not its own.

**The app uses [forge](https://github.com/emuforge/forge),** emuforge's shared parts, which is MPL-2.0.

- The menu's font is from `font8x8` by Daniel Hepper, in the public domain.
- The player's time, for cartridges with a clock, is read with `jiff` (MIT or the Unlicense).
- **The `pulseaudio` crate** by Colin Marc, MIT, makes and reads the messages for PulseAudio and PipeWire,
  in forge's sound on Linux: <https://github.com/colinmarc/pulseaudio-rs>.
- The gamepad mappings that `gilrs` has are from the SDL game controller database.
- This software is based in part on the work of the Independent JPEG Group (through the
  `jpeg-encoder` crate, which writes screenshots).
