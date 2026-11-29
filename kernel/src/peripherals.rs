use crate::{
    gpio::{self, Gpio},
    sysctl::Sysctl,
    time::SysTick,
    uart::Uart0,
};

/// One owner per peripheral block. Reset builds exactly one and hands it to
/// `kernel_main` by value, and every driver's exclusivity rests on that.
pub struct Peripherals {
    pub sysctl: Sysctl,
    pub syst: SysTick,
    pub gpio_a: Gpio<gpio::A>,
    pub gpio_b: Gpio<gpio::B>,
    pub gpio_c: Gpio<gpio::C>,
    pub gpio_d: Gpio<gpio::D>,
    pub gpio_e: Gpio<gpio::E>,
    pub gpio_f: Gpio<gpio::F>,
    pub gpio_g: Gpio<gpio::G>,
    pub uart0: Uart0,
}

impl Peripherals {
    /// # Safety
    /// At most once. A second instance would hand out every pin again.
    pub(crate) unsafe fn steal() -> Self {
        unsafe {
            Self {
                sysctl: Sysctl::steal(),
                syst: SysTick::steal(),
                gpio_a: Gpio::steal(),
                gpio_b: Gpio::steal(),
                gpio_c: Gpio::steal(),
                gpio_d: Gpio::steal(),
                gpio_e: Gpio::steal(),
                gpio_f: Gpio::steal(),
                gpio_g: Gpio::steal(),
                uart0: Uart0::steal(),
            }
        }
    }
}
