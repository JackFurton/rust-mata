//! Boot-time checks. Each prints one line that CI greps.

use core::sync::atomic::{AtomicU32, Ordering};

use crate::{
    debug,
    gpio::{self, Output, Pin},
    kprint, kprintln, sched, sync, time,
};

/// Witnesses for the two halves of RAM setup. Read volatile so the compiler
/// cannot fold them back into the constants it can see here: the point is to
/// observe what is actually in RAM after reset ran.
static mut INITIALISED: u32 = 0xC0FF_EE00;
static mut ZEROED: u32 = 0;

pub fn ram() {
    let initialised = unsafe { core::ptr::read_volatile(&raw const INITIALISED) };
    let zeroed = unsafe { core::ptr::read_volatile(&raw const ZEROED) };
    kprintln!("  .data  {initialised:#010x} (expect 0xc0ffee00)");
    kprintln!("  .bss   {zeroed:#010x} (expect 0x00000000)");
}

/// QEMU drops data writes to pins that are not outputs, so reading back a 1
/// shows into_output really reached DIR, not just that the write landed.
pub fn gpio(led: &mut Pin<gpio::F, 0, Output>) {
    led.set_high();
    let high = led.is_set_high();
    led.set_low();
    let low = led.is_set_high();
    kprintln!("  led    {} {} (expect 1 0)", high as u8, low as u8);
}

/// TICKS starts just short of the wrap, so this delay crosses it.
pub fn delay() {
    let start = time::Instant::now();
    time::delay(200);
    let end = time::Instant::now();
    kprintln!(
        "  delay  {} ticks, wrapped {} (expect 201 or 202, true)",
        end.since(start),
        end.ticks() < start.ticks()
    );
}

pub fn critical_sections() {
    let (outer, after_inner) = sync::free(|_| {
        let outer = sync::masked();
        sync::free(|_| ());
        (outer, sync::masked())
    });
    kprintln!(
        "  nest   {outer} {after_inner} {} (expect true true false)",
        sync::masked()
    );

    // Without the mask, the pended tick would run before the second read.
    let (before, inside) = sync::free(|_| {
        let before = time::Instant::now();
        time::pend_tick();
        (before, time::Instant::now())
    });
    let ran = time::Instant::now().since(before) >= 1;
    kprintln!("  defer  {} {ran} (expect true true)", inside == before);
}

static STACK_A: sched::Stack<256> = sched::Stack::new();
static STACK_B: sched::Stack<256> = sched::Stack::new();

/// Two tasks taking turns. The last to finish exits, so this decides the exit
/// status once `sched::start` runs.
pub fn spawn_tasks() {
    kprint!("  tasks ");
    sched::spawn(task_a, &STACK_A);
    sched::spawn(task_b, &STACK_B);
}

const TASKS: u32 = 2;
static FINISHED: AtomicU32 = AtomicU32::new(0);

extern "C" fn task_a() -> ! {
    run_task('a', 0xA000_0000)
}

extern "C" fn task_b() -> ! {
    run_task('b', 0xB000_0000)
}

fn run_task(name: char, seed: u32) -> ! {
    for round in 0..3 {
        kprint!(" {name}{round}");
        if !registers_survive_yield(seed + round) {
            kprintln!(" r4-r11 clobbered across a switch");
            debug::exit(1);
        }
    }
    if FINISHED.fetch_add(1, Ordering::Relaxed) + 1 == TASKS {
        kprintln!();
        debug::exit(0);
    }
    loop {
        sched::yield_now();
    }
}

/// Load r4-r11 with values from `seed`, yield, and check they came back. Has to
/// be asm: compiled code is free to keep nothing in those registers across
/// the call, which would make the check pass with a broken switch.
fn registers_survive_yield(seed: u32) -> bool {
    let diff: u32;
    unsafe {
        core::arch::asm!(
            "push {{r4-r11}}",
            "push {{r0, r1}}", // seed, kept on the task's own stack
            "mov r4, r0",
            "add r5, r4, #1",
            "add r6, r4, #2",
            "add r7, r4, #3",
            "add r8, r4, #4",
            "add r9, r4, #5",
            "add r10, r4, #6",
            "add r11, r4, #7",
            "bl {yield_now}",
            "pop {{r0, r1}}",
            "eor r1, r4, r0",
            "add r2, r0, #1", "eor r2, r2, r5", "orr r1, r1, r2",
            "add r2, r0, #2", "eor r2, r2, r6", "orr r1, r1, r2",
            "add r2, r0, #3", "eor r2, r2, r7", "orr r1, r1, r2",
            "add r2, r0, #4", "eor r2, r2, r8", "orr r1, r1, r2",
            "add r2, r0, #5", "eor r2, r2, r9", "orr r1, r1, r2",
            "add r2, r0, #6", "eor r2, r2, r10", "orr r1, r1, r2",
            "add r2, r0, #7", "eor r2, r2, r11", "orr r1, r1, r2",
            "pop {{r4-r11}}",
            yield_now = sym sched::yield_now,
            inout("r0") seed => _,
            out("r1") diff,
            clobber_abi("C"),
        );
    }
    diff == 0
}
