//! Orange's test harness: open a disc, boot it, run fields, read the TTY and the mailbox.

pub mod mkdisc;

use orange_core::Dreamcast;
use std::path::{Path, PathBuf};

/// The repository root (for tests/roms).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// One of our programs' built images: `tests/roms/bin/<name>/<name>.<ext>`.
pub fn own_image(name: &str, ext: &str) -> PathBuf {
    repo_root().join("tests/roms/bin").join(name).join(format!("{name}.{ext}"))
}

/// Boots a disc image and runs `fields` fields.
pub fn boot_and_run(path: &Path, fields: u32) -> Result<Dreamcast, String> {
    let mut dc = Dreamcast::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    for _ in 0..fields {
        dc.run_field();
    }
    Ok(dc)
}

/// Whether a test that needs `var` should run: false (skip) when it is unset, unless
/// ORANGE_TESTS_REQUIRED=1, which turns the skip into a failure.
pub fn env_dir(var: &str) -> Option<PathBuf> {
    match std::env::var_os(var) {
        Some(v) => Some(PathBuf::from(v)),
        None if std::env::var("ORANGE_TESTS_REQUIRED").as_deref() == Ok("1") => panic!("{var} is unset and ORANGE_TESTS_REQUIRED=1"),
        None => None,
    }
}
