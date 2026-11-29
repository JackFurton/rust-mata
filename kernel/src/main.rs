#![no_std]
#![no_main]

mod boot;
mod console;
mod debug;
mod fault;
#[allow(
    dead_code,
    reason = "a driver's API is wider than what the kernel uses today"
)]
mod gpio;
mod mmio;
mod mpu;
mod nvic;
mod panic;
#[allow(dead_code, reason = "most ports are not split yet")]
mod peripherals;
mod ring;
mod sched;
#[cfg_attr(
    any(feature = "fault-demo", feature = "overflow-demo"),
    allow(dead_code, reason = "the demos replace the task check")
)]
mod selftest;
#[cfg_attr(
    any(feature = "fault-demo", feature = "overflow-demo"),
    allow(dead_code, reason = "the demos stop before the shell")
)]
mod shell;
mod sync;
mod sysctl;
mod time;
mod uart;

#[cfg(any(
    feature = "misuse-pin-twice",
    feature = "misuse-read-output",
    feature = "misuse-share-unsend"
))]
mod misuse;

#[cfg(any(feature = "fault-demo", feature = "overflow-demo"))]
mod demo;

fn kernel_main(mut p: peripherals::Peripherals) -> ! {
    // The baud divisor comes from the core clock, so the PLL goes first.
    let clocks = p.sysctl.use_pll();
    let pins = p.gpio_a.split(&mut p.sysctl);
    let uart = p.uart0.configure(
        pins.pa1.into_alternate(),
        pins.pa0.into_alternate(),
        &mut p.sysctl,
        clocks,
        115_200,
    );
    console::start(uart);

    kprintln!("mata: boot");
    selftest::ram();

    let pins = p.gpio_f.split(&mut p.sysctl);
    let mut led = pins.pf0.into_output();
    selftest::gpio(&mut led);

    time::start(p.syst, clocks);
    selftest::delay();
    selftest::console();
    selftest::critical_sections();

    sync::free(|cs| fault::FAULT_LED.give(cs, led));

    // Faulting inside a task puts the frame on PSP, which is the case the
    // fault entry's stack selection exists for.
    #[cfg(feature = "fault-demo")]
    sched::spawn(demo::fault_site, 0, &demo::STACK, 1);

    #[cfg(feature = "overflow-demo")]
    sched::spawn(demo::overflow, 0, &demo::STACK, 1);

    #[cfg(not(any(feature = "fault-demo", feature = "overflow-demo")))]
    selftest::spawn_tasks();

    sched::start()
}
