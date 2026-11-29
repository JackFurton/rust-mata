//! Tasks, each on its own stack, switched in PendSV.
//!
//! On exception entry the core pushes r0-r3, r12, LR, PC and xPSR onto the
//! stack in use, and pops them again on return. A switch therefore only has to
//! save the rest (r4-r11) on the outgoing task's stack, swap PSP to the
//! incoming task's, and restore its r4-r11: the exception return does the
//! remainder. That is the reason the switch lives in an exception at all
//! rather than in `yield_now`, and PendSV is the one to use because it can sit
//! at the lowest priority. It then never switches tasks out from under a
//! running handler, only once every handler has finished, which starts to
//! matters now that SysTick asks for a switch on every tick.
//!
//! A task cannot be preempted inside a critical section: PRIMASK masks SysTick
//! and PendSV alike. PRIMASK is also not part of a task's saved state, which is
//! why yielding with it set is refused rather than left to switch later.

use core::{
    cell::{RefCell, UnsafeCell},
    sync::atomic::{AtomicBool, Ordering},
};

use crate::{
    mmio, mpu,
    sync::{self, Mutex},
    time::Instant,
};

const ICSR: usize = 0xE000_ED04;
const PENDSVSET: u32 = 1 << 28;
const SHPR3: usize = 0xE000_ED20;
const PENDSV_PRIORITY: u32 = 0xFF << 16;

/// One MPU region per task for its stack guard, so no more tasks than regions.
const MAX_TASKS: usize = mpu::REGIONS;

/// How long a task runs before an equal-priority task gets a turn.
const SLICE_TICKS: u32 = 10;

/// Priority 0 belongs to the idle task, which is always ready.
const IDLE_PRIORITY: u8 = 0;
const PRIORITIES: usize = 8;

/// A task's stack. The lowest `mpu::GUARD_BYTES` are an MPU guard, so running
/// off the bottom faults instead of overwriting whatever is below, and the
/// alignment is the guard's: an MPU region must be aligned to its size.
#[repr(C, align(32))]
pub struct Stack<const WORDS: usize> {
    words: UnsafeCell<[u32; WORDS]>,
    claimed: AtomicBool,
}

const GUARD_WORDS: usize = mpu::GUARD_BYTES as usize / 4;

// Only `spawn` touches `words`, and only after winning `claimed`.
unsafe impl<const WORDS: usize> Sync for Stack<WORDS> {}

impl<const WORDS: usize> Stack<WORDS> {
    pub const fn new() -> Self {
        const { assert!(WORDS.is_multiple_of(2) && WORDS >= 16 + GUARD_WORDS) };
        Self {
            words: UnsafeCell::new([0; WORDS]),
            claimed: AtomicBool::new(false),
        }
    }

    /// The guard's address range.
    pub fn guard(&self) -> core::ops::Range<u32> {
        let base = self.words.get() as u32;
        base..base + mpu::GUARD_BYTES
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    Sleeping(Instant),
    Exited,
}

#[derive(Clone, Copy)]
struct Task {
    sp: u32,
    priority: u8,
    state: State,
}

/// Round-robin state for one priority. Kept per level, not globally, so that a
/// task preempted by a higher priority resumes its own slice afterwards. With
/// one global cursor, a sleeper waking every slice restarted the same
/// equal-priority task each time and starved the rest of its level.
#[derive(Clone, Copy)]
struct Level {
    last: Option<usize>,
    slice_start: Instant,
}

struct Scheduler {
    tasks: [Option<Task>; MAX_TASKS],
    levels: [Level; PRIORITIES],
    current: Option<usize>,
    /// Set by the running task to give up the rest of its slice.
    yielded: bool,
}

impl Scheduler {
    fn pick(&mut self, now: Instant) -> usize {
        for task in self.tasks.iter_mut().flatten() {
            if let State::Sleeping(until) = task.state
                && now.is_at_or_after(until)
            {
                task.state = State::Ready;
            }
        }

        let ready = |task: &Option<Task>| task.filter(|t| t.state == State::Ready);
        let best = self
            .tasks
            .iter()
            .filter_map(ready)
            .map(|t| t.priority)
            .max()
            .expect("the idle task is always ready");

        let level = &mut self.levels[best as usize];
        if let Some(last) = level.last
            && !(self.yielded && self.current == Some(last))
            && now.since(level.slice_start) < SLICE_TICKS
            && ready(&self.tasks[last]).is_some_and(|t| t.priority == best)
        {
            return last;
        }

        let after = level.last.map_or(0, |last| last + 1);
        let next = (0..MAX_TASKS)
            .map(|offset| (after + offset) % MAX_TASKS)
            .find(|&i| ready(&self.tasks[i]).is_some_and(|t| t.priority == best))
            .expect("best came from a ready task");
        let level = &mut self.levels[best as usize];
        level.last = Some(next);
        level.slice_start = now;
        next
    }
}

static SCHEDULER: Mutex<RefCell<Scheduler>> = Mutex::new(RefCell::new(Scheduler {
    tasks: [None; MAX_TASKS],
    levels: [Level {
        last: None,
        slice_start: Instant::from_ticks(0),
    }; PRIORITIES],
    current: None,
    yielded: false,
}));

static STARTED: AtomicBool = AtomicBool::new(false);

/// Add a task that starts at `entry(arg)` on `stack`. Higher priorities run
/// first, and 0 is reserved for idle. Panics if the stack is already in use or
/// there is no room for another task.
pub fn spawn<const WORDS: usize>(
    entry: extern "C" fn(usize) -> !,
    arg: usize,
    stack: &'static Stack<WORDS>,
    priority: u8,
) {
    assert!(priority > IDLE_PRIORITY, "priority 0 is the idle task's");
    assert!((priority as usize) < PRIORITIES, "priority out of range");
    add(entry, arg, stack, priority);
}

fn add<const WORDS: usize>(
    entry: extern "C" fn(usize) -> !,
    arg: usize,
    stack: &'static Stack<WORDS>,
    priority: u8,
) {
    assert!(
        !stack.claimed.swap(true, Ordering::Relaxed),
        "stack already in use"
    );
    let words = unsafe { &mut *stack.words.get() };

    // What the first switch to this task will pop: r4-r11 for pend_sv, then
    // the frame the exception return expects, r0 first. The stacked PC must
    // have bit 0 clear, and xPSR must have the Thumb bit set or the return
    // faults with INVSTATE. LR is never used, as `entry` cannot return.
    let frame = &mut words[WORDS - 16..];
    frame[8] = arg as u32;
    frame[14] = entry as usize as u32 & !1;
    frame[15] = 1 << 24;
    let sp = frame.as_ptr() as u32;

    sync::free(|cs| {
        let mut scheduler = SCHEDULER.borrow(cs).borrow_mut();
        // An exited task's slot is free: nothing switches back to it, and its
        // MPU region moves to the new stack's guard below.
        let slot = scheduler
            .tasks
            .iter()
            .position(|task| task.is_none_or(|t| t.state == State::Exited))
            .expect("too many tasks");
        scheduler.tasks[slot] = Some(Task {
            sp,
            priority,
            state: State::Ready,
        });
        mpu::guard(slot, stack.guard().start);
    });
}

/// Switch to the first task. kernel_main's stack frames stay on MSP for good,
/// underneath every handler.
pub fn start() -> ! {
    static IDLE_STACK: Stack<64> = Stack::new();
    add(idle, 0, &IDLE_STACK, IDLE_PRIORITY);

    mpu::enable();

    // The first switch saves r4-r11 for a task that does not exist yet, so
    // PSP has to point somewhere that can take eight words. It has no guard.
    static DISCARD: Stack<24> = Stack::new();
    unsafe {
        mmio::write(SHPR3, mmio::read(SHPR3) | PENDSV_PRIORITY);
        let top = DISCARD.words.get() as u32 + 24 * 4;
        core::arch::asm!("msr psp, {}", in(reg) top, options(nomem, nostack, preserves_flags));
    }
    STARTED.store(true, Ordering::Relaxed);
    yield_now();
    unreachable!("start returned to kernel_main");
}

extern "C" fn idle(_: usize) -> ! {
    loop {
        unsafe { core::arch::asm!("wfi", options(nomem, nostack)) };
    }
}

fn pend_switch() {
    unsafe {
        mmio::write(ICSR, PENDSVSET);
        core::arch::asm!("dsb", "isb", options(nostack, preserves_flags));
    }
}

/// Called from SysTick. Switching on every tick lets `pick` wake sleepers on
/// time; most of these switches keep the current task.
pub fn tick() {
    if STARTED.load(Ordering::Relaxed) {
        pend_switch();
    }
}

/// Give up the rest of this slice. With interrupts masked PendSV cannot run,
/// so the switch would silently wait for the critical section to end.
pub extern "C" fn yield_now() {
    assert!(!sync::masked(), "yield inside a critical section");
    sync::free(|cs| SCHEDULER.borrow(cs).borrow_mut().yielded = true);
    pend_switch();
}

pub fn sleep_until(deadline: Instant) {
    // A loop, so a stray early return from yield_now cannot cut a sleep short.
    while !Instant::now().is_at_or_after(deadline) {
        sync::free(|cs| {
            let mut scheduler = SCHEDULER.borrow(cs).borrow_mut();
            let current = scheduler.current.expect("sleep outside a task");
            if let Some(task) = scheduler.tasks[current].as_mut() {
                task.state = State::Sleeping(deadline);
            }
        });
        yield_now();
    }
}

/// End the calling task. Its stack stays claimed.
pub fn exit() -> ! {
    sync::free(|cs| {
        let mut scheduler = SCHEDULER.borrow(cs).borrow_mut();
        let current = scheduler.current.expect("exit outside a task");
        if let Some(task) = scheduler.tasks[current].as_mut() {
            task.state = State::Exited;
        }
    });
    yield_now();
    unreachable!("an exited task was scheduled");
}

#[derive(Clone, Copy)]
pub struct TaskInfo {
    pub priority: u8,
    pub state: State,
    pub running: bool,
}

/// Every slot as it stands, for the shell.
pub fn tasks() -> [Option<TaskInfo>; MAX_TASKS] {
    sync::free(|cs| {
        let scheduler = SCHEDULER.borrow(cs).borrow();
        let mut tasks = [None; MAX_TASKS];
        for (slot, task) in scheduler.tasks.iter().enumerate() {
            tasks[slot] = task.map(|t| TaskInfo {
                priority: t.priority,
                state: t.state,
                running: scheduler.current == Some(slot),
            });
        }
        tasks
    })
}

/// The running task's slot, for the fault report. `None` before `start`, and
/// when the fault landed while the scheduler itself was borrowed.
pub fn current(cs: sync::CriticalSection<'_>) -> Option<usize> {
    SCHEDULER.borrow(cs).try_borrow().ok()?.current
}

/// Store the outgoing task's stack pointer and return the next one's.
extern "C" fn switch(sp: u32) -> u32 {
    sync::free(|cs| {
        let mut scheduler = SCHEDULER.borrow(cs).borrow_mut();
        if let Some(current) = scheduler.current
            && let Some(task) = scheduler.tasks[current].as_mut()
        {
            task.sp = sp;
        }
        let next = scheduler.pick(Instant::now());
        scheduler.current = Some(next);
        scheduler.yielded = false;
        scheduler.tasks[next].expect("pick returns a live task").sp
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
