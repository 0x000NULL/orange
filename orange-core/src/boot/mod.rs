//! The HLE boot: no boot ROM or flash dump, ever.
//!
//! The boot ROM area holds our own image (`rom`): a trap at the reset vector and the font area. The
//! syscalls live where the boot ROM puts them, in RAM below 8C008000h, reached through vectors at
//! 8C0000B0h-8C0000BCh; ours are three-instruction stubs (`HLE_TRAP; RTS; NOP`) that call
//! `syscall` here and return as a real call would.
//!
//! Sources: Comstedt, "System Calls" (mc.pp.se/dc/syscalls.html, modified 2001-03-12): the vectors,
//! the function selection (r7; r1 for ROMFONT; r6 = -1 MISC / 0 GDROM) and each documented function;
//! "IP.BIN and 1ST_READ.BIN" (2000-11-16): the load addresses and the entry. The names below are
//! Comstedt's own ("totally arbitrary", he writes), not Sega's.
//!
//! **Provisional (CLEAN-ROOM):** the register state at the entry (SR, R15, VBR) is ours, not the
//! boot ROM's; it gets checked against what the exit titles assume at M2. Unimplemented functions
//! (the GD-ROM command codes, the font glyphs) log and fail. The flash is synthesized: our own
//! partition layout, blank until titles show what they read.

pub mod rom;

use crate::Dreamcast;
use crate::disc::{Disc, ipbin, iso9660::Volume};
use crate::sh4::{HLE_TRAP, SR_BL, SR_IMASK, SR_MD};
use std::io;

pub const VEC_SYSINFO: u32 = 0x8C00_00B0;
pub const VEC_ROMFONT: u32 = 0x8C00_00B4;
pub const VEC_FLASHROM: u32 = 0x8C00_00B8;
pub const VEC_GDROM: u32 = 0x8C00_00BC;
/// A vector IP.BIN's licence-screen code calls (observed from all six exit titles, 2026-10-18; no
/// allowed source documents it). Ours returns at once and logs the registers: what the code does
/// after the call is being observed.
pub const VEC_E0: u32 = 0x8C00_00E0;

/// Our stubs, 8 bytes apart, in the syscall area.
const STUBS: u32 = 0x8C00_1000;
const STUB_SYSINFO: u32 = STUBS;
const STUB_ROMFONT: u32 = STUBS + 8;
const STUB_FLASHROM: u32 = STUBS + 16;
const STUB_GDROM: u32 = STUBS + 24;
const STUB_E0: u32 = STUBS + 32;
/// An entry at the start of RAM that Soulcalibur calls through a pointer in its own boot file
/// (8C246B60h holds 8C000000h; observed 2026-10-18): the boot leaves code there. No allowed source
/// documents it. Ours logs the registers and returns, like the 8C0000E0h vector's.
pub const ENTRY_8C000000: u32 = 0x8C00_0000;
/// SYSINFO_ID's 8 bytes (ours: zero until M4 gives the console an id setting).
const SYSINFO_ID: u32 = STUBS + 0x100;

/// The stack and status we enter with (provisional, see above).
pub const ENTRY_STACK: u32 = 0x8D00_0000;
pub const ENTRY_SR: u32 = SR_MD | SR_BL | SR_IMASK;

#[derive(Debug, Default)]
pub struct Hle {
    pub meta: Option<ipbin::Meta>,
    pub font_locked: bool,
    /// One line per syscall that was not implemented or failed, for COMPAT and the tests.
    pub log: Vec<String>,
    /// Syscalls served.
    pub calls: u64,
    /// The last GD-ROM request id handed out.
    pub gd_next_id: u32,
    /// Each GD-ROM request's status until CHECK_COMMAND reports it.
    pub gd_status: std::collections::HashMap<u32, (i32, u32)>,
    /// GD-ROM vector calls by (r6, r7), counted (diagnostics: which functions a title uses).
    pub gd_calls: std::collections::BTreeMap<(i32, u32), u64>,
    /// The drive's lid: None closed; Some(n) open, closing after n more fields (`LID_HELD`: until
    /// a disc is given). Set by `Dreamcast::swap_disc`.
    pub lid: Option<u32>,
    /// Run-only value variation (diagnostics, `orange-test --gd-word2`): CHECK_COMMAND's word 2
    /// as the request's sectors x this, in place of x 2048.
    pub word2_per_sector: Option<u32>,
}

/// `Hle::lid` held open with no disc to close on.
pub const LID_HELD: u32 = u32::MAX;

/// GDROM_CHECK_DRIVE's drive statuses (Comstedt, syscalls.html): 2 standby, 6 "drive lid is
/// open", 7 "lid is closed, but there is no disc"; and its disc type 80h, a GD-ROM.
pub const DRIVE_STANDBY: u32 = 2;
pub const DRIVE_LID_OPEN: u32 = 6;
pub const DRIVE_NO_DISC: u32 = 7;
pub const DISC_GDROM: u32 = 0x80;

/// The drive status and disc type CHECK_DRIVE reports now.
pub fn drive_status(dc: &Dreamcast) -> (u32, u32) {
    match (dc.hle.lid, &dc.disc) {
        (Some(_), _) => (DRIVE_LID_OPEN, 0),
        (None, None) => (DRIVE_NO_DISC, 0),
        (None, Some(_)) => (DRIVE_STANDBY, DISC_GDROM),
    }
}

/// Loads IP.BIN and the boot file from the disc and sets the machine up to run IP.BIN's entry.
pub fn boot_disc(dc: &mut Dreamcast, disc: &mut Disc) -> io::Result<()> {
    let ti = disc.boot_track().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no data track"))?;
    let track_lba = disc.tracks[ti].lba;
    let ip = disc.read_bytes(track_lba, ipbin::SIZE)?;
    let meta = ipbin::Meta::parse(&ip).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "IP.BIN has no Dreamcast hardware id"))?;
    let vol = Volume::open(disc, track_lba)?;
    let entry = vol.find(disc, &meta.boot_file)?;
    let boot = disc.read_bytes(entry.lba, entry.size as usize)?;
    if ipbin::BOOT_FILE_LOAD as usize + boot.len() > 0x8D00_0000 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is {} bytes: past the end of RAM", meta.boot_file, boot.len())));
    }
    dc.bus.load(ipbin::LOAD, &ip);
    dc.bus.load(ipbin::BOOT_FILE_LOAD, &boot);
    install(dc);
    dc.hle.meta = Some(meta);
    dc.cpu.set_sr(ENTRY_SR);
    dc.cpu.r[15] = ENTRY_STACK;
    dc.cpu.pc = ipbin::ENTRY;
    Ok(())
}

/// Writes our ROM image, the syscall stubs and their vectors.
pub fn install(dc: &mut Dreamcast) {
    dc.bus.rom.copy_from_slice(&rom::image());
    synthesize_flash(&mut dc.bus.flash);
    // The boot leaves the factory block in place: Crazy Taxi reads 8C000070h without calling
    // SYSINFO_INIT (observed).
    for i in 0..FACTORY_SYSINFO.len() as u32 {
        dc.bus.write8(SYSINFO_AREA + i, FACTORY_SYSINFO[i as usize]);
    }
    let stub = [HLE_TRAP, 0x000B, 0x0009, 0x0009]; // trap; RTS; NOP; (pad)
    for at in [STUB_SYSINFO, STUB_ROMFONT, STUB_FLASHROM, STUB_GDROM, STUB_E0, ENTRY_8C000000] {
        for (i, w) in stub.iter().enumerate() {
            dc.bus.write16(at + 2 * i as u32, *w);
        }
    }
    for (v, s) in [
        (VEC_SYSINFO, STUB_SYSINFO),
        (VEC_ROMFONT, STUB_ROMFONT),
        (VEC_FLASHROM, STUB_FLASHROM),
        (VEC_GDROM, STUB_GDROM),
        (VEC_E0, STUB_E0),
    ] {
        dc.bus.write32(v, s);
    }
}

/// Serves the syscall whose stub trapped at `pc`. The CPU goes on to the stub's RTS.
pub fn syscall(dc: &mut Dreamcast, pc: u32) {
    dc.hle.calls += 1;
    let r = dc.cpu.r;
    if pc == STUB_GDROM {
        *dc.hle.gd_calls.entry((r[6] as i32, r[7])).or_default() += 1;
    }
    let ret: Option<u32> = match pc {
        STUB_SYSINFO => match r[7] {
            0 => {
                // SYSINFO_INIT: the factory block from the flash to 8C000068h-8C00007Fh (Comstedt)
                for i in 0..FACTORY_SYSINFO.len() as u32 {
                    let b = dc.bus.flash[(FACTORY_SYSINFO_AT + i) as usize];
                    dc.bus.write8(SYSINFO_AREA + i, b);
                }
                Some(0)
            }
            3 => Some(SYSINFO_ID),
            f => fail(dc, format!("SYSINFO r7={f}")),
        },
        STUB_ROMFONT => match r[1] {
            0 => Some(rom::FONT),
            1 => {
                let was = dc.hle.font_locked;
                dc.hle.font_locked = true;
                Some(if was { u32::MAX } else { 0 })
            }
            2 => {
                dc.hle.font_locked = false;
                None
            }
            f => fail(dc, format!("ROMFONT r1={f}")),
        },
        STUB_FLASHROM => flashrom(dc, r),
        STUB_GDROM => match (r[6] as i32, r[7]) {
            (-1, 0) => Some(0),               // MISC_INIT
            (-1, 1) => Some(0),               // MISC_SETVECTOR: accepted, superfunctions 1-7 are not dispatched yet
            (0, 2) | (0, 3) | (0, 9) => None, // MAINLOOP, INIT, RESET: nothing queued
            (0, 4) => {
                // CHECK_DRIVE: standby with a GD-ROM, the lid open, or no disc (`drive_status`)
                let (status, kind) = drive_status(dc);
                dc.bus.write32(r[4], status);
                dc.bus.write32(r[4].wrapping_add(4), kind);
                Some(0)
            }
            (0, 10) => Some(0), // SECTOR_MODE
            (0, 0) => {
                // SEND_COMMAND: r4 = the command code, r5 = its parameter block. Every code and block
                // is logged (none is documented in an allowed source). Code 17 reads sectors
                // (determined by testing: [FAD, count, buffer, 0], FAD B06Eh = the high-density
                // area's sector 16, the ISO9660 volume descriptor); the others "complete" at once,
                // moving no data. Each request keeps its status and the bytes it transferred.
                let p: Vec<u32> = (0..4).map(|i| dc.bus.read32(r[5].wrapping_add(4 * i))).collect();
                let ps: Vec<String> = p.iter().map(|v| format!("{v:08X}")).collect();
                dc.hle.log.push(format!("GD cmd {} params @{:08X} [{}] pr {:08X}", r[4], r[5], ps.join(" "), dc.cpu.pr));
                let status = match r[4] {
                    17 => match gd_read(dc, p[0], p[1], p[2]) {
                        2 => (2, p[1].wrapping_mul(dc.hle.word2_per_sector.unwrap_or(crate::disc::SECTOR as u32))),
                        s => (s, 0),
                    },
                    _ => (2, 0),
                };
                dc.hle.gd_next_id += 1;
                dc.hle.gd_status.insert(dc.hle.gd_next_id, status);
                Some(dc.hle.gd_next_id)
            }
            (0, 1) => {
                // CHECK_COMMAND (Comstedt): 0 no such request, 2 completed (0 if asked again),
                // -1 failed. Extended status: word 2 = the request's sectors x 2048 (value variation,
                // 2026-10-28: SA2's one-sector reads go on only with 800h, not with sectors x 0, 1,
                // 1024 or 4096; the scaling with the count is ours; CLEAN-ROOM); the other three
                // words are unknown and written 0.
                let (s, bytes) = dc.hle.gd_status.remove(&r[4]).unwrap_or((0, 0));
                for i in 0..4 {
                    dc.bus.write32(r[5].wrapping_add(4 * i), if i == 2 { bytes } else { 0 });
                }
                Some(s as u32)
            }
            (s, f) => fail(dc, format!("GDROM r6={s} r7={f} (the command queue is M4)")),
        },
        ENTRY_8C000000 => {
            let msg = format!("call 8C000000: r4 {:08X} r5 {:08X} r6 {:08X} r7 {:08X} pr {:08X}", r[4], r[5], r[6], r[7], dc.cpu.pr);
            dc.hle.log.push(msg);
            None
        }
        STUB_E0 => {
            let msg = format!("vector E0: r4 {:08X} r5 {:08X} r6 {:08X} r7 {:08X} pr {:08X}", r[4], r[5], r[6], r[7], dc.cpu.pr);
            dc.hle.log.push(msg);
            None
        }
        _ => fail(dc, format!("HLE trap at {pc:08X} outside the stubs")),
    };
    if let Some(v) = ret {
        dc.cpu.r[0] = v;
    }
}

/// The synthesized flash's partitions as (offset, size). The layout is ours (no allowed source gives
/// the real one; titles take offsets from FLASHROM_INFO): five 16 KB partitions from the start.
/// Their contents start blank (FFh) until titles show what they expect (every read is logged).
/// Where SYSINFO_INIT copies the flash's factory block to (Comstedt: 8C000068h-8C00007Fh).
pub const SYSINFO_AREA: u32 = 0x8C00_0068;
/// Where that block sits in our synthesized flash. **Ours, inferred:** Soulcalibur reads 2 bytes of
/// flash at 1A05Eh directly and Crazy Taxi reads the word at 8C000070h (the block's offset 8), so
/// the block is placed to make them the same field. Not from any dump (CLEAN-ROOM).
pub const FACTORY_SYSINFO_AT: u32 = 0x1A056;

/// The 12 bytes MvC2 compares with the start of the flash partition FLASHROM INFO gives it.
/// **Origin withdrawn (2026-10-28):** read as the operand at MvC2's compare, one byte a run, which
/// is register stepping (CLEAN-ROOM "No register stepping"); the script is deleted and the
/// constant waits on a decision. Not yet written into the synthesized flash: with it alone MvC2's check still
/// fails at a later step, and a header over erased data could mislead other titles (PROGRESS).
pub const PARTITION_HEADER: [u8; 12] = [0x4B, 0x41, 0x54, 0x41, 0x4E, 0x41, 0x5F, 0x46, 0x4C, 0x41, 0x53, 0x48];
/// The factory block's contents: FFh except the field at offset 8, "00" (3030h). **Candidate value,
/// its origin withdrawn (2026-10-28):** it was read as Crazy Taxi's compare operand (register
/// stepping, CLEAN-ROOM "No register stepping"). Value variation: with 3030h Crazy Taxi reads
/// 8C000070h and goes on; with FFFFh or 3031h it drives A30100C0h, which a retail console does not
/// answer. That supports an exact check but cannot derive the value; pending a decision.
pub const FACTORY_SYSINFO: [u8; 24] = {
    let mut b = [0xFF; 24];
    b[8] = b'0';
    b[9] = b'0';
    b
};

/// Writes the factory block into a blank synthesized flash.
pub fn synthesize_flash(flash: &mut [u8]) {
    let at = FACTORY_SYSINFO_AT as usize;
    flash[at..at + FACTORY_SYSINFO.len()].copy_from_slice(&FACTORY_SYSINFO);
}

pub const FLASH_PARTITIONS: [(u32, u32); 5] = [(0x0000, 0x4000), (0x4000, 0x4000), (0x8000, 0x4000), (0xC000, 0x4000), (0x10000, 0x4000)];

/// FLASHROM (Comstedt's "System Calls"): INFO (r7 = 0), READ (1), WRITE (2: only 1s become 0s),
/// DELETE (3: a partition back to all ones).
fn flashrom(dc: &mut Dreamcast, r: [u32; 16]) -> Option<u32> {
    let flash_len = dc.bus.flash.len() as u32;
    let in_flash = |at: u32, n: u32| at.checked_add(n).is_some_and(|end| end <= flash_len);
    match r[7] {
        0 => match FLASH_PARTITIONS.get(r[4] as usize) {
            Some(&(off, size)) => {
                dc.bus.write32(r[5], off);
                dc.bus.write32(r[5].wrapping_add(4), size);
                Some(0)
            }
            None => Some(u32::MAX),
        },
        1 if in_flash(r[4], r[6]) => {
            dc.hle.log.push(format!("FLASHROM read {:05X}+{:X} -> {:08X}", r[4], r[6], r[5]));
            for i in 0..r[6] {
                let b = dc.bus.flash[(r[4] + i) as usize];
                dc.bus.write8(r[5].wrapping_add(i), b);
            }
            Some(r[6])
        }
        2 if in_flash(r[4], r[6]) => {
            for i in 0..r[6] {
                let b = dc.bus.read8(r[5].wrapping_add(i));
                dc.bus.flash[(r[4] + i) as usize] &= b;
            }
            dc.bus.flash_dirty = true;
            Some(r[6])
        }
        3 => match FLASH_PARTITIONS.iter().find(|p| p.0 == r[4]) {
            Some(&(off, size)) => {
                dc.bus.flash[off as usize..(off + size) as usize].fill(0xFF);
                dc.bus.flash_dirty = true;
                Some(0)
            }
            None => Some(u32::MAX),
        },
        f => fail(dc, format!("FLASHROM r7={f} r4={:X} r5={:08X} r6={:X}", r[4], r[5], r[6])),
    }
}

/// GD command 17 (observed): `count` sectors from `fad` to `buf`. Returns the request status.
fn gd_read(dc: &mut Dreamcast, fad: u32, count: u32, buf: u32) -> i32 {
    if dc.hle.lid.is_some() {
        return -1;
    }
    let Some(disc) = dc.disc.as_mut() else { return -1 };
    match disc.read_bytes(fad.wrapping_sub(150), count as usize * crate::disc::SECTOR) {
        Ok(data) => {
            dc.bus.dma_begin("gd-rom (hle read)");
            dc.bus.load(buf, &data);
            dc.bus.dma_end(format!("fad {fad:X} x{count} -> {buf:08X}"));
            2
        }
        Err(e) => {
            dc.hle.log.push(format!("GD read FAD {fad:X} x{count}: {e}"));
            -1
        }
    }
}

fn fail(dc: &mut Dreamcast, why: String) -> Option<u32> {
    dc.hle.log.push(why);
    Some(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(dc: &mut Dreamcast, regs: &[(usize, u32)]) -> u32 {
        for &(i, v) in regs {
            dc.cpu.r[i] = v;
        }
        syscall(dc, STUB_FLASHROM);
        dc.cpu.r[0]
    }

    #[test]
    fn flashrom_info_read_write_delete() {
        let mut dc = Dreamcast::new();
        let buf = 0x8C10_0000;
        // INFO: partition 2's extent, from our layout; partition 5 does not exist
        assert_eq!(call(&mut dc, &[(7, 0), (4, 2), (5, buf)]), 0);
        assert_eq!((dc.bus.read32(buf), dc.bus.read32(buf + 4)), FLASH_PARTITIONS[2]);
        assert_eq!(call(&mut dc, &[(7, 0), (4, 5), (5, buf)]), u32::MAX);
        // WRITE only clears bits: F0h over a blank byte, then 0Fh over that leaves 00h
        dc.bus.write8(buf, 0xF0);
        assert!(!dc.bus.flash_dirty);
        assert_eq!(call(&mut dc, &[(7, 2), (4, 0x8001), (5, buf), (6, 1)]), 1);
        assert!(dc.bus.flash_dirty, "a write marks the flash for the apps' save");
        dc.bus.write8(buf, 0x0F);
        call(&mut dc, &[(7, 2), (4, 0x8001), (5, buf), (6, 1)]);
        // READ it back
        assert_eq!(call(&mut dc, &[(7, 1), (4, 0x8000), (5, buf), (6, 2)]), 2);
        assert_eq!((dc.bus.read8(buf), dc.bus.read8(buf + 1)), (0xFF, 0x00));
        // DELETE the partition: all ones again
        assert_eq!(call(&mut dc, &[(7, 3), (4, 0x8000)]), 0);
        assert_eq!(dc.bus.flash[0x8001], 0xFF);
    }

    fn check_drive(dc: &mut Dreamcast) -> (u32, u32) {
        let out = 0x8C20_0200;
        (dc.cpu.r[4], dc.cpu.r[6], dc.cpu.r[7]) = (out, 0, 4);
        syscall(dc, STUB_GDROM);
        (dc.bus.read32(out), dc.bus.read32(out + 4))
    }

    #[test]
    fn check_drive_reports_the_lid_and_no_disc() {
        let mut dc = Dreamcast::new();
        assert_eq!(check_drive(&mut dc), (DRIVE_NO_DISC, 0), "no disc, lid closed");
        dc.swap_disc(None, 60);
        assert_eq!(check_drive(&mut dc), (DRIVE_LID_OPEN, 0));
        for _ in 0..100 {
            dc.run_field();
        }
        assert_eq!(check_drive(&mut dc), (DRIVE_LID_OPEN, 0), "held open with no disc");
        let (status, ext) = gd_command(&mut dc, 17, [0xB06E, 1, 0x8C30_0000, 0]);
        assert_eq!((status, ext[2]), (u32::MAX, 0), "no read with the lid open");
    }

    /// SEND_COMMAND then CHECK_COMMAND; returns (CHECK's status, the four extended-status words).
    fn gd_command(dc: &mut Dreamcast, code: u32, params: [u32; 4]) -> (u32, [u32; 4]) {
        let (block, ext) = (0x8C20_0000, 0x8C20_0100);
        for (i, v) in params.iter().enumerate() {
            dc.bus.write32(block + 4 * i as u32, *v);
        }
        (dc.cpu.r[4], dc.cpu.r[5], dc.cpu.r[6], dc.cpu.r[7]) = (code, block, 0, 0);
        syscall(dc, STUB_GDROM);
        let id = dc.cpu.r[0];
        (dc.cpu.r[4], dc.cpu.r[5], dc.cpu.r[6], dc.cpu.r[7]) = (id, ext, 0, 1);
        syscall(dc, STUB_GDROM);
        (dc.cpu.r[0], std::array::from_fn(|i| dc.bus.read32(ext + 4 * i as u32)))
    }

    #[test]
    fn check_command_reports_the_bytes_a_request_transferred_in_word_2() {
        let disc = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/roms/bin/hello/hello.gdi");
        let mut dc = Dreamcast::open(std::path::Path::new(disc)).unwrap();
        // a read of two sectors at FAD 150 (LBA 0) moved 4096 bytes
        assert_eq!(gd_command(&mut dc, 17, [150, 2, 0x8C30_0000, 0]), (2, [0, 0, 4096, 0]));
        // a command that moves no data
        assert_eq!(gd_command(&mut dc, 24, [0; 4]), (2, [0; 4]));
        // a failed read (far past the disc) transferred nothing
        let (status, ext) = gd_command(&mut dc, 17, [0x00FF_0000, 1, 0x8C30_0000, 0]);
        assert_eq!((status, ext[2]), (u32::MAX, 0));
    }
}

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
crate::fields!(Hle { font_locked, gd_next_id, gd_status, lid });
