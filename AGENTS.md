# snesemu: rules for agents and humans

snesemu is a Super Nintendo Entertainment System emulator core in Rust, part of
[emuforge](https://emuforge.org). Start from the
[harness](https://github.com/emuforge/harness): it has
[the ten commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md)
that every core keeps, the
[spec](https://github.com/emuforge/harness/blob/main/guides/spec.md) every
emulator meets, the
[rules](https://github.com/emuforge/harness/blob/main/guides/rules.md), how an
emulator is
[written from scratch](https://github.com/emuforge/harness/blob/main/guides/from-scratch.md), and
how it is tested with
[movies](https://github.com/emuforge/harness/blob/main/guides/movies.md), and how
[cores and front ends](https://github.com/emuforge/harness/blob/main/guides/frontends.md)
work together. They all hold here. MUST, SHOULD and MAY are used as in RFC 2119.

- Keep `docs/` (including `docs/overview.md`, `docs/using.md`, `docs/status.md`, `docs/features.md`,
  `docs/development.md`, `docs/releasing.md`, `docs/releases.md`, `docs/architecture.md`,
  `docs/savestates.md`, `docs/performance.md`, `docs/hw/*.md`) and `ROADMAP.md` in sync with code
  changes in the same piece of work (no HTML, no em dashes, no per-game compatibility counts,
  verified with `forge-docs check .`). Always update `docs/releases.md` on `main` before cutting a
  version tag
  ([documentation](https://github.com/emuforge/harness/blob/main/guides/documentation.md)).
- **snesemu is written from scratch,** from public documentation and tests, and is MPL-2.0. **No
  emulator's source is read for it,** whatever its license is. `ATTRIBUTION.md` names what it rests on.
  Only an owner can decide to port a part. Code under the GPL or LGPL never can be.
- **Nothing under the GPL or LGPL alone is used or ported in `crates/`.** forge is MPL-2.0, so every crate here can use it.
- **The apps also have [snes-nec-gpl](https://github.com/emuforge/snes-nec-gpl),** which is GPL-3.0-or-later and has the DSP-1 to DSP-4 and the
  ST010. The owner decided this. The packages are GPL-3.0-or-later as a whole, and the source of each crate keeps its
  license. `crates/` never depends on it. The standard build always has it, and all results and speeds are measured with it.
  **Who works on code here does not open it,** also when `./harness sync` put it beside this repository. Who works on it writes no code here
  ([why](https://github.com/emuforge/harness/blob/main/guides/from-scratch.md#a-part-under-the-gpl-in-a-crate-of-its-own)). `nec.rs` is
  what lies between them. For both sides, it can be read.
- **No BIOS, boot ROM or firmware is needed, shipped or used in a test.** What the sound
  processor and the cartridges' chips run is replaced by our own code
  ([how](https://github.com/emuforge/harness/blob/main/guides/porting.md#what-the-console-itself-runs)).
  The originals can be watched, never read ([how](https://github.com/emuforge/harness/blob/main/guides/firmware.md)): from a dump of a developer's own console,
  behind a `firmware` feature of the developer program with forge's `forge-firmware`, which
  `snesemu-dev` does not have yet.

## Code

- Every crate has `#![forbid(unsafe_code)]`. A crate that cannot is named here,
  with the reason, and each `unsafe` block says why it is sound.
- `crates/snesemu-core` is a core that others build on, through emuforge's own
  interface. It has no code for libretro or any other front end. Its settings are
  data. A game can be unloaded and another loaded, and several cores can run at
  once.
- It is published as one binary for each platform: standalone, `--core`, a library
  with the C API, and a libretro core. How it is started decides which. The modes
  the app's [basics](https://github.com/emuforge/harness/blob/main/guides/frontends.md#the-basics),
  the menu, the wrapping and the button mapping are forge's, and snesemu has none of its own.
  The core only gives its controllers and
  their default mapping, as data. The menu overlay is on in standalone mode only.
- The core has the
  [base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base)
  and stays pure. If it is a stepped core, that has rewind and fast forward, from
  forge. Anything else (HD textures, shaders, frame rate changes, cheats) is an
  [extra](https://github.com/emuforge/harness/blob/main/guides/commandments.md#extras):
  welcome as an optional crate that plugs in, here in `extras/<name>` (with its
  own workspace and lock file) or elsewhere. Nothing in `crates/` depends on it.
- There is one
  [standard build](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-standard-build),
  and its speed is measured automatically. No Cargo feature or environment
  variable may change what it does or how fast it is. **Switches that development
  or sweeps need are kept.** They are off by default, documented with the tests, and
  in no build that is published or measured.
- The core is deterministic. It reads no clock, random source, file or
  environment variable.
- All state is plain data. Savestates use forge's `forge-state`. Each section has a version, and
  older ones are still read. A test records each layout.
- Emulate the hardware. Never recognise a game to treat it specially.
- No silent guesses: a comment says what each rule rests on (a document or a hardware
  test). Where nothing says, it is called a guess there and in `docs/status.md`.
- `//!` on every module and `///` on every public item. Comments say what is
  true now, not how it came to be.

## Tests

- Named as a sentence that must be true. A fix has a test that fails without it.
  No test is weakened to make a check pass.
- A part is done when it agrees with its documentation, with test data (each bus cycle, for
  processors) and with test programs. Catching up late gives the same result as step by step, and a
  test compares both. Test programs are in git only with a license that
  allows it, which goes beside them.
- A test that needs a person's own game passes, with a printed note, when it is
  not there.

- Another emulator can be run beside it
  [as a reference](https://github.com/emuforge/harness/blob/main/guides/from-scratch.md#how-it-is-tested),
  without reading its source. It is never the proof. The app is
  [tested as a player sees it](https://github.com/emuforge/harness/blob/main/guides/playbooks/test-app.md).

## Working

- What knows no console and the next emulator needs is made in forge or the
  harness, in the same piece of work, and not here.
- Commit each milestone as it is built (scaffold and license, CPU/bus, each
  hardware subsystem with its `docs/hw/` page, BIOS or firmware replacement,
  app/lab/packages, playtest fixes, and each optimization pass) once its tests
  pass. Never squash or bundle the build into a single commit.
- `tools/check.sh` (format, clippy, tests, bins, licenses, markdown) MUST pass
  before every push. Say which checks ran, and which did not.
- Documentation and comments describe what is there, without diaries.
- No AI attribution lines in commits. No comparison with another project.
