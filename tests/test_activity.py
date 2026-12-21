import io
import json
import os
import re
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

root = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(root / "src"))
from activity_charts import config  # noqa: E402

with patch.dict(os.environ, ACTIVITY_CONFIG=str(root / "activity.example.toml")):
    config.config_path = root / "activity.example.toml"
    from activity_charts import dashboard, history, processes, subscriptions

g = {**vars(config), **vars(dashboard), **vars(subscriptions), **vars(history), **vars(processes)}


class DashboardTests(unittest.TestCase):
    def test_config(self):
        parse = g["subscription_settings"]
        self.assertEqual(g["enabled"], [])
        self.assertEqual(parse({"codex_weekly": False})[0], [])
        for invalid in (["codex", "codex"], ["other"], "claude"):
            with self.assertRaises(ValueError):
                parse({"subscriptions": {"enabled": invalid}})

    def test_codex(self):
        with tempfile.TemporaryDirectory() as d:
            now = time.time()
            path = Path(d) / time.strftime("%Y/%m/%d") / "rollout-test.jsonl"
            path.parent.mkdir(parents=True)
            window = dict(window_minutes=10080, used_percent=23, resets_at=int(now) + 10)
            limits = dict(limit_id="codex", secondary=window)
            event = dict(
                timestamp="1",
                type="event_msg",
                payload=dict(type="token_count", rate_limits=limits),
            )
            path.write_text(json.dumps(event) + '\n{"truncated"')
            # A partial final record and a long unrelated line must not hide a valid event.
            path.write_bytes(b"x" * 262144 + b"\n" + path.read_bytes())
            self.assertEqual(g["weekly_usage"](Path(d), now), 23)
            path.write_text(json.dumps(event))
            self.assertEqual(g["weekly_snapshot"](path, -1)[2], 23)
            self.assertIsNone(g["weekly_usage"](Path(d), now + 11))

    def test_claude(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "usage.json"
            stream = io.StringIO(
                '{"private":"ignored","rate_limits":{"seven_day":{"used_percentage":42,"resets_at":200}}}'
            )
            with patch("sys.stdout", io.StringIO()):
                g["claude_status"](stream, path)
            self.assertEqual(json.loads(path.read_text()), {"used": 42, "reset": 200})
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            self.assertEqual(g["claude_usage"](path, 100), 42)
            self.assertIsNone(g["claude_usage"](path, 200))

    def test_antigravity(self):
        group = dict(
            name="Gemini Models",
            buckets=[
                dict(window="5h", remaining_fraction=0.3),
                dict(window="weekly", remaining_fraction=0.87),
            ],
        )
        payload = dict(command=dict(data=dict(groups=[group])))
        self.assertEqual(g["antigravity_usage"](payload, group["name"], 100), 13)
        self.assertIsNone(g["antigravity_usage"](payload, "other", 100))

    def test_poll(self):
        def forbidden(*args):
            raise AssertionError("disabled provider")

        with patch.dict(
            vars(subscriptions),
            enabled=["codex"],
            weekly_usage=lambda *_: 5,
            claude_usage=forbidden,
            threading=None,
        ):
            self.assertEqual(g["SubscriptionMonitor"]().poll(1), [("codex", 5)])
        with patch.dict(
            vars(subscriptions),
            enabled=["codex", "claude"],
            weekly_usage=lambda *_: 5,
            claude_cache=Path("/missing/usage.json"),
        ):
            self.assertEqual(g["SubscriptionMonitor"]().poll(1), [("codex", 5), ("claude", None)])

    def test_footer(self):
        def plain(s):
            return re.sub(r"\x1b\[.*?m", "", s)

        def ink(s, *args):
            return s

        meters = [("codex", 5), ("claude", 100), ("antigravity", None)]
        for space in range(10, 180):
            for count in range(4):
                result = g["usage_bar"](space, meters[:count], ink, lambda *_: None, None)
                self.assertEqual(len(result), space)
        history = [(0, [1] * 17), (900, [5] * 17)]
        for w in (44, 54, 80, 120, 170):
            before = g["frame"](history, w, 41)
            after = g["frame"](history, w, 41, usage=meters)
            self.assertEqual(before[:-1], after[:-1])
            footer = plain(after[-1])
            self.assertEqual(len(footer), w)
            self.assertTrue(footer.endswith("q quit "))
            if w == 170:
                for key in g["PROVIDERS"].values():
                    self.assertIn(key, footer)


class HistoryTests(unittest.TestCase):
    def test_completed_intervals_are_immutable(self):
        for seconds in (120, 300, 900, 1800, 3600):
            for width in (24, 150, 601):
                # Include jitter, startup, a full window and deque eviction.
                for end in (37, seconds + 39):
                    history = [(i * 1.003, [i % 17, None, i % 71]) for i in range(end)]
                    before, span = g["aggregate"](history, width, seconds)
                    self.assertEqual(span, seconds)
                    newest = end * 1.003
                    shift = int(newest * width / seconds) - int(history[-1][0] * width / seconds)
                    history.append((newest, [999, 999, 999]))
                    after, _ = g["aggregate"](history[-3601:], width, seconds)
                    for a, b in zip(before, after):
                        self.assertEqual(a[shift:-1], b[: width - 1 - shift])

    def test_live_interval_then_scroll(self):
        aggregate = g["aggregate"]
        readings = [(0, [10]), (1, [20]), (5.9, [30]), (6, [99]), (7, [101])]
        self.assertEqual(aggregate(readings[:3], 150, 900)[0][0][-1], 20)
        self.assertEqual(aggregate(readings, 150, 900)[0][0][-2:], (20, 100))
        self.assertEqual(
            aggregate(readings + [(24, [1])], 150, 900)[0][0][-5:], (20, 100, None, None, 1)
        )

    @patch.object(dashboard, "memory_total", 16.42)
    def test_memory_detail_stays_fixed_after_scrolling_and_reset_recenters(self):
        def plot(amounts, reference):
            values = [None if v is None else 100 * v / 16.42 for v in amounts]
            row = dashboard.trace_strip(
                values, True, lambda text, color: text, None, None, None, 100 * reference / 16.42
            )
            return row[10:-10]

        readings = [None, 8.45, 8.65, 9.0, 9.1]
        dots = plot(readings, 8.45)
        self.assertEqual(dots, " ⠔⠒⠊⠊")
        self.assertEqual(plot(readings[2:] + [15], 8.45), dots[2:] + "⠉")
        self.assertEqual(plot([9.1, 8.9, 8.45, 7], 9.1), "⠔⠤⡠⣀")

    def test_peak_does_not_rescale_old_bars_or_traces(self):
        # Compare actual terminal characters and foreground/background colors.
        def cells(line):
            return [
                (c, style)
                for style, run in re.findall(r"\x1b\[([0-9;]+)m([^\x1b]*)", line)
                for c in run
            ]

        self.enterContext(patch.dict(vars(dashboard), theme=lambda: {}))
        history = [(i, [25 + i % 7] * 17) for i in range(600)]
        before = g["frame"](history, 170, 41)
        after = g["frame"](history + [(600, [99] * 17)], 170, 41)
        checked = 0
        for a, b in zip(before, after):
            if a.startswith("\x1b") and cells(a)[0][0] == "│":
                # Ignore background grid points fixed to the screen.
                def plot(line):
                    return [
                        None if c in " ·" and style.endswith(";48;2;26;27;38") else (c, style)
                        for c, style in cells(line)[10:-10]
                    ]

                self.assertEqual(plot(a)[1:], plot(b)[:-1])
                checked += 1
        self.assertGreater(checked, 20)

    def test_live_every_sample_advances_exactly_once(self):
        previous = None
        history = []
        for i in range(310):
            history.append((i * 1.003, [i, None, 1 + i % 17]))
            chart, span = g["aggregate"](history, 150, 0)
            self.assertEqual(span, round(history[-1][0] - history[max(0, i - 149)][0]))
            if i:
                for a, b in zip(previous, chart):
                    self.assertEqual(a[1:], b[:-1])
            self.assertEqual(chart[0][-1], i)
            previous = chart

    def test_zoom_order(self):
        step = g["next_zoom"]
        self.assertEqual(g["windows"][step(0, b"-", 170)], 5)
        self.assertEqual(g["windows"][step(0, b"+", 170)], 2)
        for width in (44, 170, 350, 620):
            for i in range(6):
                longer = step(i, b"-", width)
                if i != longer:
                    self.assertEqual(step(longer, b"+", width), i)


class HoverTests(unittest.TestCase):
    def test_event_stream(self):
        actions, tail = g["events"](b"R\x1b[<35;11;3M\x1b[<35;")
        self.assertEqual(actions, [b"R", (10, 2)])
        self.assertEqual(g["events"](tail + b"25;2M\x1b[Oq"), ([(24, 1), None, b"q"], b""))
        self.assertEqual(g["events"](b"\x1b[A"), ([], b""))

    def test_live_ranking(self):
        self.assertEqual(
            g["ranked"]({"a": 1, "b": 5, "c": 3, "d": 7}), [("d", 7), ("b", 5), ("c", 3), ("a", 1)]
        )
        self.assertIsNone(g["ranked"](None))
        self.assertEqual(g["ranked"]({}), [])

    def test_column_mapping(self):
        history = [(i, [i]) for i in range(303)]
        for seconds in (0, 120, 300, 900, 3600):
            chart, _ = g["aggregate"](history, 150, seconds)
            groups = g["column_groups"](history, 150, seconds)
            for column, group in zip(chart[0], groups):
                self.assertEqual(
                    column, sum(row[0] for row in group) / len(group) if group else None
                )

    def test_whole_panel_uses_latest_snapshot(self):
        data = [(1, [3] * 17), (2, [12] * 17)]

        def footer(x, y, seconds=0, name="current"):
            snapshot = (2, [{(2, b"1", name): 10}] * 6)
            line = g["frame"](data, 170, 40, seconds, None, (x, y), snapshot)[-1]
            return re.sub(r"\x1b\[.*?m", "", line)

        seen = []
        for y in range(39):
            expected = footer(158, y)
            self.assertIn("LIVE", expected)
            self.assertIn("current", expected)
            self.assertEqual(len(expected), 170)
            for x in (0, 10, 50, 159, 169):
                self.assertEqual(expected, footer(x, y))
            self.assertEqual(expected, footer(158, y, 900))
            if not seen or seen[-1] != expected:
                seen.append(expected)
        self.assertEqual(len(seen), 6)
        for label in g["METRICS"]:
            self.assertTrue(any(label in row for row in seen))
        self.assertIn("r reset", footer(10, 39))

    def test_stationary_pointer_updates(self):
        history = [(1, [1] * 17)]
        for name in ("first", "second"):
            snapshot = (1, [{(1, b"1", name): 1}] * 6)
            self.assertIn(name, g["frame"](history, 170, 40, 0, None, (20, 2), snapshot)[-1])

    def test_dynamic_ranking_width(self):
        data = {(100 + i, b"1", "app" + str(i)): 100 - i for i in reversed(range(40))}
        snapshot = (1, [data] * 6)
        for width in (44, 58, 80, 120, 170, 250, 450, 700):
            row = g["hover_footer"](snapshot, 0, width)
            self.assertEqual(len(row), width)
            entries = re.findall(r"#(\d+)", row)
            self.assertGreater(len(entries), 0)
            self.assertEqual(entries, [str(100 + i) for i in range(len(entries))])
            if width >= 250:
                self.assertGreater(len(entries), 5)
            if width >= 80:
                n = len(entries)
                next_entry = f"  {n + 1}. app{n} #{100 + n} {100 - n:.2f}%"
                self.assertGreater(len(row.rstrip() + next_entry), width)

    def test_rankings_stay_in_footer(self):
        history = [(1, [3] * 17)]
        data = {(1234500 + i, b"1", "longprocessname"): 200 - i for i in range(100)}
        for w in (44, 70, 170, 320):
            normal = g["frame"](history, w, 40)
            hover = g["frame"](history, w, 40, mouse=(20, 2), snapshot=(1, [data] * 6))
            self.assertEqual(normal[:-1], hover[:-1])
            for metric in range(6):
                for values in (data, None, {}):
                    self.assertEqual(len(g["hover_footer"]((1, [values] * 6), metric, w)), w)


class BaselineTests(unittest.TestCase):
    def test_idle_and_missing_rates_have_bars_only_in_sampled_columns(self):
        for seconds, step in [(0, 1), (900, 6)]:
            for rate in (0, None):
                values = [0] * 17
                for index in (3, 4, 9, 10):
                    values[index] = rate
                history = [(i * step, values) for i in range(4)]
                lines = [
                    re.sub(r"\x1b\[.*?m", "", line)
                    for line in g["frame"](history, 170, 40, seconds)
                ]
                for name in ("Disk", "Network"):
                    start = next(i for i, s in enumerate(lines) if s.startswith("╭─┤ " + name))
                    self.assertIn("0.0 B/s" if rate == 0 else "—", lines[start])
                    plot = [line[10:-10] for line in lines[start + 1 : start + 6]]
                    for glyph in ("▁", "▇"):
                        self.assertEqual(sum(row.endswith(glyph * 4) for row in plot), 1)
                        self.assertFalse(any(glyph in row[:-4] for row in plot))
                self.assertEqual(values[3], rate)
