//! Debug output over ARM semihosting.
//!
//! `bkpt #0xAB` traps to whatever is supervising the core (QEMU here, a
//! debugger on real silicon) which then performs the I/O on our behalf. It
//! needs no peripheral, so it works before any clock or UART is configured,
//! which is why the earliest boot code can talk. It is also synchronous and
//! very slow, and it hangs the core if nothing is supervising, so it stays a
//! bring-up tool rather than a logging transport.

use core::fmt::{self, Write};

const SYS_WRITE0: u32 = 0x04;
const SYS_EXIT_EXTENDED: u32 = 0x20;
const APP_EXIT: u32 = 0x2_0026;

unsafe fn call(op: u32, arg: u32) -> u32 {
    let mut ret = op;
    unsafe {
        core::arch::asm!(
            "bkpt #0xAB",
            inout("r0") ret,
            in("r1") arg,
            options(nostack, preserves_flags),
        );
    }
    ret
}

/// Output goes out in one trap per buffer rather than one per byte. A trap is a
/// single instruction, so a line that fits the buffer cannot be split by a
/// preempting task printing its own.
struct Semihost {
    bytes: [u8; 128],
    len: usize,
}

impl Semihost {
    const fn new() -> Self {
        Self {
            bytes: [0; 128],
            len: 0,
        }
    }

    fn flush(&mut self) {
        if self.len > 0 {
            // SYS_WRITE0 takes a NUL-terminated string.
            self.bytes[self.len] = 0;
            unsafe { call(SYS_WRITE0, self.bytes.as_ptr() as u32) };
            self.len = 0;
        }
    }
}

impl Write for Semihost {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for &byte in s.as_bytes() {
            if self.len == self.bytes.len() - 1 {
                self.flush();
            }
            self.bytes[self.len] = byte;
            self.len += 1;
        }
        Ok(())
    }
}

pub fn print(args: fmt::Arguments<'_>) {
    let mut out = Semihost::new();
    let _ = out.write_fmt(args);
    out.flush();
}

pub fn println(s: &str) {
    print(format_args!("{s}\n"));
}

/// Stop the machine, reporting `code` to the supervisor. Under QEMU this exits
/// with that status, which is how the integration tests pass or fail.
pub fn exit(code: u32) -> ! {
    let block = [APP_EXIT, code];
    unsafe { call(SYS_EXIT_EXTENDED, &raw const block as u32) };

    // Reached only when nothing is listening for the exit request.
    crate::fault::halt()
}

#[macro_export]
macro_rules! kprint {
    ($($arg:tt)*) => { $crate::debug::print(format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! kprintln {
    () => { $crate::debug::println("") };
    ($($arg:tt)*) => { $crate::debug::print(format_args!("{}\n", format_args!($($arg)*))) };
}
