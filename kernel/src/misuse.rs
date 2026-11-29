//! Code that must not compile. Each `misuse-*` feature turns on one case and CI
//! expects that build to fail with a specific error, so the GPIO guarantees are
//! tested rather than claimed.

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
