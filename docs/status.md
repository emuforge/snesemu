# Status

What works today, and what does not. `ROADMAP.md` says what comes next. **snesemu is new.** No
game was played to its end, and nothing was compared with a console.

## The console

| Part | State |
|---|---|
| Main processor (65C816) | All instructions. SingleStepTests' 5,080,400 cases agree in each cycle. These are not measurements of a chip. **Open:** in emulation mode, documents differ on whether the second byte of a `(d,X)` pointer wraps in its page. Here it does not, and 264 of the cases depend on it |
| Sound processor (SPC700) | All instructions, and it can stop after any cycle. SingleStepTests' 256,000 cases come from another emulator. 249,000 agree as they are. In the 7,000 of the `[dp]+Y` loads, the wait is at another cycle: here it is where Bleakley's table has it, and the test moves it. How `DIV` overflows rests only on these cases: of 120 ways that were tried, one agrees with all 1,000 of its cases |
| S-DSP | All voices, the echo, noise and envelopes, with each register in its documented step. **The table for interpolation is an approximation** (a B-spline), as no exact description was used. It can be heard in principle |
| Sound boot program | Ours. Games go back into it at `$FFC0`, `$FFC2` and `$FFC9`, and all three work. That it does not clear the direct page from `$FFC9` on is a guess |
| Picture | All modes, objects, windows, colour math, mosaic, high resolution and interlace. In 255 games, also all with a chip that is there, whole lines gave the same picture as dot by dot, and the same sound and memory, for 1,500 frames each (`2dc121c`). Changes in the middle of a line take effect at the dot that comes out, which is a guess for backgrounds |
| DMA, HDMA, interrupts, timing | There, with tests from the documents' times. `bus.rs` and `dma.rs` list what is a guess |
| Cartridges | LoROM, HiROM and ExHiROM with save memory, and LoROM with 3 MB and a slot for a data pack, chosen without a list of games. Where boards have their save memory is a guess. **The slot is always empty.** ExLoROM is not there |
| Savestates | All of the console and each chip. Tests compare consoles that go on from one with ones that were never saved. In the app, they were tried with two games, one of them with a chip from StackBlender |
| Controllers | Two pads. Multitap, mouse and light guns are not there |

## Chips in cartridges

| Chip | State |
|---|---|
| Cx4 | All 12 releases that were tried show changing pictures, for 2,400 frames (`362375d`). In earlier runs of 90 seconds, no instruction came that it does not know. Pictures of both games look right |
| Super FX | All 30 releases that were tried show changing pictures (`362375d`). Stunt Race FX (two releases) and Wild Trax go on since [TIMEUP](how-it-was-made.md#timeup-and-the-cartridges-line) shows only the console's own timer. GETBH and GETBL keep the other byte of Sreg, where fullsnes has Dreg: four games need this. Its times are partly guesses |
| SA-1 | All 50 releases that were tried show changing pictures (`362375d`). Kirby's Dream Land 3 (in both languages) goes on since [BW-RAM](how-it-was-made.md#bw-ram) is only protected while both sides have their writes off. Dragon Ball Z: Hyper Dimension shows few pictures with the script's presses, [and more without them](how-it-was-made.md#when-the-script-is-the-cause). **The SA-1 never waits for the main processor:** the core does not tell it when that uses the same memory. How long its other waits are is partly a guess |
| DSP-1 to DSP-4, ST010 | **The app and the lab have [StackBlender's chips](../ATTRIBUTION.md#the-chips-in-the-apps),** as a Rust port in a crate of its own. [Its README](https://github.com/emuforge/snes-nec-gpl#the-chips) has what is missing or wrong in each. **They were run with all 38 releases that have one** ([results](hw/dsp-1.md#with-stackblenders-chips)): none of the 36 with a DSP used a command that is not known, and both with an ST010 used a port that is not known. All chips answer at once, and how long the real ones take is not there. Telling a DSP-4 from a DSP-1 is a guess. **The core without that crate** has a part of the [DSP-1](hw/dsp-1.md), and refuses the others |
| S-DD1 | All 5 releases that were tried show changing pictures and make sound (`6ac98a1`). Pictures of both games look right, small. Its speed, and how it sees a DMA, are guesses in part |
| SPC7110, RTC-4513 | [The games' own test](hw/spc7110.md#the-games-own-test) says that all is right, also the save memory and the clock after being off, in all 5 files (`6ac98a1`). **With an empty save memory, that test comes first,** and the console has to be turned off and on twice. Then two of the games come to their menus, and *Tengai Makyou Zero* (three files) asks for the date and the time. Nothing after that was seen. How many bytes are skipped in modes 1 and 2 is partly a guess. If a game shows wrong tiles, that is the first thing to look at |
| OBC1 | Both releases show changing pictures and make sound (`2dc121c`). **The game needs a Super Scope,** which is not there |
| S-RTC | The one release that was tried asks for the date and the time (`2dc121c`). Nothing after that was seen. What most of its bytes mean is not known |
| ST011, ST018 | Not there, and not planned. They have a whole shogi engine of their maker's |

Unless something else is said, each ran for 2,400 frames (40 to 48 seconds, depending on the console) with simple presses. The OBC1 and the S-RTC had 3,600.
"Changing pictures" is more than 10 different ones, and for the Cx4, the Super FX and the SA-1 more than 60, but for Dragon Ball Z: Hyper Dimension, which showed 48 in two releases.

## In games

**The first full sweep** (`e9b2ae5`, 2026-12-01) has 3,037 releases of 2,121 licensed retail games. Each ran for 60 of the console's seconds with
presses that the lab makes. [Each game's result](https://emuforge.org/emulators/snesemu/compatibility/) is on the site.

| How far a release got | Releases |
|---|---|
| **In game:** the directions change what happens, and an agent saw that the picture was of the game | 854 |
| **Responds** to the controls, which can be in a menu | 1,417 |
| It shows a picture | 753 |
| Nothing: 9 were refused for a chip that is not there, and 4 ran without a picture | 13 |

None crashed or hung. **This does not say that a game can be played,** and none is listed as playable. A sweep of the build before, with
nearly the same games, gave the same result for each release that was in both, but for *Tintin in Tibet*. That game's country code was changed in between.

Agents looked at all pictures that can be public, and at those of the 2,184 releases in which the directions did something. The main agent then looked at 84
of the "in game" ones, chosen at random, and all were of the game. Where it was not clear, a release was left out of "in game".

**These were seen:**

- In this sweep, *Jumpin' Derby* had stripes in the pale parts of its pictures, and most of its text was missing. [Its cause was found
  after it](how-it-was-made.md#a-dma-that-was-cut-off). Since then, its text can be read. The race was not looked at again.
- In this sweep, the ground was missing in races of *Super Mario Kart* (seen in the European release) and *Battle Racers*, as the core's own DSP-1 does not
  have the commands for it. It is there since the app and the lab have [StackBlender's chips](#chips-in-cartridges). The results are from before that.

**These were seen, and not looked into:**

- *Emit Vol. 2* and *Daibakushou Jinsei Gekijou: Ooedo Nikki* make no sound in 2,400 frames.
- *Kishin Douji Zenki: Tenchi Meidou* shows no picture. After its upload, the game writes `$10` to port 1 again and again. The sound
  program clears the ports in a loop (`$F1` = `$31`) and reads all four 5 to 14 cycles later. Port 1 is always `$10` again by then, and neither side goes
  on. It was the same in four builds from `ece0887` to `a7205b4`. What went wrong before this is not known.
- *Kawa no Nushi Tsuri 2* showed only 15 different pictures in 3,600 frames, in an earlier build.
- *Star Fox* and *Vortex* show many more pictures if reading the lower byte of the Super FX's status also ends its interrupt. **No document
  says that, so it is not done.**

## The app

It runs games, in a window, with sound, gamepads and the menu. It has savestates, a game's own saves and the clock's time
from the computer. **Nobody has played a game in it, or listened to its sound.**

Its Linux packages (`2dc121c`) start on AlmaLinux 8 and Debian. Their app was driven with real key presses, on a hidden screen
without a window manager: the menu, saving and loading a state, loading it again after a restart, fast forward, a screenshot
and Quit, which asks first. A damaged state, a file that is no game and a game with a chip that is not there
were handled, each with the reason. *Tengai Makyou Zero* went through
[its own test](hw/spc7110.md#how-to-see-it) over three starts of the app, up to its title. Star Fox ran for 1,200 frames in 20.03
seconds, with none late and no gap in the sound. **Not tried:** gamepads, whether fullscreen fills the screen, changing the
controls, Wayland, and most of the settings.

## Speed

**In 11 games, the core takes about half the time that it took before the speed work.** [Performance](performance.md) says what is
done, what was measured and checked, and what did not help. The frames of
parts of 295 games were the same as in the build from before this work. **Whole games were not compared,** and nobody has listened to the new sound.
Frames without a picture or sound are not used by the core yet.

## Commandments not kept yet

[What every core has to have](https://github.com/emuforge/harness/blob/main/guides/commandments.md),
and what is missing here. Take a row out when a test shows that it is kept.

| | Missing |
|---|---|
| 1, 2 | emuforge's interface, the C API, `--core` and libretro. There is only the standalone mode |
| 5 | rewind |
| 6 | savestates are there, with tests with random programs. With games, only two were tried |
| 8 | the standard for its speed |
