//! The AICA's ARM: Pear's ARM interpreter (`pear-arm`, github.com/0x000NULL/pear at
//! 03b8cfafcea478d68665b3086151523885ebd13a, MIT, our own house code), copied whole with its
//! tests, generic over its own [`Bus`] trait. Changes from the copy: the paths, the serde derives
//! dropped, and [`Arch::V3`] for the AICA's ARM7DI (CLEAN-ROOM records the copy and the v3 limits).

pub mod bus;
pub mod cpu;

pub use bus::{Access, Bus};
pub use cpu::regs;
pub use cpu::{Arch, Cpu, Regs};
