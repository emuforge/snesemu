# snesemu

A Super Nintendo Entertainment System emulator core in Rust, part of [emuforge](https://emuforge.org). These
pages are for people who build it and work on it, and for those who want to know how the console works.

**About snesemu**

- [Status](status.md): what works today
- [Features](features.md): the base and the console's hardware, and what is there
- [How it was made](how-it-was-made.md): how agents and a person wrote it from public documents, tests and
  what games do, and what that can show
- [Development](development.md): how to build, check and test it

**How it works**

- [Architecture](architecture.md): its parts, their clocks, how a cycle and a frame go, how the parts talk to
  each other, and what runs late
- [The hardware](hw/README.md): a page for each part of the console, and for each chip in a cartridge
  - [The main processor](hw/cpu.md), and [DMA and HDMA](hw/dma.md)
  - [The picture](hw/picture.md)
  - [Sound](hw/sound.md), with the boot program
  - [Cartridges](hw/cartridges.md), and [controllers](hw/controllers.md)
  - [The Cx4](hw/cx4.md), the [Super FX](hw/super-fx.md), the [SA-1](hw/sa-1.md), the [DSP-1](hw/dsp-1.md), the
    [S-DD1](hw/s-dd1.md), the [SPC7110](hw/spc7110.md) with its clock, and the [OBC1 and the
    S-RTC](hw/obc1-and-s-rtc.md)
