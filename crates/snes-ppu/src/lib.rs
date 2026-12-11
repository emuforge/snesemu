//! The picture: PPU1 and PPU2, drawn up to any dot.
//!
//! [`Ppu`] has VRAM, CGRAM, OAM, the registers $2100 to $213F, and the picture. The clock,
//! timers, interrupts, DMA and HDMA are the core's.
//!
//! # How a core uses it
//!
//! The core counts clocks and lines. It says when something happens, as a [`Beam`], and
//! calls nothing for lines in which nothing does.
//!
//! - **An access:** [`Ppu::read`] and [`Ppu::write`], with the moment at which it takes
//!   effect. Moments only go forward in a frame. $2140 and up are not the PPU's.
//! - **V-blank:** it begins with the first line that is not before [`Ppu::vblank_line`],
//!   which the core asks at the start of each line. It lasts until the end of the frame.
//!   The core then calls [`Ppu::catch_up`] with that line and uses [`Ppu::picture`],
//!   before line 1 of the next frame.
//! - **The end of a line:** [`Ppu::line_clocks`] has its length.
//! - **The end of a frame:** after the last of [`Ppu::frame_lines`], the core calls
//!   [`Ppu::start_frame`]. It does not for the first frame after power-on or reset.
//! - **WRIO and light guns:** [`Ppu::set_latch_pin`].
//! - **Reset:** [`Ppu::catch_up`] and then [`Ppu::reset`].
//! - **Savestates:** [`Ppu`] is forge's `Stateful`, and says there what a state has. After it was
//!   loaded, [`Ppu::line`] and [`Ppu::in_vblank`] have to fit where the core is.
//!
//! # When it catches up
//!
//! The PPU is usually behind, by up to a frame. It does nothing until something could
//! show or change what it left out, and then everything up to that moment. By itself, it
//! shows a change only in these ways, and never interrupts: STAT77's flags, the OAM
//! address that V-blank loads again, MPY while mode 7 draws, and STAT78's field.
//!
//! | Access | It catches up |
//! |---|---|
//! | SLHV, OPHCT, OPVCT, STAT78, $2139 to $213B, open bus | never |
//! | MPY | to the line, in mode 7 with the screen on |
//! | STAT77 | to the dot, for objects, until both flags are set. Earlier lines are drawn |
//! | OAMDATAREAD, $2102 to $2104 | to the line. OAMDATA also finishes looking for objects up to the dot |
//! | VMAIN, the addresses of VRAM and CGRAM, and a byte that does not finish a colour | never |
//! | VMDATA, CGDATA | to the dot, if memory changes |
//! | $2105 to $2114 and $2123 to $2132, but for MOSAIC | to the dot, if the value changes |
//! | $211A to $2120 | the same, but only in mode 7 |
//! | OBSEL | to the dot, for objects, if the value changes. Earlier lines are drawn |
//! | INIDISP, MOSAIC, SETINI | to the dot, if the value changes. The OAM address can be loaded again without a change |
//!
//! With the screen off or in V-blank, those that only change the picture or the objects
//! do not have to. Nor do those that only change the picture in a frame without one.
//!
//! # Ways to run
//!
//! [`Ppu::set_picture`] leaves the picture out, and everything that a program can see is
//! the same. [`Ppu::set_exact`] draws dot by dot, with code of its own for backgrounds,
//! windows and colours, looks for objects one by one, and catches up at each access. It is
//! for tests. `tests/same.rs` compares all of this with random accesses, also with states
//! that go on in another PPU.
//!
//! What is made ahead is not part of the state:
//!
//! - Windows, colours with their brightness and math, and objects sorted into lines. Each
//!   remembers all that it was made from, so it cannot be old.
//! - The tiles of a strip of 8 lines for each layer (`strip`), and which of them have no
//!   pixels. They remember what they were made from, but for VRAM.
//! - What each line was drawn from (`unchanged`). **A whole line that has not changed since
//!   the last picture stays as it is** in the buffer. VRAM, in pages of 1K words, and CGRAM
//!   say when they change.
//!
//! VRAM and CGRAM each change only in [`Ppu::write`], which tells these, and when a state is
//! loaded, which makes them forget everything. So does a switch to or from the exact way.
//! Lines of interlaced pictures are always drawn. `tests/strips.rs` and a test in `ppu`
//! compare both with each dot by itself, over several pictures with few changes.
//!
//! # What is a guess
//!
//! No document that was read settles these, or they differ. Each place in the code says
//! more.
//!
//! - **In the middle of a line,** all registers act at once on the pixel that comes out.
//!   Backgrounds are really fetched two to three tiles earlier, and turning the screen on
//!   shows wrong tiles for a moment. Mosaic looks at the left of its block again with the
//!   new registers. A window and the math of sub pixels work as for a whole line.
//! - **CGRAM and OAM during the picture** use the CPU's address. A real console uses
//!   another one, which is not known. The prefetched word of VRAM stays as it was.
//! - **INIDISP:** brightness changes at once, and there is no glitch from the value that
//!   was on the bus before. Colours are rounded down to 5 bits.
//! - **Objects** are fetched at the start of their line, with OAM, OBSEL and VRAM as they
//!   are then. The last line of the picture looks for none. With another first object, the
//!   time of the range over flag counts from that one. Lines after the screen was off have
//!   no objects, and never wrong ones. With interlaced objects, the field chooses the
//!   rows, even if the picture is not interlaced.
//! - **The OAM address** is loaded again by INIDISP as both documents say, where they
//!   differ.
//! - **Mosaic** has a counter of lines, and a new size waits for the next block (fullsnes).
//!   Super Famicom Development Wiki says that a write starts new blocks. The counter moves
//!   at the start of a line.
//! - **High resolution:** the sub screen has the even pixels. One page of SNESdev Wiki has
//!   them the other way around. Nothing is done to the first pixel. Math uses the main
//!   pixel after it was made black. Windows of layers hide the sub pixel at their own x,
//!   and only the colour window is taken from the main pixel before it.
//! - **Mode 7's MPY** has its column 0 at the first pixel. EXTBG does nothing in other
//!   modes, which show garbage on a real console.
//! - **Latching** again replaces the counters, also if STAT78 was not read. The long dots
//!   are 323 and 327, with 6 clocks. Some pages have four with 5.
//! - **Line and frame lengths** follow SETINI as it is when the core asks. Interlace for
//!   the layout of the picture is as it is at the start of line 1. What overscan does to
//!   V-blank when it is turned on in line 225 is only partly emulated: V-blank goes on.
//! - **Power-on:** memories and registers that no document has are 0. The first frame is
//!   field 0. STAT78 has version 3.
#![forbid(unsafe_code)]

mod background;
mod beam;
mod colour;
mod draw;
mod exact;
mod memory;
mod mode7;
mod objects;
mod picture;
mod ppu;
mod priority;
mod registers;
mod scene;
mod strip;
mod tiles;
mod unchanged;
mod window;

pub use beam::{Beam, Region};
pub use mode7::Mode7Line;
pub use picture::Picture;
pub use ppu::{Hardware, Ppu};
