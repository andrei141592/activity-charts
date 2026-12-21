import os
import re
import subprocess
import time

METRICS = ("CPU", "GPU SM", "Memory RSS", "Disk I/O", "TCP traffic", "Power est.")


def process_counters(previous, disk_io=True):
    result = {}
    for pid in os.listdir("/proc"):
        if not pid.isdecimal():
            continue
        root = "/proc/" + pid + "/"
        try:
            with open(root + "stat", "rb") as f:
                name, stat = f.read().rsplit(b")", 1)
            fields = stat.split()
            rss = int(fields[21])
            if not rss:
                continue
            ticks = int(fields[11]) + int(fields[12])
            name = re.sub(rb"[^ -~]", b"?", name.split(b"(", 1)[1]).decode("ascii")
            key = (int(pid), fields[19], name)
            old = previous.get(key[0])
            if old and key == old[0]:
                key = old[0]
        except (OSError, ValueError, IndexError):
            continue
        if not disk_io:
            result[key[0]] = key, ticks, rss, None
            continue
        try:
            with open(root + "io", "rb") as f:
                io = dict(line.split() for line in f)
            disk = int(io[b"read_bytes:"]), int(io[b"write_bytes:"])
        except (OSError, KeyError, ValueError):
            disk = None
        result[key[0]] = key, ticks, rss, disk
    return result


def tcp_counters():
    # Keep only socket IDs and byte counts. Exclude local loopback traffic.
    output = subprocess.check_output(
        ["ss", "-tinpHeO", "state", "established"], stderr=subprocess.DEVNULL, timeout=0.3
    )
    result = {}
    for line in output.splitlines():
        parts = line.split(None, 4)
        if len(parts) < 5 or parts[2].startswith((b"127.", b"[::1]", b"[::ffff:127.")):
            continue
        pid = re.search(rb"\bpid=(\d+)", parts[4])
        sock = re.search(rb"\bsk:([a-f0-9]+)", parts[4])
        if pid and sock:
            stats = dict(re.findall(rb"\b(bytes_received|bytes_sent):(\d+)", parts[4]))
            result[int(pid[1]), sock[1]] = tuple(
                int(stats.get(k, 0)) for k in (b"bytes_received", b"bytes_sent")
            )
    return result


def gpu_processes(index):
    data = subprocess.check_output(
        ["nvidia-smi", "pmon", "-i", str(index), "-s", "u", "-c", "1"],
        stderr=subprocess.DEVNULL,
        timeout=0.45,
    )
    loads = {}
    for row in data.splitlines():
        fields = row.split()
        if len(fields) > 3 and fields[1].isdigit() and fields[3].isdigit():
            loads[int(fields[1])] = int(fields[3])
    return loads


def attribute_power(metrics, package, gpu_w):
    # Activity-weighted shares, including idle draw, not process energy meters.
    power = {}
    for activity, watts in zip(metrics[:2], (package, gpu_w)):
        total = sum(activity.values()) if activity else 0
        if total and watts:
            for key, load in activity.items():
                power[key] = power.get(key, 0) + watts * load / total
    return power or None


class ProcessSampler:
    def __init__(self, metric, gpu_index=None):
        self.metric = metric
        self.gpu_index = gpu_index
        self.prev = {}
        self.sockets = None
        self.page = os.sysconf("SC_PAGE_SIZE")
        if metric not in (1, 2):
            self.measure(None, None)

    def measure(self, cpu_ticks, values):
        now = time.monotonic()
        current = process_counters(self.prev, self.metric == 3)
        try:
            sockets = tcp_counters() if self.metric == 4 else None
        except (OSError, subprocess.SubprocessError):
            sockets = None
        old, previous = self.prev, self.sockets
        dt = max(0.001, now - getattr(self, "stamp", now))
        self.prev, self.sockets, self.stamp = current, sockets, now
        if values is None:
            return
        metrics = [{} for _ in METRICS]
        for pid, (key, ticks, rss, disk) in current.items():
            metrics[2][key] = rss * self.page
            prior = old.get(pid)
            if not prior or key != prior[0]:
                continue
            if ticks > prior[1]:
                metrics[0][key] = 100 * (ticks - prior[1]) / max(1, cpu_ticks)
            if disk and prior[3]:
                amount = sum(max(0, new - start) for new, start in zip(disk, prior[3]))
                if amount:
                    metrics[3][key] = amount / dt / 1e6
        if sockets is None or previous is None:
            metrics[4] = None
        else:
            for sock, counts in sockets.items():
                pid = sock[0]
                if pid not in current or sock not in previous:
                    continue
                key = current[pid][0]
                amount = sum(max(0, new - start) for new, start in zip(counts, previous[sock]))
                if amount:
                    metrics[4][key] = metrics[4].get(key, 0) + amount / dt / 1e6
        try:
            loads = (
                gpu_processes(self.gpu_index)
                if self.metric in (1, 5) and self.gpu_index is not None
                else {}
            )
            metrics[1] = (
                {current[pid][0]: v for pid, v in loads.items() if pid in current and v}
                if loads
                else None
            )
        except (OSError, subprocess.SubprocessError):
            metrics[1] = None
        metrics[5] = attribute_power(metrics, values[13], values[14])
        return (time.time(), metrics)


def ranked(data):
    if data is None:
        return None
    return sorted(data.items(), key=lambda item: item[1], reverse=True)
