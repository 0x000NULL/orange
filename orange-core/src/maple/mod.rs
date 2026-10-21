//! The Maple bus: its DMA and the devices on the four ports (a standard controller on each port
//! that has one plugged in, port A by default; M4 adds the VMU and the rumble pack).
//!
//! Source: Marcus Comstedt, "Maple Bus" (mc.pp.se/dc/maplebus.html, modified 2001-02-04) and
//! "Controllers" (controller.html, 2000-08-26): the DMA registers (A05F6C04h the descriptor list,
//! physical, 32-byte aligned; A05F6C18h ENA, back to 0 when done; A05F6C80h timing); the transfer
//! descriptor (LAST bit 31, PORT bits 17-16, GUN bit 9, LENGTH bits 7-0 = words - 1; then the result
//! address; then the frame); FFFFFFFFh at the result address when nothing answers; the frame header
//! (command 31-24, recipient 23-16, sender 15-8, additional words 7-0); the addresses (port in bits
//! 7-6, bit 5 the main peripheral); commands 1 (device info, answered with 5) and 9 (get condition,
//! answered with 8); the device-info structure; the controller's function code 001h, its condition
//! (buttons, zero = pressed; two triggers; two pairs of axes) and its function-data bits.
//!
//! **How the words sit in memory** (the page says the header and numeric parameters are big
//! endian): determined by testing (2026-10-18): a title's device-info request to port A reads
//! 00002001h as a 32-bit word, so the header's bytes are big endian in memory and an SH-4 load sees
//! the command in bits 7-0, the recipient in 15-8, the sender in 23-16 and the length in 31-24.
//! Numeric parameters (function codes, function data) are big-endian words the same way; the
//! condition structure's fields are little endian (Comstedt). Every request is logged.

use crate::sh4::Bus;

pub mod vmu;

pub const MDSTAR: u32 = 0x005F_6C04;
pub const MDST: u32 = 0x005F_6C18;

/// Buttons in the condition's 16-bit field (controller.html, last modified 2000-08-26: "3 START",
/// "2 A", "1 B", "4 UP", "5 DOWN"; zero = pressed on the bus). `Maple::pressed` uses 1 = pressed.
pub const BUTTON_B: u16 = 1 << 1;
pub const BUTTON_A: u16 = 1 << 2;
pub const BUTTON_START: u16 = 1 << 3;
pub const BUTTON_UP: u16 = 1 << 4;
pub const BUTTON_DOWN: u16 = 1 << 5;
/// The rest of the table (controller.html): "6 LEFT", "7 RIGHT", "9 Y", "10 X".
pub const BUTTON_LEFT: u16 = 1 << 6;
pub const BUTTON_RIGHT: u16 = 1 << 7;
pub const BUTTON_Y: u16 = 1 << 9;
pub const BUTTON_X: u16 = 1 << 10;

/// The controller's function code and the controls it reports (ours: a standard pad: A, B, X, Y,
/// Start, the four directions, both triggers and one stick).
const FUNC_CONTROLLER: u32 = 0x001;
const CONTROLLER_PRESENT: u32 = 0x000F_06FE;

/// One port's standard controller as the host holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pad {
    /// Plugged in: a port without a controller answers nothing.
    pub connected: bool,
    /// `BUTTON_*` held, 1 = pressed.
    pub buttons: u16,
    /// The analogue controls, 0-255 (controller.html's fields): the right and left triggers and the
    /// stick's X and Y. **Rest values are ours, provisional** (the page gives none): triggers 0, stick 128.
    pub rtrigger: u8,
    pub ltrigger: u8,
    pub joyx: u8,
    pub joyy: u8,
}

impl Pad {
    /// A controller plugged in, nothing held, at rest.
    pub const REST: Pad = Pad { connected: true, buttons: 0, rtrigger: 0, ltrigger: 0, joyx: 0x80, joyy: 0x80 };
}

#[derive(Clone, Debug)]
pub struct Maple {
    /// One line per request (command, port, words), for the notes; the first 64.
    pub log: Vec<String>,
    /// Port A's buttons held now (`BUTTON_*`, 1 = pressed), on top of `pads[0].buttons`; set by the
    /// frontend's scripts and the test harness.
    pub pressed: u16,
    /// The four ports' controllers (port A plugged in by default, B-D not).
    pub pads: [Pad; 4],
    /// Each controller's VMU (the apps' cards, slot = port): port A's in by default, formatted
    /// blank. Host state: never in a save state. Not yet seen by titles (`vmu`).
    pub vmus: [vmu::Vmu; 4],
}

impl Default for Maple {
    fn default() -> Self {
        let none = Pad { connected: false, ..Pad::REST };
        Maple {
            log: Vec::new(),
            pressed: 0,
            pads: [Pad::REST, none, none, none],
            vmus: [vmu::Vmu::new(true), vmu::Vmu::new(false), vmu::Vmu::new(false), vmu::Vmu::new(false)],
        }
    }
}

impl Maple {
    /// Runs the DMA descriptor list at `list` (a physical address) to its end.
    pub fn dma<B: Bus>(&mut self, bus: &mut B, list: u32) {
        let mut at = list | 0x8000_0000;
        for _ in 0..64 {
            let d = bus.read32(at);
            let last = d >> 31 != 0;
            let port = (d >> 16) & 3;
            if d & (1 << 9) != 0 {
                break; // gun mode: nothing sent or received
            }
            let len = (d & 0xFF) + 1;
            let result = bus.read32(at + 4) | 0x8000_0000;
            let frame: Vec<u32> = (0..len).map(|i| bus.read32(at + 8 + 4 * i)).collect();
            if self.log.len() < 64 {
                let ws: Vec<String> = frame.iter().map(|w| format!("{w:08X}")).collect();
                self.log.push(format!("maple port {port}: {}", ws.join(" ")));
            }
            let mut pad = self.pads[port as usize];
            if port == 0 {
                pad.buttons |= self.pressed;
            }
            let reply = Self::answer(port, &frame, &pad);
            match reply {
                Some(words) => {
                    for (i, w) in words.iter().enumerate() {
                        bus.write32(result + 4 * i as u32, *w);
                    }
                }
                None => bus.write32(result, 0xFFFF_FFFF),
            }
            at += 8 + 4 * len;
            if last {
                break;
            }
        }
    }

    /// The device on `port`'s reply to a request frame, or None for no answer.
    fn answer(port: u32, frame: &[u32], pad: &Pad) -> Option<Vec<u32>> {
        if !pad.connected {
            return None;
        }
        let h = *frame.first()?;
        let cmd = h as u8 as i8;
        let from = (h >> 16) & 0xFF;
        let me = port << 6 | 0x20;
        let header = |code: i8, words: usize| code as u8 as u32 | from << 8 | me << 16 | (words as u32) << 24;
        match cmd {
            1 => {
                let mut info = vec![0u32; 28];
                info[0] = FUNC_CONTROLLER.swap_bytes();
                info[1] = CONTROLLER_PRESENT.swap_bytes();
                let mut bytes = [0u8; 96]; // area, direction, name, licence (ours)
                bytes[0] = 0xFF; // every region
                let name = b"Orange Controller";
                bytes[2..2 + name.len()].copy_from_slice(name);
                bytes[2 + name.len()..32].fill(b' ');
                let lic = b"Orange (MIT)";
                bytes[32..32 + lic.len()].copy_from_slice(lic);
                bytes[32 + lic.len()..92].fill(b' ');
                bytes[92..94].copy_from_slice(&0x01AEu16.to_le_bytes()); // standby power (ours)
                bytes[94..96].copy_from_slice(&0x01F4u16.to_le_bytes()); // maximum power (ours)
                for (i, c) in bytes.as_chunks::<4>().0.iter().enumerate() {
                    info[4 + i] = u32::from_le_bytes(*c);
                }
                let mut out = vec![header(5, 28)];
                out.extend(info);
                Some(out)
            }
            9 => {
                // the buttons (zero = pressed), the right and left triggers, the stick; the second
                // stick (which our controller doesn't report) centred
                let w1 = (!pad.buttons) as u32 | (pad.rtrigger as u32) << 16 | (pad.ltrigger as u32) << 24;
                let w2 = pad.joyx as u32 | (pad.joyy as u32) << 8 | 0x8080_0000;
                Some(vec![header(8, 3), FUNC_CONTROLLER.swap_bytes(), w1, w2])
            }
            3 | 4 => Some(vec![header(7, 0)]),
            _ => Some(vec![header(-3, 0)]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ram(Vec<u8>);
    impl Bus for Ram {
        fn read8(&mut self, a: u32) -> u8 {
            self.0[(a & 0xFFFF) as usize]
        }
        fn read16(&mut self, a: u32) -> u16 {
            u16::from_le_bytes([self.read8(a), self.read8(a + 1)])
        }
        fn read32(&mut self, a: u32) -> u32 {
            u32::from_le_bytes([self.read8(a), self.read8(a + 1), self.read8(a + 2), self.read8(a + 3)])
        }
        fn write8(&mut self, a: u32, v: u8) {
            self.0[(a & 0xFFFF) as usize] = v;
        }
        fn write16(&mut self, a: u32, v: u16) {
            for (i, b) in v.to_le_bytes().iter().enumerate() {
                self.write8(a + i as u32, *b);
            }
        }
        fn write32(&mut self, a: u32, v: u32) {
            for (i, b) in v.to_le_bytes().iter().enumerate() {
                self.write8(a + i as u32, *b);
            }
        }
    }

    #[test]
    fn device_info_on_port_a_and_nothing_on_port_b() {
        let mut ram = Ram(vec![0; 0x10000]);
        // port A: request device info (command 1, to 20h from 00h, no words); port B, last
        ram.write32(0x1000, 0);
        ram.write32(0x1004, 0x0C00_2000);
        ram.write32(0x1008, 0x0000_2001); // as RE:CV writes it
        ram.write32(0x100C, 1 << 31 | 1 << 16);
        ram.write32(0x1010, 0x0C00_3000);
        ram.write32(0x1014, 0x0040_6001);
        let mut m = Maple::default();
        m.dma(&mut ram, 0x0C00_1000);
        assert_eq!(ram.read32(0x2000), 0x1C20_0005, "device info (5), to 00h from 20h, 28 words");
        assert_eq!(ram.read32(0x2004), FUNC_CONTROLLER.swap_bytes());
        assert_eq!(ram.read32(0x3000), 0xFFFF_FFFF, "no answer on port B");
    }

    #[test]
    fn get_condition_reports_held_buttons_as_zero_bits() {
        let mut ram = Ram(vec![0; 0x10000]);
        // port A, last: get condition (command 9) for the controller function
        ram.write32(0x1000, 1 << 31 | 1);
        ram.write32(0x1004, 0x0C00_2000);
        ram.write32(0x1008, 0x0100_2009);
        ram.write32(0x100C, FUNC_CONTROLLER.swap_bytes());
        let mut m = Maple::default();
        m.dma(&mut ram, 0x0C00_1000);
        assert_eq!(ram.read32(0x2008), 0x0000_FFFF, "nothing held");
        m.pressed = BUTTON_START | BUTTON_A;
        m.dma(&mut ram, 0x0C00_1000);
        assert_eq!(ram.read32(0x2000), 0x0320_0008, "condition (8), 3 words");
        assert_eq!(ram.read32(0x2008), 0x0000_FFF3, "Start (bit 3) and A (bit 2) read as zero");
        assert_eq!(ram.read32(0x200C), 0x8080_8080, "stick centred, second stick centred");
    }

    #[test]
    fn each_port_reports_its_own_pad() {
        let mut ram = Ram(vec![0; 0x10000]);
        // port B, last: get condition
        ram.write32(0x1000, 1 << 31 | 1 << 16 | 1);
        ram.write32(0x1004, 0x0C00_2000);
        ram.write32(0x1008, 0x0100_6009);
        ram.write32(0x100C, FUNC_CONTROLLER.swap_bytes());
        let mut m = Maple::default();
        m.dma(&mut ram, 0x0C00_1000);
        assert_eq!(ram.read32(0x2000), 0xFFFF_FFFF, "port B unplugged by default");
        m.pads[1] = Pad { buttons: BUTTON_X | BUTTON_RIGHT, rtrigger: 0xFF, ltrigger: 0x40, joyx: 0, joyy: 0xFF, ..Pad::REST };
        m.pressed = BUTTON_A; // port A's only
        m.dma(&mut ram, 0x0C00_1000);
        assert_eq!(ram.read32(0x2000), 0x0360_0008, "condition (8), to 00h from 60h (port B)");
        assert_eq!(ram.read32(0x2008), 0x40FF_FB7F, "X (bit 10) and RIGHT (bit 7) zero; R FFh, L 40h");
        assert_eq!(ram.read32(0x200C), 0x8080_FF00, "stick X 0, Y FFh");
    }
}
