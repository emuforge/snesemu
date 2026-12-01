# Super Nintendo Entertainment System games

In a first test of 3,037 releases, 3,024 showed a picture. In 854 of them, an agent also saw that the game itself was running and answered
the directions. **This does not say that they can be played to the end.** snesemu opens `.sfc` and `.smc` files, also in ZIPs. It needs no
BIOS, boot ROM or other file. Twelve kinds of chips in cartridges are there: the Super FX, the SA-1, the Cx4, the S-DD1, the
SPC7110, the OBC1 and the S-RTC, and **since that test, the DSP-1 to DSP-4 and the ST010, which are by StackBlender.** **It is new:** nobody has played a game to its end, or listened to its
sound. Super Mario Kart and Pilotwings now have their ground.
[Status](status.md) says what works, and what does not.

## Where it comes from

snesemu is our own implementation, written from scratch from public documentation and tests. It
is not a port of another emulator, but for one small part of how the SPC7110 chip decompresses, which is
neviksti's work. **The chips for some games, such as Super Mario Kart, are a port of [StackBlender](https://stackblender.com)'s,**
and are in a [crate of their own](https://github.com/emuforge/snes-nec-gpl). With them, the packages are GPL-3.0-or-later as a whole, and snesemu's
own code stays MPL-2.0. [The credits](../ATTRIBUTION.md) name what it rests on, with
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
- **StackBlender,** who worked out what the DSP-1 to DSP-4 and the ST010 do, and published it as free software. The ones
  in snesemu's app are a port of these.
- **undisbeliever and SnesLab,** for their pages on the picture, and those who made **SingleStepTests,** for the
  cases that both processors are tested with.

[The credits](../ATTRIBUTION.md) say what came from each of them, with the addresses. If somebody is missing
or something is wrong, please say so: that comes first.

## What we added

It has no base, so all of it is ours. Some of what it does:

- **Its own boot program for the sound processor,** found from what games do with it. No file of the
  console maker is in it ([how it was found](https://github.com/emuforge/snesemu/blob/main/crates/snesemu-core/src/boot.rs)).
- **Our own chips for cartridges:** the [Super FX](hw/super-fx.md), the [SA-1](hw/sa-1.md), the [Cx4](hw/cx4.md), the
  [S-DD1](hw/s-dd1.md), the [OBC1 and the S-RTC](hw/obc1-and-s-rtc.md), part of the [DSP-1](hw/dsp-1.md), and the
  [SPC7110](hw/spc7110.md), whose decompression is ported in part.
- **Games that check a chip for us.** The games with an SPC7110 test their chip themselves when their save is empty. They found a mistake,
  and now say that all is right, also what the battery keeps, with the clock ([how](how-it-was-made.md#a-chip-that-tests-itself)).
- **Clocks in cartridges** that go on while the console is off ([how](hw/cartridges.md#a-battery-with-a-clock)).
- **It does nothing until something can tell.** The picture, the sound and the chips in cartridges catch up in one go, lines that did
  not change are not drawn again, and waits are passed. **In 11 games, the core takes about half the time that it took before this work,** with the same memory, pictures, sound and
  savestates in all 729,000 frames that were compared. These were parts of 295 games, and not whole ones. [Performance](performance.md)
  has each change, [the times](performance.md#how-much-faster-it-is) and [what was checked](performance.md#what-was-checked).
