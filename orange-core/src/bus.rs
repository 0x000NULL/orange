//! The physical memory map (MMU off) and the on-chip registers in P4.
//!
//! Sources: SH7750 hardware manual (REJ09B0366) section 3 (P0-P4 and area 7 = P4) and the SCIF's
//! register table (section 16); Marcus Comstedt, "Dreamcast memory map" (mc.pp.se/dc/memory.html,
//! modified 2000-11-18): areas 0 (boot ROM 2 MB, flash 256 KB, hardware registers), 1 (video RAM,
//! 8 MB), 3 (system RAM, 16 MB), 4 (tile accelerator input). Everything not modelled yet is a plain
//! register file, counted in `unmodelled`, so tests can see what a program touched.

use crate::sh4::{self, Bus};
use std::collections::HashMap;

pub const RAM_SIZE: usize = 16 << 20;
pub const ROM_SIZE: usize = 2 << 20;
pub const FLASH_SIZE: usize = 256 << 10;
pub const VRAM_SIZE: usize = 8 << 20;

/// SCIF (manual table 16.2): the transmit FIFO data register and the status register.
pub const SCFTDR2: u32 = 0xFFE8_000C;
pub const SCFSR2: u32 = 0xFFE8_0010;
/// SCFSR2's TEND and TDFE: the transmitter is always empty and ready (output is immediate).
const SCFSR2_READY: u16 = 0x0060;

pub struct Machine {
    pub ram: Vec<u8>,
    pub rom: Vec<u8>,
    pub flash: Vec<u8>,
    pub vram: Vec<u8>,
    /// Bytes sent through the SCIF: our programs' TTY.
    pub serial: Vec<u8>,
    pub expevt: u32,
    pub tra: u32,
    pub intevt: u32,
    /// Registers and areas not modelled yet, by address (all access sizes share one map).
    regs: HashMap<u32, u32>,
    /// Accesses that went to `regs`.
    pub unmodelled: u64,
    /// Writes into the boot ROM (ignored).
    pub rom_writes: u64,
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

enum Target {
    Ram(usize),
    Rom(usize),
    Flash(usize),
    Vram(usize),
    /// A P4 / area 7 register, by its P4 address.
    P4(u32),
    /// Anything else, by physical address.
    Other(u32),
}

impl Machine {
    pub fn new() -> Self {
        Machine {
            ram: vec![0; RAM_SIZE],
            rom: vec![0; ROM_SIZE],
            flash: vec![0xFF; FLASH_SIZE],
            vram: vec![0; VRAM_SIZE],
            serial: Vec::new(),
            expevt: 0,
            tra: 0,
            intevt: 0,
            regs: HashMap::new(),
            unmodelled: 0,
            rom_writes: 0,
        }
    }

    #[inline]
    fn decode(addr: u32) -> Target {
        if addr >= 0xE000_0000 {
            return Target::P4(addr);
        }
        let p = addr & 0x1FFF_FFFF;
        match p >> 26 {
            0 if (p as usize) < ROM_SIZE => Target::Rom(p as usize),
            0 if ((p as usize) - ROM_SIZE) < FLASH_SIZE => Target::Flash(p as usize - ROM_SIZE),
            1 => Target::Vram((p as usize) & (VRAM_SIZE - 1)),
            3 => Target::Ram((p as usize) & (RAM_SIZE - 1)),
            7 => Target::P4(p | 0xE000_0000),
            _ => Target::Other(p),
        }
    }

    fn reg_read(&mut self, a: u32) -> u32 {
        match a {
            sh4::EXPEVT => self.expevt,
            sh4::TRA => self.tra,
            0xFF00_0028 => self.intevt,
            SCFSR2 => SCFSR2_READY as u32,
            _ => {
                self.unmodelled += 1;
                self.regs.get(&a).copied().unwrap_or(0)
            }
        }
    }

    fn reg_write(&mut self, a: u32, v: u32) {
        match a {
            sh4::EXPEVT => self.expevt = v,
            sh4::TRA => self.tra = v,
            0xFF00_0028 => self.intevt = v,
            SCFTDR2 => self.serial.push(v as u8),
            SCFSR2 => {} // flags clear on write; ours are always "ready"
            _ => {
                self.unmodelled += 1;
                self.regs.insert(a, v);
            }
        }
    }

    /// Copies bytes into memory at a CPU address (loaders; RAM, VRAM, ROM and flash only).
    pub fn load(&mut self, addr: u32, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            let a = addr.wrapping_add(i as u32);
            match Self::decode(a) {
                Target::Ram(o) => self.ram[o] = b,
                Target::Vram(o) => self.vram[o] = b,
                Target::Rom(o) => self.rom[o] = b,
                Target::Flash(o) => self.flash[o] = b,
                _ => panic!("load into unmapped address {a:08X}"),
            }
        }
    }

    /// Reads a word at a CPU address (diagnostics, tests).
    pub fn peek32(&mut self, addr: u32) -> u32 {
        self.read32(addr)
    }
}

macro_rules! access {
    ($read:ident, $write:ident, $t:ty, $n:expr) => {
        #[inline]
        fn $read(&mut self, addr: u32) -> $t {
            let get = |m: &[u8], o: usize| <$t>::from_le_bytes(m[o..o + $n].try_into().unwrap());
            match Self::decode(addr) {
                Target::Ram(o) => get(&self.ram, o),
                Target::Rom(o) => get(&self.rom, o),
                Target::Flash(o) => get(&self.flash, o),
                Target::Vram(o) => get(&self.vram, o),
                Target::P4(a) => self.reg_read(a) as $t,
                Target::Other(p) => self.reg_read(p) as $t,
            }
        }
        #[inline]
        fn $write(&mut self, addr: u32, v: $t) {
            let put = |m: &mut [u8], o: usize| m[o..o + $n].copy_from_slice(&v.to_le_bytes());
            match Self::decode(addr) {
                Target::Ram(o) => put(&mut self.ram, o),
                Target::Vram(o) => put(&mut self.vram, o),
                Target::Rom(_) => self.rom_writes += 1,
                // Flash writes go through the FLASHROM syscall (M4 models the chip's commands).
                Target::Flash(_) => self.unmodelled += 1,
                Target::P4(a) => self.reg_write(a, v as u32),
                Target::Other(p) => self.reg_write(p, v as u32),
            }
        }
    };
}

impl Bus for Machine {
    access!(read8, write8, u8, 1);
    access!(read16, write16, u16, 2);
    access!(read32, write32, u32, 4);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ram_mirrors_through_p1_p2_and_area_3() {
        let mut m = Machine::new();
        m.write32(0x8C00_1000, 0xDEAD_BEEF);
        assert_eq!(m.read32(0xAC00_1000), 0xDEAD_BEEF);
        assert_eq!(m.read32(0x0C00_1000), 0xDEAD_BEEF);
        assert_eq!(m.read32(0x8D00_1000), 0xDEAD_BEEF); // 16 MB mirror
    }

    #[test]
    fn scif_collects_text_and_is_always_ready() {
        let mut m = Machine::new();
        assert_eq!(m.read16(SCFSR2) & 0x60, 0x60);
        m.write8(SCFTDR2, b'o');
        m.write8(0x1FE8_000C, b'k'); // area 7 is P4
        assert_eq!(m.serial, b"ok");
    }

    #[test]
    fn rom_is_read_only() {
        let mut m = Machine::new();
        m.rom[0] = 0x12;
        m.write8(0xA000_0000, 0x34);
        assert_eq!(m.read8(0xA000_0000), 0x12);
        assert_eq!(m.rom_writes, 1);
    }
}
