//! The kernel's terminal on UART0. Output is queued and sent from the UART
//! interrupt, and input is queued by it for `read`.
//!
//! Before `start` there is no UART to talk through, so output falls back to
//! semihosting, which needs nothing configured.

use core::{
    fmt::{self, Write},
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};

use crate::{
    debug, nvic,
    ring::Ring,
    sync::{self, Handoff},
    uart::{self, Uart},
};

struct Console {
    uart: Uart,
    tx: Ring<512>,
    rx: Ring<64>,
    /// RX interrupts masked because `rx` filled up.
    throttled: bool,
}

static CONSOLE: Handoff<Console> = Handoff::new();
static READY: AtomicBool = AtomicBool::new(false);
static SENT_BY_INTERRUPT: AtomicU32 = AtomicU32::new(0);

pub fn start(mut uart: Uart) {
    uart.listen(uart::INT_TX | uart::INT_RX | uart::INT_RX_TIMEOUT);
    sync::free(|cs| {
        CONSOLE.give(
            cs,
            Console {
                uart,
                tx: Ring::new(),
                rx: Ring::new(),
                throttled: false,
            },
        )
    });
    nvic::enable(uart::IRQ);
    READY.store(true, Ordering::Release);
}

impl Console {
    /// Move queued bytes into the transmit FIFO.
    ///
    /// The TX interrupt fires when the FIFO drains through its trigger level,
    /// not while it sits below it, so it only comes if the FIFO was filled past
    /// that level. This leaves bytes queued only once the FIFO is full, which
    /// guarantees the interrupt that sends them.
    ///
    /// Never more than a FIFO's worth per call, even when TXFF says there is
    /// room. QEMU sends each byte the moment it is written and never sets TXFF,
    /// so uncapped, the writer would send everything itself and the interrupt
    /// path would never run under CI. On silicon the FIFO is full by then, so
    /// the cap changes nothing.
    fn pump(&mut self) -> u32 {
        let mut sent = 0;
        while sent < uart::FIFO_DEPTH as u32 {
            let Some(byte) = self.tx.front() else {
                // Nothing left to refill with, so the next drain would only
                // raise an interrupt with no work in it.
                self.uart.clear(uart::INT_TX);
                break;
            };
            if !self.uart.try_write(byte) {
                break;
            }
            self.tx.pop();
            sent += 1;
        }
        sent
    }

    fn receive(&mut self) {
        // Cleared before draining, so a byte that lands after the last read
        // raises a fresh interrupt instead of sitting in the FIFO unannounced.
        self.uart.clear(uart::INT_RX | uart::INT_RX_TIMEOUT);
        while self.rx.free() > 0 {
            let Some(byte) = self.uart.read() else {
                return;
            };
            self.rx.push(byte);
        }
        // Full. Bytes left in the FIFO keep the RX interrupt asserted, so stop
        // listening until `read` makes room, rather than drop them. QEMU holds
        // the rest of a paste back meanwhile; silicon overruns after 16 more,
        // which is no worse than dropping here.
        self.uart.unlisten(uart::INT_RX | uart::INT_RX_TIMEOUT);
        self.throttled = true;
    }

    fn read(&mut self) -> Option<u8> {
        let byte = self.rx.pop();
        if self.throttled {
            self.throttled = false;
            self.uart.listen(uart::INT_RX | uart::INT_RX_TIMEOUT);
            self.receive();
        }
        byte
    }

    fn send_polled(&mut self, bytes: &[u8]) {
        while let Some(byte) = self.tx.pop() {
            self.uart.write_blocking(byte);
        }
        for &byte in bytes {
            self.uart.write_blocking(byte);
        }
    }
}

pub extern "C" fn uart0() {
    let sent = sync::free(|cs| {
        CONSOLE.try_with(cs, |console| {
            console.receive();
            console.pump()
        })
    });
    if let Some(sent) = sent {
        SENT_BY_INTERRUPT.fetch_add(sent, Ordering::Relaxed);
    }
}

/// Bytes the interrupt has sent, as opposed to the writer priming the FIFO.
pub fn sent_by_interrupt() -> u32 {
    SENT_BY_INTERRUPT.load(Ordering::Relaxed)
}

/// The oldest byte typed and not yet read.
pub fn read() -> Option<u8> {
    sync::free(|cs| CONSOLE.try_with(cs, Console::read)).flatten()
}

/// Queue `bytes` all at once, so a line cannot be split by a task that
/// preempts this one to print its own.
fn send(bytes: &[u8]) {
    // With interrupts masked, or from a handler at or above the UART's
    // priority, the interrupt that frees queue space cannot run, so waiting
    // for it would hang. Write straight to the FIFO instead, behind whatever
    // is already queued.
    if sync::masked() || sync::in_handler() {
        sync::free(|cs| {
            if CONSOLE
                .try_with(cs, |console| console.send_polled(bytes))
                .is_none()
            {
                // Only a fault lands inside the console's own critical
                // section, and it never returns to the writer it interrupted.
                let mut uart = unsafe { Uart::steal() };
                bytes.iter().for_each(|&b| uart.write_blocking(b));
            }
        });
        return;
    }

    loop {
        let queued = sync::free(|cs| {
            CONSOLE
                .try_with(cs, |console| {
                    if console.tx.free() < bytes.len() {
                        // Masked, so an interrupt arriving now stays pending
                        // and wakes this, rather than being taken before it.
                        unsafe { core::arch::asm!("wfi", options(nomem, nostack)) };
                        return false;
                    }
                    bytes.iter().for_each(|&b| _ = console.tx.push(b));
                    console.pump();
                    true
                })
                .expect("console started")
        });
        if queued {
            return;
        }
    }
}

/// Send everything queued and wait for the line to go idle. For the last
/// output before the machine stops.
pub fn flush() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    sync::free(|cs| {
        let flushed = CONSOLE.try_with(cs, |console| {
            console.send_polled(&[]);
            console.uart.flush();
        });
        if flushed.is_none() {
            unsafe { Uart::steal() }.flush();
        }
    });
}

/// Output goes to the UART a buffer at a time, which is what keeps a line
/// that fits the buffer in one piece.
struct Chunk {
    bytes: [u8; 128],
    len: usize,
}

impl Chunk {
    fn flush(&mut self) {
        if self.len > 0 {
            send(&self.bytes[..self.len]);
            self.len = 0;
        }
    }
}

impl Write for Chunk {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for &byte in s.as_bytes() {
            if self.len == self.bytes.len() {
                self.flush();
            }
            self.bytes[self.len] = byte;
            self.len += 1;
        }
        Ok(())
    }
}

pub fn print(args: fmt::Arguments<'_>) {
    if !READY.load(Ordering::Acquire) {
        return debug::print(args);
    }
    let mut chunk = Chunk {
        bytes: [0; 128],
        len: 0,
    };
    let _ = chunk.write_fmt(args);
    chunk.flush();
}

#[macro_export]
macro_rules! kprint {
    ($($arg:tt)*) => { $crate::console::print(format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! kprintln {
    () => { $crate::console::print(format_args!("\n")) };
    ($($arg:tt)*) => { $crate::console::print(format_args!("{}\n", format_args!($($arg)*))) };
}
