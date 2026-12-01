# Super Nintendo Entertainment System games

snesemu runs most of the Super Nintendo games that were tried, from `.sfc` and `.smc` files and from ZIPs. It needs no
BIOS, boot ROM or other file. **It is new:** nobody has played a game to its end, and there are no
savestates yet. [Status](status.md) says what works, and what does not.

## Where it comes from

snesemu is our own implementation, written from scratch from public documentation and tests. It
is not a port of another emulator. [The credits](../ATTRIBUTION.md) name what it rests on, with
our thanks to the people who found out how this console works and wrote it down.

## What we added

It has no base, so all of it is ours. Some of what it does:

- **Its own boot program for the sound processor,** found from what games do with it. No file of the
  console maker is in it ([how it was found](https://github.com/emuforge/snesemu/blob/main/crates/snesemu-core/src/boot.rs)).
- **Our own Cx4, Super FX and SA-1,** for cartridges with those chips.
- **It does nothing until something can tell.** The picture and the sound side catch up
  in one go ([how](architecture.md#doing-nothing)).
