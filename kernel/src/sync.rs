//! Sharing state between thread mode and interrupt handlers on one core.
//!
//! On a single core the only way two contexts touch the same data at once is
//! an interrupt landing mid-access. Masking interrupts for the duration rules
//! that out, which is all `free` does, and the token it hands its closure is
//! the proof `Mutex` asks for.

use core::{
    cell::{RefCell, UnsafeCell},
    marker::PhantomData,
};

/// Proof that interrupts are masked for `'cs`. Only `free` makes one, and the
/// closure's signature keeps it from escaping.
#[derive(Clone, Copy)]
pub struct CriticalSection<'cs>(PhantomData<&'cs ()>);

pub fn masked() -> bool {
    let primask: u32;
    unsafe {
        core::arch::asm!("mrs {}, PRIMASK", out(reg) primask, options(nostack, preserves_flags))
    };
    primask & 1 != 0
}

/// Whether an exception handler is running, rather than thread mode.
pub fn in_handler() -> bool {
    let ipsr: u32;
    unsafe {
        core::arch::asm!("mrs {}, IPSR", out(reg) ipsr, options(nomem, nostack, preserves_flags))
    };
    ipsr != 0
}

/// Run `f` with interrupts masked, then put PRIMASK back as it was. Restoring
/// rather than unmasking is what lets these nest: an inner `free` must not
/// unmask in the middle of an outer one.
///
/// PRIMASK masks every exception with a configurable priority. NMI and
/// HardFault ignore it, so a fault handler can land inside a critical section.
pub fn free<R>(f: impl for<'cs> FnOnce(CriticalSection<'cs>) -> R) -> R {
    let was_masked = masked();
    // No `nomem` on either block, so each is a compiler barrier and accesses
    // inside `f` cannot be moved out past the mask or the unmask.
    unsafe { core::arch::asm!("cpsid i", options(nostack, preserves_flags)) };
    let result = f(CriticalSection(PhantomData));
    if !was_masked {
        unsafe { core::arch::asm!("cpsie i", options(nostack, preserves_flags)) };
    }
    result
}

/// A value shared with interrupt handlers, reachable only in a critical section.
pub struct Mutex<T>(UnsafeCell<T>);

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }

    pub fn borrow<'cs>(&'cs self, _cs: CriticalSection<'cs>) -> &'cs T {
        unsafe { &*self.0.get() }
    }
}

// Sharing `&Mutex<T>` between thread mode and a handler gives each of them a
// `&T`, which would normally need `T: Sync`. `T: Send` is enough here because
// `borrow` needs interrupts masked, so the two contexts take turns and the
// value in effect moves between them. That rests on there being one core and
// on the mask being real: without it a handler could run while thread mode is
// halfway through a `Cell::set`, or holds a `RefCell` borrow. NMI and
// HardFault are the exception, see `free`.
unsafe impl<T: Send> Sync for Mutex<T> {}

/// A slot for handing something, usually a peripheral, to an interrupt handler
/// at init. Given once, then borrowed inside critical sections.
pub struct Handoff<T>(Mutex<RefCell<Option<T>>>);

impl<T> Handoff<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(RefCell::new(None)))
    }

    pub fn give(&self, cs: CriticalSection<'_>, value: T) {
        let previous = self.0.borrow(cs).borrow_mut().replace(value);
        assert!(previous.is_none(), "handed off twice");
    }

    /// `None` if nothing has been given yet, or if the value is already
    /// borrowed by the context this one interrupted.
    pub fn try_with<R>(&self, cs: CriticalSection<'_>, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let mut slot = self.0.borrow(cs).try_borrow_mut().ok()?;
        slot.as_mut().map(f)
    }
}
