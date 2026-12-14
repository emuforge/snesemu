# Savestates

snesemu supports full-machine savestates at any point, including between individual 65C816 steps,
exposed through `Console::save_state` and `Console::load_state`
(`crates/snesemu-core/src/console.rs`, `crates/snesemu-core/src/bus/state.rs`). The standalone app
provides ten slots per game (`F2` save, `F4` load, `F6`/`F7` select slot) with thumbnail pictures
and `--state N|FILE` boot support.

## File format and sections

When written to disk by `forge-app`, raw core savestate bytes are wrapped by `forge_state::pack`:

- **Magic:** 8-byte header `EMUFORG\x01`.
- **Envelope section:** `FILE` (version 1) containing the emulator name (`"snesemu"`), game ID
  (FNV-1a hash of the ROM without copier header), and an FNV-1a checksum of the payload.
- **Core stream:** uncompressed little-endian `forge-state` sections in fixed order.

Core sections written by `Console::save_state`:

| Order | Tag | Current version | Owning crate | Contents |
|---|---|---|---|---|
| 1 | `CONS` | 1 | `snesemu-core` | Video standard (`Video::Ntsc` / `Video::Pal`), cartridge map mode, ROM size, RAM size, and coprocessor chip ID |
| 2 | `C816` | 1 | `snes-65816` | 65C816 registers (`A`, `X`, `Y`, `S`, `D`, `DBR`, `PBR`, `PC`, `P`), emulation flag, halt/stop/IRQ state |
| 3 | `BUS ` | 1 | `snesemu-core` | Master clock, CPU cycle count, open bus, 128 KiB WRAM, WRAM address, MEMSEL fast-ROM flag, controller shift/auto-joypad state, 8 DMA/HDMA channels, multiplier/divider, scanline/VBlank/frame counters, NMI/IRQ/refresh/HDMA/pad timers |
| 4 | `CART` | 1 | `snesemu-core` | Cartridge battery-backed SRAM bytes (length implied by the loaded cartridge) |
| 5 | `PPU ` | 1 | `snes-ppu` | 64 KiB VRAM, CGRAM, OAM, PPU registers, BG/OBJ/window/color-math/Mode 7 latches, scanline and interlace state |
| 6 | `SND ` | 1 | `snesemu-core` | Audio master clock sync, fractional cycle remainder, 64 KiB audio RAM, three S-SMP timers, four CPU-APU port pairs, DSP address, TEST register, boot-ROM flag; embeds nested `S700` (v1, `snes-spc700`) and `SDSP` (v1, `snes-dsp`) sections |

When the cartridge carries a coprocessor, one or two chip sections follow immediately after `SND `:

| Chip | Tag | Current version | Owning crate | Contents |
|---|---|---|---|---|
| Capcom Cx4 | `CX4 ` | 1 | `snes-cx4` | Cx4 data RAM, registers, instruction state, DMA state, and clock sync |
| Super FX (GSU-1/2) | `GSU ` | 1 | `snes-gsu` | GSU registers, 512-byte code cache, pixel cache, ROM/RAM buffers, and clock sync |
| SA-1 | `SA1 ` | 1 | `snes-sa1` | SA-1 65C816 core, 2 KiB I-RAM, ROM/BW-RAM banking, DMA/char-conv, math, timers, IRQs |
| Built-in DSP-1 | `DSP1` | 1 | `snes-dsp1` | Built-in partial DSP-1 state (when no external NEC provider is loaded) |
| External NEC chip (DSP-1..4, ST010) | `NEC ` | 1 | `snesemu-core` + `snes-nec-gpl` | 32-byte provider name/version identifier (`"crate-name N"`) plus chip state |
| S-DD1 | `SDD1` | 1 | `snes-sdd1` | S-DD1 ROM bank registers, DMA setup, and decompression state |
| SPC7110 | `7110` | 1 | `snes-spc7110` | SPC7110 banking, decompression, data-port, and math registers |
| SPC7110 RTC-4513 | `4513` | 1 | `snes-spc7110` | Optional second section present when the SPC7110 board includes an RTC-4513 clock |
| OBC1 | `OBC1` | 1 | `snes-obc1` | OBC1 OAM helper registers |
| S-RTC | `SRTC` | 1 | `snes-srtc` | S-RTC clock registers and clock sync |

Not stored in a savestate: the ROM image, derived bus page tables, scheduled next-IRQ/next-event
caches, Super FX lookahead buffers (`Ahead`), the completed RGBA frame buffer, the current frame's
audio sample buffer, and host/app extra state (such as MSU-1 playback position or scanline
overclock configuration).

## Save and load protocol

### Saving

1. `Bus::for_state` catches up every lazy subsystem (PPU, SPC700/S-DSP, cartridge coprocessor,
   hardware multiplier/divider, and S-SMP timers) to the current master clock so the serialized
   state is identical regardless of whether `--exact` or fast catch-up is active.
2. `Console::save_state` writes `CONS`, `C816`, `BUS `, `CART`, `PPU `, `SND ` (with nested
   `S700` and `SDSP`), and any active coprocessor section(s) into a `StateIo`.

### Loading

1. `forge_state::check` validates section framing and checks that the exact sequence of top-level
   section tags matches the currently loaded console and cartridge before any state is mutated.
2. `Console::load_state` loads into a cloned copy (temporarily moving the ROM buffer to avoid
   duplicating it). `CONS` verifies matching video standard (NTSC vs PAL), cartridge map mode,
   ROM/RAM sizes, and chip kind; `NEC ` additionally verifies the 32-byte provider/version tag.
3. `Bus::is_sane` and `Bus::is_together` verify internal time, scanline, DMA, math, timer, and
   coprocessor synchronization invariants. Derived lookup tables (`pages`, `irq_at`, `chip_at`) are
   rebuilt from loaded registers.
4. Only if all checks pass does the loaded console replace the active instance. Any invalid or
   mismatched state returns a human-readable error and leaves the running game untouched.

## Versioning and compatibility rules

- Each section carries its own version number (`u16`). New fields must bump the affected section's
  version while retaining read support for earlier versions.
- Layout tests (`the_layout_of_a_state_is_the_one_of_its_version` in
  `crates/snesemu-core/src/console/tests.rs` and per-crate layout tests) pin the serialized field
  shapes and fail CI if a layout changes without a version bump.
- Randomized round-trip and corruption tests in `crates/snesemu-core/src/console/tests.rs` verify
  that saving/loading at arbitrary steps produces identical subsequent frames across plain boards
  and every coprocessor, and that damaged states fail cleanly.

## Limitations

- **Cartridge SRAM rollback:** `CART` stores cartridge battery RAM, so loading a savestate
  restores cartridge SRAM (and RTC registers on clock boards) to the moment the state was saved.
- **Provider compatibility:** A savestate created with the built-in `DSP1` crate cannot load into
  an app build using `snes-nec-gpl` (`NEC `), and vice versa.
- **Extras state:** App-level extras such as MSU-1 audio playback position are not serialized into
  the core savestate stream.
