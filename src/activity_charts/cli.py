"""Headless commands do not initialize the terminal or poll subscriptions."""

import json
import sys
import time

from . import __version__, config

NAMES = ["cpu", "gpu", "memory", "disk", "network", "power"]
UNITS = ["percent", "percent", "bytes", "MB/s", "MB/s", "W"]


def parser():
    import argparse

    class Parser(argparse.ArgumentParser):
        def error(self, message):
            if "--json" in sys.argv[1:]:
                self.exit(2, json.dumps(dict(schema_version=1, error=message, code=2)) + "\n")
            super().error(message)

    p = Parser(
        prog="activity-charts",
        description="Linux resource monitor. Run without arguments for the dashboard.",
    )
    p.add_argument("--version", action="version", version="%(prog)s " + __version__)
    p.add_argument("--claude-status", action="store_true", help="read Claude status JSON on stdin")
    sub = p.add_subparsers(dest="command")
    for cmd, desc in [
        ("status", "Sample live system metrics"),
        ("top", "Rank processes by metric"),
        ("doctor", "Check available capabilities"),
        ("sensors", "Discover devices and sensors"),
        ("config", "Validate or show effective settings"),
    ]:
        c = sub.add_parser(cmd, help=desc)
        c.add_argument("--json", action="store_true")
        if cmd == "config":
            c.add_argument("action", choices=["validate", "show"])
        if cmd == "top":
            c.add_argument("metric", choices=NAMES)
            c.add_argument("--limit", type=int, default=10)
        if cmd in ("top", "status"):
            c.add_argument("--interval", type=float, default=1, help="seconds, 0.1 to 60")
    return p


def inspect(hw):
    from .sensors import package_watts

    return dict(
        available=hw.available,
        selected=dict(
            gpu=hw.card.name if hw.card else None,
            disk=hw.disk.name if hw.disk else None,
            network=[p.name for p in hw.net],
            battery=hw.battery.name if hw.battery else None,
        ),
        vendor=hw.vendor,
        model=hw.gpu_name or None,
        temperatures={
            k: str(path)
            if path
            else ("nvml" if hw.nv else "nvidia-smi" if hw.smi else None)
            if k == "gpu"
            else None
            for k, path in [
                ("cpu", hw.cpu_temp),
                ("wifi", hw.wifi_temp),
                ("disk", hw.disk_temp),
                ("gpu", hw.gpu_temp),
            ]
        },
        gpu_backend="nvml" if hw.nv else "nvidia-smi" if hw.smi else "sysfs" if hw.card else None,
        package_reader=package_watts(hw.power_file) is not None,
    )


def diagnostics(hw, choices):
    import shutil

    data = inspect(hw)
    warnings = []
    for name, value in data["selected"].items():
        if not value and choices[name] != "off" and (name != "battery" or choices[name] != "auto"):
            warnings.append(name + " unavailable. Check [hardware] and activity-charts sensors.")
    if not data["package_reader"]:
        warnings.append("CPU watts unavailable. Check the optional activity-power service.")
    if not shutil.which("ss"):
        warnings.append("TCP rankings require ss (iproute2).")
    if hw.card and hw.gpu()[0] is None:
        warnings.append("Driver does not report GPU utilization.")
    if hw.vendor == "NVIDIA" and not hw.smi:
        warnings.append("GPU rankings require nvidia-smi pmon.")
    return dict(
        config=str(config.config_path), warnings=warnings, devices=data, version=__version__
    )


def status(values):
    (
        cpu,
        gpu,
        mem,
        read,
        down,
        ct,
        gt,
        dt,
        wt,
        write,
        up,
        busy,
        total,
        package,
        board,
        other,
        battery,
    ) = values
    source = (
        "battery"
        if battery is not None
        else "cpu_gpu_sum"
        if package is not None and board is not None
        else "partial"
        if total is not None
        else "unavailable"
    )
    return dict(
        cpu=dict(usage_percent=cpu, temperature_c=ct, power_watts=package),
        gpu=dict(usage_percent=gpu, temperature_c=gt, power_watts=board),
        memory=dict(usage_percent=mem),
        disk=dict(read_mb_s=read, write_mb_s=write, busy_percent=busy, temperature_c=dt),
        network=dict(download_mb_s=down, upload_mb_s=up, wifi_temperature_c=wt),
        power=dict(total_watts=total, source=source, other_watts=other),
    )


def execute(args):
    cfg = config.load()
    if args.claude_status:
        from .subscriptions import claude_cache, claude_status, data_errors

        try:
            claude_status(sys.stdin, claude_cache)
        except data_errors as e:
            raise ValueError("invalid Claude status or cache") from e
        return
    if args.command == "config":
        return (
            cfg
            if args.action == "show"
            else dict(
                valid=True, path=str(config.config_path), defaults=not config.config_path.exists()
            )
        )
    if not args.command and not (sys.stdin.isatty() and sys.stdout.isatty()):
        raise ValueError("Interactive terminal required. Try activity-charts status --json.")
    from .sensors import Hardware

    choices = cfg["hardware"].copy()
    if args.command == "top" and args.metric not in ("power", "gpu"):
        choices["gpu"] = "off"
    hw = Hardware(choices)
    if not args.command:
        from .runtime import run

        return run(hw)
    if args.command == "sensors":
        return inspect(hw)
    if args.command == "doctor":
        return diagnostics(hw, choices)
    if not 0.1 <= args.interval <= 60:
        raise ValueError("interval must be 0.1 to 60")
    if args.command == "top":
        from .processes import ProcessSampler, ranked

        if args.limit < 1:
            raise ValueError("limit must be positive")
        i = NAMES.index(args.metric)
        sampler = ProcessSampler(i, hw.index)
    if hw.vendor == "Intel":
        hw.gpu()
    old = hw.counters()
    time.sleep(args.interval)
    new = hw.counters()
    values = (
        hw.sample(old, new, hw.gpu())
        if args.command == "status" or args.metric == "power"
        else [None] * 17
    )
    if args.command == "status":
        return status(values)
    result = ranked(sampler.measure(new[1] - old[1], values)[1][i])
    return dict(
        metric=args.metric,
        unit=UNITS[i],
        estimated=i == 5,
        available=result is not None,
        processes=[dict(pid=k[0], name=k[2], value=v) for k, v in (result or [])[: args.limit]],
    )


def main():
    # The dashboard never needs the subcommand parser or its help text.
    if len(sys.argv) == 1:
        from types import SimpleNamespace

        args = SimpleNamespace(command=None, claude_status=False)
    else:
        args = parser().parse_args()
    structured = getattr(args, "json", False)
    try:
        data = execute(args)
        if data is not None:
            if structured:
                print(
                    json.dumps(
                        dict(schema_version=1, command=args.command, data=data), allow_nan=False
                    )
                )
            else:
                print(json.dumps(data, indent=2, ensure_ascii=False))
        return 0
    except KeyboardInterrupt:
        return 130
    except (ValueError, OSError) as exc:
        code = 2 if isinstance(exc, ValueError) else 1
        print(
            json.dumps(dict(schema_version=1, error=str(exc), code=code))
            if structured
            else str(exc),
            file=sys.stderr,
        )
        return code
