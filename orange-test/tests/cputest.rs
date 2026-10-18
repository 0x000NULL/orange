//! M1's homebrew gate: tests/roms/cputest checks the integer unit, the FPU, exceptions, the MMU (a
//! mapping and a TLB-miss refill), the store queues, the OC RAM, a TMU interrupt and a DMAC
//! transfer on the whole machine, and reports through the TTY and the mailbox.

use orange_test::{boot_and_run, own_image};

#[test]
fn cputest_passes() {
    let mut dc = boot_and_run(&own_image("cputest", "gdi"), 30).unwrap();
    let tty = dc.tty();
    let failed: Vec<&str> = tty.lines().filter(|l| l.starts_with("FAIL")).collect();
    assert!(failed.is_empty(), "cputest failures:\n{}", failed.join("\n"));
    assert!(tty.contains("cputest PASS"), "cputest did not finish; TTY:\n{tty}");
    let mb = dc.mailbox().expect("mailbox");
    assert_eq!((mb.status, mb.failures), (1, 0));
    assert_eq!(dc.cpu.unimplemented, 0, "unimplemented instruction at {:?}", dc.cpu.last_unimplemented);
    assert!(dc.hle.log.is_empty(), "syscalls failed: {:?}", dc.hle.log);
}

#[test]
fn bench_runs() {
    let mut dc = boot_and_run(&own_image("bench", "gdi"), 10).unwrap();
    let first = dc.mailbox().expect("mailbox").heartbeat;
    assert!(first > 0, "bench never finished a round");
    dc.run_field();
    assert!(dc.mailbox().unwrap().heartbeat > first);
    assert_eq!(dc.cpu.unimplemented, 0, "unimplemented instruction at {:?}", dc.cpu.last_unimplemented);
}
