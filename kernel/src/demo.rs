//! Deliberate faults, so the reporting in `fault` can be checked rather than
//! eyeballed. Built only under `fault-demo` or `overflow-demo`.

use crate::{debug, fault::FAULT_LED, sched, sync};

#[cfg(all(feature = "fault-demo", feature = "overflow-demo"))]
compile_error!("enable one demo at a time");

pub static STACK: sched::Stack<256> = sched::Stack::new();

/// `udf` is the architecturally undefined instruction. It raises UsageFault
/// with CFSR.UNDEFINSTR, and the stacked PC points at the instruction itself
/// rather than past it, which is what makes it usable as a fixture.
///
/// Naked so that `udf` is the first instruction at this symbol. A plain
/// function gets a frame-pointer prologue at `opt-level = 1`, which put the
/// fault two instructions in and made the expected address profile-dependent.
#[cfg(feature = "fault-demo")]
#[unsafe(naked)]
pub extern "C" fn fault_site(_: usize) -> ! {
    core::arch::naked_asm!("udf #0")
}

/// Recurse until the stack runs into its guard.
#[cfg(feature = "overflow-demo")]
pub extern "C" fn overflow(_: usize) -> ! {
    #[inline(never)]
    #[allow(unconditional_recursion, reason = "that is the demo")]
    fn recurse(depth: u32) -> u32 {
        // Kept live across the call, so the recursion cannot become a loop.
        let frame = core::hint::black_box([depth; 8]);
        recurse(depth + 1).wrapping_add(frame[7])
    }
    recurse(0);
    unreachable!()
}

/// Called from the fault report with the stacked PC, if the frame could be
/// read, and the MemManage fault address, if one was recorded.
pub fn check(pc: Option<u32>, mmfar: Option<u32>) -> ! {
    let ok = check_fault(pc, mmfar);

    let lit = sync::free(|cs| FAULT_LED.try_with(cs, |led| led.is_set_high()));
    let led_ok = lit == Some(true);
    crate::kprintln!("demo: fault led {}", if led_ok { "lit" } else { "dark" });

    debug::exit(if ok && led_ok { 0 } else { 1 })
}

#[cfg(feature = "fault-demo")]
fn check_fault(pc: Option<u32>, _: Option<u32>) -> bool {
    // A function's address in Rust carries the thumb bit, since that is what a
    // branch needs to stay in thumb state. The core strips it before stacking.
    let site: extern "C" fn(usize) -> ! = fault_site;
    let expected = (site as usize as u32) & !1;

    if pc == Some(expected) {
        crate::kprintln!("demo: pc matches fault_site");
        return true;
    }
    crate::kprintln!("demo: pc {} is not fault_site {expected:#010x}", Hex(pc));
    false
}

#[cfg(feature = "overflow-demo")]
fn check_fault(_: Option<u32>, mmfar: Option<u32>) -> bool {
    let guard = STACK.guard();
    if mmfar.is_some_and(|address| guard.contains(&address)) {
        crate::kprintln!("demo: overflow hit the guard");
        return true;
    }
    crate::kprintln!(
        "demo: mmfar {} is not in the guard {:#010x}..{:#010x}",
        Hex(mmfar),
        guard.start,
        guard.end
    );
    false
}

struct Hex(Option<u32>);

impl core::fmt::Display for Hex {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            Some(value) => write!(f, "{value:#010x}"),
            None => f.write_str("none"),
        }
    }
}
