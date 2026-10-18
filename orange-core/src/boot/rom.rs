//! Our boot ROM image (MIT, built here; no Sega code). It holds:
//! - at the reset vector (A0000000h), `HLE_TRAP`: a machine reset without the HLE boot stops there;
//! - the font area at `FONT`, which ROMFONT_ADDRESS returns. M0 leaves it blank; M4 fills it from a
//!   public-domain bitmap font (Fig's precedent), in the layout the syscall promises.
//!
//! `HLE_TRAP` (FFFDh) is undefined on the SH-4: no instruction in the software manual's code map
//! has 1111 1111 1111 1101 (FSCA is 1111nnn011111101, FTRV 1111nn0111111101, FSCHG F3FDh, FRCHG
//! FBFDh), so no real program contains it.

use crate::bus::ROM_SIZE;
use crate::sh4::HLE_TRAP;

/// The font area, as the address ROMFONT_ADDRESS returns (P2, uncached).
pub const FONT: u32 = 0xA010_0000;

pub fn image() -> Vec<u8> {
    let mut rom = vec![0u8; ROM_SIZE];
    rom[0..2].copy_from_slice(&HLE_TRAP.to_le_bytes());
    rom
}
