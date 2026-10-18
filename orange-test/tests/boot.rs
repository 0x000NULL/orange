//! M0's gate: our hello program reaches its main loop under the HLE boot, from a `.gdi`, a `.cue`
//! and a `.chd`; and tests/roms/bin is current with its sources.

use orange_test::{boot_and_run, own_image, repo_root};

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

/// SHA-1 (FIPS 180-4), for the MANIFEST check (Mango's, house code).
fn sha1(data: &[u8]) -> String {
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
