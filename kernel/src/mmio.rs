//! Raw register access.

pub unsafe fn read(addr: usize) -> u32 {
    unsafe { (addr as *const u32).read_volatile() }
}

pub unsafe fn write(addr: usize, value: u32) {
    unsafe { (addr as *mut u32).write_volatile(value) }
}

/// Alias word for one bit of a peripheral register. Writing it sets or clears
/// that bit in a single bus write, so drivers sharing a register (eight pins in
/// one GPIO DIR, say) never race each other through a read-modify-write.
pub const fn bitband(addr: usize, bit: u32) -> usize {
    assert!(addr >= 0x4000_0000 && addr < 0x4010_0000 && bit < 32);
    0x4200_0000 + (addr - 0x4000_0000) * 32 + bit as usize * 4
}
