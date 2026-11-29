# mata

A bare-metal kernel for ARM Cortex-M, written from scratch in Rust. No
`cortex-m-rt`, no HAL crates, no `std`: the linker script, vector table, reset
path and every driver are in this repo, because the point is to understand what
those crates normally hide.

Runs on QEMU's `lm3s6965evb` (Stellaris LM3S6965, Cortex-M3, 256K flash / 64K
SRAM). Real hardware support comes later, behind a board abstraction.

## Run it

```sh
cargo run              # builds, boots under QEMU, runs the checks, then a shell
cargo run --release
```

Kernel output goes to UART0, which QEMU connects to the terminal. Once the boot
checks pass you get a `mata>` prompt; `help` lists the commands, `exit` or
Ctrl-A x quits.

`cargo run` exits with the kernel's own exit status, so it doubles as the test
harness.

Debugging:

```sh
qemu-system-arm -cpu cortex-m3 -machine lm3s6965evb -nographic \
  -semihosting-config enable=on,target=native \
  -kernel target/thumbv7m-none-eabi/debug/mata -S -gdb tcp::3333
arm-none-eabi-gdb -ex 'target remote :3333' target/thumbv7m-none-eabi/debug/mata
```

## Layout

```
.cargo/config.toml   target triple + QEMU runner
kernel/link.x        memory map, vector table placement, section layout
kernel/build.rs      hands link.x to the linker
kernel/src/boot.rs   vector table, reset handler
kernel/src/fault.rs  exception entry and fault reporting
kernel/src/debug.rs  semihosting: early output and the exit status
kernel/src/console.rs  kernel output, queued and sent from the UART interrupt
kernel/src/mmio.rs   volatile access and bit-band aliases
kernel/src/sysctl.rs clock gating and the PLL
kernel/src/gpio.rs   typestate GPIO pins
kernel/src/uart.rs   PL011 UART driver
kernel/src/nvic.rs   device interrupt enables
kernel/src/ring.rs   fixed-size byte queue
kernel/src/shell.rs  the command shell the kernel ends up in
kernel/src/time.rs   SysTick, monotonic clock, delay
kernel/src/sync.rs   critical sections, Mutex, Handoff
kernel/src/sched.rs  tasks, stacks, the PendSV context switch
kernel/src/mpu.rs    stack guards
kernel/src/peripherals.rs  the one owner of every peripheral
kernel/src/selftest.rs boot checks that CI greps
kernel/src/misuse.rs code that must not compile, behind --features misuse-*
kernel/src/demo.rs   deliberate faults, behind --features fault-demo / overflow-demo
ci/shell.py          types ci/session.txt into the shell, one line per prompt
```

## Roadmap

Tracked as issues, one per stage. Each lands as its own PR.
