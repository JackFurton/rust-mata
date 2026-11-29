//! GPIO, with each pin's configuration carried in its type.
//!
//! A pin starts `Disabled` and changes mode by being consumed and returned as a
//! different type, so reading an output or driving an input is a type error
//! rather than a silent no-op. Pins come out of a port exactly once, by moving
//! the port into `split`, which is also where the port's clock is ungated:
//! there is no way to hold a pin on a gated port.

use core::marker::PhantomData;

use crate::{mmio, sysctl::Sysctl};

const DIR: usize = 0x400;
const AFSEL: usize = 0x420;
const PUR: usize = 0x510;
const PDR: usize = 0x514;
const DEN: usize = 0x51C;

pub trait Port {
    const BASE: usize;
}

pub struct Disabled;
pub struct Output;
pub struct Alternate;
pub struct Input<Pull>(PhantomData<Pull>);
pub struct Floating;
pub struct PullUp;
pub struct PullDown;

/// A port that has not been split yet, and so may still be gated.
pub struct Gpio<P>(PhantomData<P>);

impl<P> Gpio<P> {
    pub(crate) const unsafe fn steal() -> Self {
        Self(PhantomData)
    }
}

pub struct Pin<P, const N: u8, Mode> {
    _port: PhantomData<P>,
    _mode: PhantomData<Mode>,
}

impl<P: Port, const N: u8, Mode> Pin<P, N, Mode> {
    const fn new() -> Self {
        Pin {
            _port: PhantomData,
            _mode: PhantomData,
        }
    }

    /// # Safety
    /// Whoever holds this pin must never use it again.
    pub(crate) const unsafe fn steal() -> Self {
        Self::new()
    }

    fn into_mode<M>(self) -> Pin<P, N, M> {
        Pin::new()
    }

    fn configure(&self, register: usize, on: bool) {
        unsafe { mmio::write(mmio::bitband(P::BASE + register, N as u32), on as u32) }
    }

    pub fn into_output(self) -> Pin<P, N, Output> {
        self.configure(AFSEL, false);
        self.configure(PUR, false);
        self.configure(PDR, false);
        self.configure(DIR, true);
        self.configure(DEN, true);
        self.into_mode()
    }

    /// Hands the pin to its peripheral. The LM3S6965 has one alternate function
    /// per pin and no PCTL, so AFSEL alone picks it, and the drivers that take
    /// these pins name the exact ones they need.
    pub fn into_alternate(self) -> Pin<P, N, Alternate> {
        self.configure(PUR, false);
        self.configure(PDR, false);
        self.configure(AFSEL, true);
        self.configure(DEN, true);
        self.into_mode()
    }

    pub fn into_floating_input(self) -> Pin<P, N, Input<Floating>> {
        self.into_input(false, false)
    }

    pub fn into_pull_up_input(self) -> Pin<P, N, Input<PullUp>> {
        self.into_input(true, false)
    }

    pub fn into_pull_down_input(self) -> Pin<P, N, Input<PullDown>> {
        self.into_input(false, true)
    }

    fn into_input<Pull>(self, up: bool, down: bool) -> Pin<P, N, Input<Pull>> {
        self.configure(AFSEL, false);
        self.configure(DIR, false);
        self.configure(PUR, up);
        self.configure(PDR, down);
        self.configure(DEN, true);
        self.into_mode()
    }

    /// Address bits 9:2 of GPIODATA mask which pins an access touches, so this
    /// address reads and writes pin N alone, without a read-modify-write.
    fn data() -> usize {
        P::BASE + (1 << (N + 2))
    }
}

impl<P: Port, const N: u8> Pin<P, N, Output> {
    pub fn set_high(&mut self) {
        unsafe { mmio::write(Self::data(), 0xFF) }
    }

    pub fn set_low(&mut self) {
        unsafe { mmio::write(Self::data(), 0) }
    }

    pub fn is_set_high(&self) -> bool {
        unsafe { mmio::read(Self::data()) != 0 }
    }

    pub fn toggle(&mut self) {
        if self.is_set_high() {
            self.set_low()
        } else {
            self.set_high()
        }
    }
}

impl<P: Port, const N: u8, Pull> Pin<P, N, Input<Pull>> {
    pub fn is_high(&self) -> bool {
        unsafe { mmio::read(Self::data()) != 0 }
    }

    pub fn is_low(&self) -> bool {
        !self.is_high()
    }
}

macro_rules! ports {
    ($($Port:ident $Parts:ident $base:literal $clock:literal [$($pin:ident $n:literal),*])*) => {$(
        pub struct $Port;

        impl Port for $Port {
            const BASE: usize = $base;
        }

        pub struct $Parts {
            $(pub $pin: Pin<$Port, $n, Disabled>,)*
        }

        impl Gpio<$Port> {
            pub fn split(self, sysctl: &mut Sysctl) -> $Parts {
                sysctl.ungate_gpio($clock);
                $Parts { $($pin: Pin::new(),)* }
            }
        }
    )*};
}

// The LM3S6965's bonded pins. PB7 and PC0-3 are left out: they are JTAG out of
// reset, and reconfiguring them takes the debugger away on real hardware.
ports! {
    A PartsA 0x4000_4000 0 [pa0 0, pa1 1, pa2 2, pa3 3, pa4 4, pa5 5, pa6 6, pa7 7]
    B PartsB 0x4000_5000 1 [pb0 0, pb1 1, pb2 2, pb3 3, pb4 4, pb5 5, pb6 6]
    C PartsC 0x4000_6000 2 [pc4 4, pc5 5, pc6 6, pc7 7]
    D PartsD 0x4000_7000 3 [pd0 0, pd1 1, pd2 2, pd3 3, pd4 4, pd5 5, pd6 6, pd7 7]
    E PartsE 0x4002_4000 4 [pe0 0, pe1 1, pe2 2, pe3 3]
    F PartsF 0x4002_5000 5 [pf0 0, pf1 1, pf2 2, pf3 3]
    G PartsG 0x4002_6000 6 [pg0 0, pg1 1]
}
