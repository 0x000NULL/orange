//! Builds small GD-ROM images of our own programs: a `.gdi` and a `.cue` over the same three track
//! files, laid out as a GD-ROM is (a single-density data track and audio track, then the
//! high-density data track at `HD_LBA` holding IP.BIN, an ISO9660 volume and the boot file).
//!
//! IP.BIN is ours: the meta-information fields (Comstedt, "IP0000.BIN files") with our own names,
//! and at 300h a three-instruction bootstrap that jumps to 8C010000h. It carries no Sega code (the
//! licence-screen code real discs carry is not needed: the HLE boot does not check it).
//! ISO9660 follows ECMA-119; extents are written as frame addresses (LBA + 150), the convention the
//! reader has to detect anyway (orange-core `disc::iso9660`).

use orange_core::disc::{FAD_OFFSET, HD_LBA, RAW, SECTOR, ipbin};
use std::io;
use std::path::Path;

/// Frames in the single-density tracks (data, then audio) and the least in the high-density track.
const SD_DATA_FRAMES: u32 = 64;
const SD_AUDIO_FRAMES: u32 = 64;
const HD_MIN_FRAMES: u32 = 64;

/// Turns an ELF (ours: little-endian SH, linked at 8C010000h) into the flat boot file.
pub fn elf_to_bin(elf: &[u8]) -> Result<Vec<u8>, String> {
    let u16le = |at: usize| u16::from_le_bytes(elf[at..at + 2].try_into().unwrap());
    let u32le = |at: usize| u32::from_le_bytes(elf[at..at + 4].try_into().unwrap());
    if elf.len() < 52 || &elf[..4] != b"\x7fELF" || elf[4] != 1 || elf[5] != 1 {
        return Err("not a 32-bit little-endian ELF".into());
    }
    if u16le(18) != 42 {
        return Err(format!("ELF machine {} is not SH (42)", u16le(18)));
    }
    let (phoff, phnum, phentsize) = (u32le(28) as usize, u16le(44) as usize, u16le(42) as usize);
    let mut segs = Vec::new();
    for i in 0..phnum {
        let p = phoff + i * phentsize;
        if u32le(p) == 1 && u32le(p + 16) > 0 {
            segs.push((u32le(p + 8), u32le(p + 4) as usize, u32le(p + 16) as usize)); // vaddr, offset, filesz
        }
    }
    let base = segs.iter().map(|s| s.0).min().ok_or("no loadable segment")?;
    if base != ipbin::BOOT_FILE_LOAD {
        return Err(format!("linked at {base:08X}, not {:08X}", ipbin::BOOT_FILE_LOAD));
    }
    let end = segs.iter().map(|s| s.0 as usize + s.2).max().unwrap();
    let mut out = vec![0u8; end - base as usize];
    for (va, off, sz) in segs {
        let at = (va - base) as usize;
        out[at..at + sz].copy_from_slice(&elf[off..off + sz]);
    }
    Ok(out)
}

fn put(b: &mut [u8], at: usize, s: &str, len: usize) {
    let mut f = s.as_bytes().to_vec();
    f.resize(len, b' ');
    b[at..at + len].copy_from_slice(&f[..len]);
}

/// Our IP.BIN (32 KB).
pub fn ip_bin(title: &str) -> Vec<u8> {
    let mut ip = vec![0u8; ipbin::SIZE];
    ip[..16].copy_from_slice(ipbin::HARDWARE_ID);
    put(&mut ip, 0x10, "ORANGE HOMEBREW", 16);
    put(&mut ip, 0x20, "0000 CD-ROM1/1", 16);
    put(&mut ip, 0x30, "JUE", 8);
    put(&mut ip, 0x38, "0000000", 8);
    put(&mut ip, 0x40, "T-ORANGE", 10);
    put(&mut ip, 0x4A, "V1.000", 6);
    put(&mut ip, 0x50, "20261018", 16);
    put(&mut ip, 0x60, "1ST_READ.BIN", 16);
    put(&mut ip, 0x70, "ORANGE", 16);
    put(&mut ip, 0x80, title, 128);
    // 300h: MOV.L @(1,PC),R0 (the word at 308h); JMP @R0; NOP; NOP; .long 8C010000h
    for (i, w) in [0xD001u16, 0x402B, 0x0009, 0x0009].iter().enumerate() {
        ip[0x300 + 2 * i..0x302 + 2 * i].copy_from_slice(&w.to_le_bytes());
    }
    ip[0x308..0x30C].copy_from_slice(&ipbin::BOOT_FILE_LOAD.to_le_bytes());
    ip
}

fn both16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    b[at + 2..at + 4].copy_from_slice(&v.to_be_bytes());
}
fn both32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    b[at + 4..at + 8].copy_from_slice(&v.to_be_bytes());
}

/// An ECMA-119 directory record.
fn dir_record(extent: u32, size: u32, dir: bool, name: &[u8]) -> Vec<u8> {
    let len = 33 + name.len() + (name.len() + 1) % 2;
    let mut r = vec![0u8; len];
    r[0] = len as u8;
    both32(&mut r, 2, extent);
    both32(&mut r, 10, size);
    r[18..25].copy_from_slice(&[126, 10, 18, 0, 0, 0, 0]); // 2026-10-18 00:00:00 UTC
    r[25] = if dir { 2 } else { 0 };
    both16(&mut r, 28, 1);
    r[32] = name.len() as u8;
    r[33..33 + name.len()].copy_from_slice(name);
    r
}

/// The high-density data track's user data: IP.BIN, the volume, the boot file.
pub fn hd_track(title: &str, boot: &[u8]) -> Vec<u8> {
    let fad = |rel: u32| HD_LBA + FAD_OFFSET + rel;
    let boot_sectors = boot.len().div_ceil(SECTOR) as u32;
    let total = (21 + boot_sectors).max(HD_MIN_FRAMES);
    let mut t = vec![0u8; total as usize * SECTOR];
    t[..ipbin::SIZE].copy_from_slice(&ip_bin(title));
    // Root directory (sector 18): ".", "..", 1ST_READ.BIN.
    let mut root = Vec::new();
    root.extend(dir_record(fad(18), SECTOR as u32, true, &[0]));
    root.extend(dir_record(fad(18), SECTOR as u32, true, &[1]));
    root.extend(dir_record(fad(21), boot.len() as u32, false, b"1ST_READ.BIN;1"));
    t[18 * SECTOR..18 * SECTOR + root.len()].copy_from_slice(&root);
    // Path tables (sectors 19 L, 20 M): the root only.
    let pt = |big: bool| {
        let mut p = vec![1u8, 0];
        let e = fad(18);
        p.extend(if big { e.to_be_bytes() } else { e.to_le_bytes() });
        p.extend([0, 1, 0, 0]);
        p
    };
    let ptl = pt(false);
    t[19 * SECTOR..19 * SECTOR + ptl.len()].copy_from_slice(&ptl);
    let ptm = pt(true);
    t[20 * SECTOR..20 * SECTOR + ptm.len()].copy_from_slice(&ptm);
    // Primary volume descriptor (sector 16) and the terminator (17).
    let p = 16 * SECTOR;
    t[p] = 1;
    t[p + 1..p + 6].copy_from_slice(b"CD001");
    t[p + 6] = 1;
    put(&mut t, p + 8, "SEGA SEGAKATANA", 32);
    put(&mut t, p + 40, "ORANGE_TEST", 32);
    both32(&mut t, p + 80, fad(total));
    both16(&mut t, p + 120, 1);
    both16(&mut t, p + 124, 1);
    both16(&mut t, p + 128, SECTOR as u16);
    both32(&mut t, p + 132, ptl.len() as u32);
    t[p + 140..p + 144].copy_from_slice(&fad(19).to_le_bytes());
    t[p + 148..p + 152].copy_from_slice(&fad(20).to_be_bytes());
    let rr = dir_record(fad(18), SECTOR as u32, true, &[0]);
    t[p + 156..p + 156 + 34].copy_from_slice(&rr);
    t[p + 881] = 1;
    let q = 17 * SECTOR;
    t[q] = 255;
    t[q + 1..q + 6].copy_from_slice(b"CD001");
    t[q + 6] = 1;
    t[21 * SECTOR..21 * SECTOR + boot.len()].copy_from_slice(boot);
    t
}

fn bcd(v: u32) -> u8 {
    (((v / 10) << 4) | (v % 10)) as u8
}

/// Raw Mode 1 frames (2352 bytes: sync, header, user data; EDC/ECC left zero) for user data at `lba`.
pub fn raw_mode1(data: &[u8], lba: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / SECTOR * RAW);
    for (i, s) in data.chunks(SECTOR).enumerate() {
        let fad = lba + FAD_OFFSET + i as u32;
        let mut f = vec![0u8; RAW];
        f[1..11].fill(0xFF);
        f[12] = bcd(fad / 75 / 60);
        f[13] = bcd(fad / 75 % 60);
        f[14] = bcd(fad % 75);
        f[15] = 1;
        f[16..16 + s.len()].copy_from_slice(s);
        out.extend(f);
    }
    out
}

/// Writes `<dir>/<name>.gdi`, `<dir>/<name>.cue` and their track files.
pub fn write_images(dir: &Path, name: &str, title: &str, boot: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut sd = vec![0u8; SD_DATA_FRAMES as usize * SECTOR];
    sd[..ipbin::SIZE].copy_from_slice(&ip_bin(title));
    std::fs::write(dir.join("track01.bin"), raw_mode1(&sd, 0))?;
    std::fs::write(dir.join("track02.raw"), vec![0u8; SD_AUDIO_FRAMES as usize * RAW])?;
    std::fs::write(dir.join("track03.bin"), raw_mode1(&hd_track(title, boot), HD_LBA))?;
    let gdi = format!("3\n1 0 4 2352 track01.bin 0\n2 {SD_DATA_FRAMES} 0 2352 track02.raw 0\n3 {HD_LBA} 4 2352 track03.bin 0\n");
    std::fs::write(dir.join(format!("{name}.gdi")), gdi)?;
    let cue = "REM SINGLE-DENSITY AREA\n\
               FILE \"track01.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n\
               FILE \"track02.raw\" BINARY\n  TRACK 02 AUDIO\n    INDEX 01 00:00:00\n\
               REM HIGH-DENSITY AREA\n\
               FILE \"track03.bin\" BINARY\n  TRACK 03 MODE1/2352\n    INDEX 01 00:00:00\n";
    std::fs::write(dir.join(format!("{name}.cue")), cue)?;
    Ok(())
}
