//! Disc images: the track model, the readers (`.gdi`, `.cue`, `.chd`, `.m3u`), ISO9660 and IP.BIN.
//!
//! Every image is streamed: a track keeps its file open and reads a frame at a time.
//!
//! Addresses: an LBA is a sector number on the disc. CD frame addresses (FAD) are LBA + 150, the
//! two-second lead-in of the CD standards (ECMA-130, and SFF-8020/MMC's MSF addressing).
//! Where the high-density area starts (`HD_LBA`) is observed (CLEAN-ROOM, 2026-10-21): all nine
//! exit and spare images' own track tables, and the first disc read of a title. `.gdi` files state
//! their track LBAs themselves; `.cue` and `.chd` need `HD_LBA`. **Provisional (CLEAN-ROOM):**
//! which address convention a GD-ROM's ISO9660 extents use; the ISO9660 reader detects it from the
//! root directory's own record.

pub mod chd;
pub mod cue;
pub mod gdi;
pub mod ipbin;
pub mod iso9660;
pub mod m3u;

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// User bytes in a Mode 1 data sector.
pub const SECTOR: usize = 2048;
/// A raw CD frame's sector bytes.
pub const RAW: usize = 2352;
/// FAD = LBA + 150.
pub const FAD_OFFSET: u32 = 150;
/// The first sector of the high-density area, as an LBA (observed: see the module notes).
pub const HD_LBA: u32 = 45000;

/// Where a track's frames come from.
pub trait FrameSource: Send {
    /// Reads frame `index` (0 = the track's first frame) into `out`: 2048 user bytes for a data track,
    /// or the 2352 sample bytes of an audio frame.
    fn read(&mut self, index: u32, out: &mut [u8]) -> io::Result<()>;
}

pub struct Track {
    pub number: u32,
    /// The track's first sector (INDEX 01).
    pub lba: u32,
    pub frames: u32,
    pub audio: bool,
    pub src: Box<dyn FrameSource>,
}

impl Track {
    pub fn contains(&self, lba: u32) -> bool {
        lba >= self.lba && lba - self.lba < self.frames
    }
}

pub struct Disc {
    pub tracks: Vec<Track>,
}

impl Disc {
    /// The first track of the high-density area (a GD-ROM's track 3), else the first data track.
    pub fn boot_track(&self) -> Option<usize> {
        self.tracks.iter().position(|t| !t.audio && t.lba >= HD_LBA).or_else(|| self.tracks.iter().position(|t| !t.audio))
    }

    /// Reads the user data of a data sector by LBA.
    pub fn read_lba(&mut self, lba: u32, out: &mut [u8; SECTOR]) -> io::Result<()> {
        let t = self
            .tracks
            .iter_mut()
            .find(|t| t.contains(lba))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("LBA {lba} is on no track")))?;
        if t.audio {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("LBA {lba} is on audio track {}", t.number)));
        }
        let i = lba - t.lba;
        t.src.read(i, out)
    }

    /// Reads `count` bytes starting at an LBA (whole sectors, then trimmed).
    pub fn read_bytes(&mut self, lba: u32, count: usize) -> io::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(count.div_ceil(SECTOR) * SECTOR);
        let mut buf = [0u8; SECTOR];
        let mut l = lba;
        while out.len() < count {
            self.read_lba(l, &mut buf)?;
            out.extend_from_slice(&buf);
            l += 1;
        }
        out.truncate(count);
        Ok(out)
    }
}

/// Opens a disc image by its extension: `.gdi`, `.cue`, `.chd` (feature `chd`), or `.m3u` (its
/// first disc).
pub fn open(path: &Path) -> io::Result<Disc> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "gdi" => gdi::open(path),
        "cue" => cue::open(path),
        "chd" => chd::open(path),
        "m3u" => {
            let discs = m3u::read(path)?;
            let first = discs.first().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "empty .m3u"))?;
            open(first)
        }
        _ => Err(io::Error::new(io::ErrorKind::Unsupported, format!("not a disc image this build reads: {}", path.display()))),
    }
}

/// A seekable byte source: a file, or an app's callback (orange-ffi).
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

/// Opens a sheet's track file by the name the sheet gives it: the file and its length.
pub type Opener<'a> = dyn FnMut(&str) -> io::Result<(Box<dyn ReadSeek>, u64)> + 'a;

/// An opener for the files beside a sheet at `path`.
pub(crate) fn beside(path: &Path) -> impl FnMut(&str) -> io::Result<(Box<dyn ReadSeek>, u64)> + '_ {
    let dir = path.parent().unwrap_or(Path::new("."));
    move |name| {
        let p = dir.join(name);
        let file = File::open(&p).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", p.display())))?;
        let len = file.metadata()?.len();
        Ok((Box::new(file), len))
    }
}

/// A track stored in a file of whole frames (`.gdi` and `.cue` tracks).
pub struct FileTrack {
    file: Box<dyn ReadSeek>,
    /// Where the track's first frame starts in the file.
    offset: u64,
    /// Bytes per frame in the file: 2352 (raw) or 2048 (cooked).
    frame_bytes: u64,
    /// Where the user data sits in a frame (16 in a raw Mode 1 frame; 0 for audio and cooked).
    data_at: usize,
    audio: bool,
    raw: Vec<u8>,
}

impl FileTrack {
    /// A track from `offset` in `file` (`len` bytes, named `name` in errors) to its end.
    pub fn new(file: Box<dyn ReadSeek>, len: u64, name: &str, offset: u64, frame_bytes: u64, audio: bool) -> io::Result<(Self, u32)> {
        if frame_bytes != RAW as u64 && frame_bytes != SECTOR as u64 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{name}: {frame_bytes}-byte frames")));
        }
        let frames = (len.saturating_sub(offset) / frame_bytes) as u32;
        let data_at = if !audio && frame_bytes == RAW as u64 { 16 } else { 0 };
        Ok((FileTrack { file, offset, frame_bytes, data_at, audio, raw: vec![0; frame_bytes as usize] }, frames))
    }
}

impl FrameSource for FileTrack {
    fn read(&mut self, index: u32, out: &mut [u8]) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(self.offset + index as u64 * self.frame_bytes))?;
        self.file.read_exact(&mut self.raw)?;
        let n = if self.audio { out.len().min(self.raw.len()) } else { SECTOR };
        out[..n].copy_from_slice(&self.raw[self.data_at..self.data_at + n]);
        Ok(())
    }
}

/// Splits a line into words, keeping "quoted strings" whole (the quotes removed).
pub(crate) fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

pub(crate) fn bad(path: &Path, why: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{}: {why}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_keep_quoted_names() {
        assert_eq!(words(r#"3 45000 4 2352 "track 03.bin" 0"#), ["3", "45000", "4", "2352", "track 03.bin", "0"]);
        assert_eq!(words("  FILE \"a b.bin\" BINARY "), ["FILE", "a b.bin", "BINARY"]);
    }
}
