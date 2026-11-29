#!/usr/bin/env python3
"""Boot the kernel, then type each line of a script into its shell.

usage: shell.py SCRIPT COMMAND...

QEMU drops bytes that reach the UART before the guest enables its receiver,
so input cannot simply be piped in at startup. This waits for each prompt
before typing the next line, as a person would. Lines may use Python escapes
(\\x7f for backspace). Exits with COMMAND's status, or 124 on a timeout.
"""

import os
import select
import subprocess
import sys
import time

PROMPT = b"mata> "
TIMEOUT = 60


def main():
    script, command = sys.argv[1], sys.argv[2:]
    with open(script) as f:
        lines = [line.rstrip("\n").encode().decode("unicode_escape") for line in f]

    proc = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    deadline = time.monotonic() + TIMEOUT
    seen = b""
    sent = 0

    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            proc.kill()
            print("\nshell.py: timed out", file=sys.stderr)
            return 124
        ready, _, _ = select.select([proc.stdout], [], [], remaining)
        if not ready:
            continue
        chunk = os.read(proc.stdout.fileno(), 4096)
        if not chunk:
            return proc.wait()
        sys.stdout.buffer.write(chunk)
        sys.stdout.buffer.flush()
        seen += chunk

        # CRLF, so every line also checks that the LF of the pair is dropped:
        # an extra empty line would print one prompt too many.
        if sent < len(lines) and seen.count(PROMPT) > sent:
            proc.stdin.write(lines[sent].encode("latin-1") + b"\r\n")
            proc.stdin.flush()
            sent += 1


if __name__ == "__main__":
    sys.exit(main())
