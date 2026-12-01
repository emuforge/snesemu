# The DSP-1

The DSP-1 is a chip for mathematics in cartridges, an NEC processor with a program and data of its maker.
Super Mario Kart and Pilotwings have one. Games send it a command with some numbers, and get the results.
**Its program and data are not here, and were not used or rebuilt:** not from a copy, not from its test
command that sends out its data, and not from an emulator. Eight of its commands are described in public. Our
own program does those with ordinary mathematics.

**It is not enough for games that use the chip for a ground plane in [mode 7](picture.md#mode-7), and the core
does not use it yet.** The four commands for that are missing. A game with a DSP is
[refused](cartridges.md#chips). The header also does not say which of four DSPs a cartridge has. snesemu has
no list of games, so this has no answer yet.

It is in `crates/snes-dsp1`. Its [README](../../crates/snes-dsp1/README.md) has every equation, the errors,
and how the results are derived.

| | Used for |
|---|---|
| **fullsnes,** "NEC uPD77C25 - Registers & Flags & Overview" and "BIOS Functions" | the registers, the protocol, the boards, and the commands' names |
| **The SNESdev Wiki's "DSP-1",** as edited on 2025-02-13 | the inputs, the outputs, the number formats, the equations and the cycles of eight commands |

An owner decided that the wiki's page can be a source. It does not name its own.

## What is there

Numbers are 16 bits. An angle is a fraction of a turn: `$4000` is 90°.

| Command | Inputs | What it gives |
|---|---|---|
| `$00` | a, b | a × b / 2^15 |
| `$10` | a number and an exponent | its inverse, as a number and an exponent |
| `$04` | an angle and r | r × sine, and r × cosine |
| `$08` | x, y, z | x² + y² + z², in 32 bits |
| `$18` | x, y, z, r | (x² + y² + z² − r²) / 2^15 |
| `$28` | x, y, z | the square root of x² + y² + z² |
| `$0C` | an angle, x, y | the point, turned in two dimensions |
| `$1C` | three angles, x, y, z | the point, turned in three dimensions |

**The crate also answers two more commands, which are guesses.** fullsnes gives `$20` the same name as `$00`,
and `$38` the same as `$18`, and nothing more. The crate answers them in the same way. How they differ is not
known.

**How exact is it?** Each result is compared with its equation in floating point, worked out separately, for
50,000 random inputs and many edge values. `$10` is compared for every number but 0. `$00`, `$08` and `$18`
are exactly what their equation says, rounded down, if it fits. `$04`, `$0C` and `$1C` are at most 0.501 of
the last digit away from it, and `$28` at most 0.5. With `$10`, the result times the input is 1, with an error
of at most 2^-15. **This is the distance from the equation, and not from the chip.** How the chip rounds,
which tables it uses, and what it gives when a result does not fit are not known. Nothing was compared with
one. For results that do not fit, the nearest value that fits is used, which is a guess. `$1C` is the least
certain. The wiki's equation and its text have the angles in another order. The equation is used.

All tables are made from formulas when the emulator is compiled, with whole numbers only: π by Machin's
formula, and the sines and cosines by their power series.

## How a program talks to it

There is one data register of 16 bits (DR) and a status (SR). **A command is one byte, and each number is two
bytes, the lower one first.** In the status, bit 7 (RQM) says that the chip waits for the main processor. Bit
4 says that the first half of a number has gone through, and bit 2 that the next value has only one byte.

**For example,** command `$00` multiplies 0.5 by 0.25. Its numbers have 15 bits after the point:

| | Main processor | The chip |
|---|---|---|
| 1 | waits until bit 7 of the status is 1, and writes `$00` | takes the command. It is busy for 6 of its cycles |
| 2 | waits until bit 7 is 1, and writes `$00` and `$40` (0.5) | has the first number, and is busy for 12 cycles |
| 3 | waits, and writes `$00` and `$20` (0.25) | has the second number. It is busy for 4 cycles, and then has the result in DR |
| 4 | waits, and reads `$00` and `$10`, which is 0.125 | busy for 4 cycles. After that, DR has `$80` |

**The chip cannot tell a read from a write.** Any complete value lets it go on. So a read while it waits for a
number takes what DR has as that number. A write while it gives its results counts as a read. `$80` is in DR
when it waits for a command. It is not a command, so if a program reads too much, nothing starts.

**The times are guesses in part.** The cycles come from the wiki, which does not say what they are. Here they
are the chip's own, at its highest speed of 8.192 MHz. The boards' real speeds are in neither source. This
gives the shortest time that could fit. If a program uses a value while the chip is busy, it only changes DR,
which is a guess.

The chip uses no ROM or RAM of the cartridge, and has no interrupt. It does nothing between accesses, so it
can wait for any time. The crate also knows where its two registers are on the kinds of boards in fullsnes
(`ports.rs`).

## What is missing, and why

**19 commands have only a name in public.** Their number of inputs and outputs, their order, units and
formats, and their equations are not described:

| Commands | What is missing above all |
|---|---|
| `$02` sets up the projection | how it describes the camera and the screen, and what it keeps for the next three |
| `$0A` gives the data for a line of mode 7 | how it goes on from line to line, and how it ends |
| `$06` projects an object, `$0E` finds a point on the screen | both need what `$02` keeps |
| `$01`, `$11`, `$21` set an attitude | which angles or numbers make its matrix, in which order, and how large it is |
| `$0D`, `$1D`, `$2D`, `$03`, `$13`, `$23`, `$0B`, `$1B`, `$2B` use one of these matrices | the matrix itself |
| `$14` turns an angle in three dimensions | which angle is turned by which |
| `$0F` a memory test, `$2F` the version | the test's inputs and outputs. For the version, fullsnes has the result, and not the inputs |

**General mathematics has many forms of a perspective projection. Which one the chip uses is the question.**
Writing one of them without knowing would be invented, so it is not done. `$1F` sends out the chip's data. It
is never answered, as that is its maker's.

After a missing command, each byte of data that is read is 0, and the chip is always ready. What is written
does nothing. The first write after a read is taken as a new command. This is our own choice, so that a game
does not wait forever. Where the real command would end is not known, so what comes next can be wrong. The
chip keeps a log of the commands that came, and of the first missing one, for reports.

**A way forward** is to run games with the chip and look at what they send, from outside: which commands, how
many values, and in which ranges. That does not give the answers, so public documents and games alone are not
enough for exact results. [How it was made](../how-it-was-made.md#what-is-still-not-known) has the other open
questions.
