//! `orange-mkdisc <program.elf> <out dir> <name>`: our program as a `.gdi` + `.cue` GD-ROM image set.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() != 3 {
        eprintln!("usage: orange-mkdisc <program.elf> <out dir> <name>");
        return ExitCode::from(2);
    }
    let run = || -> Result<(), String> {
        let elf = std::fs::read(&a[0]).map_err(|e| format!("{}: {e}", a[0]))?;
        let boot = orange_test::mkdisc::elf_to_bin(&elf)?;
        let title = format!("ORANGE TEST PROGRAM: {}", a[2]);
        orange_test::mkdisc::write_images(&PathBuf::from(&a[1]), &a[2], &title, &boot).map_err(|e| e.to_string())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("orange-mkdisc: {e}");
            ExitCode::from(2)
        }
    }
}
