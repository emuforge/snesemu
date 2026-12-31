<p align="center">
  <img src="assets/logo/snesemu-text.svg" alt="snesemu" width="420">
</p>

A Super Nintendo / Super Famicom emulator core in Rust, part of [emuforge](https://emuforge.org). It
is our own implementation, written from scratch from public documentation and tests, with
one small part that is ported and credited (`ATTRIBUTION.md`). It is new, and
`docs/status.md` says what works.

- **Documentation:** <https://emuforge.org/emulators/snesemu/docs/>
- **What games do on it:** <https://emuforge.org/emulators/snesemu/compatibility/>
- **All-in-one app:** [emuforge](https://emuforge.org/frontend/) runs snesemu and every other emuforge core on Linux, macOS, Windows, Android, and iOS.
- **Self-hosted library:** [emuserver](https://emuforge.org/server/) serves your games in any browser, streams from your server, and syncs saves with the emuforge app.
- **In the browser:** [wasmemu](https://emuforge.org/web/) embeds WebAssembly emuforge cores on websites and web apps via hosted `stable` and `nightly` channels at `wasmemu.emuforge.org`.
- **To help,** with an agent or without, start from the
  [harness](https://github.com/emuforge/harness).

snesemu builds on the work of others, which `ATTRIBUTION.md` credits. You need your
own games. None are here, and please do not ask for any.

## License

| | |
|---|---|
| **The code here** | the Mozilla Public License 2.0 (`COPYING`). It is our own implementation, written from public documentation and tests, but for the small part that is ported. The core and its crates can be used by others under these terms. [forge](https://github.com/emuforge/forge), which the app and the lab also have, is MPL-2.0 too |
| **The packages, and anything else built from `apps/`,** such as the app, its libretro core and the lab | **the GNU General Public License, version 3 or later, as a whole** (`licenses/GPL-3.0.txt`). They also have [snes-nec-gpl](https://github.com/emuforge/snes-nec-gpl), with the DSP-1 to DSP-4 and the ST010. It is a Rust port of chips by **[StackBlender](https://stackblender.com)**. Super Mario Kart, Pilotwings and others need them. The source of a package is this repository at its commit, with the other sources at the versions in its `Cargo.lock` |

The core does not depend on snes-nec-gpl. Without it, it has only a part of the DSP-1, and refuses games with the others.
