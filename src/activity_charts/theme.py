"""Omarchy updates the current theme via symlinks. Cache by target and mtime."""

import os
import re
import tomllib
from functools import lru_cache
from pathlib import Path

palette_path = (
    Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state"))
    / "omarchy/current/theme/colors.toml"
)
keys = dict(
    main_bg="background",
    title="foreground",
    div_line="muted",
    bright_foreground="bright_foreground",
    cpu_box="magenta",
    proc_box="blue",
    mem_box="green",
    net_box="red",
    temp_mid="yellow",
    cpu_start="cyan",
    cpu_mid="blue",
    free_start="magenta",
    download_mid="red",
    used_start="green",
    upload_start="green",
    hi_fg="accent",
)


@lru_cache(maxsize=2)
def palette(path, inode, mtime):
    data = tomllib.loads(path.read_text())
    return {
        k: data[v][1:]
        for k, v in keys.items()
        if isinstance(data.get(v), str) and re.fullmatch("#[a-fA-F0-9]{6}", data[v])
    }


def theme():
    try:
        stat = palette_path.stat()
        return palette(palette_path, stat.st_ino, stat.st_mtime_ns)
    except (ValueError, OSError):
        return {}
