//! A line-at-a-time command shell on the console.

use crate::{
    console, debug, kprint, kprintln,
    sched::{self, State},
    time,
};

static STACK: sched::Stack<512> = sched::Stack::new();

const PROMPT: &str = "mata> ";

pub fn spawn() {
    sched::spawn(run, 0, &STACK, 1);
}

extern "C" fn run(_: usize) -> ! {
    let mut line = Line::new();
    let mut after_cr = false;
    kprint!("{PROMPT}");
    loop {
        let byte = read_byte();
        // A terminal sends CR for Enter and a pipe sends LF, so both end a
        // line, and the LF of a CRLF pair is dropped so it doesn't end a second.
        let crlf = after_cr && byte == b'\n';
        after_cr = byte == b'\r';
        match byte {
            _ if crlf => {}
            b'\r' | b'\n' => {
                kprintln!();
                execute(line.as_str());
                line.clear();
                kprint!("{PROMPT}");
            }
            0x08 | 0x7F if line.pop() => kprint!("\x08 \x08"),
            b' '..=b'~' if line.push(byte) => kprint!("{}", byte as char),
            _ => {}
        }
    }
}

/// The scheduler cannot block a task on an interrupt yet, so this polls once a
/// tick. Sleeping between polls, rather than spinning, leaves the core to
/// lower priorities.
fn read_byte() -> u8 {
    loop {
        if let Some(byte) = console::read() {
            return byte;
        }
        sched::sleep_until(time::Instant::now().plus(1));
    }
}

fn execute(line: &str) {
    let line = line.trim();
    let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim_start();
    match command {
        "" => {}
        "help" => kprint!(
            "help         this list\n\
             echo <text>  print text\n\
             uptime       time since boot\n\
             tasks        every task slot\n\
             exit [code]  stop QEMU with this status\n"
        ),
        "echo" => kprintln!("{rest}"),
        "uptime" => kprintln!("up {} ms", time::uptime_ms()),
        "tasks" => tasks(),
        "exit" => match rest {
            "" => debug::exit(0),
            code => match code.parse() {
                Ok(code) => debug::exit(code),
                Err(_) => kprintln!("exit: not a number: {code}"),
            },
        },
        _ => kprintln!("unknown command: {command} (try help)"),
    }
}

fn tasks() {
    let now = time::Instant::now();
    kprintln!("slot prio state");
    for (slot, task) in sched::tasks().iter().enumerate() {
        let Some(task) = task else { continue };
        kprint!("{slot:<4} {:<4} ", task.priority);
        match task.state {
            _ if task.running => kprintln!("running"),
            State::Ready => kprintln!("ready"),
            State::Sleeping(until) => kprintln!("sleeping {} ms", until.since(now)),
            State::Exited => kprintln!("exited"),
        }
    }
}

/// Only printable ASCII goes in, so the contents are always valid UTF-8.
struct Line {
    bytes: [u8; 64],
    len: usize,
}

impl Line {
    const fn new() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }

    /// `false` once full; the rest of the line is ignored.
    fn push(&mut self, byte: u8) -> bool {
        let room = self.len < self.bytes.len();
        if room {
            self.bytes[self.len] = byte;
            self.len += 1;
        }
        room
    }

    fn pop(&mut self) -> bool {
        let any = self.len > 0;
        self.len = self.len.saturating_sub(1);
        any
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}
