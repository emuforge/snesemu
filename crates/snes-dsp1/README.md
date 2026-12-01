# snes-dsp1

Our own program for the DSP-1, a mathematics chip in cartridges. The chip's program and data ROM are
its maker's. **They are not used, read or rebuilt here,** not from a dump, not from the chip's test command, and
not from an emulator. All tables are made from formulas while compiling (`src/math.rs`).

**It is not enough for games that use the chip for a ground plane.** The four commands for that are missing.

## Sources

| | Used for |
|---|---|
| [fullsnes](https://problemkaputt.de/fullsnes.htm): "NEC uPD77C25 - Registers & Flags & Overview" and "BIOS Functions" | the registers, the protocol, the boards, and the commands' names |
| [SNESdev Wiki, "DSP-1"](https://snes.nesdev.org/wiki/DSP-1), as edited on 2025-02-13 | inputs, outputs, number formats, equations and cycles of eight commands, and two of the maps |

The maker's manual and emulators' code were not opened. **Where these two pages have their facts from is only partly known:**

- The wiki page names no source. All eight commands rest on it. Its number formats and cycles look as if they could be from the
  maker's documents. That was not checked, as it would mean opening them.
- fullsnes also has a wiring for LoROM with 2 MB, and names the maker's manual for it. **It was not used.** `Wiring::LargeLoRom`
  is from what games do ([how](../../docs/hw/dsp-1.md#the-place-that-games-showed)).

An owner decided that the wiki's page can be a source.

## The commands that are there

An angle is a 16-bit fraction of a turn: $4000 is 90°. (The wiki gives angles 8 bits and a unit of 1/65536 of a turn.
Both cannot be right, and all its other inputs are 16-bit, so the unit is used.) T is a fraction with 15 bits after the point.
I is an integer. H2 is the high word of a 32-bit value with one bit after the point, and L2 its low word.

| Byte | Inputs | Outputs | Equation | Error in the tests |
|---|---|---|---|---|
| $00 | a, b (T or I) | T or H2 | a b / 2^15, rounded down | none: exactly that |
| $10 | coefficient (T), exponent | the same | 1 / (a 2^e) | output times input is 1 within 2^-15, for every coefficient except 0 |
| $04 | angle, r | r sin, r cos | | at most 0.501 units |
| $08 | x, y, z (I) | L2, H2 | x² + y² + z² | none, if it fits |
| $18 | x, y, z, r | T or H2 | (x² + y² + z² - r²) / 2^15, rounded down | none: exactly that |
| $28 | x, y, z | the same unit | √(x² + y² + z²) | at most 0.5 units |
| $0C | angle, x, y (I) | x, y | x cos + y sin, y cos - x sin | at most 0.501 units |
| $1C | angles 1, 2, 3, then x, y, z (I) | x, y, z | the row (x, y, z), times the matrices for y (angle 3), x (angle 2) and z (angle 1) | at most 0.501 units |

**The error is that against the equation, after limiting it to 16 bits (32 for $08). It is not the error against
the chip,** which nothing here was compared with. How far the chip is from the equation is not known.

- **$20 and $38 are missing.** fullsnes gives them the same names as $00 and $18, and nothing more. How they differ is not known.
- **$10:** the wiki's equation can also be read as (1/a) 2^e. Its text says that it is the inverse of a number
  with an exponent, so it is 1 / (a 2^e).
- **$0C:** the equation is clear. On a screen, where y goes down, it turns counterclockwise, as the text says.
- **$1C: the wiki contradicts itself.** Its equation uses the angles 1, 2 and 3 for z, x and y, and its text says that
  they are for x, y and z. The equation is used, as it also gives an order. **This is the least certain of them.**
- **$28:** fullsnes says that it has a bug on the DSP-1 and 1A that the 1B does not have, but not what it is. There is none here.

Not known for any of them: how and when the chip rounds, its tables and how it uses them, the width and order of its
steps, what it does when a result does not fit, and what it gives for the inverse of 0. `src/math.rs` says what is done instead.

### How the results are derived

- **π** comes from Machin's formula, and the sine and cosine of 2 x 256 angles from their power series, with 60 fraction bits. They
  are kept with 30.
- **Any angle** is the sum of its two bytes, so its sine and cosine come from those of the two parts. They are within
  2 units of 2^-30, which is tested for all 65536. Quarter turns are exact.
- **Rotations** keep 12 more bits than the result between the steps, and round once at the end. Each step adds at most 2^-13 for
  its rounding and 2^-12 for the sines, so three add less than 0.0015.
- **The inverse** moves the coefficient to N, from 0.5 to below 1. 1/N is above 1 and at most 2, so half of it is the
  new coefficient, and the exponent is one higher. Only N = 0.5 would give 1.0, so it becomes 0.5 with another 1 in the exponent. The
  coefficient is at least $4000, so rounding it to the nearest changes it by at most 2^-15 of itself.
- **The square root** is the integer one, and goes up by 1 when the rest is larger than it.

## The commands that are missing

`COMMANDS` in `src/commands.rs` is the list that the code uses. For each of these, the sources give a name only. **What is missing is
the number, order, units and formats of its inputs and outputs, and its equation.** For some, there is more:

| Byte | What else is missing |
|---|---|
| $02 set up the projection | how the camera, its angles and the screen are described, and which values are kept for the other three |
| $0A data of a raster line | how it goes on from line to line, and how it ends. No source says whether it repeats |
| $06 project an object, $0E a point on the screen | as $02: both need what it sets |
| $01, $11, $21 set an attitude | which angles or values make the matrix, in which order, and its scale |
| $0D, $1D, $2D, $03, $13, $23, $0B, $1B, $2B | the matrix that $01, $11 or $21 sets, and which way it is used. The equations are then a matrix product and an inner product |
| $14 rotate an angle in 3D | which angles are turned by which |
| $0F memory test | nothing more |
| $2F ROM version | its inputs. fullsnes gives the output: $0100 for the DSP-1 and 1A, $0101 for the 1B |

General mathematics gives a perspective projection, but not which of its many forms the chip uses. Those would be invented values.

**$1F sends out the chip's data ROM and is never answered.** It is not in `COMMANDS`.

After a missing command, or $1F, every byte of data that is read is 0, the chip is always ready, and what is written is ignored. The first write after
a read is taken as the next command. **This is our own choice, not the chip's behaviour.** Where a missing command really ends is not known, so what comes after
it can be wrong. `Dsp1::log` names the first one. Its other entries are only certain up to there.

A byte that is in neither source does nothing. It is in the log too, except $80, which is known to be no command.

## The registers

`src/lib.rs` describes the protocol and its guesses, and `src/ports.rs` where the registers are on each kind of board.

Each time from the wiki is used as the first at which the next value can be exchanged. It is rounded down to master clocks, with the
chip at 8.192 MHz, and with the NTSC console's clock, on a PAL console too. 8.192 MHz is its highest clock, and the boards' clocks are not in the sources. The wiki does not say what its cycles are: that they
are the chip's is a guess. An unknown byte takes 6 cycles, like a command. Both are guesses.
