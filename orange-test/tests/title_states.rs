//! Save states on the exit titles (M4): each title's state taken at a field, loaded into a fresh
//! machine of the same disc, runs on exactly as the first machine did (the whole state and the
//! picture compared). Discs from ORANGE_ROMS, read in place as `titles.rs` reads them; they skip
//! without it (CI has no discs). Release only. Counts and hashes only; no picture is kept.

use orange_core::Dreamcast;
use std::path::{Path, PathBuf};

fn disc(rel: &str) -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("ORANGE_ROMS")?).join(rel);
    p.exists().then_some(p)
}

fn boot(path: &Path) -> Dreamcast {
    let mut dc = Dreamcast::open(path).unwrap();
    dc.render_hook = Some(Box::new(orange_sw::render_job));
    dc
}

fn round_trip(rel: &str, at: u32, then: u32) {
    let Some(path) = disc(rel) else {
        eprintln!("skipped: {rel} not under ORANGE_ROMS");
        return;
    };
    let mut dc = boot(&path);
    for _ in 0..at {
        dc.run_field();
    }
    let s1 = dc.save_state();
    for _ in 0..then {
        dc.run_field();
    }
    let s2 = dc.save_state();
    let mut fresh = boot(&path);
    fresh.load_state(&s1).unwrap();
    for _ in 0..then {
        fresh.run_field();
    }
    let same_state = fresh.save_state() == s2;
    let same_picture = fresh.bus.pvr.scan_out(&fresh.bus.vram).rgba == dc.bus.pvr.scan_out(&dc.bus.vram).rgba;
    println!("{rel}: state at field {at} {} bytes; {then} fields on: same state {same_state}, same picture {same_picture}", s1.len());
    assert!(same_state && same_picture, "{rel}: a fresh machine from the state ran on differently");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn sonic_adventure_2() {
    round_trip("Sonic Adventure 2 (USA) (En,Ja,Fr,De,Es)/Sonic Adventure 2 (USA) (En,Ja,Fr,De,Es).chd", 1500, 300);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn soulcalibur() {
    round_trip("Soulcalibur (USA)/Soulcalibur (USA).chd", 200, 300);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn crazy_taxi() {
    round_trip("Crazy Taxi (USA)/Crazy Taxi (USA).chd", 1000, 300);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn marvel_vs_capcom_2() {
    round_trip("Marvel vs. Capcom 2 (USA)/Marvel vs. Capcom 2 (USA).chd", 60, 40);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn sega_rally_2() {
    round_trip("Sega Rally 2 (USA)/Sega Rally 2 (USA).chd", 300, 300);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "title runs need --release")]
fn resident_evil_code_veronica() {
    round_trip("Resident Evil - Code - Veronica (USA)/Resident Evil - Code - Veronica (USA) (Disc 1).chd", 600, 300);
}
