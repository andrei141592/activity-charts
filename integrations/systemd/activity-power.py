"""Publish aggregate package watts. No raw energy counters or user input."""

import time
from pathlib import Path


def energy(path):
    try:
        return int(path.read_text())
    except (ValueError, OSError):
        return None


def packages(root):
    # Avoid counting the same package again via intel-rapl-mmio or subdomains.
    for path in root.glob("*:*"):
        if path.name.count(":") != 1 or path.name.split(":")[0] not in ("intel-rapl", "amd-rapl"):
            continue
        try:
            if (path / "name").read_text().strip().startswith("package"):
                yield path
        except OSError:
            continue


def watts(before, after, limit, seconds):
    if before is None or after is None or seconds <= 0:
        return None
    diff = after - before
    if diff < 0:
        diff += limit or 0
    value = diff / 1e6 / seconds
    return value if 0 <= value < 5000 else None


def main():
    dest = Path("/run/activity-power/sample")
    tmp = dest.with_suffix(".tmp")
    sources = list(packages(Path("/sys/class/powercap")))
    if not sources:
        raise SystemExit("No supported package energy counters")
    limits = [energy(d / "max_energy_range_uj") for d in sources]

    def sample():
        return time.monotonic(), [energy(d / "energy_uj") for d in sources]

    start, old = sample()
    while True:
        time.sleep(1)
        now, new = sample()
        readings = [watts(a, b, limit, now - start) for a, b, limit in zip(old, new, limits)]
        value = "-" if None in readings else f"{sum(readings):.3f}"
        tmp.write_text(f"{now} {value} -\n")
        tmp.replace(dest)
        start, old = now, new


if __name__ == "__main__":
    main()
