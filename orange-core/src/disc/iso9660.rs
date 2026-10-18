//! ISO9660 on a data track (ECMA-119): the primary volume descriptor at the track's sector 16, the
//! root directory, and file lookup by name.
//!
//! A GD-ROM's extents are absolute disc addresses; whether they count as LBAs or as frame
//! addresses (LBA + 150) is detected from the root directory's own "." record, which must point at
//! the sector it sits in (see `disc`'s provisional note).

use super::{Disc, FAD_OFFSET, SECTOR};
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// The first sector, as an LBA on the disc.
    pub lba: u32,
    pub size: u32,
    pub dir: bool,
}

fn err(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.into())
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// The volume on the data track starting at `track_lba`.
pub struct Volume {
    /// Subtracted from an extent to get an LBA (0 or 150).
    pub bias: u32,
    pub root: Entry,
}

impl Volume {
    pub fn open(disc: &mut Disc, track_lba: u32) -> io::Result<Volume> {
        let mut pvd = [0u8; SECTOR];
        disc.read_lba(track_lba + 16, &mut pvd)?;
        if pvd[0] != 1 || &pvd[1..6] != b"CD001" {
            return Err(err("no ISO9660 primary volume descriptor at sector 16"));
        }
        let rec = &pvd[156..156 + 34];
        let extent = le32(rec, 2);
        let size = le32(rec, 10);
        for bias in [FAD_OFFSET, 0] {
            let Some(lba) = extent.checked_sub(bias) else { continue };
            let mut dir = [0u8; SECTOR];
            if disc.read_lba(lba, &mut dir).is_ok() && dir[0] >= 34 && le32(&dir, 2) == extent && dir[32] == 1 && dir[33] == 0 {
                return Ok(Volume { bias, root: Entry { name: String::new(), lba, size, dir: true } });
            }
        }
        Err(err(format!("the root directory's extent {extent} points at no matching directory")))
    }

    pub fn list(&self, disc: &mut Disc, dir: &Entry) -> io::Result<Vec<Entry>> {
        let data = disc.read_bytes(dir.lba, dir.size as usize)?;
        let mut out = Vec::new();
        let mut at = 0;
        while at < data.len() {
            let len = data[at] as usize;
            if len == 0 {
                // Records never cross a sector: skip to the next one.
                at = (at / SECTOR + 1) * SECTOR;
                continue;
            }
            let r = &data[at..(at + len).min(data.len())];
            if r.len() < 34 {
                break;
            }
            let nl = r[32] as usize;
            let raw = &r[33..(33 + nl).min(r.len())];
            if !(nl == 1 && (raw[0] == 0 || raw[0] == 1)) {
                let name = String::from_utf8_lossy(raw);
                let name = name.split(';').next().unwrap_or("").trim_end_matches('.').to_string();
                let extent = le32(r, 2);
                let lba = extent.checked_sub(self.bias).ok_or_else(|| err(format!("{name}: extent {extent}")))?;
                out.push(Entry { name, lba, size: le32(r, 10), dir: r[25] & 2 != 0 });
            }
            at += len;
        }
        Ok(out)
    }

    /// Finds a file in the root directory by name (case-insensitive, version suffix ignored).
    pub fn find(&self, disc: &mut Disc, name: &str) -> io::Result<Entry> {
        self.list(disc, &self.root.clone())?
            .into_iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{name} is not in the root directory")))
    }
}
