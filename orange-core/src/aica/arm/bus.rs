//! What a CPU needs from the outside world. Each Pear CPU has its own bus (the ARM9's and the
//! ARM7's memory maps differ); CPU unit tests use a flat test bus. Every access advances the
//! implementor's clock by its cost, so the cycle model lives behind this trait.

use crate::aica::arm::cpu::Regs;

/// Sequential vs non-sequential access (selects the S/N waitstate).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    N,
    S,
}

pub trait Bus {
    fn read8(&mut self, addr: u32, a: Access) -> u8;
    fn read16(&mut self, addr: u32, a: Access) -> u16;
    fn read32(&mut self, addr: u32, a: Access) -> u32;
    fn write8(&mut self, addr: u32, v: u8, a: Access);
    fn write16(&mut self, addr: u32, v: u16, a: Access);
    fn write32(&mut self, addr: u32, v: u32, a: Access);
    /// Opcode fetch (Thumb).
    fn fetch16(&mut self, addr: u32, a: Access) -> u16;
    /// Opcode fetch (ARM).
    fn fetch32(&mut self, addr: u32, a: Access) -> u32;
    /// Internal cycles (multiplies, register-specified shifts, LDM/STM internal cycle).
    fn idle(&mut self, cycles: u32);
    /// The IRQ line (IME && (IE & IF) != 0).
    fn irq_pending(&self) -> bool;
    /// The FIQ line (Orange: the AICA's interrupt output). Default: never asserted.
    fn fiq_pending(&self) -> bool {
        false
    }
    fn now(&self) -> u64;
    /// Base address of the exception vectors (ARM9: CP15 control bit 13 selects FFFF0000h).
    fn vector_base(&self) -> u32 {
        0
    }
    /// True when a sequential access at `addr` must be timed as non-sequential anyway (a burst
    /// boundary on the bus). Default: never.
    fn seq_break(&self, _addr: u32) -> bool {
        false
    }
    /// MRC from coprocessor `cp`: `Some(value)`, or `None` when no such coprocessor register
    /// exists (the CPU takes the Undefined instruction exception). Default: no coprocessors.
    fn cp_read(&mut self, _cp: u32, _op1: u32, _crn: u32, _crm: u32, _op2: u32) -> Option<u32> {
        None
    }
    /// MCR to coprocessor `cp`; false = no such coprocessor register (Undefined instruction).
    fn cp_write(&mut self, _cp: u32, _op1: u32, _crn: u32, _crm: u32, _op2: u32, _v: u32) -> bool {
        false
    }
    /// Service `swi num` in HLE. Returns false if the CPU must take the real SWI exception.
    fn swi_hle(&mut self, _num: u8, _regs: &mut Regs) -> bool {
        false
    }
    /// `Some(seq)` (once) when the last HLE SWI charged the real handler's cost, including its
    /// return through `movs pc, lr`: the CPU must then refill the pipeline at the return address,
    /// starting with a sequential fetch when `seq`.
    fn swi_took_refill(&mut self) -> Option<bool> {
        None
    }
    /// Emulate BIOS code at `regs.r[15]` in HLE (exception vectors, the IRQ dispatcher). Returns
    /// false if nothing handled it; the implementor checks the address itself.
    fn hle_vector(&mut self, _regs: &mut Regs) -> bool {
        false
    }
}
