//! Code that must not compile. Each `misuse-*` feature turns on one case and CI
//! expects that build to fail with a specific error, so the type-level guarantees are
//! tested rather than claimed.

#[cfg(any(feature = "misuse-pin-twice", feature = "misuse-read-output"))]
use crate::gpio::PartsF;

#[cfg(feature = "misuse-pin-twice")]
pub fn pin_twice(pins: PartsF) {
    let _led = pins.pf0.into_output();
    let _again = pins.pf0.into_output();
}

#[cfg(feature = "misuse-read-output")]
pub fn read_output(pins: PartsF) -> bool {
    pins.pf0.into_output().is_high()
}

/// A raw pointer is not Send, so a Mutex around one cannot be Sync, and a
/// static needs Sync before a handler can see it.
#[cfg(feature = "misuse-share-unsend")]
pub static SHARED: crate::sync::Mutex<core::cell::Cell<*const u8>> =
    crate::sync::Mutex::new(core::cell::Cell::new(core::ptr::null()));
