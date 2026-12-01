# The hardware

Each page says what a part of the Super Nintendo Entertainment System does, how snesemu emulates it, where its
facts are from, and what is missing or a guess. Where parts talk to each other, it goes through an example
step by step. To see how all parts run together, start with [the architecture](../architecture.md).

| Page | What is in it |
|---|---|
| [The main processor](cpu.md) | the 65C816, its memory map, how long an access takes, interrupts, and the multiplier and the divider. An IRQ in the middle of the picture |
| [DMA and HDMA](dma.md) | the eight channels, how long they take, and what they cannot do. A window that HDMA changes from line to line |
| [The picture](picture.md) | modes, backgrounds, mode 7, objects, windows, colour math and counters, and how the picture is drawn late |
| [Sound](sound.md) | the sound processor, its ports and timers, our boot program, and the S-DSP with its 32 steps. An upload from both sides |
| [Cartridges](cartridges.md) | the header, how the map is found, what is where, save memory, what a battery keeps with a clock, and how a chip is found |
| [Controllers](controllers.md) | the pads, read by the program or by the console. A press of a button on its way to the game |

Some cartridges have a chip of their own:

| Page | What the chip is | In the core |
|---|---|---|
| [The Cx4](cx4.md) | a processor for mathematics, with tables that are made from formulas | yes |
| [The Super FX](super-fx.md) | a processor that draws | yes |
| [The SA-1](sa-1.md) | a second, faster 65C816, with DMA and more | yes |
| [The DSP-1](dsp-1.md) | a chip for mathematics, of which only a part is known in public. Where games showed its registers | in part: commands are missing |
| [The S-DD1](s-dd1.md) | decompresses graphics while a DMA reads them. A DMA of 64 bytes | yes |
| [The SPC7110](spc7110.md) | decompresses data, and can have a clock. The games' own test of it | yes |
| [The OBC1 and the S-RTC](obc1-and-s-rtc.md) | one changes a copy of the objects' table, and the other one is a clock | yes |

The pages of the Cx4, the Super FX and the SA-1 say who can use the ROM and the RAM when, how the chip interrupts the main processor,
and what is seen at which time. The other chips have no interrupt, and do nothing between two accesses but count a clock. [Status](../status.md) has the state of each part, and the games that do not
work.
