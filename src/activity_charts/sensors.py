"""Linux counters. Discover once, read only selected devices on the hot path."""

import atexit
import re
import subprocess
import time
from functools import cached_property
from pathlib import Path


def read(path):
    try:
        return Path(path).read_text().strip() if path else ""
    except (OSError, UnicodeError):
        return ""


def number(path, scale=1):
    raw = read(path)
    return int(raw) / scale if raw.isdigit() else None


def select(paths, choice):
    if choice == "off":
        return None
    return next((p for p in paths if choice in ("auto", p.name)), None)


def temperature(path):
    value = number(path, 1000)
    return value if value is not None and value < 150 else None


def temp_file(device):
    inputs = sorted(device.glob("temp*_input"))
    for p in inputs:
        if read(p.with_name(p.name.replace("_input", "_label"))).startswith(
            ("Package id", "Tctl", "Composite", "edge")
        ):
            return p
    return next(iter(inputs), None)


def package_watts(path):
    try:
        stamp, package, *_ = read(path).split()
        value = float(package)
        if 0 <= time.monotonic() - float(stamp) < 3 and 0 <= value < 10000:
            return value
    except ValueError:
        pass


class Nvidia:
    """Hold a single libnvidia-ml handle. No Python bindings required."""

    def __init__(self, address):
        import ctypes as c

        self.c = c
        lib = self.lib = c.CDLL("libnvidia-ml.so.1")
        if lib.nvmlInit_v2():
            raise OSError("NVML init failed")
        atexit.register(lib.nvmlShutdown)
        self.handle = c.c_void_p()
        if lib.nvmlDeviceGetHandleByPciBusId_v2(address.encode(), c.byref(self.handle)):
            raise OSError("NVML device unavailable")
        name = c.create_string_buffer(128)
        lib.nvmlDeviceGetName(self.handle, name, len(name))
        self.name = (
            name.value.decode(errors="replace")
            .removeprefix("NVIDIA GeForce ")
            .removesuffix(" Laptop GPU")
        )
        self.index = self.get("nvmlDeviceGetIndex")

    def get(self, key, *args):
        value = self.c.c_uint()
        fn = getattr(self.lib, key, None)
        if fn and fn(self.handle, *args, self.c.byref(value)) == 0:
            return value.value

    def sample(self):
        util = (self.c.c_uint * 2)()
        load = None
        if not self.lib.nvmlDeviceGetUtilizationRates(self.handle, self.c.byref(util)):
            load = util[0]
        mw = self.get("nvmlDeviceGetPowerUsage")
        return load, self.get("nvmlDeviceGetTemperature", 0), None if mw is None else mw / 1000


class Hardware:
    def __init__(self, choices, root=Path("/sys"), power_file=Path("/run/activity-power/sample")):
        self.power_file = power_file
        disks = sorted(
            (p for p in (root / "block").glob("*") if (p / "device").exists()),
            key=lambda p: (read(p / "removable") == "1", not p.name.startswith("nvme"), p.name),
        )
        self.disk = select(disks, choices["disk"])
        devices = sorted((root / "class/net").glob("*"))
        self.net = (
            [d for d in devices if (d / "device").exists()]
            if choices["network"] == "auto"
            else [d for d in devices if d.name == choices["network"] and d.name != "off"]
        )
        self.links = [(p / "statistics/rx_bytes", p / "statistics/tx_bytes") for p in self.net]
        self.battery = select(
            sorted(
                p
                for p in (root / "class/power_supply").glob("*")
                if read(p / "type") == "Battery" and read(p / "scope") != "Device"
            ),
            choices["battery"],
        )
        hw = [(read(d / "name"), d) for d in sorted((root / "class/hwmon").glob("hwmon*"))]

        def sensor(prefix):
            return next(
                (
                    t
                    for prefix_name in prefix
                    for n, d in hw
                    if n.startswith(prefix_name) and (t := temp_file(d))
                ),
                None,
            )

        self.cpu_temp = sensor(("coretemp", "k10temp", "zenpower", "cpu_thermal", "acpitz"))
        self.wifi_temp = sensor(("iwlwifi", "ath", "mt76"))
        self.disk_temp = None
        if self.disk:
            target = (self.disk / "device").resolve()
            self.disk_temp = next(
                (temp_file(d) for n, d in hw if target in d.resolve().parents), None
            )
            if not self.disk_temp and self.disk.name.startswith("nvme"):
                controller = re.match("nvme[0-9]+", self.disk.name)
                if controller:
                    self.disk_temp = next(
                        (
                            temp_file(d)
                            for n, d in hw
                            if n == "nvme" and controller[0] in d.resolve().parts
                        ),
                        None,
                    )
        vendors = {"0x10de": "NVIDIA", "0x1002": "AMD", "0x8086": "Intel"}
        cards = {
            p: vendors.get(read(p / "device/vendor"), "Other")
            for p in sorted((root / "class/drm").glob("card[0-9]*"))
            if p.name[4:].isdigit()
        }
        self.automatic = choices["gpu"] == "auto"
        if self.automatic:
            cards_active = {
                p: v
                for p, v in cards.items()
                if read(p / "device/power/runtime_status") != "suspended"
            }
        else:
            cards_active = cards
        self.card = select(
            sorted(cards_active, key=lambda p: ["NVIDIA", "AMD", "Intel", "Other"].index(cards[p])),
            choices["gpu"],
        )
        self.vendor = cards.get(self.card)
        self.available = dict(
            gpu=[p.name for p in cards],
            disk=[p.name for p in disks],
            network=[p.name for p in devices],
            battery=[
                p.name
                for p in (root / "class/power_supply").glob("*")
                if read(p / "type") == "Battery"
            ],
        )
        self.gpu_name = self.vendor or ""
        self.nv = None
        self.index = None
        self.monitor = None
        self.gpu_temp = None
        self.address = None
        if self.card:
            self.monitor = next((self.card / "device/hwmon").glob("hwmon*"), None)
            if self.monitor:
                self.gpu_temp = temp_file(self.monitor)
            self.address = next(
                (
                    s.split("=", 1)[1]
                    for s in read(self.card / "device/uevent").splitlines()
                    if s.startswith("PCI_SLOT_NAME=")
                ),
                None,
            )
            if self.vendor == "NVIDIA" and self.address:
                try:
                    self.nv = Nvidia(self.address)
                    self.index = self.nv.index
                    self.gpu_name = self.nv.name or self.vendor
                except (OSError, AttributeError):
                    pass
        self.last_busy = None

    @cached_property
    def smi(self):
        if self.vendor == "NVIDIA":
            import shutil

            return shutil.which("nvidia-smi")

    def gpu(self):
        if not self.card:
            return None, None, None
        if self.nv:
            try:
                return self.nv.sample()
            except (OSError, AttributeError):
                return None, None, None
        if self.smi and self.address:
            try:
                raw = subprocess.check_output(
                    [
                        self.smi,
                        "-i",
                        self.address,
                        "--query-gpu=utilization.gpu,temperature.gpu,power.draw",
                        "--format=csv,noheader,nounits",
                    ],
                    stderr=subprocess.DEVNULL,
                    timeout=0.6,
                    text=True,
                )
                values = raw.strip().split(",")
                if len(values) == 3:
                    return tuple(
                        float(x) if re.fullmatch(r"\d+(?:\.\d+)?", x.strip()) else None
                        for x in values
                    )
            except (OSError, subprocess.SubprocessError):
                pass
        load = number(self.card / "device/gpu_busy_percent")
        if load is None and self.vendor == "Intel":
            # Some kernels expose cumulative busy nanoseconds per engine.
            busy = number(self.card / "engine/rcs0/busy")
            if busy is not None:
                now = time.monotonic_ns()
                if self.last_busy and busy >= self.last_busy[1]:
                    load = min(
                        100, (busy - self.last_busy[1]) * 100 / max(1, now - self.last_busy[0])
                    )
                self.last_busy = (now, busy)
        watts = None
        if self.monitor:
            for name in ("power1_average", "power1_input"):
                watts = number(self.monitor / name, 1e6)
                if watts is not None:
                    break
        return load, temperature(self.gpu_temp), watts

    def power(self, gpu_w):
        cpu = package_watts(self.power_file)
        battery = self.battery
        platform = None
        if battery and read(battery / "status") == "Discharging":
            platform = number(battery / "power_now", 1e6)
            if not platform:
                platform = (number(battery / "current_now", 1e6) or 0) * (
                    number(battery / "voltage_now", 1e6) or 0
                ) or None
        measured = [v for v in (cpu, gpu_w) if v is not None]
        total = platform if platform is not None else sum(measured) if measured else None
        other = None
        if platform is not None and len(measured) == 2 and platform >= sum(measured):
            other = platform - sum(measured)
        return [total, cpu, gpu_w, other, platform]

    def counters(self):
        cpu = list(map(int, read("/proc/stat").splitlines()[0].split()[1:9]))
        stat = read(self.disk / "stat").split() if self.disk else []

        def network(index):
            values = [read(pair[index]) for pair in self.links]
            return sum(map(int, values)) if values and all(values) else None

        disk = [int(stat[k]) for k in (9, 2, 6)] if len(stat) > 9 else [None] * 3
        return (time.monotonic(), sum(cpu), sum(cpu[3:5]), *disk, network(0), network(1))

    def sample(self, old, new, gpu):
        dt = max(0.001, new[0] - old[0])

        def delta(k):
            if None not in (new[k], old[k]) and new[k] >= old[k]:
                return (new[k] - old[k]) / dt

        cpu = 100 * (1 - (new[2] - old[2]) / max(1, new[1] - old[1]))
        busy = min(100, delta(3) / 10) if delta(3) is not None else None
        # Linux block statistics count sectors in units of 512 bytes.
        rates = [
            delta(k) * (512 if k < 6 else 1) / 1e6 if delta(k) is not None else None
            for k in range(4, 8)
        ]
        mem = {s.split(":")[0]: int(s.split()[1]) for s in read("/proc/meminfo").splitlines()}
        load, temp, gpu_w = gpu
        return [
            cpu,
            load,
            100 * (1 - mem["MemAvailable"] / mem["MemTotal"]),
            rates[0],
            rates[2],
            temperature(self.cpu_temp),
            temp,
            temperature(self.disk_temp),
            temperature(self.wifi_temp),
            rates[1],
            rates[3],
            busy,
            *self.power(gpu_w),
        ]
