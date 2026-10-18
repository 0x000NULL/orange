//! `orange-test <disc> [--frames N] [--tty] [--expect TEXT] [--trace]`: boot a disc headless and
//! check it. Exit 0 = pass, 1 = a check failed, 2 = an error.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut disc: Option<PathBuf> = None;
    let mut frames = 60u32;
    let mut tty = false;
    let mut expect: Vec<String> = Vec::new();
    let mut trace = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--frames" => match args.next().and_then(|v| v.parse().ok()) {
                Some(n) => frames = n,
                None => return usage("--frames needs a number"),
            },
            "--tty" => tty = true,
            "--expect" => match args.next() {
                Some(t) => expect.push(t),
                None => return usage("--expect needs text"),
            },
            "--trace" => trace = true,
            s if s.starts_with("--") => return usage(&format!("unknown flag {s}")),
            s => disc = Some(PathBuf::from(s)),
        }
    }
    let Some(disc) = disc else { return usage("no disc image") };
    let mut dc = match orange_core::Dreamcast::open(&disc) {
        Ok(dc) => dc,
        Err(e) => {
            eprintln!("orange-test: {}: {e}", disc.display());
            return ExitCode::from(2);
        }
    };
    if trace && let Some(m) = &dc.hle.meta {
        eprintln!("IP.BIN: {:?} boot file {:?} areas {:?}", m.title, m.boot_file, m.areas);
    }
    for _ in 0..frames {
        dc.run_field();
    }
    let text = dc.tty();
    if tty {
        print!("{text}");
    }
    if trace {
        eprintln!(
            "fields {} cycles {} pc {:08X} unimplemented {} (last {:?}) syscalls {} unmodelled {}",
            dc.field, dc.cpu.cycles, dc.cpu.pc, dc.cpu.unimplemented, dc.cpu.last_unimplemented, dc.hle.calls, dc.bus.unmodelled
        );
        for l in &dc.hle.log {
            eprintln!("hle: {l}");
        }
        eprintln!("mailbox: {:?}", dc.mailbox());
    }
    let missing: Vec<&String> = expect.iter().filter(|e| !text.contains(e.as_str())).collect();
    if missing.is_empty() {
        ExitCode::SUCCESS
    } else {
        for m in missing {
            eprintln!("orange-test: the TTY never showed {m:?}");
        }
        ExitCode::from(1)
    }
}

fn usage(why: &str) -> ExitCode {
    eprintln!("orange-test: {why}\nusage: orange-test <disc> [--frames N] [--tty] [--expect TEXT] [--trace]");
    ExitCode::from(2)
}
