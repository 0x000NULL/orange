//! M5's homebrew gate: tests/roms/aicatest drives Orange's AICA channel model from the SH-4 and the
//! output is measured here. **It tests the model against its own hypotheses and provisional
//! choices** (aica/channel.rs), not against hardware: the five tones' pitches, their order, the pan
//! sides and the program's own checks of the status registers. No audio is hashed (no audio golden
//! before a listening pass, M5's rule).

use orange_core::Dreamcast;
use orange_test::own_image;

const RATE: f64 = 48_000.0;
/// Analysis windows: 0.1 s.
const WINDOW: usize = 4800;

/// One window: its frequency (from the first and last rising zero crossing of left + right), and
/// the left and right energy.
#[derive(Debug, Clone, Copy)]
struct Window {
    hz: f64,
    left: f64,
    right: f64,
}

fn windows(sound: &[i16]) -> Vec<Window> {
    sound
        .chunks_exact(2 * WINDOW)
        .map(|w| {
            let (mut left, mut right) = (0f64, 0f64);
            let mut rises = Vec::new();
            let mut prev = 0i32;
            for (i, f) in w.chunks_exact(2).enumerate() {
                left += (f[0] as f64).powi(2);
                right += (f[1] as f64).powi(2);
                let m = f[0] as i32 + f[1] as i32;
                if prev < 0 && m >= 0 {
                    rises.push(i);
                }
                prev = m;
            }
            let hz = if rises.len() > 2 {
                (rises.len() - 1) as f64 * RATE / (rises[rises.len() - 1] - rises[0]) as f64
            } else {
                0.0
            };
            Window { hz, left: (left / WINDOW as f64).sqrt(), right: (right / WINDOW as f64).sqrt() }
        })
        .collect()
}

/// A window's class: (expected Hz, sides) with sides 'C' (both), 'L', 'R'.
fn class(w: &Window) -> Option<(u32, char)> {
    if w.left < 100.0 && w.right < 100.0 {
        return None;
    }
    let side = if w.right < 1.0 {
        'L'
    } else if w.left < 1.0 {
        'R'
    } else if (w.left / w.right - 1.0).abs() < 0.01 {
        'C'
    } else {
        '?'
    };
    let hz = [441.0, 882.0, 661.5].into_iter().find(|&h| (w.hz / h - 1.0).abs() < 0.01)?;
    Some((hz as u32, side))
}

#[test]
fn aicatest_passes_and_plays_its_five_tones() {
    let mut dc = Dreamcast::open(&own_image("aicatest", "gdi")).unwrap();
    let mut sound = Vec::new();
    for _ in 0..480 {
        dc.run_field();
        sound.append(&mut dc.bus.aica.out);
    }
    let tty = dc.tty();
    let failed: Vec<&str> = tty.lines().filter(|l| l.starts_with("FAIL")).collect();
    assert!(failed.is_empty(), "aicatest failures:\n{}", failed.join("\n"));
    assert!(tty.contains("aicatest: PASS"), "aicatest did not finish; TTY:\n{tty}");
    assert_eq!(dc.mailbox().map(|m| (m.status, m.failures)), Some((1, 0)));
    // the tones, in order, each lasting about a second (8 or more whole windows of 0.1 s)
    let mut runs: Vec<((u32, char), usize)> = Vec::new();
    for c in windows(&sound).iter().map(class) {
        match (c, runs.last_mut()) {
            (Some(c), Some((last, n))) if *last == c => *n += 1,
            (Some(c), _) => runs.push((c, 1)),
            (None, _) => {}
        }
    }
    let tones: Vec<(u32, char)> = runs.iter().filter(|(_, n)| *n >= 8).map(|(c, _)| *c).collect();
    assert_eq!(tones, [(441, 'C'), (882, 'C'), (441, 'L'), (441, 'R'), (661, 'C')], "runs: {runs:?}");
}
