# Roadmap

Where snesemu is going. `docs/status.md` says where it is.

1. **The parts by themselves:** the 65C816, the SPC700, the S-DSP and the picture, each
   with its tests.
2. **The console:** the bus and its timing, DMA and HDMA, interrupts, the cartridge,
   controllers, and our own code in place of the sound processor's boot ROM.
3. **The app,** with forge's standalone mode, and the first game without an extra chip
   played by a person.
4. **Timing,** with public test programs in CI, where their licenses allow it.
5. **The chips in cartridges,** in the order in which games use them. Those that run
   firmware get our own replacements.
6. **Movies:** the number that stay in sync, and the frames in sync, are the measure.
7. **The lab and the first results.**
8. **One binary** with the modes from forge, and the rest of the base (`docs/features.md`).
9. **Speed** on modest hardware: the core, measured on fixed work, and each mode in use.
10. **More platforms.**

It is complete when it keeps all of
[the commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md).
`docs/status.md` lists those it does not keep yet.
