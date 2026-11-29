//! System control: peripheral clock gating.

use crate::mmio;

const RCGC2: usize = 0x400F_E108;

/// Every peripheral comes out of reset with its clock gated, and silicon does
/// not respond to a gated block. QEMU's lm3s6965evb does: GPIO writes take
/// effect with RCGC2 still zero. So nothing under QEMU catches a missing
/// ungate, and drivers take `&mut Sysctl` to ungate their own block instead.
pub struct Sysctl(());

impl Sysctl {
    pub(crate) const unsafe fn steal() -> Self {
        Self(())
    }

    pub(crate) fn ungate_gpio(&mut self, port: u32) {
        unsafe {
            mmio::write(mmio::bitband(RCGC2, port), 1);
            // The datasheet asks for three system clocks between ungating a
            // block and the first access to it. Reading back forces the write
            // out of the bus first.
            mmio::read(RCGC2);
            core::arch::asm!("nop", "nop", "nop", options(nomem, nostack));
        }
    }
}
