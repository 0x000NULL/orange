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
//! (FLASHROM's partitions, the GD-ROM command queue, the font glyphs) log and fail; M4 fills them.

pub mod rom;

use crate::Dreamcast;
use crate::disc::{Disc, ipbin, iso9660::Volume};
use crate::sh4::{Bus, HLE_TRAP, SR_BL, SR_IMASK, SR_MD};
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
    let stub = [HLE_TRAP, 0x000B, 0x0009, 0x0009]; // trap; RTS; NOP; (pad)
    for at in [STUB_SYSINFO, STUB_ROMFONT, STUB_FLASHROM, STUB_GDROM, STUB_E0] {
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
    let ret: Option<u32> = match pc {
        STUB_SYSINFO => match r[7] {
            0 => Some(0),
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
        STUB_FLASHROM => fail(dc, format!("FLASHROM r7={} (the synthesized flash is M4)", r[7])),
        STUB_GDROM => match (r[6] as i32, r[7]) {
            (-1, 0) => Some(0),               // MISC_INIT
            (-1, 1) => Some(0),               // MISC_SETVECTOR: accepted, superfunctions 1-7 are not dispatched yet
            (0, 2) | (0, 3) | (0, 9) => None, // MAINLOOP, INIT, RESET: nothing queued
            (0, 4) => {
                // CHECK_DRIVE: standby (2), a GD-ROM (80h)
                dc.bus.write32(r[4], 2);
                dc.bus.write32(r[4].wrapping_add(4), 0x80);
                Some(0)
            }
            (0, 10) => Some(0), // SECTOR_MODE
            (0, 0) => {
                // SEND_COMMAND: r4 = the command code, r5 = its parameter block. Logged while the codes
                // are being observed (none is documented in an allowed source); every request
                // "completes" at once.
                let p: Vec<String> = (0..4).map(|i| format!("{:08X}", dc.bus.read32(r[5].wrapping_add(4 * i)))).collect();
                dc.hle.log.push(format!("GD cmd {} params @{:08X} [{}] pr {:08X}", r[4], r[5], p.join(" "), dc.cpu.pr));
                dc.hle.gd_next_id += 1;
                Some(dc.hle.gd_next_id)
            }
            (0, 1) => {
                // CHECK_COMMAND: completed (2), extended status zero
                for i in 0..4 {
                    dc.bus.write32(r[5].wrapping_add(4 * i), 0);
                }
                Some(2)
            }
            (s, f) => fail(dc, format!("GDROM r6={s} r7={f} (the command queue is M4)")),
        },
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

fn fail(dc: &mut Dreamcast, why: String) -> Option<u32> {
    dc.hle.log.push(why);
    Some(u32::MAX)
}
