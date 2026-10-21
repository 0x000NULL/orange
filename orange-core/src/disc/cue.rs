//! `.cue` for GD-ROMs: one FILE per track, the areas marked by `REM SINGLE-DENSITY AREA` and
//! `REM HIGH-DENSITY AREA` comments (the layout Redump's GD-ROM cues use). Each area's LBAs count
//! from its own start: 0 for the single-density area, `HD_LBA` for the high-density area
//! (observed, see `disc`). A track starts at its INDEX 01.

use super::{Disc, FileTrack, HD_LBA, Opener, RAW, SECTOR, Track, bad, beside, words};
use std::io;
use std::path::Path;

fn msf(s: &str) -> Option<u32> {
    let p: Vec<u32> = s.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    match p[..] {
        [m, s, f] => Some((m * 60 + s) * 75 + f),
        _ => None,
    }
}

pub fn open(path: &Path) -> io::Result<Disc> {
    let text = std::fs::read_to_string(path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    parse(&text, path, &mut beside(path))
}

/// A `.cue`'s text, its track files opened by name through `open` (`path` names it in errors).
/// Without area comments, track 3 starts the high-density area (a GD-ROM's boot track; the rule
/// basket's DISC-PROBE.md states for Redump sheets). A file's first track without an INDEX 01
/// starts at the file's start (basket's shared probe sheets have none).
pub fn parse(text: &str, path: &Path, open: &mut Opener) -> io::Result<Disc> {
    let mut areas_marked = false;
    // No TRACK yet in the current FILE.
    let mut fresh_file = false;
    // Where the next file starts on the disc.
    let mut area_next = 0u32;
    let mut file: Option<String> = None;
    let mut file_start = 0u32;
    // The track being read: number, mode (audio, frame bytes), first in its file.
    let mut cur: Option<(u32, bool, u64, bool)> = None;
    let mut tracks: Vec<Track> = Vec::new();
    // Places a track at frame `at` of the current file; returns where the next file starts.
    let mut place = |tracks: &mut Vec<Track>, file: &Option<String>, file_start: u32, (number, audio, fb): (u32, bool, u64), at: u32| {
        let name = file.clone().ok_or_else(|| bad(path, "TRACK before FILE"))?;
        let (f, len) = open(&name)?;
        let (src, frames_in_file) = FileTrack::new(f, len, &name, at as u64 * fb, fb, audio)?;
        tracks.push(Track { number, lba: file_start + at, frames: frames_in_file, audio, src: Box::new(src) });
        io::Result::Ok(file_start + at + frames_in_file)
    };
    // A track still waiting for its INDEX 01 when the next FILE or TRACK (or the end) comes.
    let unindexed = |number: u32| bad(path, format!("track {number} has no INDEX 01"));
    for line in text.lines() {
        let w = words(line);
        let Some(head) = w.first().map(|s| s.to_ascii_uppercase()) else { continue };
        match head.as_str() {
            "REM" => {
                let rest = line.to_ascii_uppercase();
                if rest.contains("HIGH-DENSITY") {
                    area_next = area_next.max(HD_LBA);
                }
                areas_marked |= rest.contains("DENSITY AREA");
            }
            "FILE" => {
                if let Some((number, audio, fb, first)) = cur.take() {
                    if !first {
                        return Err(unindexed(number));
                    }
                    area_next = place(&mut tracks, &file, file_start, (number, audio, fb), 0)?;
                }
                file = Some(w.get(1).cloned().ok_or_else(|| bad(path, "FILE without a name"))?);
                file_start = area_next;
                fresh_file = true;
            }
            "TRACK" => {
                let number = w.get(1).and_then(|n| n.parse().ok()).ok_or_else(|| bad(path, line))?;
                let mode = w.get(2).map(|m| m.to_ascii_uppercase()).unwrap_or_default();
                let (audio, fb) = match mode.as_str() {
                    "AUDIO" => (true, RAW as u64),
                    "MODE1/2352" => (false, RAW as u64),
                    "MODE1/2048" => (false, SECTOR as u64),
                    m => return Err(bad(path, format!("track {number} mode {m}"))),
                };
                if let Some((n, a, f, first)) = cur.take() {
                    if !first {
                        return Err(unindexed(n));
                    }
                    area_next = place(&mut tracks, &file, file_start, (n, a, f), 0)?;
                }
                // only when track 3 starts its own file: in one file for every track, the INDEX
                // positions are the layout
                if number == 3 && !areas_marked && fresh_file {
                    file_start = file_start.max(HD_LBA);
                }
                cur = Some((number, audio, fb, fresh_file));
                fresh_file = false;
            }
            "INDEX" if w.get(1).map(String::as_str) == Some("01") => {
                let (number, audio, fb, _) = cur.take().ok_or_else(|| bad(path, "INDEX before TRACK"))?;
                let at = w.get(2).and_then(|s| msf(s)).ok_or_else(|| bad(path, line))?;
                area_next = place(&mut tracks, &file, file_start, (number, audio, fb), at)?;
            }
            _ => {}
        }
    }
    if let Some((number, audio, fb, first)) = cur.take() {
        if !first {
            return Err(unindexed(number));
        }
        place(&mut tracks, &file, file_start, (number, audio, fb), 0)?;
    }
    if tracks.is_empty() {
        return Err(bad(path, "no tracks"));
    }
    Ok(Disc { tracks })
}

#[cfg(test)]
mod tests {
    #[test]
    fn msf_to_frames() {
        assert_eq!(super::msf("00:02:00"), Some(150));
        assert_eq!(super::msf("01:00:74"), Some(4574));
    }
}
