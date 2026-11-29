#![no_std]
#![no_main]

mod boot;
mod debug;
mod fault;
#[allow(
    dead_code,
    reason = "a driver's API is wider than what the kernel uses today"
)]
mod gpio;
mod mmio;
mod panic;
#[allow(dead_code, reason = "most ports are not split yet")]
mod peripherals;
mod sysctl;
mod time;

#[cfg(any(feature = "misuse-pin-twice", feature = "misuse-read-output"))]
mod misuse;

#[cfg(feature = "fault-demo")]
mod demo;

/// Witnesses for the two halves of RAM setup. Read volatile so the compiler
/// cannot fold them back into the constants it can see here: the point is to
/// observe what is actually in RAM after reset ran.
static mut INITIALISED: u32 = 0xC0FF_EE00;
static mut ZEROED: u32 = 0;

fn kernel_main(mut p: peripherals::Peripherals) -> ! {
    let initialised = unsafe { core::ptr::read_volatile(&raw const INITIALISED) };
    let zeroed = unsafe { core::ptr::read_volatile(&raw const ZEROED) };

    kprintln!("mata: boot");
    kprintln!("  .data  {initialised:#010x} (expect 0xc0ffee00)");
    kprintln!("  .bss   {zeroed:#010x} (expect 0x00000000)");

    // QEMU drops data writes to pins that are not outputs, so reading back a 1
    // shows into_output really reached DIR, not just that the write landed.
    let pins = p.gpio_f.split(&mut p.sysctl);
    let mut led = pins.pf0.into_output();
    led.set_high();
    let high = led.is_set_high();
    led.set_low();
    let low = led.is_set_high();
    kprintln!("  led    {} {} (expect 1 0)", high as u8, low as u8);

    // TICKS starts just short of the wrap, so this delay crosses it.
    let clocks = p.sysctl.use_pll();
    time::start(p.syst, clocks);
    let start = time::Instant::now();
    time::delay(200);
    let end = time::Instant::now();
    kprintln!(
        "  delay  {} ticks, wrapped {} (expect 201 or 202, true)",
        end.since(start),
        end.ticks() < start.ticks()
    );

    #[cfg(feature = "fault-demo")]
    demo::fault_site();

    #[cfg(not(feature = "fault-demo"))]
    debug::exit(0)
}
