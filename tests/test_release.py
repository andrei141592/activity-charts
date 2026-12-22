import fcntl
import json
import os
import pty
import runpy
import select
import struct
import subprocess
import sys
import tempfile
import termios
import time
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "src"))
from activity_charts import sensors, theme  # noqa: E402
from activity_charts.cli import status  # noqa: E402
from activity_charts.sensors import Hardware  # noqa: E402


class HardwareTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.choices = dict(gpu="auto", disk="auto", network="auto", battery="auto")

    def populate(self, values):
        for name, value in values.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(str(value))

    def discover(self):
        return Hardware(self.choices, self.root, self.root / "power")

    def test_missing_sensors(self):
        hw = self.discover()
        self.assertEqual(hw.gpu(), (None, None, None))
        self.assertEqual(hw.power(None), [None] * 5)
        self.assertEqual(hw.counters()[3:], (None,) * 5)

    def test_amd_and_battery(self):
        self.populate(
            {
                "class/drm/card0/device/vendor": "0x1002",
                "class/drm/card0/device/gpu_busy_percent": 42,
                "class/drm/card0/device/hwmon/hwmon9/temp1_input": 43000,
                "class/drm/card0/device/hwmon/hwmon9/power1_average": 12300000,
                "class/hwmon/hwmon0/name": "acpitz",
                "class/hwmon/hwmon0/temp1_input": 80000,
                "class/hwmon/hwmon1/name": "k10temp",
                "class/hwmon/hwmon1/temp1_input": 65000,
                "class/power_supply/BAT0/type": "Battery",
                "class/power_supply/BAT0/status": "Discharging",
                "class/power_supply/BAT0/power_now": 37000000,
                "power": f"{time.monotonic()} 12 -",
                "block/sda/device/model": "Example SSD",
            }
        )
        hw = self.discover()
        self.assertEqual(hw.gpu(), (42, 43, 12.3))
        self.assertEqual(hw.power(10), [37, 12, 10, 15, 37])
        self.assertEqual(sensors.temperature(hw.cpu_temp), 65)
        self.assertEqual(hw.disk.name, "sda")
        self.choices["gpu"] = "off"
        self.assertIsNone(self.discover().card)

    def test_intel_and_sleeping_gpu(self):
        self.populate(
            {
                "class/drm/card0/device/vendor": "0x8086",
                "class/drm/card1/device/vendor": "0x10de",
                "class/drm/card1/device/power/runtime_status": "suspended",
                "class/drm/card0/engine/rcs0/busy": 0,
            }
        )
        hw = self.discover()
        self.assertEqual(hw.vendor, "Intel")
        with patch.object(time, "monotonic_ns", side_effect=[1000, 2000]):
            self.assertIsNone(hw.gpu()[0])
            self.populate({"class/drm/card0/engine/rcs0/busy": 300})
            self.assertEqual(hw.gpu()[0], 30)

    def test_theme_reload(self):
        with patch.object(theme, "palette_path", self.root / "colors.toml"):
            self.assertEqual(theme.theme(), {})
            self.populate({"colors.toml": 'background="#ffffff"'})
            self.assertEqual(theme.theme()["main_bg"], "ffffff")
            self.populate({"colors.toml": 'background="#112233"\nmode="dark"'})
            self.assertEqual(theme.theme()["main_bg"], "112233")

    def test_rapl(self):
        helper = runpy.run_path(str(ROOT / "integrations/systemd/activity-power.py"))
        self.assertEqual(helper["watts"](99000000, 1000000, 100000000, 1), 2)
        self.assertIsNone(helper["watts"](1, None, None, 1))
        self.populate({"power": f"{time.monotonic() - 5} 40 -"})
        self.assertIsNone(sensors.package_watts(self.root / "power"))

    def test_power_sources(self):
        self.assertEqual(status([None] * 17)["power"]["source"], "unavailable")
        self.assertEqual(status([0] * 13 + [None, 0, None, None])["power"]["source"], "partial")


class Commands(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.env = dict(HOME=tmp.name, PATH="/usr/bin:/bin", PYTHONDONTWRITEBYTECODE="1")
        self.cmd = [sys.executable, str(ROOT / "activity-charts")]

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
                cmd + ["--omarchy", "--skill"], cwd=ROOT, env=env, check=True, capture_output=True
            )
            cfg = self.home / ".config/activity-charts/activity.toml"
            if not _:
                cfg.write_text("default_minutes=5")
            self.assertEqual(cfg.read_text(), "default_minutes=5")
        self.cmd = [str(self.home / ".local/bin/activity-charts")]
        self.assertEqual(
            json.loads(self.call("config", "show", "--json"))["data"]["default_minutes"], 5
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

        def expect(text):
            data = b""
            end = time.monotonic() + 5
            while time.monotonic() < end:
                if select.select([m], [], [], 0.2)[0]:
                    data += os.read(m, 65536)
                if text in data:
                    return
            self.fail(str(data[-150:]))

        try:
            expect(b"r reset")
            os.write(m, b"\033[<35;12;21M")
            expect(b"LIVE  Memory RSS")
            os.write(m, b"\033[<35;12;40M-")
            expect(b"5m   r reset")
            os.write(m, b"r+")
            expect(b"live   r reset")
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
