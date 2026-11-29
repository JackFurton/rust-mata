//! A deliberate fault, so the reporting in `fault` can be checked rather than
//! eyeballed. Built only under the `fault-demo` feature.

use crate::{debug, fault::FAULT_LED, sched, sync};

pub static STACK: sched::Stack<256> = sched::Stack::new();

/// `udf` is the architecturally undefined instruction. It raises UsageFault
/// with CFSR.UNDEFINSTR, and the stacked PC points at the instruction itself
/// rather than past it, which is what makes it usable as a fixture.
///
/// Naked so that `udf` is the first instruction at this symbol. A plain
/// function gets a frame-pointer prologue at `opt-level = 1`, which put the
/// fault two instructions in and made the expected address profile-dependent.
#[unsafe(naked)]
pub extern "C" fn fault_site(_: usize) -> ! {
    core::arch::naked_asm!("udf #0")
}

/// Called from the fault report with the stacked PC.
pub fn check(pc: u32) -> ! {
    // A function's address in Rust carries the thumb bit, since that is what a
    // branch needs to stay in thumb state. The core strips it before stacking.
    let site: extern "C" fn(usize) -> ! = fault_site;
    let expected = (site as usize as u32) & !1;

    let pc_ok = pc == expected;
    if pc_ok {
        crate::kprintln!("demo: pc matches fault_site");
    } else {
        crate::kprintln!("demo: pc {pc:#010x} is not fault_site {expected:#010x}");
    }

    let lit = sync::free(|cs| FAULT_LED.try_with(cs, |led| led.is_set_high()));
    let led_ok = lit == Some(true);
    crate::kprintln!("demo: fault led {}", if led_ok { "lit" } else { "dark" });

    debug::exit(if pc_ok && led_ok { 0 } else { 1 })
}
