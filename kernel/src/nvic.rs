//! Device interrupt enables.

use crate::mmio;

const ISER: usize = 0xE000_E100;

/// ISER is write-one-to-set, so this needs no read-modify-write and cannot
/// race another enable.
pub fn enable(irq: u32) {
    unsafe { mmio::write(ISER + (irq as usize / 32) * 4, 1 << (irq % 32)) }
}
