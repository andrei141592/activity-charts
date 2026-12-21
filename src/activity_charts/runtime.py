"""One-second dashboard. Only request per-process counters during hover."""

import os
import select
import sys
import termios
import time
import tty
from collections import deque
from concurrent.futures import ThreadPoolExecutor

from . import dashboard as ui
from .config import windows
from .processes import ProcessSampler
from .subscriptions import SubscriptionMonitor


class Rankings:
    def __init__(self, hw):
        self.hw = hw
        self.sampler = None

    def lookup(self, metric, values):
        if not self.sampler or self.sampler.metric != metric:
            self.sampler = ProcessSampler(metric, self.hw.index)
            self.previous = self.hw.counters()[1]
            if metric not in (1, 2):
                time.sleep(0.2)
        ticks = self.hw.counters()[1]
        snapshot = self.sampler.measure(ticks - self.previous, values)
        self.previous = ticks
        return snapshot


def redraw(lines, previous):
    updates = [
        f"\033[{i}H" + row
        for i, row in enumerate(lines, 1)
        if previous is None or i > len(previous) or row != previous[i - 1]
    ]
    if updates:
        sys.stdout.write(
            "\033[?2026h"
            + ("\033[2J" if previous is None else "")
            + "".join(updates)
            + "\033[0m\033[?2026l"
        )
        sys.stdout.flush()


def run(hw):
    if hw.gpu_name:
        ui.panels[1] = ("GPU · " + hw.gpu_name[:25], "proc_box", 6)
    if not hw.disk or not hw.disk.name.startswith("nvme"):
        ui.panels[3] = ("Disk" + (" · " + hw.disk.name[:16] if hw.disk else ""), "cpu_box", 7)
    settings = termios.tcgetattr(0)
    try:
        tty.setcbreak(0)
        print("\033[?1049h\033[?25l\033[?7l" + ui.MOUSE_ON, end="", flush=True)
        with ThreadPoolExecutor(max_workers=2) as pool:
            display(hw, pool)
    finally:
        termios.tcsetattr(0, termios.TCSADRAIN, settings)
        print(ui.MOUSE_OFF + "\033[0m\033[?7h\033[?25h\033[?1049l", end="", flush=True)


def display(hw, pool):
    history = deque(maxlen=3601)
    zoom = ui.initial_zoom
    monitor = SubscriptionMonitor()
    pending = b""
    dirty = True
    mouse = owner = job = metric = snapshot = previous = size = None
    next_rank = 0
    gpu_job = None
    reset = True
    while True:
        if reset:
            history.clear()
            rankings = Rankings(hw)
            job = metric = snapshot = None
            old = hw.counters()
            deadline = old[0] + 0.2
            if gpu_job is None and hw.card:
                gpu_job = pool.submit(hw.gpu)
            reset = False
        if time.monotonic() >= deadline:
            new = hw.counters()
            gpu = (None, None, None)
            if gpu_job is not None and gpu_job.done():
                gpu = gpu_job.result()
                gpu_job = None
            history.append((new[0], hw.sample(old, new, gpu)))
            if len(history) == 1:
                memory_baseline = history[-1][1][2]
            old = new
            usage = monitor.poll(new[0])
            deadline = new[0] + 1
            dirty = True
        if size != os.get_terminal_size():
            size = os.get_terminal_size()
            previous = mouse = None
            dirty = True
        if history:
            if dirty:
                targets = {}
                base = ui.frame(
                    history,
                    *size,
                    windows[zoom] * 60,
                    usage,
                    targets=targets,
                    memory_baseline=memory_baseline,
                )
                dirty = False
            over = (
                targets.get(mouse[1]) if mouse and 0 <= mouse[0] < min(size.columns, 620) else None
            )
            if over != metric:
                metric = over
                snapshot = None
                next_rank = 0
                rankings = Rankings(hw)
            if job is not None and job.done():
                if owner is rankings:
                    snapshot = job.result()
                job = None
            if metric is not None and job is None and time.monotonic() >= next_rank:
                owner = rankings
                job = pool.submit(owner.lookup, metric, history[-1][1])
                next_rank = time.monotonic() + 1
            lines = base
            if metric is not None and snapshot:
                lines = base.copy()
                lines[-1] = ui.hover_row(snapshot, metric, size.columns)
            if lines is not previous:
                redraw(lines, previous)
                previous = lines
        # Start GPU polling just before the next tick. A slow driver cannot
        # hold up CPU, disk, networking or keyboard input.
        now = time.monotonic()
        if hw.card and gpu_job is None and now >= deadline - 0.15:
            gpu_job = pool.submit(hw.gpu)
        wake = deadline if gpu_job is not None or not hw.card else deadline - 0.15
        wait = max(0, min(0.05 if job is not None else 0.25, wake - time.monotonic()))
        if select.select([0], [], [], wait)[0]:
            incoming = os.read(0, 4096)
            if not incoming:
                return
            actions, pending = ui.events(pending + incoming)
            for key in actions:
                if key in (b"q", b"Q"):
                    return
                if key in (b"r", b"R"):
                    reset = True
                elif key in (b"+", b"=", b"-"):
                    zoom = ui.next_zoom(zoom, key, size.columns)
                    dirty = True
                elif key is None or isinstance(key, tuple):
                    mouse = key
        elif pending == b"\x1b" and wait >= 0.03:
            return
