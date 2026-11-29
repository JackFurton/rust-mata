//! System control: peripheral clock gating.

use crate::mmio;

const RCGC1: usize = 0x400F_E104;
const RCGC2: usize = 0x400F_E108;

/// Every peripheral comes out of reset with its clock gated, and silicon does
/// not respond to a gated block. QEMU's lm3s6965evb does: GPIO and UART0 both
/// work with RCGC1 and RCGC2 still zero. So nothing under QEMU catches a missing
/// ungate, and drivers take `&mut Sysctl` to ungate their own block instead.
pub struct Sysctl(());

impl Sysctl {
    pub(crate) const unsafe fn steal() -> Self {
        Self(())
    }

    pub(crate) fn ungate_gpio(&mut self, port: u32) {
        Self::ungate(RCGC2, port)
    }

    pub(crate) fn ungate_uart(&mut self, uart: u32) {
        Self::ungate(RCGC1, uart)
    }

    fn ungate(register: usize, bit: u32) {
        unsafe {
            mmio::write(mmio::bitband(register, bit), 1);
            // The datasheet asks for three system clocks between ungating a
            // block and the first access to it. Reading back forces the write
            // out of the bus first.
            mmio::read(register);
            core::arch::asm!("nop", "nop", "nop", options(nomem, nostack));
        }
    }
}

const RIS: usize = 0x400F_E050;
const RCC: usize = 0x400F_E060;

const MOSCDIS: u32 = 1 << 0;
const OSCSRC: u32 = 0b11 << 4;
const XTAL: u32 = 0xF << 6;
const XTAL_8MHZ: u32 = 0xE << 6;
const BYPASS: u32 = 1 << 11;
const PWRDN: u32 = 1 << 13;
const USESYSDIV: u32 = 1 << 22;
const SYSDIV: u32 = 0xF << 23;
const PLLLRIS: u32 = 1 << 6;

/// Proof that the core clock has been set, and what to.
#[derive(Clone, Copy)]
pub struct Clocks {
    pub sysclk_hz: u32,
}

impl Sysctl {
    /// Run the core at 50 MHz from the PLL, fed by the EVB's 8 MHz crystal.
    ///
    /// Out of reset the part runs on its internal oscillator, which is only
    /// good to 30%, while QEMU runs it at 12.5 MHz. Anything timed off the
    /// reset clock would disagree between the two. QEMU computes the clock as
    /// 200 MHz / (SYSDIV + 1) and ignores the rest, so the sequence below is
    /// for silicon, in the order the datasheet gives.
    pub fn use_pll(&mut self) -> Clocks {
        unsafe {
            let mut rcc = mmio::read(RCC);

            // Run from the raw oscillator while the PLL is reconfigured.
            rcc = (rcc | BYPASS) & !USESYSDIV;
            mmio::write(RCC, rcc);

            rcc = (rcc & !(MOSCDIS | OSCSRC | XTAL | PWRDN)) | XTAL_8MHZ;
            mmio::write(RCC, rcc);

            // 400 MHz PLL, halved before SYSDIV, so /4 gives 50 MHz.
            rcc = (rcc & !SYSDIV) | (3 << 23) | USESYSDIV;
            mmio::write(RCC, rcc);

            // QEMU reports lock immediately, so this loop has only run on paper.
            while mmio::read(RIS) & PLLLRIS == 0 {}

            mmio::write(RCC, rcc & !BYPASS);
        }
        Clocks {
            sysclk_hz: 50_000_000,
        }
    }
}
