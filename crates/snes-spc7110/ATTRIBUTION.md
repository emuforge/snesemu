# Attribution: snes-spc7110

Nearly all of this crate is our own, as [`ATTRIBUTION.md`](../../ATTRIBUTION.md) says. **One file is a
port:** `src/mode0.rs`, from neviksti's decompressor.

| Part of the decompression | Where | What it is |
|---|---|---|
| The table of states and the arithmetic coder (`EVOLUTION`, `Coder`). **All three modes use them** | `src/mode0.rs` | Port |
| Mode 0: its contexts and its prediction (`Mode0`) | `src/mode0.rs` | Port |
| Modes 1 and 2: the earlier pixels, their relation, the contexts, the order of values, rows and tiles (`Pixels`) | `src/pixels.rs` | Our own, from fullsnes |
| What starts a mode, skips bytes and gives them | `src/decompress.rs`, `src/chip.rs` | Our own, from fullsnes and the documents that the code names |
| The compressors of all modes, for tests | `src/tests.rs` | Our own. They use the ported table. Mode 0 is the port turned around, and modes 1 and 2 are from fullsnes. The example's data is fullsnes' |

## What was ported

| | |
|---|---|
| Author | neviksti |
| File | `DecompTest.c`: the table `EvolutionTable`, the contexts, and the function `Decompress`, which is all of mode 0 |
| Not ported | Its `main`, which compares files, the table `SeenEvolution` and all output, which are for his tests |
| Where he posted it | <https://forums.nesdev.org/viewtopic.php?p=34787#p34787>, 2008-07-11, 3:19 as the forum shows it (10:19 UTC). The link there is `http://neviksti.com/SPC7110/DecompTest.c` |
| What was read | The Internet Archive's copy of that address from 2014-09-21: <https://web.archive.org/web/20140921211717id_/http://neviksti.com/SPC7110/DecompTest.c> |
| SHA-256 | `3ea969922ca6dbbaf56d4e10ae24b3e07853dd95211b5d7433bb32192f55f05e` (6,504 bytes) |
| Changed | It is in Rust, gives one byte at a time, and keeps its state between them. The coder is a part of its own, and has 31 contexts and not 30, for mode 2. It gives whether a bit differs from the one 16 bits earlier, so one history of that replaces `inverts` and `lps`, which were only used together. The renormalisation shifts all bits at once |

The copy's date on his server is 2008-10-31, and not July. The other files of that folder that were
looked at have the same date, within 33 seconds, so the folder was copied then. The file still has the
test code that he mentions in his post ("there's remanent junk in there from tests i was running").
That it is the same as on 2008-07-14 is our conclusion from this, and cannot be shown.

The port was compared with the original `Decompress`, built from that copy: 2,000 runs with made-up
data gave the same 20,070,137 bytes, and used both transitions of all 53 states.

## The permission

In the thread "SPC7110 Reverse Engineering Project", Near (byuu) asked on 2008-07-13, 23:00
(<https://forums.nesdev.org/viewtopic.php?p=34880#p34880>):

> Adding the finished compressor should only take a few minutes, and I can add any work-in-progress
> ones if you'd like to see the results in-game. Which brings me to a question: neviksti, I'll respect
> whatever license you want to use for your decompressor, but would I have your permission to use it?
> Ideally, I'd like to release my part of the SPC7110 class under the 2-clause BSD license and/or to
> the public domain. The decompressor portion can be any license you'd like, of course.

neviksti answered on **2008-07-14, 1:15** (8:15 UTC,
<https://forums.nesdev.org/viewtopic.php?p=34882#p34882>). This is all that he wrote about it:

> Oh I don't care about any of that liscence stuff.  If someone can make sense of my code and use it,
> great for them.  Do with it as you please.

## What is not ported

**neviksti's modes 1 and 2** are in later files: `DecompTest1.c`, which he posted on 2008-07-17
(<https://forums.nesdev.org/viewtopic.php?p=35030#p35030>), and `DecompTest2.c`, on 2008-07-19
(<https://forums.nesdev.org/viewtopic.php?p=35060#p35060>). The statement is older than both, and the
thread does not repeat it for them. **They were not opened,** and nothing here is from them. Nothing of
other people's code in that thread, and no emulator's, was used.

**Modes 1 and 2 here are our own.** Their rules are from Martin Korth's **fullsnes**, "SNES Cart SPC7110
Decompression Algorithm", <https://problemkaputt.de/fullsnes.htm> (as it was on 2021-01-28). An
owner decided on 2026-12-01 that its sections on algorithms can be a source. Its pseudocode is not
copied: the code has its own structure. Posts in the thread describe in words how modes 1 and 2
choose contexts and order values. They were read while looking for the permission, before these modes
were written, and agree with fullsnes.

fullsnes does not say where its description comes from. It describes the same algorithm that the
thread found.

## With thanks

neviksti worked it out in that thread together with Andreas Naive, jolly_codger, caitsith2, kammedo and
others. **The code is neviksti's, and not all ideas and numbers in it are:**

- **The way to keep the range in 8 bits,** by taking it off the value, is Andreas Naive's idea in
  words, as neviksti says on 2008-06-24.
- **The table of states** is data, and not code. Andreas Naive saw that it is like the table of the
  QM-coder in the ITU's recommendation. On 2008-07-09 he posted the upper 8 bits of that one, and three
  states that differ on the chip. neviksti measured on the chip which states it has and what
  follows them, and posted the table with 53 states on 2008-07-10. He corrected it after that. fullsnes
  has the same numbers, which were compared with those here.

They have no part in snesemu: please report its problems here, and not to them.
