"""Measure the TUI and its children inside a private pseudo-terminal."""

import argparse
import fcntl
import json
import os
import pty
import resource
import select
import struct
import subprocess
import termios
import time

p = argparse.ArgumentParser()
p.add_argument("program")
p.add_argument("--seconds", type=int, default=20)
p.add_argument("--hover", action="store_true")
args = p.parse_args()
m, s = pty.openpty()
fcntl.ioctl(s, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 170, 0, 0))
proc = subprocess.Popen([args.program], stdin=s, stdout=s, stderr=s)
start = time.monotonic()
frames = size = peak = 0
private = pss = 0
while time.monotonic() - start < args.seconds:
    if proc.poll() is not None:
        raise SystemExit("dashboard exited early")
    if select.select([m], [], [], 0.2)[0]:
        chunk = os.read(m, 65536)
        frames += chunk.count(b"\033[?2026l")
        size += len(chunk)
        if args.hover and frames == 1:
            os.write(m, b"\033[<35;12;21M")
        with open(f"/proc/{proc.pid}/statm") as f:
            peak = max(peak, int(f.read().split()[1]) * os.sysconf("SC_PAGE_SIZE"))
with open(f"/proc/{proc.pid}/smaps_rollup") as f:
    stats = {
        row.split(":")[0]: int(row.split()[1]) for row in f if row.startswith(("Pss:", "Private_"))
    }
    private = sum(v for k, v in stats.items() if k.startswith("Private_"))
    pss = stats["Pss"]
os.write(m, b"q")
assert proc.wait(4) == 0
r = resource.getrusage(resource.RUSAGE_CHILDREN)
duration = time.monotonic() - start
print(
    json.dumps(
        dict(
            seconds=round(duration, 2),
            frames=frames,
            cpu_pct=round(100 * (r.ru_utime + r.ru_stime) / duration, 2),
            peak_mib=round(peak / 2**20, 2),
            private_mib=round(private / 1024, 2),
            pss_mib=round(pss / 1024, 2),
            bytes_written=size,
        )
    )
)
