//! `.gdi`: a text list of a GD-ROM's tracks, one file each. Observed format (the files are plain
//! text): a first line with the track count, then per track `number lba type sector_size file
//! offset`, where type 4 is data and 0 audio, and the file name may be quoted.

use super::{Disc, FileTrack, Opener, Track, bad, beside, words};
use std::io;
use std::path::Path;

pub fn open(path: &Path) -> io::Result<Disc> {
    let text = std::fs::read_to_string(path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    parse(&text, path, &mut beside(path))
}

/// A `.gdi`'s text, its track files opened by name through `open` (`path` names it in errors).
pub fn parse(text: &str, path: &Path, open: &mut Opener) -> io::Result<Disc> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let count: usize = lines.next().and_then(|l| l.parse().ok()).ok_or_else(|| bad(path, "no track count"))?;
    let mut tracks = Vec::new();
    for line in lines {
        let w = words(line);
        if w.len() < 6 {
            return Err(bad(path, format!("track line `{line}`")));
        }
        let num = |i: usize| w[i].parse::<u64>().map_err(|_| bad(path, format!("track line `{line}`")));
        let (number, lba, kind, size) = (num(0)? as u32, num(1)? as u32, num(2)?, num(3)?);
        let offset = num(5)?;
        let audio = match kind {
            0 => true,
            4 => false,
            k => return Err(bad(path, format!("track {number} has type {k}"))),
        };
        let (file, len) = open(&w[4])?;
        let (src, frames) = FileTrack::new(file, len, &w[4], offset, size, audio)?;
        tracks.push(Track { number, lba, frames, audio, src: Box::new(src) });
    }
    if tracks.len() != count {
        return Err(bad(path, format!("{} tracks listed, {count} announced", tracks.len())));
    }
    Ok(Disc { tracks })
}
