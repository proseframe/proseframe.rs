#!/usr/bin/env python3
"""Run one test binary under a time limit per test: test-limit.py BINARY [ARGS...].

Libtest prints "test NAME has been running for over 60 seconds" for a slow test.
From that line this helper times the test; if it has not finished when it
passes CHECKS_TEST_LIMIT seconds (default 600), the binary's whole process group
is killed and the test is named on stderr. CHECKS_BINARY_LIMIT seconds (default
2700) bounds the binary as a whole. The exit status is the binary's, or 124 on
a timeout. A limit of 0 turns that limit off.
"""

import os
import re
import signal
import subprocess
import sys
import threading
import time

WARN_SECONDS = 60
SLOW = re.compile(rb"^test (.+?) has been running for over \d+ seconds")
DONE = re.compile(rb"^test (.+?) \.\.\. ")


def limit(name, default):
    try:
        return float(os.environ.get(name, default))
    except ValueError:
        return float(default)


class Watch:
    def __init__(self):
        self.lock = threading.Lock()
        self.slow = {}

    def line(self, text):
        text = text.rstrip(b"\r\n")
        slow = SLOW.match(text)
        if slow:
            with self.lock:
                self.slow.setdefault(slow.group(1), time.monotonic() - WARN_SECONDS)
            return
        done = DONE.match(text)
        if done:
            with self.lock:
                self.slow.pop(done.group(1), None)

    def over(self, per_test):
        now = time.monotonic()
        with self.lock:
            for name, started in self.slow.items():
                if now - started >= per_test:
                    return name.decode("utf-8", "replace"), now - started
        return None


def pump(source, sink, watch):
    for text in iter(source.readline, b""):
        sink.write(text)
        sink.flush()
        watch.line(text)
    source.close()


def kill_group(child):
    pgid = child.pid
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(pgid, sig)
        except (ProcessLookupError, PermissionError):
            break
        try:
            child.wait(timeout=5)
            break
        except subprocess.TimeoutExpired:
            continue
    try:
        os.killpg(pgid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass
    child.wait()


def main():
    command = sys.argv[1:]
    if not command:
        print("usage: test-limit.py BINARY [ARGS...]", file=sys.stderr)
        return 2
    per_test = limit("CHECKS_TEST_LIMIT", 600)
    per_binary = limit("CHECKS_BINARY_LIMIT", 2700)
    watch = Watch()
    child = subprocess.Popen(
        command,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        start_new_session=True,
    )
    pgid = child.pid
    threads = [
        threading.Thread(target=pump, args=(child.stdout, sys.stdout.buffer, watch), daemon=True),
        threading.Thread(target=pump, args=(child.stderr, sys.stderr.buffer, watch), daemon=True),
    ]
    for thread in threads:
        thread.start()

    def forward(signum, frame):
        kill_group(child)
        sys.exit(128 + signum)

    signal.signal(signal.SIGTERM, forward)
    signal.signal(signal.SIGINT, forward)

    started = time.monotonic()
    binary = os.path.relpath(command[0])
    reason = None
    while child.poll() is None:
        try:
            child.wait(timeout=0.2)
        except subprocess.TimeoutExpired:
            pass
        if per_test > 0:
            hit = watch.over(per_test)
            if hit:
                reason = f"test {hit[0]} in {binary} ran over {per_test:g} s (running {hit[1]:.0f} s)"
        if reason is None and per_binary > 0 and time.monotonic() - started >= per_binary:
            with watch.lock:
                running = ", ".join(sorted(n.decode("utf-8", "replace") for n in watch.slow))
            reason = f"{binary} ran over {per_binary:g} s" + (f"; still running: {running}" if running else "")
        if reason:
            kill_group(child)
            break
    for thread in threads:
        thread.join(timeout=5)
    if reason:
        print(f"\nci/test-limit.py: TIMED OUT: {reason}; killed its process group {pgid}", file=sys.stderr)
        return 124
    code = child.returncode
    return 128 - code if code < 0 else code


if __name__ == "__main__":
    sys.exit(main())
