//! M4's save states (`orange_core::state`) on our programs: a state taken between fields, loaded
//! back (into the same machine or a fresh one of the same disc), runs on exactly as the machine
//! did; anything else is refused and changes nothing.

use orange_core::Dreamcast;
use orange_core::state::StateError;
use orange_test::own_image;

fn boot(name: &str) -> Dreamcast {
    let mut dc = Dreamcast::open(&own_image(name, "gdi")).unwrap();
    dc.render_hook = Some(Box::new(orange_sw::render_job));
    dc
}

fn run(dc: &mut Dreamcast, fields: u32) {
    for _ in 0..fields {
        dc.run_field();
    }
}

#[test]
fn a_state_runs_on_exactly_as_the_machine_did() {
    for name in ["hello", "cputest", "fbtest"] {
        let mut dc = boot(name);
        run(&mut dc, 30);
        let s1 = dc.save_state();
        run(&mut dc, 60);
        let s2 = dc.save_state();
        assert_ne!(s1, s2, "{name}: the machine moved on");
        // back into the same machine
        dc.load_state(&s1).unwrap();
        assert_eq!(dc.save_state(), s1, "{name}: loaded as saved");
        run(&mut dc, 60);
        assert_eq!(dc.save_state(), s2, "{name}: the same 60 fields again");
        // into a fresh machine of the same disc
        let mut fresh = boot(name);
        fresh.load_state(&s1).unwrap();
        run(&mut fresh, 60);
        assert_eq!(fresh.save_state(), s2, "{name}: a fresh machine runs on the same");
        assert_eq!(fresh.bus.pvr.scan_out(&fresh.bus.vram).rgba, dc.bus.pvr.scan_out(&dc.bus.vram).rgba);
        println!("{name}: state {} bytes", s1.len());
    }
}

#[test]
fn other_states_are_refused_and_change_nothing() {
    let mut dc = boot("hello");
    run(&mut dc, 10);
    let before = dc.save_state();
    let mut other = boot("fbtest");
    run(&mut other, 10);
    let theirs = other.save_state();
    assert!(matches!(dc.load_state(&theirs), Err(StateError::OtherGame(_))), "another of our programs is another disc");
    assert_eq!(dc.load_state(b"not a state at all"), Err(StateError::NotAState));
    let mut wrong_version = before.clone();
    wrong_version[8..12].copy_from_slice(&999u32.to_le_bytes());
    assert_eq!(dc.load_state(&wrong_version), Err(StateError::Version(999)));
    assert!(dc.load_state(&before[..before.len() - 1]).is_err(), "truncated");
    let mut extra = before.clone();
    extra.push(0);
    assert!(dc.load_state(&extra).is_err(), "trailing bytes");
    let mut bad_section = before.clone();
    bad_section[8 + 4 + 32] ^= 0xFF; // the first section's tag
    assert!(dc.load_state(&bad_section).is_err());
    assert_eq!(dc.save_state(), before, "every refusal left the machine as it was");
}
