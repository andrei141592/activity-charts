import math
import re
import time
from functools import lru_cache
from pathlib import Path

from .config import layout, load, windows
from .history import aggregate
from .processes import METRICS, ranked
from .subscriptions import usage_bar
from .theme import theme

panel_order, extra_rows, temperatures, initial_zoom, memory_unit, _, scales = layout(load())
power_limit, disk_limit, network_limit = scales
memory_total = (
    int(Path("/proc/meminfo").read_text().splitlines()[0].split()[1])
    * 1024
    / (10**9 if memory_unit == "GB" else 2**30)
)


def power_panel(lines, chart, live, width, rows, ink, color, bg, dim):
    accent = color("free_start", "ad8ee6")
    colors = [
        color("cpu_mid", "7aa2f7"),
        color("cpu_start", "449dab"),
        color("used_start", "9ece6a"),
    ]
    total, cpu, gpu_w, other, platform = live[12:]
    source = (
        "Battery total"
        if platform is not None
        else "CPU+GPU total"
        if cpu is not None and gpu_w is not None
        else "Partial"
    )

    def watts(v):
        return "—" if v is None else f"{v:.1f}W"

    labels = [(f" Power · {source} {watts(total)} ", accent)]
    labels.extend(
        (f" {name} {watts(v)} ", c)
        for name, v, c in zip(("CPU", "GPU", "~Other"), (cpu, gpu_w, other), colors)
    )

    def header():
        return sum(len(s) for s, c in labels)

    if other is None or header() > width + 14:
        labels.pop()
    if header() > width + 14:
        short = "BAT" if platform is not None else "Sum" if source == "CPU+GPU total" else "Part"
        labels = [
            (f" Power {short} {watts(total)}", accent),
            (f" CPU {watts(cpu)}", colors[0]),
            (f" GPU {watts(gpu_w)}", colors[1]),
        ]
    if header() > width + 14:
        labels[0] = (labels[0][0].replace(" Power", ""), accent)
    lines.append(
        ink("╭─┤", accent)
        + "".join(ink(s, c, True) for s, c in labels)
        + ink("├" + "─" * (width + 15 - header()) + "╮", accent)
    )
    scale = power_limit
    columns = []
    for value, a, b, rest, system in zip(*chart[12:]):
        if value is None:
            columns.append([])
            continue
        # The measured total sets the bar height even when sensors disagree.
        size = max(1, round(min(value, scale) * rows * 8 / scale)) if value else 0
        parts = [a or 0, b or 0]
        parts.append(max(0, value - sum(parts)))
        denom = sum(parts) or 1
        first = round(size * parts[0] / denom)
        second = round(size * sum(parts[:2]) / denom)
        tail = colors[2] if rest is not None else accent
        columns.append(
            [colors[0]] * first + [colors[1]] * (second - first) + [tail] * (size - second)
        )
    for level in reversed(range(rows)):
        tick = level in (0, rows - 1)
        axis = f"{scale} W" if level == rows - 1 else "0 W" if level == 0 else ""
        row = ink("│", accent) + ink(axis.rjust(8), accent) + ink("┤" if tick else "│", dim)
        last = None
        for j, col in enumerate(columns):
            segment = col[level * 8 : level * 8 + 8]
            if not segment:
                ch, pair = (
                    ("·" if (width - j) % 10 == 0 or (tick and j % 2 == 0) else " "),
                    (dim, bg),
                )
            elif len(segment) == 8 and segment[0] != segment[-1]:
                ch, pair = " ▁▂▃▄▅▆▇"[segment.count(segment[0])], (segment[0], segment[-1])
            else:
                ch, pair = " ▁▂▃▄▅▆▇█"[len(segment)], (segment[-1], bg)
            if pair != last:
                row += style(*pair)
                last = pair
            row += ch
        lines.append(row + ink("│", dim) + ink("        ", dim) + ink("│", accent))


def rgb(code):
    return tuple(bytes.fromhex(code))


def trace_strip(values, memory, ink, accent, trace_color, dim, baseline=None):
    # A terminal cell has only two colors. Keep the line off the bar cells
    # so even fractional bars always have the same foreground and background.
    factor = memory_total / 100 if memory else 1
    samples = [v * factor if v is not None else None for v in values]
    valid = [v for v in samples if v is not None]
    low, high = (min(valid), max(valid)) if valid else (0, 0)
    # Keep the reference fixed even after the first sample scrolls away.
    if memory and baseline is None:
        baseline = next((v for v in values if v is not None), 0)
    dots = []
    for value in values:
        if value is None:
            dots.append(" ")
            continue
        if memory:
            delta = (value - baseline) * factor
            distance = abs(delta)
            step = (distance >= 0.1) + (distance >= 0.4) + (distance >= 1.5)
            # Stagger the two dots for half-row steps in one Braille cell.
            dots.append("⣀⡠⠤⠔⠒⠊⠉"[3 + (step if delta > 0 else -step)])
            continue
        level = (value - 20) / 80
        dots.append("⣀⠤⠒⠉"[max(0, min(3, round(3 * level)))])

    def label(value):
        if not valid:
            return "—"
        if memory:
            precision = max(0, min(2, 6 - len(memory_unit) - len(str(int(value)))))
            return f"{value:.{precision}f}{memory_unit}"
        return f"{value:.1f}°C"

    return (
        ink("│", accent)
        + ink(("↓" + label(low)).rjust(8), trace_color)
        + ink("│", dim)
        + ink("".join(dots), trace_color)
        + ink("│", dim)
        + ink(("↑" + label(high)).ljust(8), trace_color)
        + ink("│", accent)
    )


@lru_cache(maxsize=256)
def style(fg, bg, bold=False):
    colors = ";".join(map(str, fg)) + ";48;2;" + ";".join(map(str, bg))
    return f"\033[0;{1 if bold else 22};38;2;{colors}m"


def paint(text, fg, bg, bold=False):
    return style(fg, bg, bold) + text


def speed(rate):
    if rate is None:
        return "—"
    for factor, unit in [(1000, "GB/s"), (1, "MB/s"), (0.001, "kB/s"), (0.000001, "B/s")]:
        if rate >= factor or factor == 0.000001:
            return f"{rate / factor:.1f} {unit}"


panels = [
    ("CPU", "cpu_box", 5),
    ("GPU", "proc_box", 6),
    ("Memory", "mem_box", None),
    ("Disk · NVMe", "cpu_box", 7),
    ("Network", "net_box", 8),
]


def hover_footer(snapshot, metric, width):
    stamp, metrics = snapshot
    title = "LIVE  " + METRICS[metric] + "  " + time.strftime("%H:%M:%S", time.localtime(stamp))
    top = ranked(metrics[metric])
    if not top:
        status = "Unavailable" if top is None else "No current activity"
        if len(title) + 3 + len(status) > width:
            title = "LIVE  " + METRICS[metric]
        return (title + "   " + status).ljust(width)
    detail = title
    for rank, ((pid, _, name), value) in enumerate(top, 1):
        if metric in (0, 1):
            amount = f"{value:.2f}%"
        elif metric == 2:
            amount = f"{value / 1048576:.1f} MiB"
        elif metric == 5:
            amount = f"~{value:.2f} W"
        else:
            amount = speed(value)
        entry = f"  {rank}. {name} #{pid} {amount}"
        if len(detail) + len(entry) > width:
            if rank == 1:
                # A narrow terminal may need a shorter heading and name.
                detail = "LIVE " + METRICS[metric]
                suffix = f" #{pid} {amount}"
                room = width - len(detail) - len(suffix) - 2
                detail += "  " + name[:room] + suffix
            break
        detail += entry
    return detail.ljust(width)


def frame(
    history,
    w,
    h,
    seconds=900,
    usage=None,
    mouse=None,
    snapshot=None,
    targets=None,
    memory_baseline=None,
):
    if w < 44 or h < 16:
        return ["Resize to 44 × 16 or larger"[:w]]
    palette = theme()

    def color(key, default):
        return rgb(palette.get(key, default))

    bg = color("main_bg", "1a1b26")
    fg = color("title", "a9b1d6")
    dim = color("div_line", "414868")
    heat = color("temp_mid", "e0af68")
    width = min(w - 20, 600)
    live = history[-1][1]
    chart, _ = aggregate(history, width, seconds)
    lines = []
    heights = [1, 1, 1, 2, 2, 2]
    for j in range(max(0, h - 22)):
        heights[extra_rows[j % len(extra_rows)]] += 1

    def ink(s, col=fg, bold=False):
        return paint(s, col, bg, bold)

    hit_rows = {}
    for position, i in enumerate(panel_order):
        start_row = len(lines)
        if i == 5:
            power_panel(lines, chart, live, width, heights[i], ink, color, bg, dim)
            if position >= 22 - h:
                lines.append(ink("╰" + "─" * (width + 18) + "╯", color("free_start", "ad8ee6")))
            hit_rows.update(dict.fromkeys(range(start_row, len(lines)), i))
            continue
        name, key, sensor = panels[i]
        if i not in temperatures:
            sensor = None
        accent = color(key, "7aa2f7")
        load = color(
            ["cpu_mid", "cpu_start", "used_start", "free_start", "download_mid"][i], "7aa2f7"
        )
        if load == heat:
            load = color("hi_fg", "7aa2f7")
        rows = heights[i]
        dual = i >= 3
        data = chart[i]
        outgoing = chart[i + 6] if dual else ()
        other = color("upload_start", "9ece6a")
        memory = i == 2
        trace_color = color("bright_foreground", "f0f5ff") if memory else heat
        trace_values = data if memory else chart[sensor] if sensor else []
        scale = disk_limit if i == 3 else network_limit if i == 4 else 100
        # Fixed logarithmic transfer rates keep small transfers visible.
        denominator = math.log1p(scale * 1000) if dual else scale
        label = "—" if live[i] is None else f"{live[i]:.1f}%"
        temp = (
            ""
            if not sensor
            else ("Wi-Fi " if i == 4 else "")
            + ("—" if live[sensor] is None else f"{live[sensor]:.1f}°C")
        )
        if w < 82:
            name = name.split(" ·")[0]
        if i == 3 and w >= 82 and live[11] is not None:
            name += f"  {live[11]:.0f}% busy"
        left, second = " ▆ " + label + " ", ""
        right = " ⠶ " + temp + " " if sensor else ""
        if memory:
            used = memory_total * live[i] / 100
            right = (
                f" ⠶ {used:.2f} / {memory_total:.2f} {memory_unit} "
                if w >= 52
                else f" ⠶ {used:.2f} {memory_unit} "
            )
        if dual:
            a, b = ("Read", "Write") if i == 3 else ("Down", "Up")
            left, second = f" {a} {speed(live[i])} ", f" {b} {speed(live[i + 6])} "
            if w < 68:
                name = "SSD" if i == 3 else "Net"

                def short(v):
                    return speed(v).replace(" ", "").replace("/s", "").replace(".0B", "B")

                left = f" {a[0]} {short(live[i])} "
                second = f"{b[0]} {short(live[i + 6])} "
                right = " " + temp.replace("Wi-Fi ", "") + " " if sensor else ""
        title = "╭─┤ " + name + " "
        gap = width + 20 - len(title + left + second + right) - 3
        lines.append(
            ink("╭─┤", accent)
            + ink(title[3:], fg, True)
            + ink(left, load, True)
            + ink(second, other, True)
            + ink("├" + "─" * (gap - 1) + ("┤" if trace_values else "─"), accent)
            + ink(right, trace_color, True)
            + ink("─╮", accent)
        )
        footer = position >= 22 - h
        if trace_values and (rows > (2 if dual else 1) or footer):
            if rows > (2 if dual else 1):
                rows -= 1
            else:
                footer = False
            lines.append(
                trace_strip(trace_values, memory, ink, accent, trace_color, dim, memory_baseline)
            )
        for level in reversed(range(rows)):
            ratio = level / max(1, rows - 1)
            tick = level in (0, rows - 1) or (rows >= 5 and level * 2 == rows - 1)
            axis = f"{ratio * 100:.0f}%" if tick else ""
            split = rows // 2
            lower = dual and level < split
            if dual:
                axis = speed(scale).replace(".0 ", " ") if level in (0, rows - 1) else ""
            right_axis = "  log" if dual and level == rows - 1 else ""
            if rows == 1:
                axis = "%"
            if memory and tick:
                right_axis = (
                    f"{ratio * memory_total:.1f} {memory_unit}" if rows > 1 else memory_unit
                )
            row = (
                ink("│", accent)
                + ink(
                    axis.replace(" ", "").rjust(8) if len(axis) > 8 else axis.rjust(8),
                    other if lower else load,
                )
                + ink("┤" if tick else "│", dim)
            )
            depth = split - 1 - level if lower else level - split if dual else level
            height = split if lower else rows - split if dual else rows
            fill = other if lower else load
            cells = []
            for j in range(width):
                k = j - width + len(data)
                value = outgoing[k] if lower else data[k]
                magnitude = math.log1p(value * 1000) if dual and value is not None else value
                n = (
                    0
                    if magnitude is None
                    else min(8, max(0, math.ceil(magnitude * height * 8 / denominator) - depth * 8))
                )
                # CPU is present for every sample, even if an I/O counter is missing.
                # Draw a one-eighth cell baseline on both sides of the zero line.
                if dual and depth == 0 and chart[0][k] is not None:
                    n = max(1, n)
                if n:
                    cell = (" ▁▂▃▄▅▆▇█"[8 - n], bg, fill) if lower else (" ▁▂▃▄▅▆▇█"[n], fill, bg)
                else:
                    cell = ("·" if (width - j) % 10 == 0 or (tick and j % 2 == 0) else " ", dim, bg)
                if cells and cells[-1][1] == cell[1] and cells[-1][2] == cell[2]:
                    cells[-1][0] += cell[0]
                else:
                    cells.append(list(cell))
            row += "".join(paint(*cell) for cell in cells)
            lines.append(
                row
                + ink("├" if tick and memory else "│", dim)
                + ink(right_axis.ljust(8), trace_color)
                + ink("│", accent)
            )
        if footer:
            if dual:
                note = " Read ↑   Write ↓ " if i == 3 else " Download ↑   Upload ↓ "
                lines.append(
                    ink("╰──┤" + note + "├" + "─" * (width + 14 - len(note)) + "╯", accent)
                )
            else:
                lines.append(ink("╰" + "─" * (width + 18) + "╯", accent))
        hit_rows.update(dict.fromkeys(range(start_row, len(lines)), i))
    mode = f"{seconds // 60}m" if seconds else "live"
    controls = (
        f"now   − longer  + shorter   {mode}   r reset   q quit "
        if w >= 58
        else f"now   −/+  {mode}   r reset   q quit "
    )
    bar = usage_bar(width + 20 - len(controls), usage, ink, color, dim)
    lines.append(bar + ink(controls))
    if targets is not None:
        targets.update(hit_rows)
    if mouse and snapshot:
        x, y = mouse
        if y in hit_rows and 0 <= x < width + 20:
            lines[-1] = ink(hover_footer(snapshot, hit_rows[y], w), fg, True)
    return lines


def next_zoom(index, key, columns):
    # Sort the one-reading view by its actual span so +/- always move
    # in the requested direction, including on very wide displays.
    live_seconds = max(1, min(columns - 20, 600))
    order = sorted(range(len(windows)), key=lambda i: windows[i] * 60 or live_seconds)
    pos = order.index(index) + (1 if key == b"-" else -1)
    return order[max(0, min(len(order) - 1, pos))]


MOUSE_ON = "\033[?1003h\033[?1006h\033[?1004h"
MOUSE_OFF = "\033[?1004l\033[?1006l\033[?1003l"
CSI = re.compile(rb"\x1b\[([0-9;<?]*)([@-~])")


def events(buf):
    # A read may contain a partial escape sequence or many motion events.
    result = []
    while buf:
        if buf[0] != 27:
            result.append(buf[:1])
            buf = buf[1:]
            continue
        match = CSI.match(buf)
        if not match:
            if len(buf) < 64 and (len(buf) == 1 or buf.startswith(b"\x1b[")):
                break
            buf = buf[1:]
            continue
        params, kind = match.groups()
        buf = buf[match.end() :]
        if kind == b"O":
            result.append(None)
        elif kind in (b"M", b"m") and re.fullmatch(rb"<\d{1,5};\d{1,5};\d{1,5}", params):
            _, x, y = map(int, params[1:].split(b";"))
            result.append((x - 1, y - 1))
    return result, buf


def hover_row(snapshot, metric, width):
    colors = theme()
    return paint(
        hover_footer(snapshot, metric, width),
        rgb(colors.get("title", "a9b1d6")),
        rgb(colors.get("main_bg", "1a1b26")),
        True,
    )
