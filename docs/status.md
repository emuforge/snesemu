# Status

What works today, and what does not. `ROADMAP.md` says what comes next. **snesemu is new.** No
game was played to its end, and nothing was compared with a console.

## The console

| Part | State |
|---|---|
| Main processor (65C816) | All instructions. SingleStepTests' 5,080,400 cases agree in each cycle. These are not measurements of a chip. **Open:** in emulation mode, documents differ on whether the second byte of a `(d,X)` pointer wraps in its page. Here it does not, and 264 of the cases depend on it |
| Sound processor (SPC700) | All instructions, and it can stop after any cycle. SingleStepTests' 256,000 cases come from another emulator. 249,000 agree as they are. In the 7,000 of the `[dp]+Y` loads, the wait is at another cycle: here it is where Bleakley's table has it, and the test moves it. How `DIV` overflows rests only on these cases: of 120 ways that were tried, one agrees with all 1,000 of its cases |
| S-DSP | All voices, the echo, noise and envelopes, with each register in its documented step. **The table for interpolation is an approximation** (a B-spline), as no exact description was used. It can be heard in principle |
| Sound boot program | Ours. Games go back into it at `$FFC0`, `$FFC2` and `$FFC9`, and all three work |
| Picture | All modes, objects, windows, colour math, mosaic, high resolution and interlace. In 22,500 frames of 15 games, whole lines gave the same picture as dot by dot. Changes in the middle of a line take effect at the dot that comes out, which is a guess for backgrounds |
| DMA, HDMA, interrupts, timing | There, with tests from the documents' times. `bus.rs` and `dma.rs` list what is a guess |
| Cartridges | LoROM, HiROM and ExHiROM with save memory, chosen without a list of games. Where boards have their save memory is a guess. ExLoROM, and 3 MB games with a slot for a data pack, are not there |
| Controllers | Two pads. Multitap, mouse and light guns are not there |

## Chips in cartridges

| Chip | State |
|---|---|
| Cx4 | Both games ran for 90 seconds, in all 12 releases that were tried, without an instruction that it does not know. Pictures of both look right |
| Super FX | 27 of 30 releases that were tried show changing pictures. Stunt Race FX (in both releases) and Wild Trax stop early. GETBH and GETBL keep the other byte of Sreg, where fullsnes has Dreg: four games need this. Its times are partly guesses |
| SA-1 | 46 of 50 releases that were tried show changing pictures and make sound. Kirby's Dream Land 3 (in both languages) stays white. Dragon Ball Z: Hyper Dimension (in both languages) stays on its title. How its processors wait for each other is a guess |
| DSP-1 | Not joined to the core. Its crate has the eight commands that are described in public, and two that are guesses. **The four for the ground in mode 7 are missing** |
| DSP-2 to DSP-4, ST010, ST011, ST018, S-DD1, SPC7110, OBC1, clocks | Not there |

## In games

Two random samples of 240 retail files without a chip ran for 2,400 frames each (40 to 48 seconds, depending on the
console), with simple presses. 236 and 238 showed more than 10 different pictures, and none crashed. The pictures of
the first sample were looked at, small. **That they start and draw does not say that they can be played.**

## The app

It runs games, in a window, with sound, gamepads and the menu. **Savestates are not there yet:**
saving one writes an empty file, and loading says that there are none. A game's own saves are
joined, but were not tested in the app.

## Speed

Nothing was measured on its own yet. None of the shortcuts for waits in
[Architecture](architecture.md#doing-nothing) is built, and the S-DSP keeps up with the sound
processor in each cycle.

## Commandments not kept yet

[What every core has to have](https://github.com/emuforge/harness/blob/main/guides/commandments.md),
and what is missing here. Take a row out when a test shows that it is kept.

| | Missing |
|---|---|
| 1, 2 | emuforge's interface, the C API, `--core` and libretro. There is only the standalone mode |
| 5 | savestates, and rewind |
| 6 | savestates |
| 8 | the standard for its speed |
| 9 | the lab, and the public record of what games do |
