# snesemu-lab (the compatibility lab)

Runs games without a window and with nobody looking, to find out what they do.
What it finds is published through
[snesemu-compatibility](https://github.com/emuforge/snesemu-compatibility) and shown
on [emuforge.org](https://emuforge.org/emulators/snesemu/compatibility/). The
[harness](https://github.com/emuforge/harness) runs it:

```
./harness library snes FOLDER
./harness sweep snesemu --jobs 8
./harness summary snesemu
./harness pack snesemu
```

```
cargo run --release -p snesemu-lab -- help
cargo test -p snesemu-lab
```

It is [forge](https://github.com/emuforge/forge)'s lab of stepped consoles
(`forge-sweep`), with what that needs to know of the Super Nintendo. It has no `unsafe`.

## Which games

`games.tsv` has the releases that it runs. **A game is known by what is in it, and not by its file's
name:** by the SHA-1 of its data, without what a copier added. So everyone's results are about the
same releases, and nothing that the
[rules](https://github.com/emuforge/harness/blob/main/guides/rules.md#games) leave
out is run or published. It has hashes and names, and no game data. The names are as in No-Intro's sets.

- **Licensed games that were sold for the console while it was,** in every region. Those that
  Nintendo wrote to cartridges in Japanese shops (`np` in the release) are among them.
- Not there: prototypes, betas, demos, contest cartridges, unlicensed and aftermarket games, later
  re-releases, test programs, and devices such as the Super Game Boy.
- A title has one line for each release. Files with the same data are one release.
- To add a release, add its line: `snesemu-lab identify FILE` says what identifies it.
  Check that it was licensed and sold at retail when it was new. A title's id and its
  releases never change once they are published.

The console is NTSC or PAL as the game's header says (`docs/status.md`).

## What a run is

Each game runs in a process of its own for 60 of the console's seconds, without
saves. Nothing is pressed until four seconds after the first picture. Then Start and
A are pressed in turn. In the second half it holds right and presses A and B. The same build does the same each
time, however many jobs there are, except that a run can end early when the machine is
far too slow.

| Outcome | What happened |
|---|---|
| `running` | it still ran at the end. The game can still be wrong in many ways, or stay on its first screen |
| `boot-error` | it could not be started |
| `fatal` | the main processor stopped itself (`STP`) |
| `crashed`, `hung` | the emulator failed |

A game that waits for something that never comes is `running`, even when it does nothing more.

It measures no speed. **How far a game got is a stage, and each one has its evidence:**

| Stage | What shows it |
|---|---|
| `picture` | it showed a picture. That can be wrong, or only a message |
| `responds` | **the controls change the picture.** Every five seconds, the lab goes on from the same state for one second without buttons, and with each of two. The console always does the same, so whatever differs is what the buttons did. It tries left and right first, then up and down, and then A, and Start. Only the dots that are not the same in all runs are compared, and forge decides whether that is a proof. Then the run goes on from that state, as if nothing was measured. It can be in a menu |
| `in-game` | the same **with directions**, and an agent or a person saw that it was measured in the game. A demo that Start ends looks like a game, so the other buttons are no proof of one. The lab keeps that picture as `control.jpg` |
| `playable` | **it was run to its end by a movie, and an agent or a person saw that ending.** Its authors, license and link are in the result, as its license asks for that. It can still have faults. The lab does not play movies back yet |

What was seen is noted with `./harness vouch snesemu FILE --by agent`, before `pack`.
A run that proves nothing can still be of a game that works: it can have been in a demo
or a story.

A folder of `--out` (`local/lab`) has a run's record and its pictures, and nothing of
the file that the game was in. `pack` writes what is to be published: the results,
at most two small pictures of each release, and `titles.json` with the titles that
the database does not have yet. **Results need no pictures.**
