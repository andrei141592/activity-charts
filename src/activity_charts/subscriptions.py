import json
import os
import subprocess
import threading
import time
from datetime import datetime
from functools import lru_cache
from pathlib import Path

from .config import PROVIDERS, load, subscription_settings

enabled, refresh_seconds, bar_width, ag_group, ag_seconds = subscription_settings(load())


@lru_cache(maxsize=32)
def weekly_snapshot(path, modified):
    # The modification time invalidates cached results when Codex appends a record.
    with path.open("rb") as stream:
        stream.seek(max(0, stream.seek(0, 2) - 262144))
        tail = stream.read(262144)
    # Search backwards in place. Only copy a candidate record for JSON parsing.
    start = len(tail) + 1
    while start:
        end = start - 1
        start = tail.rfind(b"\n", 0, end) + 1
        if (
            tail.find(b'"token_count"', start, end) < 0
            or tail.find(b'"rate_limits"', start, end) < 0
        ):
            continue
        line = tail[start:end]
        try:
            event = json.loads(line)
            payload = event["payload"]
            if event["type"] != "event_msg" or payload["type"] != "token_count":
                continue
            limits = payload["rate_limits"]
            if limits.get("limit_id") != "codex":
                continue
            for key in ("primary", "secondary"):
                window = limits.get(key) or {}
                if window.get("window_minutes") == 10080:
                    used = float(window["used_percent"])
                    if 0 <= used <= 100:
                        return str(event["timestamp"]), int(window["resets_at"]), used
        except (ValueError, TypeError, KeyError, AttributeError, UnicodeError, OverflowError):
            continue


def weekly_usage(root, now):
    recent = []
    for day in range(8):
        directory = root / time.strftime("%Y/%m/%d", time.localtime(now - day * 86400))
        for path in directory.glob("rollout-*.jsonl"):
            try:
                recent.append((path.stat().st_mtime_ns, path))
            except OSError:
                continue
    snapshots = []
    for modified, path in sorted(recent, reverse=True)[:8]:
        try:
            snapshot = weekly_snapshot(path, modified)
            if snapshot:
                snapshots.append(snapshot)
        except OSError:
            continue
    if snapshots:
        _, reset, used = max(snapshots)
        if reset > now:
            return used


def percentage(value):
    if type(value) not in (int, float) or not 0 <= value <= 100:
        raise ValueError("invalid percentage")
    return value


def claude_status(stream, path):
    import tempfile

    # Claude Code sends the full status payload on stdin. Persist only two numbers.
    window = json.load(stream).get("rate_limits", {}).get("seven_day")
    if not window:
        path.unlink(missing_ok=True)
        return
    used = percentage(window["used_percentage"])
    reset = int(window["resets_at"])
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile("w", dir=path.parent, delete=False) as tmp:
        json.dump({"used": used, "reset": reset}, tmp)
    os.replace(tmp.name, path)
    print(f"Claude weekly {used:g}% used")


def claude_usage(path, now):
    snapshot = json.loads(path.read_text())
    if snapshot["reset"] > now:
        return percentage(snapshot["used"])


def antigravity_usage(payload, group, now):
    for entry in payload["command"]["data"]["groups"]:
        if entry["name"] != group:
            continue
        for bucket in entry["buckets"]:
            if bucket["window"] != "weekly":
                continue
            reset = bucket.get("reset_time")
            if reset and datetime.fromisoformat(reset).timestamp() <= now:
                continue
            fraction = percentage(bucket["remaining_fraction"])
            return percentage(round(100 * (1 - fraction), 6))


claude_cache = (
    Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "activity-charts/claude.json"
)
sessions = Path(os.environ.get("CODEX_HOME", Path.home() / ".codex")) / "sessions"
data_errors = (
    OSError,
    ValueError,
    TypeError,
    KeyError,
    AttributeError,
    OverflowError,
    subprocess.SubprocessError,
)


class SubscriptionMonitor:
    def __init__(self):
        self.values = {}
        self.next_local = self.next_ag = 0
        self.worker = None
        self.ag_value = None

    def fetch_ag(self):
        try:
            raw = subprocess.check_output(
                ["agy", "usage", "--json"],
                stdin=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=10,
            )
            self.ag_value = antigravity_usage(json.loads(raw), ag_group, time.time())
        except data_errors:
            self.ag_value = None

    def poll(self, stamp):
        if stamp >= self.next_local:
            self.next_local = stamp + refresh_seconds
            for key, reader, source in [
                ("codex", weekly_usage, sessions),
                ("claude", claude_usage, claude_cache),
            ]:
                if key in enabled:
                    try:
                        self.values[key] = reader(source, time.time())
                    except data_errors:
                        self.values[key] = None
        if "antigravity" in enabled:
            if stamp >= self.next_ag and not (self.worker and self.worker.is_alive()):
                self.next_ag = stamp + ag_seconds
                self.worker = threading.Thread(target=self.fetch_ag, daemon=True)
                self.worker.start()
            self.values["antigravity"] = self.ag_value
        return [(key, self.values.get(key)) for key in enabled]


def usage_bar(space, usage, ink, color, dim):
    if not usage:
        return ink(" " * space)
    colors = {
        "codex": color("cpu_mid", "7aa2f7"),
        "claude": color("temp_mid", "e0af68"),
        "antigravity": color("used_start", "9ece6a"),
    }
    # Shorten all meters equally before dropping bars or labels.
    for style in ("weekly", "7d", "compact", "initials"):
        parts = []
        for key, value in usage:
            name = PROVIDERS[key]
            if style == "initials":
                name = name[0]
            elif style != "compact":
                name += " " + style
            pct = "—" if value is None else f"{value:.1f}".removesuffix(".0") + "%"
            parts.append(
                (
                    name,
                    pct + (" used" if style == "weekly" and value is not None else ""),
                    value,
                    colors[key],
                )
            )
        gap = 3 if style in ("weekly", "7d") else 1
        base = sum(len(name) + len(pct) + 1 for name, pct, _, _ in parts) + gap * (len(parts) - 1)
        size = min(bar_width, (space - base - 2) // len(parts) - 1)
        if size < 4:
            if style in ("weekly", "7d") or base + 2 > space:
                continue
            size = 0
        pad = space - base - (size + 1) * len(parts) if size else space - base
        items = []
        for name, pct, value, accent in parts:
            meter = ""
            if size:
                full, fraction = divmod(round(size * 8 * (value or 0) / 100), 8)
                fill = "█" * full + " ▏▎▍▌▋▊▉"[fraction].strip()
                track = "░" if value is not None else "·"
                meter = ink(fill, accent) + ink(track * (size - len(fill)) + " ", dim)
            items.append(ink(name + " ") + meter + ink(pct, accent, True))
        return ink(" " * (pad // 2)) + ink(" " * gap).join(items) + ink(" " * (pad - pad // 2))
    return ink(" " * space)
