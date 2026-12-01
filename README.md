<p align="center">
  <img src="assets/logo/snesemu-text.svg" alt="snesemu" width="420">
</p>

A Super Nintendo / Super Famicom emulator core in Rust, part of [emuforge](https://emuforge.org). It
is our own implementation, written from scratch from public documentation and tests, with
one small part that is ported and credited (`ATTRIBUTION.md`). **A game
is all you need:** snesemu never requires a BIOS, boot ROM or firmware. It is new, and
`docs/status.md` says what works.

- **Documentation:** <https://emuforge.org/emulators/snesemu/docs/>
- **What games do on it:** <https://emuforge.org/emulators/snesemu/compatibility/>
- **To help,** with an agent or without, start from the
  [harness](https://github.com/emuforge/harness).

snesemu builds on the work of others, which `ATTRIBUTION.md` credits. You need your
own games. None are here, and please do not ask for any.

snesemu's own code is under the Mozilla Public License 2.0 (`COPYING`). It is our own
implementation, written from public documentation and tests. The app also has
[forge](https://github.com/emuforge/forge) in it, which is MPL-2.0 too.
