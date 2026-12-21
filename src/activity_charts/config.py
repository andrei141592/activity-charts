import os
import re
import tomllib
from functools import lru_cache
from pathlib import Path

windows = (0, 2, 5, 15, 30, 60)
config_path = (
    Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
    / "activity-charts/activity.toml"
)
config_path = Path(os.environ.get("ACTIVITY_CONFIG", config_path)).expanduser()

PROVIDERS = {"codex": "Codex", "claude": "Claude", "antigravity": "Antigravity"}


def subscription_settings(settings):
    legacy = settings.get("codex_weekly", False)
    options = settings.get("subscriptions", {})
    if not isinstance(options, dict) or not isinstance(legacy, bool):
        raise ValueError("expected a subscriptions table or a codex_weekly boolean")
    enabled = options.get("enabled", ["codex"] if legacy else [])
    if not isinstance(enabled, list) or any(
        not isinstance(k, str) or k not in PROVIDERS for k in enabled
    ):
        raise ValueError("subscriptions.enabled must list codex, claude or antigravity")
    if len(set(enabled)) != len(enabled):
        raise ValueError("list each subscription only once")
    ag = options.get("antigravity", {})
    if not isinstance(ag, dict) or not isinstance(ag.get("group", ""), str):
        raise ValueError("subscriptions.antigravity.group must be a string")

    def integer(table, key, default, low, high):
        value = table.get(key, default)
        if type(value) is not int or not low <= value <= high:
            raise ValueError(f"{key} must be an integer between {low} and {high}")
        return value

    return (
        enabled,
        integer(options, "refresh_seconds", 15, 5, 3600),
        integer(options, "bar_width", 20, 4, 40),
        ag.get("group", "Gemini Models"),
        integer(ag, "refresh_seconds", 300, 60, 86400),
    )


def layout(settings):
    names = ["cpu", "gpu", "memory", "disk", "network", "power"]
    sensors = ["cpu", "gpu", "disk", "network"]
    order = settings.get("order", ["cpu", "gpu", "power", "memory", "disk", "network"])
    if isinstance(order, list) and "power" not in order:
        order = order + ["power"]
    extra = settings.get("extra_rows", ["power", "disk", "network", "cpu", "gpu", "memory"])
    temps = settings.get("temperatures", sensors)
    unit = settings.get("memory_unit", "GB")
    if unit not in ("GB", "GiB"):
        raise ValueError("memory_unit must be GB or GiB")
    limits = settings.get("scales", {})
    if not isinstance(limits, dict):
        raise ValueError("scales must be a table")
    scales = tuple(
        limits.get(k, v)
        for k, v in (("power_watts", 150), ("disk_mb_s", 7000), ("network_mb_s", 1250))
    )
    if any(type(n) is not int or not 1 <= n <= 99999 for n in scales):
        raise ValueError("chart limits must be integers from 1 to 99999")
    minutes = settings.get("default_minutes", "live")
    if minutes == "live":
        minutes = 0
    if (
        not isinstance(order, list)
        or len(order) != len(names)
        or not all(n in order for n in names)
    ):
        raise ValueError("order must include each panel exactly once")
    if not isinstance(extra, list) or not extra or any(n not in names for n in extra):
        raise ValueError("extra_rows must list one or more valid panels")
    if not isinstance(temps, list) or any(n not in sensors for n in temps):
        raise ValueError("temperatures accepts cpu, gpu, disk and network")
    if type(minutes) is not int or minutes not in windows:
        raise ValueError(f"default_minutes must be live or one of {windows[1:]}")
    return (
        [names.index(n) for n in order],
        [names.index(n) for n in extra],
        {names.index(n) for n in temps},
        windows.index(minutes),
        unit,
        subscription_settings(settings),
        scales,
    )


@lru_cache(maxsize=1)
def load(path=None):
    """Read and validate a configuration without starting the UI or polling sensors."""
    path = path or config_path
    try:
        raw = tomllib.loads(path.read_text())
    except FileNotFoundError:
        if "ACTIVITY_CONFIG" in os.environ or path.is_symlink():
            raise
        raw = {}
    allowed = {
        "order",
        "extra_rows",
        "temperatures",
        "default_minutes",
        "memory_unit",
        "codex_weekly",
        "hardware",
        "subscriptions",
        "scales",
    }

    def keys(table, known):
        if not isinstance(table, dict):
            raise ValueError("expected a TOML table")
        extra = set(table) - known
        if extra:
            raise ValueError("unknown options: " + ", ".join(sorted(extra)))

    keys(raw, allowed)
    keys(raw.get("scales", {}), {"power_watts", "disk_mb_s", "network_mb_s"})
    sub = raw.get("subscriptions", {})
    keys(sub, {"enabled", "refresh_seconds", "bar_width", "antigravity"})
    keys(sub.get("antigravity", {}), {"group", "refresh_seconds"})
    hardware = {"gpu": "auto", "disk": "auto", "network": "auto", "battery": "auto"}
    keys(raw.get("hardware", {}), set(hardware))
    hardware.update(raw.get("hardware", {}))
    for k, v in hardware.items():
        if not isinstance(v, str) or not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._-]*", v):
            raise ValueError("invalid device name for " + k)
    panel_order, extra_rows, temperatures, initial_zoom, memory_unit, subscriptions, scales = (
        layout(raw)
    )
    power_limit, disk_limit, network_limit = scales
    enabled, refresh_seconds, bar_width, ag_group, ag_seconds = subscriptions
    names = ["cpu", "gpu", "memory", "disk", "network", "power"]
    return dict(
        order=[names[i] for i in panel_order],
        extra_rows=[names[i] for i in extra_rows],
        temperatures=[names[i] for i in sorted(temperatures)],
        default_minutes=windows[initial_zoom] or "live",
        memory_unit=memory_unit,
        hardware=hardware,
        scales=dict(power_watts=power_limit, disk_mb_s=disk_limit, network_mb_s=network_limit),
        subscriptions=dict(
            enabled=enabled,
            refresh_seconds=refresh_seconds,
            bar_width=bar_width,
            antigravity=dict(group=ag_group, refresh_seconds=ag_seconds),
        ),
    )
