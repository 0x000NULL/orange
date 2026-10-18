//! Orange's Dreamcast: the machine without a GPU dependency.

pub mod boot;
pub mod bus;
pub mod disc;
pub mod onchip;
pub mod pvr;
pub mod sh4;

use std::io;
use std::path::Path;

/// SH-4 instructions per NTSC field: 200 MHz / 59.94 Hz, at one instruction a cycle until M1's costs.
pub const CYCLES_PER_FIELD: u64 = 3_336_670;

/// Our programs' mailbox (tests/roms/common): magic `OTTY`, then a heartbeat, a status and a count.
pub const MAILBOX: u32 = 0x8CFF_0000;
pub const MAILBOX_MAGIC: u32 = u32::from_le_bytes(*b"OTTY");

pub struct Dreamcast {
    pub cpu: sh4::Sh4,
    pub bus: bus::Machine,
    pub hle: boot::Hle,
    pub disc: Option<disc::Disc>,
    /// Fields run.
    pub field: u64,
}

impl Default for Dreamcast {
    fn default() -> Self {
        Self::new()
    }
}

/// What our programs report through the mailbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mailbox {
    pub heartbeat: u32,
    pub status: u32,
    pub failures: u32,
}

impl Dreamcast {
    /// A machine at reset with our ROM image (no disc).
    pub fn new() -> Self {
        let mut dc = Dreamcast { cpu: sh4::Sh4::new(), bus: bus::Machine::new(), hle: boot::Hle::default(), disc: None, field: 0 };
        boot::install(&mut dc);
        dc
    }

    /// A machine booted from a disc image through the HLE boot.
    pub fn with_disc(mut disc: disc::Disc) -> io::Result<Self> {
        let mut dc = Dreamcast::new();
        boot::boot_disc(&mut dc, &mut disc)?;
        dc.disc = Some(disc);
        Ok(dc)
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        Self::with_disc(disc::open(path)?)
    }

    /// Runs one field's worth of instructions.
    pub fn run_field(&mut self) {
        let end = self.cpu.cycles + CYCLES_PER_FIELD;
        while self.cpu.cycles < end {
            self.bus.onchip.now = self.cpu.cycles;
            self.cpu.step(&mut self.bus);
            if let Some(pc) = self.cpu.hle.take() {
                boot::syscall(self, pc);
            }
            if self.cpu.cycles >= self.bus.onchip.next_event {
                self.bus.onchip.now = self.cpu.cycles;
                self.bus.onchip.service();
            }
            if let Some((level, code)) = self.bus.onchip.pending
                && self.cpu.accepts(level)
            {
                self.cpu.interrupt(code);
            }
        }
        self.field += 1;
    }

    /// The text our programs sent through the SCIF.
    pub fn tty(&self) -> String {
        String::from_utf8_lossy(&self.bus.serial).into_owned()
    }

    /// Our programs' mailbox, if one has been set up.
    pub fn mailbox(&mut self) -> Option<Mailbox> {
        use sh4::Bus;
        if self.bus.read32(MAILBOX) != MAILBOX_MAGIC {
            return None;
        }
        Some(Mailbox {
            heartbeat: self.bus.read32(MAILBOX + 4),
            status: self.bus.read32(MAILBOX + 8),
            failures: self.bus.read32(MAILBOX + 12),
        })
    }
}
