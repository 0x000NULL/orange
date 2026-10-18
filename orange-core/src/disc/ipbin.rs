//! IP.BIN: the 32 KB at the start of the boot track (its first 16 sectors), loaded at 8C008000h.
//!
//! Source: Marcus Comstedt, "IP.BIN and 1ST_READ.BIN" (mc.pp.se/dc/ip.bin.html, modified
//! 2000-11-16) for the size, load address and sections, and "IP0000.BIN files"
//! (mc.pp.se/dc/ip0000.bin.html, modified 2000-10-16) for the meta-information fields.

pub const SIZE: usize = 0x8000;
pub const LOAD: u32 = 0x8C00_8000;
/// The entry the boot ROM calls once IP.BIN and the boot file are loaded (the licence-screen code).
pub const ENTRY: u32 = 0x8C00_8300;
/// Where the boot file (1ST_READ.BIN) is loaded and entered.
pub const BOOT_FILE_LOAD: u32 = 0x8C01_0000;
/// The hardware id a Dreamcast disc carries at offset 0.
pub const HARDWARE_ID: &[u8; 16] = b"SEGA SEGAKATANA ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub hardware_id: String,
    pub maker_id: String,
    pub device_info: String,
    /// Up to 8 region letters (J, U, E), spaces where a region is not allowed.
    pub areas: String,
    pub peripherals: String,
    pub product: String,
    pub version: String,
    pub date: String,
    pub boot_file: String,
    pub company: String,
    pub title: String,
}

fn field(b: &[u8], at: usize, len: usize) -> String {
    String::from_utf8_lossy(&b[at..at + len]).trim_end().to_string()
}

impl Meta {
    /// Reads the meta information (the first 256 bytes). None when the hardware id doesn't match.
    pub fn parse(b: &[u8]) -> Option<Meta> {
        if b.len() < 0x100 || &b[..16] != HARDWARE_ID {
            return None;
        }
        Some(Meta {
            hardware_id: field(b, 0x00, 16),
            maker_id: field(b, 0x10, 16),
            device_info: field(b, 0x20, 16),
            areas: String::from_utf8_lossy(&b[0x30..0x38]).to_string(),
            peripherals: field(b, 0x38, 8),
            product: field(b, 0x40, 10),
            version: field(b, 0x4A, 6),
            date: field(b, 0x50, 16),
            boot_file: field(b, 0x60, 16),
            company: field(b, 0x70, 16),
            title: field(b, 0x80, 128),
        })
    }

    /// The peripherals field as a number (its bits, including the Windows CE one, are read at M8).
    pub fn peripherals_value(&self) -> Option<u32> {
        u32::from_str_radix(self.peripherals.trim(), 16).ok()
    }
}
