import fcntl
import json
import os
import pty
import select
import struct
import subprocess
import tempfile
import termios
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class Commands(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.env = dict(HOME=tmp.name, PATH="/usr/bin:/bin", PYTHONDONTWRITEBYTECODE="1")
        self.cmd = [str(ROOT / "activity-charts")]

    def call(self, *args, code=0):
        proc = subprocess.run(
            self.cmd + list(args),
            check=False,
            env=self.env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(proc.returncode, code, proc.stderr)
        output = proc.stderr if code else proc.stdout
        self.assertNotIn("Traceback", output)
        self.assertNotIn("\x1b", output)
        return output

    def test_agent_cli(self):
        self.assertIn("status", self.call("--help"))
        self.assertIn("terminal", self.call(code=2))
        for args in [
            ("config", "validate"),
            ("config", "show"),
            ("sensors",),
            ("doctor",),
            ("status", "--interval", ".1"),
            ("top", "memory", "--interval", ".1", "--limit", "2"),
        ]:
            report = json.loads(self.call(*args, "--json"))
            self.assertEqual(report["schema_version"], 1)
            self.assertEqual(report["command"], args[0])
            if args[0] == "top":
                self.assertLessEqual(len(report["data"]["processes"]), 2)
            if args == ("config", "show"):
                self.assertEqual(report["data"]["subscriptions"]["enabled"], [])

    def test_invalid_config(self):
        path = self.home / "invalid.toml"
        self.env["ACTIVITY_CONFIG"] = str(path)
        for text in (
            "[broken",
            'memory_unit="KB"',
            '[hardware]\ndisk="../bad"',
            '[subscriptions]\nenabled=["bad"]',
            "bogus=1",
        ):
            path.write_text(text)
            self.assertEqual(
                json.loads(self.call("config", "validate", "--json", code=2))["code"], 2
            )

    def test_install_upgrade_remove(self):
        cmd = [str(ROOT / "install")]
        env = dict(
            self.env,
            TMPDIR=str(self.home),
            XDG_DATA_HOME=str(self.home / "data"),
            XDG_CONFIG_HOME=str(self.home / ".config"),
        )
        for _ in range(2):
            subprocess.run(
                cmd + ["--omarchy", "--skill"],
                cwd=ROOT,
                env=env,
                check=True,
                capture_output=True,
            )
            cfg = self.home / ".config/activity-charts/activity.toml"
            if not _:
                cfg.write_text("default_minutes=5")
            self.assertEqual(cfg.read_text(), "default_minutes=5")
        self.cmd = [str(self.home / ".local/bin/activity-charts")]
        self.assertEqual(
            json.loads(self.call("config", "show", "--json"))["data"]["default_minutes"],
            5,
        )
        subprocess.run(cmd + ["--remove"], cwd=ROOT, env=env, check=True, capture_output=True)
        self.assertTrue(cfg.exists())
        self.assertFalse(Path(self.cmd[0]).exists())
        self.assertFalse((self.home / "data/applications/activity-charts.desktop").exists())

    def test_terminal(self):
        m, s = pty.openpty()
        self.addCleanup(os.close, m)
        self.addCleanup(os.close, s)
        fcntl.ioctl(s, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 170, 0, 0))
        proc = subprocess.Popen(self.cmd, env=self.env, stdin=s, stdout=s, stderr=s)

        def expect(text, *, no_rankings=False):
            data = b""
            end = time.monotonic() + 5
            while time.monotonic() < end:
                if select.select([m], [], [], 0.2)[0]:
                    data += os.read(m, 65536)
                if no_rankings:
                    self.assertNotIn(b"LIVE  ", data)
                    self.assertNotIn(b"TOTAL ", data)
                if text in data:
                    return
            self.fail(str(data[-150:]))

        try:
            expect(b"Top energy 2m")
            os.write(m, b"\033[<35;12;21M")
            expect(b"LIVE  RAM RSS")
            os.write(m, b"-")
            expect("5m   − longer".encode(), no_rankings=True)
            time.sleep(0.7)
            os.write(m, b"-")
            expect("15m   − longer".encode(), no_rankings=True)
            start = time.monotonic()
            os.write(m, b"+")
            expect("5m   − longer".encode(), no_rankings=True)
            expect(b"TOTAL 5m")
            self.assertGreaterEqual(time.monotonic() - start, 2.95)
            os.write(m, b"+")
            expect("2m   − longer".encode(), no_rankings=True)
            os.write(m, b"\033[<35;12;40M-")
            expect("5m   − longer".encode())
            os.write(m, b"r+")
            expect("2m   − longer".encode())
            os.write(m, b"q")
            expect(b"\033[?1003l")
            self.assertEqual(proc.wait(3), 0)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()

    def test_bad_arguments_are_json(self):
        message = json.loads(self.call("top", "unsupported", "--json", code=2))
        self.assertEqual(message["code"], 2)

    def test_config_preserves_defaults_with_overrides(self):
        path = self.home / "settings.toml"
        path.write_text('[hardware]\ngpu="off"\n[subscriptions]\nenabled=["claude"]')
        self.env["ACTIVITY_CONFIG"] = str(path)
        data = json.loads(self.call("config", "show", "--json"))["data"]
        self.assertEqual(data["subscriptions"]["enabled"], ["claude"])
        self.assertEqual(data["hardware"]["gpu"], "off")
        self.assertEqual(data["hardware"]["network"], "auto")

    def test_no_terminal_escape_from_device_config(self):
        path = self.home / "settings.toml"
        path.write_text('[hardware]\ndisk="bad\\u001Bvalue"')
        self.env["ACTIVITY_CONFIG"] = str(path)
        self.call("config", "validate", "--json", code=2)

    def test_doctor_without_devices(self):
        path = self.home / "empty.toml"
        path.write_text('[hardware]\ngpu="off"\ndisk="nonexistent"\nnetwork="off"\nbattery="off"')
        self.env["ACTIVITY_CONFIG"] = str(path)
        data = json.loads(self.call("doctor", "--json"))["data"]
        self.assertTrue(any("disk unavailable" in item for item in data["warnings"]))
        self.assertFalse(any("gpu unavailable" in item for item in data["warnings"]))

    def test_claude_status_cache(self):
        cache = self.home / ".cache/activity-charts/claude.json"
        status = {"rate_limits": {"seven_day": {"used_percentage": 42, "resets_at": 200}}}
        status["private"] = "ignored"
        both = {"rate_limits": {**status["rate_limits"], "five_hour": {"used_percentage": 83, "resets_at": 100}}}
        for payload in (status, both, {}):
            result = subprocess.run(
                self.cmd + ["--claude-status"],
                env=self.env,
                input=json.dumps(payload),
                check=True,
                text=True,
                capture_output=True,
            )
            if payload:
                expected = {"used": 42, "reset": 200}
                if payload is both:
                    expected["five_hour"] = {"used": 83, "reset": 100}
                    self.assertIn("weekly 42% used · 5h 83% used", result.stdout)
                self.assertEqual(json.loads(cache.read_text()), expected)
                self.assertEqual(cache.stat().st_mode & 0o777, 0o600)
        self.assertFalse(cache.exists())
