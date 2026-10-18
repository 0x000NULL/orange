//! `.m3u` playlists for multi-disc games: one image path per line, relative to the playlist; `#`
//! lines are comments (Fig's model).

use std::io;
use std::path::{Path, PathBuf};

pub fn read(path: &Path) -> io::Result<Vec<PathBuf>> {
    let text = std::fs::read_to_string(path)?;
    let dir = path.parent().unwrap_or(Path::new("."));
    Ok(text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| dir.join(l)).collect())
}
