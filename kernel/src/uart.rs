//! UART0, an ARM PL011.

use crate::{
    gpio::{self, Alternate, Pin},
    mmio,
    sysctl::{Clocks, Sysctl},
};

const BASE: usize = 0x4000_C000;
const DR: usize = BASE;
const FR: usize = BASE + 0x018;
const IBRD: usize = BASE + 0x024;
const FBRD: usize = BASE + 0x028;
const LCRH: usize = BASE + 0x02C;
const CTL: usize = BASE + 0x030;
const IM: usize = BASE + 0x038;
const ICR: usize = BASE + 0x044;

const BUSY: u32 = 1 << 3;
const RXFE: u32 = 1 << 4;
const TXFF: u32 = 1 << 5;

const FEN: u32 = 1 << 4;
const WLEN_8: u32 = 0b11 << 5;

const UARTEN: u32 = 1 << 0;
const TXE: u32 = 1 << 8;
const RXE: u32 = 1 << 9;

/// Bits of IM and ICR.
pub const INT_RX: u32 = 1 << 4;
pub const INT_TX: u32 = 1 << 5;
/// Bytes below the RX trigger level sitting unread for 32 bit periods. Without
/// it, a keystroke on silicon waits until seven more arrive.
pub const INT_RX_TIMEOUT: u32 = 1 << 6;

pub const IRQ: u32 = 5;
pub const FIFO_DEPTH: usize = 16;

pub struct Uart0(());

impl Uart0 {
    pub(crate) const unsafe fn steal() -> Self {
        Self(())
    }

    /// 8N1 with the FIFOs on.
    pub fn configure(
        self,
        tx: Pin<gpio::A, 1, Alternate>,
        rx: Pin<gpio::A, 0, Alternate>,
        sysctl: &mut Sysctl,
        clocks: Clocks,
        baud: u32,
    ) -> Uart {
        sysctl.ungate_uart(0);

        // The divisor is sysclk / (16 * baud), split into a 16-bit integer
        // part and a fraction in 64ths, rounded to the nearest 64th.
        let divisor = (clocks.sysclk_hz as u64 * 4 + baud as u64 / 2) / baud as u64;
        assert!((64..1 << 22).contains(&divisor), "baud rate out of range");

        unsafe {
            mmio::write(CTL, 0);
            mmio::write(IBRD, (divisor >> 6) as u32);
            mmio::write(FBRD, (divisor & 63) as u32);
            // The divisor only takes effect on an LCRH write, so this goes last.
            mmio::write(LCRH, WLEN_8 | FEN);
            mmio::write(CTL, UARTEN | TXE | RXE);
        }
        Uart { _tx: tx, _rx: rx }
    }
}

pub struct Uart {
    _tx: Pin<gpio::A, 1, Alternate>,
    _rx: Pin<gpio::A, 0, Alternate>,
}

impl Uart {
    /// For a fault handler that interrupted the console's owner mid-write and
    /// has nothing else to print through.
    ///
    /// # Safety
    /// Whoever owns the real `Uart` must never run again.
    pub(crate) unsafe fn steal() -> Self {
        Self {
            _tx: unsafe { Pin::steal() },
            _rx: unsafe { Pin::steal() },
        }
    }

    /// `false` if the transmit FIFO is full.
    pub fn try_write(&mut self, byte: u8) -> bool {
        unsafe {
            if mmio::read(FR) & TXFF != 0 {
                return false;
            }
            mmio::write(DR, byte as u32);
        }
        true
    }

    pub fn write_blocking(&mut self, byte: u8) {
        while !self.try_write(byte) {}
    }

    pub fn read(&mut self) -> Option<u8> {
        unsafe { (mmio::read(FR) & RXFE == 0).then(|| mmio::read(DR) as u8) }
    }

    /// Wait until the last byte has left the shift register, not just the FIFO.
    pub fn flush(&mut self) {
        while unsafe { mmio::read(FR) } & BUSY != 0 {}
    }

    pub fn listen(&mut self, interrupts: u32) {
        unsafe { mmio::write(IM, mmio::read(IM) | interrupts) }
    }

    pub fn unlisten(&mut self, interrupts: u32) {
        unsafe { mmio::write(IM, mmio::read(IM) & !interrupts) }
    }

    pub fn clear(&mut self, interrupts: u32) {
        unsafe { mmio::write(ICR, interrupts) }
    }
}
