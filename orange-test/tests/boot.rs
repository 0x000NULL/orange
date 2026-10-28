//! M0's gate: our hello program reaches its main loop under the HLE boot, from a `.gdi`, a `.cue`
//! and a `.chd`; and tests/roms/bin is current with its sources.

use orange_test::{boot_and_run, own_image, repo_root, sha1};

fn reaches_main_loop(ext: &str) {
    let path = own_image("hello", ext);
    let mut dc = boot_and_run(&path, 5).unwrap();
    let meta = dc.hle.meta.clone().expect("IP.BIN read");
    assert_eq!(meta.boot_file, "1ST_READ.BIN");
    assert!(dc.tty().contains("Orange hello: main loop reached\n"), "TTY: {:?}", dc.tty());
    let first = dc.mailbox().expect("the mailbox is set up");
    assert_eq!(first.status, 1);
    for _ in 0..5 {
        dc.run_field();
    }
    let later = dc.mailbox().unwrap();
    assert!(later.heartbeat > first.heartbeat, "the heartbeat stopped: {first:?} then {later:?}");
    assert_eq!(dc.cpu.unimplemented, 0, "unimplemented instruction at {:?}", dc.cpu.last_unimplemented);
    assert!(dc.hle.log.is_empty(), "syscalls failed: {:?}", dc.hle.log);
}

#[test]
fn hello_from_gdi() {
    reaches_main_loop("gdi");
}

#[test]
fn hello_from_cue() {
    reaches_main_loop("cue");
}

#[test]
fn hello_from_chd() {
    reaches_main_loop("chd");
}

/// The CHD chdman made from hello.gdi has the same tracks at the same LBAs. chdman (0.251) stretches
/// a GD-ROM's track 2 to the start of the high-density area (FRAMES 44936 here, not the .gdi's 64),
/// so an audio track's length is not compared (CLEAN-ROOM, "observed from chdman's output").
#[test]
fn chd_and_gdi_tracks_agree() {
    let gdi = orange_core::disc::open(&own_image("hello", "gdi")).unwrap();
    let chd = orange_core::disc::open(&own_image("hello", "chd")).unwrap();
    let shape = |d: &orange_core::disc::Disc| {
        d.tracks.iter().map(|t| (t.number, t.lba, t.audio, if t.audio { 0 } else { t.frames })).collect::<Vec<_>>()
    };
    assert_eq!(shape(&chd), shape(&gdi));
    assert_eq!(chd.tracks[1].lba + chd.tracks[1].frames, orange_core::disc::HD_LBA);
}

#[test]
fn own_programs_are_current() {
    let root = repo_root();
    let manifest = std::fs::read_to_string(root.join("tests/roms/bin/MANIFEST")).unwrap();
    let mut listed = Vec::new();
    for line in manifest.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        // sha1sum's "<sha>  <path>" (text) or "<sha> *<path>" (binary).
        let (sha, path) = line.split_once(' ').unwrap();
        let path = path.trim_start_matches([' ', '*']);
        let data = std::fs::read(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(sha1(&data), sha, "{path} changed since tests/roms/bin was built: run scripts/build-test-roms.sh");
        listed.push(path.to_string());
    }
    let mut stack = vec![root.join("tests/roms")];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            if p.is_dir() {
                if !rel.ends_with("/build") {
                    stack.push(p);
                }
            } else if !rel.starts_with("tests/roms/bin/") {
                assert!(listed.contains(&rel), "{rel} is not in tests/roms/bin/MANIFEST: run scripts/build-test-roms.sh");
            }
        }
    }
    for ext in ["gdi", "cue", "chd"] {
        let out = format!("tests/roms/bin/hello/hello.{ext}");
        assert!(listed.contains(&out), "{out} missing from MANIFEST");
    }
}

/// Registers are recorded for our own programs only (2026-10-28): the same run of
/// hello with its IP.BIN's maker changed records PCs alone in the ring and nothing at `regs_at`.
#[test]
fn registers_only_on_our_own_programs() {
    let run = |own: bool| {
        let mut dc = boot_and_run(&own_image("hello", "gdi"), 2).unwrap();
        if !own {
            dc.hle.meta.as_mut().unwrap().maker_id = "SEGA ENTERPRISES".into();
        }
        assert_eq!(dc.own_program(), own);
        dc.pc_ring = Some(Default::default());
        dc.regs_at = Some((dc.cpu.pc, Vec::new()));
        for _ in 0..2 {
            dc.run_field();
        }
        let ring = dc.pc_ring.unwrap().ring;
        assert!(!ring.is_empty());
        (ring.iter().all(|e| e.1.is_some()), ring.iter().all(|e| e.1.is_none()), dc.regs_at.unwrap().1.len())
    };
    let (all_regs, _, _) = run(true);
    assert!(all_regs, "our own program: every entry carries its registers");
    let (_, pcs_only, seen) = run(false);
    assert!(pcs_only, "any other disc: PCs only");
    assert_eq!(seen, 0, "any other disc: nothing at regs_at");
}
