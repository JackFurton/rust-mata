//! Memory protection: a no-access guard at the bottom of each task stack.
//!
//! Background accesses use the default memory map (PRIVDEFENA), so the guards
//! are the only thing the MPU restricts. HFNMIENA stays clear, which turns the
//! MPU off while HardFault runs. A stack overflow escalates to HardFault, and
//! the exception entry for it may have stacked its frame into the guard, so
//! that is what lets the fault report read the frame at all.

use crate::mmio;

const MPU_CTRL: usize = 0xE000_ED94;
const MPU_RBAR: usize = 0xE000_ED9C;
const MPU_RASR: usize = 0xE000_EDA0;

const CTRL_ENABLE: u32 = 1 << 0;
const PRIVDEFENA: u32 = 1 << 2;
const RBAR_VALID: u32 = 1 << 4;
const RASR_XN: u32 = 1 << 28;
const RASR_ENABLE: u32 = 1 << 0;

pub const REGIONS: usize = 8;

/// The smallest region the ARMv7-M MPU supports. A region's base has to be
/// aligned to its size.
pub const GUARD_BYTES: u32 = 32;

/// Make the `GUARD_BYTES` at `base` inaccessible, through region `region`.
/// AP = 0 denies privileged code too, which is all of it here.
pub fn guard(region: usize, base: u32) {
    assert!(region < REGIONS && base.is_multiple_of(GUARD_BYTES));
    let size = GUARD_BYTES.trailing_zeros() - 1; // region is 2^(SIZE + 1) bytes
    unsafe {
        mmio::write(MPU_RBAR, base | RBAR_VALID | region as u32);
        mmio::write(MPU_RASR, RASR_XN | (size << 1) | RASR_ENABLE);
        core::arch::asm!("dsb", "isb", options(nostack, preserves_flags));
    }
}

pub fn enable() {
    unsafe {
        mmio::write(MPU_CTRL, PRIVDEFENA | CTRL_ENABLE);
        core::arch::asm!("dsb", "isb", options(nostack, preserves_flags));
    }
}
