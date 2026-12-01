# Super Nintendo Entertainment System games

snesemu runs most of the Super Nintendo games that were tried, from `.sfc` and `.smc` files and from ZIPs. It needs no
BIOS, boot ROM or other file. **It is new:** nobody has played a game to its end, and there are no
savestates yet. [Status](status.md) says what works, and what does not.

## Where it comes from

snesemu is our own implementation, written from scratch from public documentation and tests. It
is not a port of another emulator, but for one small part of how the SPC7110 chip decompresses, which is
neviksti's work. [The credits](../ATTRIBUTION.md) name what it rests on, with
our thanks to the people who found out how this console works and wrote it down.

**These people found out how this console works, and wrote it down for everybody.** They have
no part in snesemu, and it could not be there without them. Thank you:

- **Martin Korth (nocash),** for fullsnes, which nearly every part uses.
- **anomie,** for the documents on timing, DMA, the picture and the S-DSP, and **jwdonal,** for the updates to the
  last one. The Super Famicom Development Wiki keeps many of them.
- **Everybody who writes the SNESdev Wiki and the Super Famicom Development Wiki.**
- **Bruce Clark** and **Kris Bleakley,** for what they wrote about the two processors.
- **Overload, Segher and ikari_01,** for what they found out about the Cx4. Much of it was tested or measured on
  the chip.
- **Andreas Naive,** who worked out the S-DD1 from the outside, and whose work is part of what is known about the SPC7110.
- **neviksti,** for the SPC7110, and for letting everybody use his program. Part of it is ported here, and all three of its modes use that part.
- **Near and AWJ,** for what they measured and concluded about the S-DD1. **Dark Force, The Dumper, kammedo and
  Charles MacDonald,** for their work on the SPC7110.
- **undisbeliever and SnesLab,** for their pages on the picture, and those who made **SingleStepTests,** for the
  cases that both processors are tested with.

[The credits](../ATTRIBUTION.md) say what came from each of them, with the addresses. If somebody is missing
or something is wrong, please say so: that comes first.

## What we added

It has no base, so all of it is ours. Some of what it does:

- **Its own boot program for the sound processor,** found from what games do with it. No file of the
  console maker is in it ([how it was found](https://github.com/emuforge/snesemu/blob/main/crates/snesemu-core/src/boot.rs)).
- **Our own Cx4, Super FX and SA-1,** for cartridges with those chips.
- **It does nothing until something can tell.** The picture and the sound side catch up
  in one go ([how](architecture.md#doing-nothing)).
