# Development

You need the Rust toolchain pinned in `rust-toolchain.toml`.

```sh
cargo build --release
cargo test --workspace
tools/check.sh          # everything CI runs; run before every push
tools/check.sh clippy   # single check: format, clippy, tests, bins, licenses, or markdown
```

`tools/check.sh` also requires two tools:

```sh
cargo install --locked cargo-deny
cargo install --locked --git https://github.com/emuforge/forge forge-docs
```

On Linux, building the standalone app requires ALSA and udev development headers (`libasound2-dev`
and `libudev-dev` on Debian/Ubuntu).

**Run tests without `--release` too**, as `tools/check.sh` does: debug builds catch integer
overflows that release builds wrap.

## Running apps, libretro, and WebAssembly

Standalone app:

```sh
cargo run --release -p snesemu -- path/to/game.sfc
```

Libretro and `forge-c` dynamic library:

```sh
cargo build --release -p snesemu-libretro
# Produces target/release/libsnesemu_libretro.so on Linux (or .dylib / .dll)
forge-libretro-check target/release/libsnesemu_libretro.so path/to/game.sfc
```

WebAssembly core (requires `rustup target add wasm32-unknown-unknown`):

```sh
cargo build --release --target wasm32-unknown-unknown -p snesemu-wasm
```

## Tests for the processors

Both processors are verified against SingleStepTests instruction/cycle traces (not stored in this
repository; both are MIT licensed):

| Processor | Repository | Commit | Cases |
|---|---|---|---|
| 65C816 | <https://github.com/SingleStepTests/65816> | `307c63f5673c8c6b861c52f71ddb89212a227480` | 5,080,400 (2.7 GB) |
| SPC700 | <https://github.com/SingleStepTests/spc700> | `67d15f492b2740964abd4efd1229e0ec9c342228` | 256,000 |

Clone both into one directory outside this repository as `65816` and `spc700` at those commits:

```sh
mkdir TESTS && cd TESTS
git clone https://github.com/SingleStepTests/65816
git -C 65816 checkout 307c63f5673c8c6b861c52f71ddb89212a227480
git clone https://github.com/SingleStepTests/spc700
git -C spc700 checkout 67d15f492b2740964abd4efd1229e0ec9c342228
```

Point `SNES_TESTS` to that directory's absolute path:

```sh
SNES_TESTS=/path/to/TESTS cargo test --release -p snes-65816 --locked --test single_step -- --test-threads 6 --nocapture
SNES_TESTS=/path/to/TESTS cargo test --release -p snes-spc700 --locked --test single_step -- --test-threads 6 --nocapture
```

- Without `SNES_TESTS`, both tests print a skip note and pass (CI does not download the datasets).
- Missing files or wrong case counts fail the test.
- Setting `SNES_TESTS_LIST=1` prints every failing 65C816 case. Documented exclusions are noted at
  the top of `crates/snes-65816/tests/single_step.rs` and
  `crates/snes-spc700/tests/single_step.rs`.
- See [How it was made](how-it-was-made.md#test-data-for-the-processors) for what these datasets
  do and do not prove.

## Compatibility lab (`snesemu-lab`)

[`apps/snesemu-lab`](https://github.com/emuforge/snesemu/blob/main/apps/snesemu-lab/README.md) runs
your own ROM library headlessly and records status and screenshots. Each game starts with an empty
save, so SPC7110 titles that run a self-test on blank SRAM show that test screen first.

## After a change for speed

`apps/snesemu-dev` drives `snesemu-core` (with `snes-nec-gpl`) headlessly for timing and
frame-by-frame equivalence verification alongside forge's
[`tools/builds.py`](https://github.com/emuforge/forge/blob/main/tools/builds.py).

Available subcommands:

- `snesemu-dev run GAME [options]` - print per-frame CPU time (JSON) and final RAM hash
- `snesemu-dev verify GAME --out FILE [options]` - write per-frame 8-byte hashes of memory,
  picture, sound, and savestate
- `snesemu-dev reload GAME [options]` - periodically save, run divergent frames, reload, and verify
  identical subsequent frames
- `snesemu-dev shot GAME --at N,M,... --out PREFIX [options]` - write PPM screenshots at specified
  frames

Options: `--plays N`, `--random N`, `--idle N`, `--start A-B`, `--skip N`, `--region ntsc|pal`,
`--exact`, `--times N`.

Example comparison workflow between two builds (`OLD` and `NEW`):

```sh
cargo build --release -p snesemu-dev        # copy target/release/snesemu-dev as OLD
cargo build --release -p snesemu-dev        # copy new build as NEW

../forge/tools/builds.py cases games.json --games GAMES --end .zip -- --plays 3600
../forge/tools/builds.py compare OLD NEW games.json --out results.jsonl
../forge/tools/builds.py reload NEW games.json
../forge/tools/builds.py times OLD NEW games.json --quiet
```

- Test across LoROM, HiROM, PAL, Mode 7, and each coprocessor, including `--idle` runs.
- Use `snesemu-dev shot` to confirm timed sections are not stuck on pause screens.
- Use `perf stat -e instructions:u,cycles:u` on Linux for low-noise instruction counts.
- `--exact` enables dot-by-dot PPU rendering, cycle-by-cycle audio, and single-step CPU execution
  to cross-check fast catch-up paths.
- Keep game lists and output JSONL files outside every repository.

## After a change to a subsystem

- **Savestates:** Add new persistent fields to the owning crate's `Stateful` implementation, bump
  its section version while retaining read support for older versions, and update the layout tests
  in `crates/snesemu-core/src/console/tests.rs` and [Savestates](savestates.md).
- **Exact vs fast equivalence:** Keep fast paths matching exact execution (`crates/snes-ppu/tests/same.rs`,
  `crates/snes-dsp/src/tests.rs`, `tests/same.rs` in `snes-cx4` and `snes-gsu`, `src/tests.rs` in
  `snes-sa1`, `snes-spc700/tests/whole.rs`, and `sound.rs` / `bus/tests.rs` / `console/tests/waits.rs`
  in `snesemu-core`).
- **Deterministic clocks:** Cartridge RTCs read initial host time only via `Settings::time`.
- **Bus and DMA timings:** Verified in `crates/snesemu-core/src/bus/tests.rs`; check primary
  hardware docs before modifying expected cycle counts.
- **Documentation:** Update the relevant `docs/` pages (and `docs/releases.md` before tagging a
  release) in the same piece of work.

## Android APK build

`apps/snesemu` is a library exposing `EMULATOR`, `CORE`, and (under the default `activity` feature)
`android_main` for `forge-app`'s `ForgeActivity`. To build an APK locally (requires Android SDK,
NDK, `aarch64-linux-android` target, and `cargo-ndk`):

```sh
../forge/tools/android-apk.sh snesemu org.emuforge.snesemu snesemu target/android/snesemu.apk
adb install -r target/android/snesemu.apk
```

Launch with arguments via ADB:

```sh
adb shell am start -n org.emuforge.snesemu/org.emuforge.app.ForgeActivity --esa args '<game>,--log,debug'
```

## Documentation

All documentation lives in `docs/` as plain Markdown and is checked by `forge-docs check .`. Follow
[the documentation guide](https://github.com/emuforge/harness/blob/main/guides/documentation.md).
To browse Rustdoc locally:

```sh
cargo doc --workspace --no-deps --open
```
