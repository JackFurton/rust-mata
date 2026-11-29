//! Cooperative tasks, each on its own stack, switched in PendSV.
//!
//! On exception entry the core pushes r0-r3, r12, LR, PC and xPSR onto the
//! stack in use, and pops them again on return. A switch therefore only has to
//! save the rest (r4-r11) on the outgoing task's stack, swap PSP to the
//! incoming task's, and restore its r4-r11: the exception return does the
//! remainder. That is the reason the switch lives in an exception at all
//! rather than in `yield_now`, and PendSV is the one to use because it can sit
//! at the lowest priority. It then never switches tasks out from under a
//! running handler, only once every handler has finished, which starts to
//! matter when SysTick asks for switches in stage 7.

use core::{
    cell::{RefCell, UnsafeCell},
    sync::atomic::{AtomicBool, Ordering},
};

use crate::{
    mmio,
    sync::{self, Mutex},
};

const ICSR: usize = 0xE000_ED04;
const PENDSVSET: u32 = 1 << 28;
const SHPR3: usize = 0xE000_ED20;
const PENDSV_PRIORITY: u32 = 0xFF << 16;

const MAX_TASKS: usize = 4;

/// A task's stack. 8-byte aligned, since AAPCS wants SP aligned to 8 at every
/// call and the initial frame is built at the top.
#[repr(C, align(8))]
pub struct Stack<const WORDS: usize> {
    words: UnsafeCell<[u32; WORDS]>,
    claimed: AtomicBool,
}

// Only `spawn` touches `words`, and only after winning `claimed`.
unsafe impl<const WORDS: usize> Sync for Stack<WORDS> {}

impl<const WORDS: usize> Stack<WORDS> {
    pub const fn new() -> Self {
        const { assert!(WORDS.is_multiple_of(2) && WORDS >= 16) };
        Self {
            words: UnsafeCell::new([0; WORDS]),
            claimed: AtomicBool::new(false),
        }
    }
}

struct Scheduler {
    sp: [u32; MAX_TASKS],
    count: usize,
    current: Option<usize>,
}

static SCHEDULER: Mutex<RefCell<Scheduler>> = Mutex::new(RefCell::new(Scheduler {
    sp: [0; MAX_TASKS],
    count: 0,
    current: None,
}));

/// Add a task that starts at `entry` on `stack`. Panics if the stack is
/// already in use or there is no room for another task.
pub fn spawn<const WORDS: usize>(entry: extern "C" fn() -> !, stack: &'static Stack<WORDS>) {
    assert!(
        !stack.claimed.swap(true, Ordering::Relaxed),
        "stack already in use"
    );
    let words = unsafe { &mut *stack.words.get() };

    // What the first switch to this task will pop: r4-r11 for pend_sv, then
    // the frame the exception return expects. The stacked PC must have bit 0
    // clear, and xPSR must have the Thumb bit set or the return faults with
    // INVSTATE. LR is never used, as `entry` cannot return.
    let frame = &mut words[WORDS - 16..];
    frame[14] = entry as usize as u32 & !1;
    frame[15] = 1 << 24;
    let sp = frame.as_ptr() as u32;

    sync::free(|cs| {
        let mut scheduler = SCHEDULER.borrow(cs).borrow_mut();
        let slot = scheduler.count;
        assert!(slot < MAX_TASKS, "too many tasks");
        scheduler.sp[slot] = sp;
        scheduler.count += 1;
    });
}

/// Switch to the first task. kernel_main's stack frames stay on MSP for good,
/// underneath every handler.
pub fn start() -> ! {
    // The first switch saves r4-r11 for a task that does not exist yet, so
    // PSP has to point somewhere that can take eight words.
    static DISCARD: Stack<16> = Stack::new();
    unsafe {
        mmio::write(SHPR3, mmio::read(SHPR3) | PENDSV_PRIORITY);
        let top = DISCARD.words.get() as u32 + 16 * 4;
        core::arch::asm!("msr psp, {}", in(reg) top, options(nomem, nostack, preserves_flags));
    }
    yield_now();
    unreachable!("start returned to kernel_main");
}

pub extern "C" fn yield_now() {
    unsafe {
        mmio::write(ICSR, PENDSVSET);
        core::arch::asm!("dsb", "isb", options(nostack, preserves_flags));
    }
}

/// Store the outgoing task's stack pointer and return the next one's.
extern "C" fn switch(sp: u32) -> u32 {
    sync::free(|cs| {
        let mut scheduler = SCHEDULER.borrow(cs).borrow_mut();
        assert!(scheduler.count > 0, "no tasks to run");
        let next = match scheduler.current {
            Some(current) => {
                scheduler.sp[current] = sp;
                (current + 1) % scheduler.count
            }
            None => 0,
        };
        scheduler.current = Some(next);
        scheduler.sp[next]
    })
}

/// Return to thread mode on PSP whatever was running before: the first switch
/// comes from kernel_main on MSP, every later one from a task.
#[unsafe(naked)]
pub unsafe extern "C" fn pend_sv() {
    core::arch::naked_asm!(
        "mrs r0, psp",
        "stmdb r0!, {{r4-r11}}",
        "bl {switch}",
        "ldmia r0!, {{r4-r11}}",
        "msr psp, r0",
        "mvn lr, #2", // EXC_RETURN 0xFFFFFFFD
        "bx lr",
        switch = sym switch,
    )
}
