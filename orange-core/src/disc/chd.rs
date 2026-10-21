//! `.chd` (MAME's compressed hunks) through the `chd` crate (pure Rust, BSD-3-Clause; CLEAN-ROOM),
//! with the cargo feature `chd`. Kumquat's `image/chd.rs` (house code) is the pattern; the GD-ROM
//! track handling is ours.
//!
//! A CD or GD-ROM CHD holds frames of 2352 sector bytes plus 96 subcode bytes, the tracks one after
//! another. Each track's metadata entry (`CHGD` for a GD-ROM, `CHGT` its legacy tag, `CHT2`/`CHTR`
//! for a CD; tag names as the crate's `src/metadata.rs` defines them) gives its
//! number, type and frame count. Layout facts established by experiment on fixtures that the
//! `chdman` binary made from our own images (`tests/roms`), never from MAME's source: each track's
//! frames start on a multiple of 4 frames (`TRACK_ALIGN`), and chdman (0.251) stretches a GD-ROM's
//! track 2 to reach the high-density area (a .gdi's 64-frame track 2 became FRAMES:44936). A
//! GD-ROM's tracks 1-2 are the
//! single-density area from LBA 0; track 3 onward the high-density area from `HD_LBA`
//! (observed, see `disc`).

use super::{Disc, ReadSeek};
use std::io::{self, SeekFrom};
use std::path::Path;

/// The caps basket's DISC-PROBE.md sets, checked before the decoder is called: the `chd` crate
/// allocates the expanded map from the header's hunk count before it reads a byte, and a failed
/// allocation aborts. Past a cap the image is refused. (The numbers and the header reading are the
/// launcher's `probe.rs`, house code.)
pub const MAP_LIMIT: u64 = 16 << 20;
pub const HUNK_COUNT_LIMIT: u64 = 4_500_000;
pub const HUNK_LIMIT: u32 = 1 << 20;

/// The magic a CHD starts with.
pub const MAGIC: &[u8; 8] = b"MComprHD";

/// Whether `r` (positioned anywhere) is a CHD within the caps. Leaves `r` at 0.
pub fn within_caps(r: &mut dyn ReadSeek) -> io::Result<bool> {
    let be32 = |b: &[u8], at: usize| u32::from_be_bytes(b[at..at + 4].try_into().unwrap());
    let be64 = |b: &[u8], at: usize| u64::from_be_bytes(b[at..at + 8].try_into().unwrap());
    r.seek(SeekFrom::Start(0))?;
    let mut head = [0u8; 124];
    let mut n = 0;
    while n < head.len() {
        match r.read(&mut head[n..])? {
            0 => break,
            k => n += k,
        }
    }
    let head = &head[..n];
    if head.len() < 64 || &head[..8] != MAGIC {
        return Ok(false);
    }
    let sizes = match be32(head, 12) {
        5 if head.len() >= 124 => {
            let hunk = be32(head, 56);
            let hunks = be64(head, 32).div_ceil(hunk.max(1) as u64);
            // no compressors: 4 bytes a hunk; otherwise the compressed map's own header says
            let map = if be32(head, 16) == 0 {
                hunks * 4
            } else {
                let mut len = [0u8; 4];
                r.seek(SeekFrom::Start(be64(head, 40)))?;
                match r.read_exact(&mut len) {
                    Ok(()) => 16 + u32::from_be_bytes(len) as u64,
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
                    Err(e) => return Err(e),
                }
            };
            Some((map, hunks, hunk))
        }
        3 | 4 => {
            let hunks = be32(head, 24) as u64;
            let hunk = be32(head, if be32(head, 12) == 3 { 76 } else { 44 });
            Some((hunks * 16, hunks, hunk))
        }
        _ => None,
    };
    r.seek(SeekFrom::Start(0))?;
    Ok(sizes.is_some_and(|(map, hunks, hunk)| map <= MAP_LIMIT && hunks <= HUNK_COUNT_LIMIT && hunk != 0 && hunk <= HUNK_LIMIT))
}

/// Whether a CHD's track metadata is a GD-ROM's (`CHGD`, or the legacy `CHGT`): DISC-PROBE.md's
/// rule, decided before any hunk is read. Errors for what isn't a CHD within the caps.
#[cfg(feature = "chd")]
pub fn is_gdrom(r: Box<dyn ReadSeek>, name: &str) -> io::Result<bool> {
    imp::is_gdrom(r, name)
}

/// Opens a CHD from any seekable source (`name` names it in errors).
#[cfg(feature = "chd")]
pub fn open_reader(r: Box<dyn ReadSeek>, name: &str) -> io::Result<Disc> {
    imp::open_reader(r, name)
}

#[cfg(not(feature = "chd"))]
pub fn is_gdrom(_: Box<dyn ReadSeek>, name: &str) -> io::Result<bool> {
    Err(io::Error::new(io::ErrorKind::Unsupported, format!("{name}: built without CHD support")))
}

#[cfg(not(feature = "chd"))]
pub fn open_reader(_: Box<dyn ReadSeek>, name: &str) -> io::Result<Disc> {
    Err(io::Error::new(io::ErrorKind::Unsupported, format!("{name}: built without CHD support")))
}

#[cfg(feature = "chd")]
pub fn open(path: &Path) -> io::Result<Disc> {
    imp::open(path)
}

/// The raw track metadata strings (`CHGD`/`CHT2`/`CHTR`), as the image states them, before any LBA
/// is assigned (diagnostics: the image's own track table).
#[cfg(feature = "chd")]
pub fn metadata(path: &Path) -> io::Result<Vec<String>> {
    imp::metadata(path)
}

#[cfg(not(feature = "chd"))]
pub fn metadata(path: &Path) -> io::Result<Vec<String>> {
    Err(io::Error::new(io::ErrorKind::Unsupported, format!("{}: built without CHD support", path.display())))
}

#[cfg(not(feature = "chd"))]
pub fn open(path: &Path) -> io::Result<Disc> {
    Err(io::Error::new(io::ErrorKind::Unsupported, format!("{}: built without CHD support", path.display())))
}

#[cfg(feature = "chd")]
mod imp {
    use super::super::{Disc, FrameSource, HD_LBA, RAW, ReadSeek, SECTOR, Track, bad};
    use std::fs::File;
    use std::io::{self, BufReader};
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    const FRAME: usize = RAW + 96;
    pub const TRACK_ALIGN: u32 = 4;
    const CHGD: u32 = u32::from_be_bytes(*b"CHGD");
    const CHGT: u32 = u32::from_be_bytes(*b"CHGT");
    const CHT2: u32 = u32::from_be_bytes(*b"CHT2");
    const CHTR: u32 = u32::from_be_bytes(*b"CHTR");

    struct Reader {
        chd: chd::Chd<BufReader<Box<dyn ReadSeek>>>,
        frames_per_hunk: u32,
        hunk: Vec<u8>,
        cmp: Vec<u8>,
        cur: Option<u32>,
    }

    impl Reader {
        fn frame(&mut self, frame: u32, out: &mut [u8; FRAME]) -> io::Result<()> {
            let h = frame / self.frames_per_hunk;
            if self.cur != Some(h) {
                self.cur = None;
                let mut hk = self.chd.hunk(h).map_err(|e| io::Error::other(format!("CHD hunk {h}: {e}")))?;
                hk.read_hunk_in(&mut self.cmp, &mut self.hunk).map_err(|e| io::Error::other(format!("CHD hunk {h}: {e}")))?;
                self.cur = Some(h);
            }
            let at = (frame % self.frames_per_hunk) as usize * FRAME;
            out.copy_from_slice(&self.hunk[at..at + FRAME]);
            Ok(())
        }
    }

    struct ChdTrack {
        reader: Arc<Mutex<Reader>>,
        /// The track's first frame in the CHD.
        first: u32,
        data_at: usize,
        audio: bool,
        frame: Box<[u8; FRAME]>,
    }

    impl FrameSource for ChdTrack {
        fn read(&mut self, index: u32, out: &mut [u8]) -> io::Result<()> {
            self.reader.lock().unwrap().frame(self.first + index, &mut self.frame)?;
            let n = if self.audio { out.len().min(RAW) } else { SECTOR };
            out[..n].copy_from_slice(&self.frame[self.data_at..self.data_at + n]);
            Ok(())
        }
    }

    struct Meta {
        number: u32,
        kind: String,
        frames: u32,
        pregap: u32,
        pregap_stored: bool,
    }

    fn parse(t: &str) -> Option<Meta> {
        let field = |k: &str| t.split_whitespace().find_map(|w| w.strip_prefix(k).and_then(|r| r.strip_prefix(':')).map(str::to_string));
        Some(Meta {
            number: field("TRACK")?.parse().ok()?,
            kind: field("TYPE")?,
            frames: field("FRAMES")?.parse().ok()?,
            pregap: field("PREGAP").and_then(|v| v.parse().ok()).unwrap_or(0),
            pregap_stored: field("PGTYPE").is_some_and(|v| v.starts_with('V')),
        })
    }

    pub fn metadata(path: &Path) -> io::Result<Vec<String>> {
        let f = File::open(path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        let mut chd = chd::Chd::open(BufReader::new(f), None).map_err(|e| bad(path, format!("CHD: {e}")))?;
        let refs: Vec<_> = chd.metadata_refs().collect();
        let mut out = Vec::new();
        for r in refs {
            let m = r.read(chd.inner()).map_err(|e| bad(path, format!("CHD metadata: {e}")))?;
            if m.metatag == CHGD || m.metatag == CHT2 || m.metatag == CHTR {
                let end = m.value.iter().position(|&b| b == 0).unwrap_or(m.value.len());
                out.push(String::from_utf8_lossy(&m.value[..end]).into_owned());
            }
        }
        Ok(out)
    }

    pub fn open(path: &Path) -> io::Result<Disc> {
        let f = File::open(path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        open_reader(Box::new(f), &path.display().to_string())
    }

    /// The `chd` crate's reader over `r`, after the caps.
    fn chd_of(mut r: Box<dyn ReadSeek>, path: &Path) -> io::Result<chd::Chd<BufReader<Box<dyn ReadSeek>>>> {
        if !super::within_caps(&mut *r)? {
            return Err(bad(path, "not a CHD within the caps"));
        }
        chd::Chd::open(BufReader::new(r), None).map_err(|e| bad(path, format!("CHD: {e}")))
    }

    pub fn is_gdrom(r: Box<dyn ReadSeek>, name: &str) -> io::Result<bool> {
        use chd::metadata::MetadataTag;
        let path = Path::new(name);
        let mut chd = chd_of(r, path)?;
        let refs: Vec<_> = chd.metadata_refs().collect();
        Ok(refs.iter().any(|r| r.metatag() == CHGD || r.metatag() == CHGT))
    }

    pub fn open_reader(r: Box<dyn ReadSeek>, name: &str) -> io::Result<Disc> {
        let path = Path::new(name);
        let mut chd = chd_of(r, path)?;
        let unit = chd.header().unit_bytes() as usize;
        let hunk_bytes = chd.header().hunk_size() as usize;
        if unit != FRAME || !hunk_bytes.is_multiple_of(unit) {
            return Err(bad(path, format!("CHD units of {unit} bytes are not CD frames")));
        }
        let refs: Vec<_> = chd.metadata_refs().collect();
        let mut metas = Vec::new();
        let mut gd = false;
        for r in refs {
            let m = r.read(chd.inner()).map_err(|e| bad(path, format!("CHD metadata: {e}")))?;
            if m.metatag == CHGD || m.metatag == CHGT || m.metatag == CHT2 || m.metatag == CHTR {
                gd |= m.metatag == CHGD || m.metatag == CHGT;
                let end = m.value.iter().position(|&b| b == 0).unwrap_or(m.value.len());
                let t = String::from_utf8_lossy(&m.value[..end]).into_owned();
                metas.push(parse(&t).ok_or_else(|| bad(path, format!("CHD track metadata `{t}`")))?);
            }
        }
        metas.sort_by_key(|m| m.number);
        let reader = Arc::new(Mutex::new(Reader {
            chd,
            frames_per_hunk: (hunk_bytes / unit) as u32,
            hunk: vec![0; hunk_bytes],
            cmp: Vec::new(),
            cur: None,
        }));
        let mut tracks = Vec::new();
        let mut chd_frame = 0u32;
        let mut lba = 0u32;
        for m in metas {
            let (audio, data_at) = match m.kind.as_str() {
                "AUDIO" => (true, 0),
                "MODE1" | "MODE2_FORM1" => (false, 0),
                "MODE1_RAW" => (false, 16),
                "MODE2_RAW" => (false, 24),
                k => return Err(bad(path, format!("CHD track {} has type {k}", m.number))),
            };
            if gd && m.number == 3 {
                lba = HD_LBA;
            }
            let stored_pregap = if m.pregap_stored { m.pregap } else { 0 };
            let data_frames = m.frames - stored_pregap;
            lba += if m.pregap_stored { 0 } else { m.pregap };
            tracks.push(Track {
                number: m.number,
                lba: lba + stored_pregap,
                frames: data_frames,
                audio,
                src: Box::new(ChdTrack {
                    reader: reader.clone(),
                    first: chd_frame + stored_pregap,
                    data_at,
                    audio,
                    frame: Box::new([0; FRAME]),
                }),
            });
            lba += m.frames;
            chd_frame += m.frames.div_ceil(TRACK_ALIGN) * TRACK_ALIGN;
        }
        if tracks.is_empty() {
            return Err(bad(path, "CHD has no track metadata"));
        }
        Ok(Disc { tracks })
    }
}
