//! M2's title goldens: the scanned-out frame's SHA-1 at a field, per exit title, reviewed
//! on a contact sheet before pinning (CONTRIBUTING.md). Discs come from ORANGE_ROMS, read in
//! place (nothing is written beside them); without it these skip, even with
//! ORANGE_TESTS_REQUIRED=1, since CI has no discs. Release only: thousands of fields in a debug
//! build take far too long.
//!
//! Every golden here is **interim, untextured (texturing off by default)**: reviewed 2026-10-20;
//! each changes once, when texturing goes on by default, and that change gets its own review.
//! M5's audio golden (SA2's sound) sits here too, pinned after a listening pass, not a contact sheet.

use orange_core::maple::BUTTON_START;
use orange_test::{boot_and_listen, boot_and_render_pressing, frame_sha1, sound_sha1};
use std::path::PathBuf;

fn disc(rel: &str) -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("ORANGE_ROMS")?).join(rel);
    p.exists().then_some(p)
}

fn golden(rel: &str, fields: u32, want: &str) {
    golden_pressing(rel, fields, &[], want);
}

fn golden_pressing(rel: &str, fields: u32, presses: &[(u16, u32, u32)], want: &str) {
    let Some(path) = disc(rel) else {
        eprintln!("skipped: {rel} not under ORANGE_ROMS");
        return;
    };
    let dc = boot_and_render_pressing(&path, fields, presses).unwrap();
    let (sha, w, h) = frame_sha1(&dc);
    assert_eq!((sha.as_str(), w, h), (want, 640, 480), "{rel} at field {fields}");
}

const SA2: &str = "Sonic Adventure 2 (USA) (En,Ja,Fr,De,Es)/Sonic Adventure 2 (USA) (En,Ja,Fr,De,Es).chd";

/// SA2's title screen. Weak: untextured, the whole frame is white (backdrop and logo in white
/// vertex colour), so it only catches "not the title screen".
#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn sa2_title_screen_interim_untextured() {
    golden(SA2, 2700, "9075bd5bff66c268c79f6551f48c450f4f6e6bd7");
}

/// SA2's intro: the 3D logo, grey-shaded on white. Mid-animation, so any timing change that moves
/// the intro by a field moves this hash (reviewed each time).
#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn sa2_intro_logo_interim_untextured() {
    golden(SA2, 2300, "d4895eb2cc6bca572600050061fb37b1692e075d");
}

/// SA2's first 2400 fields of sound (40 s at 48 kHz): the SHA-1 of the samples as a WAV's data
/// chunk. Pinned 2026-10-28 after a listening pass of exactly this render
/// (sa2-612bce9-pitch-loop-unverified.flac, whose STREAMINFO MD5 the same samples reproduce):
/// "the sound is fine", recognisable, pitch right, loops OK. **Interim**: it pins our provisional
/// pitch, loop, pan and gain and no envelope (CLEAN-ROOM "M5"), so it moves whenever any of those
/// is modelled, and each move gets a new listen.
#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn sa2_sound_2400_fields_interim_no_envelope() {
    let Some(path) = disc(SA2) else {
        eprintln!("skipped: {SA2} not under ORANGE_ROMS");
        return;
    };
    let sound = boot_and_listen(&path, 2400).unwrap();
    assert_eq!((sound.len() / 2, sound_sha1(&sound).as_str()), (1_921_919, "914f59bdf29cf4142b4bc6036f73aa7ec61559b9"));
}

/// Soulcalibur's title screen: the reviewed picture. First pinned at f900, where the title waited
/// on a G2 DMA end that never came; with bit 15 (2026-10-20) it goes on, so the same picture is
/// now a single field, 280, between a fade in and a fade out: timing-sensitive like SA2's f2300.
#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn soulcalibur_title_screen_interim_untextured() {
    golden("Soulcalibur (USA)/Soulcalibur (USA).chd", 280, "fbea56808258a2acf3aacb0c9f0c102a2a38bc1f");
}

/// Crazy Taxi's pre-title logo screen (the flame logo without the press-start text; it waits for
/// Start here). Relabelled 2026-10-20: first pinned as the title screen.
#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn crazy_taxi_pre_title_logo_screen_interim_untextured() {
    golden("Crazy Taxi (USA)/Crazy Taxi (USA).chd", 900, "39ca08d1f376962c2441169f56e879538855b391");
}

/// Crazy Taxi's title screen (the flame logo, "PRESS START BUTTON" and the copyright line), reached
/// by holding Start over fields 1000-1010 from the pre-title logo screen; the same hash 1700-1800.
#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn crazy_taxi_title_screen_after_start_interim_untextured() {
    golden_pressing(
        "Crazy Taxi (USA)/Crazy Taxi (USA).chd",
        1700,
        &[(BUTTON_START, 1000, 1010)],
        "7b79cae73cef4f8efedef081ea4751bdfe47cc23",
    );
}
