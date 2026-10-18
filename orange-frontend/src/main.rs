//! `orange`: the desktop app. Until M4 brings the window (on basket v0.6.0), only the headless runner:
//! `orange --headless [--frames N] [--tty] <disc>`. `--dump out.png` arrives with the renderer (M2).

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (mut headless, mut tty, mut frames, mut disc) = (false, false, 60u32, None::<PathBuf>);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--headless" => headless = true,
            "--tty" => tty = true,
            "--frames" => match args.next().and_then(|v| v.parse().ok()) {
                Some(n) => frames = n,
                None => return fail("--frames needs a number"),
            },
            s if s.starts_with("--") => return fail(&format!("unknown flag {s}")),
            s => disc = Some(PathBuf::from(s)),
        }
    }
    if !headless {
        return fail("the window arrives at M4; use --headless");
    }
    let Some(disc) = disc else { return fail("no disc image") };
    let mut dc = match orange_core::Dreamcast::open(&disc) {
        Ok(dc) => dc,
        Err(e) => return fail(&format!("{}: {e}", disc.display())),
    };
    for _ in 0..frames {
        dc.run_field();
    }
    if tty {
        print!("{}", dc.tty());
    }
    ExitCode::SUCCESS
}

fn fail(why: &str) -> ExitCode {
    eprintln!("orange: {why}");
    ExitCode::from(2)
}
