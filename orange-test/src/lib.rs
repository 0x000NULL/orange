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

/// Boots a disc image with orange-sw rendering each STARTRENDER (as the `orange-test` CLI does) and
/// runs `fields` fields: what title goldens hash.
pub fn boot_and_render(path: &Path, fields: u32) -> Result<Dreamcast, String> {
    boot_and_render_pressing(path, fields, &[])
}

/// `boot_and_render` holding port-A buttons over fields: (`maple::BUTTON_*`, first, last), counted
/// from 1 as `orange-test --press` counts them.
pub fn boot_and_render_pressing(path: &Path, fields: u32, presses: &[(u16, u32, u32)]) -> Result<Dreamcast, String> {
    let mut dc = Dreamcast::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    dc.render_hook = Some(Box::new(orange_sw::render_job));
    for n in 1..=fields {
        dc.bus.maple.pressed = presses.iter().filter(|(_, from, to)| (*from..=*to).contains(&n)).fold(0, |m, (b, _, _)| m | b);
        dc.run_field();
    }
    Ok(dc)
}

/// `boot_and_render` collecting the AICA's output over every field, as `orange-test --wav` does:
/// interleaved stereo 16-bit frames at `aica::channel::OUT_RATE`.
pub fn boot_and_listen(path: &Path, fields: u32) -> Result<Vec<i16>, String> {
    let mut dc = Dreamcast::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    dc.render_hook = Some(Box::new(orange_sw::render_job));
    let mut sound = Vec::new();
    for _ in 0..fields {
        dc.run_field();
        sound.append(&mut dc.bus.aica.out);
    }
    Ok(sound)
}

/// SHA-1 of interleaved 16-bit samples as little-endian bytes (a WAV's data chunk): audio goldens.
pub fn sound_sha1(samples: &[i16]) -> String {
    sha1(&samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>())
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

/// SHA-1 (FIPS 180-4), for the MANIFEST check and frame hashes (Mango's, house code).
pub fn sha1(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// The scanned-out picture's hash: SHA-1 of its RGBA bytes, with its size (a title golden).
pub fn frame_sha1(dc: &Dreamcast) -> (String, usize, usize) {
    let f = dc.bus.pvr.scan_out(&dc.bus.vram);
    (sha1(&f.rgba), f.width, f.height)
}

/// Interleaved stereo 16-bit samples as a WAV file (PCM, little-endian).
pub fn wav(samples: &[i16], rate: u32) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&2u16.to_le_bytes()); // stereo
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        w.extend_from_slice(&s.to_le_bytes());
    }
    w
}
