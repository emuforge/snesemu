# Performance

snesemu does less work for each frame where that cannot change anything. **What it puts out has to be the same
to the last bit:** memory, the picture, sound and savestates. It is not a trade of accuracy for speed. No
shortcut knows any game, and none needs a special kind of CPU or a setting. It is all safe Rust, without
generated machine code. [nesemu](https://github.com/emuforge/nesemu/blob/main/docs/performance.md) and
[mdemu](https://github.com/emuforge/mdemu/blob/main/docs/performance.md) did this first, and most of the ideas are from there.

## The idea

**Find out when something can next be seen, and do nothing exactly until then.** Each part says how long it can
be left alone. That time can be too early, which only costs time. **It is never too late.** An access, an
interrupt or anything else that could bring it forward ends it, and it is found again. What is found ahead is
not in a savestate. [Architecture](architecture.md#what-is-left-behind) has the basis of this, which was there
from the start: the picture, the sound side and the chips in cartridges catch up only when something could tell.

**A profile came first,** of 11 games that were seen in play or in moving scenes. In games without a chip, the sound side took about
40% of the time in most, the backgrounds 15 to 19%, and the main processor 20 to 25%. In *Mega Man X2*, about 26% was only for
reaching the Cx4. In *Star Fox* and *Doom*, about 17 to 20% was around the Super FX and its events. **Each idea was counted
in games before it was built,** where that was possible.

## Sound

| What is done | Why the result is the same |
|---|---|
| **The S-DSP is behind the sound processor,** and makes up to 64 samples at once. Before, it did one of its 32 steps in each cycle | It says which memory it could use for 64 samples ahead: pages for the voices (tracked in 256-byte read/write flag tables), and exact bytes for the echo. It catches up before a change of any of these, and before any use of what the echo could write. The same value again changes nothing where it only reads. Random tests check that it uses nothing else |
| **It catches up for few uses of its registers.** Many instructions read an address before they write it, and many music programs write the same values again and again | Only ENDX, VxENVX and VxOUTX change by themselves, so reading another register cannot tell. Only a write that could do something counts. KON always can, as it keys on again. Only some registers decide which memory is used. A random test writes all others meanwhile |
| **Voice mixing, Gaussian interpolation, BRR decoding and FIR echo work in blocks** with packed four-weight Gaussian rows, specialized unmodulated voice loops, skipped silent/zero-tap work, hoisted BRR shift/filter selection, and direct output emission | Every sample uses the same 15-bit Gaussian weights, clamping, wrapping and BRR nibble math as step-by-step execution; unit tests and bit-exact comparisons verify all samples |
| **With an echo of one entry, only the echo goes sample by sample.** Two of the 11 games use that, and had a block for each sample | Each sample reads what the last one wrote. The voices do not, and if one does read it, the exact steps are used |
| **The sound processor uses a flat 256-way dispatch and does whole instructions** whenever there is time for the current opcode's maximum cycle count (up to 12 cycles) | **There is no second copy of what an instruction does.** Each opcode has a function made from the code for single cycles, with the opcode fixed, so that the compiler leaves out all the choices. A test checks `max_cycles` and compares whole-instruction execution against single cycles across all 256 opcodes |
| **Its waits are passed,** for a timer or for a port. When it goes back with the same registers, and nothing has changed, it does the same again | A write of the same value is no change. A read of what the S-DSP can change is one, and so is a timer that had counted. Timers say when they next have something, and ports only change between two calls. A round can go back several times: copies are compared after 1, 2, 4 and more steps back |

**How much a wait helps depends on the game's music program.** It could pass 79% of the sound processor's cycles in *Donkey Kong Country*,
54% in *Super Castlevania IV*, 43% in *Aladdin*, 30% in *Mega Man X2*, and 0 to 8% in the other seven. Those change something nearly
all the time. What a music program reads and writes was logged. No program was disassembled, as some are the console maker's.

A test runs 120 random programs that play, use the echo, wait, read registers and change themselves, beside the
exact code. It compares what the main processor sees, all samples, the processor and the states.

## The main processor

| What is done | Why the result is the same |
|---|---|
| **WAI is passed** up to the next time that something is due. In *Donkey Kong Country*, 38% of the processor's cycles were in it | Neither interrupt is active, and until then each of its cycles does nothing but take 6 clocks |
| **Loops that wait are passed.** When the processor is as it was before, the next time around is run and recorded. If it and main memory are then as they were, its steps are passed | It may read main memory, the cartridge's own ROM and RAM, ROM that a chip leaves alone, `$4212` (HVBJOY), `$4210` (RDNMI when clear), SA-1 waiting registers/shared memory, and Super FX status (`$3030`, and 16-bit `$3030`/`$3031` when its IRQ is clear). No DMA may be started, and no HDMA may write to memory. It may write to main memory and undo that, as calls do. For Super FX status loops, all possible values of the status byte (32 or 256, cached for 32 loop shapes) are checked to prove the loop repeats identically until status changes. **Each step in which something could be due is run as ever,** clamping to the next H-blank edge, NMI, SA-1 wake time, Super FX status change, refresh, HDMA or frame end |
| **One packed 8 KB page table** holds each 4 KB page's kind, mapping and clock speed, with direct inline ROM reads and word fetches | Replaces separate 16 KB mapping and 2 KB speed tables. Chip-owned ROM pages check chip ownership inline instead of rebuilding the table. Time, cycles and the open bus are identical to two byte reads, and a random test compares them |
| **Idle HDMA scanline pauses are skipped** when no HDMA channel is active (`$420C` is zero) | When `$420C` is written non-zero, the current line's HDMA cycle is restored if the write cycle started before the HDMA time, keeping mid-line enables exact |

A test runs 24 random programs on each of 12 kinds of cartridges, with waits, interrupts, HDMA, loaded states and
resets. It compares the picture, sound and states with running each step, and checks that each kind passed waits.

## The picture

| What is done | Why the result is the same |
|---|---|
| **Tiles are read once for their 8 lines,** and those without a pixel are skipped in one word check. In four games that were counted, 40 to 71% of the tile rows had none. Rendering writes directly into the frame buffer, mixes low-resolution layers branchlessly, and draws Mode 7 BG1 without an intermediate texel buffer. Offset-per-tile and modes 5 and 6 still go the older way | Each layer remembers what its tiles were read with. Any change of that, or of VRAM, makes it read them again. Direct rendering and branchless mixing compute the exact same colours as the per-dot path |
| **A line that has not changed is not drawn again** ([how](hw/picture.md#when-it-is-drawn)). 23 to 76% of the shown lines had the same inputs in ten games, and 2% in *F-Zero*, which moves nearly all of them | OAM, CGRAM, VRAM and PPU registers track changes on writes instead of copying and comparing whole tables on every line. Lines that are drawn in pieces, interlaced pictures and loaded states do not count |
| **Math with the fixed colour is a palette** of 512 colours, so that each dot is looked up once | The result only depends on the colour and whether math applies. The palette knows what it was made from |

Tests compare all three with the exact way, in all modes, with random changes, regions, interlace, high resolution,
frames without a picture, states and resets. The kept lines need about 155 KB more memory.

## Chips in cartridges

| What is done | Why the result is the same |
|---|---|
| **ROM and RAM that a chip leaves alone are used directly:** with the Cx4, the Super FX, the SA-1 (only ROM), the S-DD1 and the SPC7110 | A chip only takes memory or changes banks after a write to its registers, and the core looks at that right after it. Finding out late that it gave memory back only means asking it once more. A random test compares each kind with asking the chip |
| **The SA-1's loops that wait are passed,** and it reports when it next wakes so the main processor can pass loops polling it. 79 to 97% of its steps were in such loops, in the games that were counted | [Nothing was written or read that changes by itself](hw/sa-1.md#how-the-core-uses-it). Writes by the main processor and DMA, and the timer, end it. A test runs 2,600 random programs, and looks at the chip's interrupt clock by clock |
| **The Super FX runs ahead** of its next event, looks up status changes by binary search on packed timestamps, and serves status polling even when its IRQ is masked. Any of its instructions can be followed by `STOP`, so it had 12,065 events a frame in *Star Fox* and 6,716 in *Doom*. Only about 2 and fewer than 1 of them changed its interrupt | [It never ends a `STOP` ahead](hw/super-fx.md#when-it-runs), and goes back before anything could tell. Plain instructions skip undo logging, and prefix status tracking is enabled only while the main processor polls the high status byte. A test compares 132,000 values of its status with going to each time |
| **The SA-1 keeps a 16-entry direct-mapped ROM page cache,** and **the Super FX fetches directly from contiguous loaded cache windows** with hoisted bus-conflict checks and one-jump opcode dispatch | The SA-1 cache is cleared when bank mappings change, and the Super FX cache window is recomputed when `CBR` changes or lines load (with a guard for unaligned damaged states). Tests check bank changes, damaged states, and every instruction |

## The app

Each frame's colours were made one at a time. Now red, green and blue are made together, for a whole row in one simple
loop. In a small program that only did this, it took 12.5 µs a frame in place of 58 µs. A test compares all 32,768 colours.

**On Linux, the app's sound goes to PulseAudio and PipeWire through forge's own small client.** The library it used
before cleared 1 MiB before each read of the sound server's messages, and asked the server for the time after each
request. In *Super Mario World* on a hidden screen, the old app made 471 of these reads a second. The new one makes one
read and one write for each of the 94 requests a second. The core and its sound are the same. Its
CPU time was not measured in snesemu, and the times below are from before it. The sound was not judged by ear, and its delay was not measured.

## What was checked

**Each frame was compared with the build from before this work** (`4d88581`): main memory, what the battery keeps, the picture,
sound, and the savestate. Each run started when the console was turned on, and had up to 2,700 frames:

- **383 runs of 295 games, 729,000 frames: all the same.** 136 of the games have a chip: 50 with an SA-1, 36 with a DSP, 30 with a Super FX, 6 with a
  Cx4, 5 with an SPC7110, 4 with an S-DD1, and 5 others. The rest are a random sample of releases without one, for NTSC and PAL. The
  buttons followed a script or looked random. In 81 of the runs no button was pressed, and 16 were on the other region's console. Both
  builds refuse three more runs, of two games whose chips are not there.
- **Savestates were loaded in the middle of all 383 runs,** after something else had run, and each of the next 60 frames was compared. It found
  nothing wrong, but for what `snesemu-dev` itself compared: in games with a clock, what the battery keeps has the time when the clock was last
  read, and loading takes that again. The older build did so too.
- **The new build was also compared with itself and `Console::set_exact`,** in 29 runs. All were the same. Chips in cartridges have no exact
  switch. Their crates' tests compare them with going step by step.
- **`tools/check.sh` passes.** SingleStepTests' cases all agree again, in release builds: 5,080,400 for the 65C816,
  and 256,000 for the SPC700, which check its single cycles.

**For the follow-up optimization pass (`acf2845` to `c693c66`),** each change was checked against `acf2845`:

- **4,342 runnable ROMs in a 4,640-file library sweep (`builds.py sweep`, 300 frames each with random inputs): 4,342 of 4,342 matched**
  in final main memory and battery RAM hashes (287 refused identically by both builds; 11 non-game chip firmware ZIPs had no `.sfc` or `.smc`).
  The sweep caught one edge case where writing `$420C` on the cycle crossing the HDMA boundary dropped HDMA for that line; it was fixed and covered by a unit test.
- **18 representative games compared frame by frame (`builds.py compare`):** 18 of 18 matched in memory, picture, sound and savestate across both 1,200 random-input frames and 3,600 play-script frames (86,400 frames total).
- **Mid-run savestate reloads (`builds.py reload`) and `--exact` (`Console::set_exact`)** on those 18 games: 18 of 18 matched with zero differences.
- **`tools/check.sh` passes** (format, clippy, all workspace tests including register/chip wait-loop equivalence and 256-opcode SPC700 `max_cycles` tests, license checks, and `forge-docs check`).

**These are parts of games, and not whole ones,** and games use little of what a console can do. So what is found
ahead has tests of its own, as the tables above say.

## How much faster it is

**Both tables compare snesemu only with its own older build:** `4d88581`, from before all of this work, and the
code of `9f18482`, which has all of it. Both ran on the same computer, with an AMD Ryzen 9 5950X, Linux and the `powersave` governor.

### The core, for each frame

| Game | Has | `4d88581` | `9f18482` | Now takes |
|---|---|---|---|---|
| Mega Man X2 (USA) | Cx4 | 0.95 ms | 0.32 ms | 34% |
| Super Ghouls 'N Ghosts (Europe) | | 0.72 ms | 0.31 ms | 44% |
| Doom (USA) | Super FX | 2.21 ms | 0.97 ms | 44% |
| Contra III: The Alien Wars (USA) | | 0.73 ms | 0.33 ms | 46% |
| Kirby Super Star (USA) | SA-1 | 1.91 ms | 0.93 ms | 49% |
| Donkey Kong Country (USA) | | 0.63 ms | 0.31 ms | 50% |
| Aladdin (USA) | | 0.71 ms | 0.35 ms | 50% |
| Star Fox (USA) | Super FX | 1.91 ms | 0.99 ms | 52% |
| Super Castlevania IV (USA) | | 0.61 ms | 0.32 ms | 52% |
| Earthworm Jim (USA) | | 0.84 ms | 0.49 ms | 59% |
| F-Zero (USA) | mode 7 | 0.79 ms | 0.50 ms | 64% |

**The geometric mean is 49% of the time, so the core is about twice as fast in these games.** It is the CPU time that
one CPU core takes for a frame, on average over 1,200 frames from frame 2,400 on (600 from frame 3,000 in *Star Fox*). `snesemu-dev` presses
the same buttons in both builds. Pictures from these frames were looked at: they are from play, or from scenes that move.
Forge's `builds.py times --quiet` ran both builds in turns, and ran again what other work on the computer disturbed. The
lowest of three rounds counts. A copy of the new build was timed against itself first: they differed by 0.1% on average, and by 2% at most. In each
game, main memory and what the battery keeps were the same in both builds at the end.

### Follow-up pass (`acf2845` to `c693c66`)

Comparing `acf2845` and `c693c66` on the same AMD Ryzen 9 5950X, Linux, `powersave` governor, with `builds.py times --quiet --rounds 3` (`--plays 3600 --skip 2400`, `--skip 3000` for *Star Fox*). A self-vs-self run of `c693c66` had a geometric mean of `1.000` (2.4% maximum difference on a single short-frame game):

| Game | Has | `acf2845` | `c693c66` | Now takes |
|---|---|---|---|---|
| Kirby Super Star (USA) | SA-1 | 0.443 ms | 0.237 ms | 53% |
| Star Fox (USA) | Super FX | 0.980 ms | 0.740 ms | 76% |
| Super Metroid (Japan, USA) | | 0.260 ms | 0.223 ms | 86% |
| Super Mario Kart (USA) | DSP-1 | 0.287 ms | 0.247 ms | 86% |
| Mega Man X2 (USA) | Cx4 | 0.200 ms | 0.173 ms | 87% |
| F-Zero (USA) | mode 7 | 0.203 ms | 0.177 ms | 87% |
| Contra III: The Alien Wars (USA) | | 0.157 ms | 0.137 ms | 87% |
| Super Mario World (USA) | | 0.273 ms | 0.240 ms | 88% |
| Chrono Trigger (USA) | | 0.200 ms | 0.177 ms | 88% |
| Super Mario World 2: Yoshi's Island (USA) | Super FX 2 | 0.597 ms | 0.530 ms | 89% |
| Earthworm Jim (USA) | | 0.360 ms | 0.327 ms | 91% |
| Aladdin (USA) | | 0.110 ms | 0.100 ms | 91% |
| Doom (USA) | Super FX 2 | 0.943 ms | 0.860 ms | 91% |
| Super Castlevania IV (USA) | | 0.313 ms | 0.287 ms | 92% |
| Super Mario RPG (USA) | SA-1 | 0.493 ms | 0.457 ms | 93% |
| Street Fighter Alpha 2 (USA) | S-DD1 | 0.367 ms | 0.340 ms | 93% |
| Super Ghouls 'N Ghosts (Europe) | | 0.173 ms | 0.163 ms | 94% |
| Donkey Kong Country (USA) | | 0.310 ms | 0.293 ms | 95% |

**The geometric mean is 86% of `acf2845`'s time across all 18 games** (85% across the 11 games in the first table), with every game faster. Across all 4,342 runnable ROMs in the 300-frame parallel library sweep (`--jobs 16`), the geometric mean was `0.903x` (`0.909x` total CPU time).

### The whole app

| Game | `4d88581` | `9f18482` |
|---|---|---|
| Donkey Kong Country (USA) | 9.8% | 5.7% |
| Super Castlevania IV (USA) | 8.9% | 5.9% |
| Star Fox (USA) | 18.9% | 13.0% |

**This is how much of one CPU core the app needs at the game's normal speed,** with all of its threads, its window and its
sound. Each number is **one measurement of 15 seconds,** eight seconds after the start, in the games' intros and
demos, with no buttons. A picture from each run was looked at: both builds show the same scene. It was a Wayland desktop
with KDE. Other work ran on the computer, and nothing was run again because of it, so small differences mean nothing.
What the desktop itself needs to show the window is not in it. The app woke up about 650 times a second in both builds, which was not looked into.

**Neither table is a promise for another game or computer.** They are a few games, and parts of them.

## What was tried and is not here

- **All of an instruction's bytes read ahead,** for the main processor: up to 2% fewer instructions without a chip.
  *Kirby Super Star* needed about 10% more, as its SA-1 uses the same code, and the other chip games 3 to 4% more.
- **Inlining all helpers of the main processor:** 1 to 3% fewer instructions, but the program grew by 2.2 MB.
- **A second monomorphized 65C816 executor for recording wait loops (`QuietBus`):** doubled the interpreter's instruction-cache footprint and slowed games by 5 to 8%, so it was reverted.
- **Rebuilding all 2,048 page-table entries whenever a chip toggles ROM ownership:** slowed *Yoshi's Island* by 7.8%; checking chip ownership inline for chip-ROM pages avoided that cost.
- **Keeping the last four contents of CGRAM,** so that lines stay when a game changes it and changes it back: no gain.
- **Joining the Super FX's prefixes with the next instruction, and remembering which lines of its cache are loaded:**
  at most about 4% of *Doom*'s cycles, and nothing clear in *Star Fox*. **Keeping the status for each instruction at all times** cost 8% in a
  game that hardly reads it, so it is only kept while it is read.
- **Finding longer loops of the SA-1:** at most 10 to 12% of the steps that were left, so it was not built.

**What could still help:** in *Contra III*, *Super Castlevania IV* and *Earthworm Jim*, about 41 to 46% of the main processor's
cycles are in wait loops that change memory each time around (such as random number generators). These cannot be passed as they are.
