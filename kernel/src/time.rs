//! A monotonic millisecond clock driven by SysTick.

use core::sync::atomic::{AtomicU32, Ordering};

use crate::{mmio, sysctl::Clocks};

const ICSR: usize = 0xE000_ED04;
const PENDSTSET: u32 = 1 << 26;

const SYST_CSR: usize = 0xE000_E010;
const SYST_RVR: usize = 0xE000_E014;
const SYST_CVR: usize = 0xE000_E018;

const ENABLE: u32 = 1 << 0;
const TICKINT: u32 = 1 << 1;
const CLKSOURCE_CORE: u32 = 1 << 2;

/// Under QEMU on macOS each 1 ms period runs ~0.26 ms long (2000 ticks took
/// 2.53 s of wall time, while 200 ticks at 100 Hz took 2.01 s). That is host
/// timer granularity, not the reload, so leave the reload alone.
pub const TICK_HZ: u32 = 1000;

/// Written by the SysTick handler, read from thread mode. As a plain `static
/// mut` that is a data race, and the compiler would be free to hoist the load
/// out of `delay`'s loop and spin forever.
///
/// Starts 100 ticks short of wrapping, as Linux starts jiffies five minutes
/// short, so code that compares ticks with `<` breaks on every boot rather than
/// 49.7 days in.
static TICKS: AtomicU32 = AtomicU32::new(FIRST_TICK);
const FIRST_TICK: u32 = 0u32.wrapping_sub(100);

pub struct SysTick(());

impl SysTick {
    pub(crate) const unsafe fn steal() -> Self {
        Self(())
    }
}

/// Takes `Clocks` because the reload is derived from the core clock, which has
/// to be settled first, and consumes the SysTick so it starts once.
pub fn start(_syst: SysTick, clocks: Clocks) {
    let reload = clocks.sysclk_hz / TICK_HZ - 1;
    assert!(reload < 1 << 24, "SysTick reload is 24 bits");
    unsafe {
        mmio::write(SYST_RVR, reload);
        mmio::write(SYST_CVR, 0);
        mmio::write(SYST_CSR, CLKSOURCE_CORE | TICKINT | ENABLE);
    }
}

/// Milliseconds since `start`, wrapping after 49.7 days.
pub fn uptime_ms() -> u32 {
    Instant::now().since(Instant(FIRST_TICK)) * (1000 / TICK_HZ)
}

/// Raise SysTick now, as if a tick had arrived, which costs the clock a tick.
/// The barriers make it take effect before the next instruction unless masked.
pub fn pend_tick() {
    unsafe {
        mmio::write(ICSR, PENDSTSET);
        core::arch::asm!("dsb", "isb", options(nostack, preserves_flags));
    }
}

pub extern "C" fn sys_tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
    crate::sched::tick();
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Instant(u32);

impl Instant {
    pub fn now() -> Self {
        Self(TICKS.load(Ordering::Relaxed))
    }

    pub const fn from_ticks(ticks: u32) -> Self {
        Self(ticks)
    }

    pub fn ticks(self) -> u32 {
        self.0
    }

    pub fn plus(self, ticks: u32) -> Self {
        Self(self.0.wrapping_add(ticks))
    }

    /// Whether `deadline` has come, treating anything up to 2^31 ticks behind
    /// as past and anything ahead as future.
    pub fn is_at_or_after(self, deadline: Instant) -> bool {
        self.since(deadline) < 1 << 31
    }

    /// Ticks from `earlier` to `self`, correct across the wrap provided the two
    /// are less than 2^32 ticks apart.
    pub fn since(self, earlier: Instant) -> u32 {
        self.0.wrapping_sub(earlier.0)
    }
}

/// Wait at least `ms` milliseconds. The first tick can land just after `start`
/// is read, so waiting `ms` ticks could fall up to one short; hence the `+ 1`.
pub fn delay(ms: u32) {
    let start = Instant::now();
    while Instant::now().since(start) <= ms {
        // Sleeps until the next interrupt, which is at most one tick away.
        unsafe { core::arch::asm!("wfi", options(nomem, nostack)) };
    }
}
