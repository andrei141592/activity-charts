"""Run the optional service manager only in a private tree with fake commands."""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class ServiceManager(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.unit = self.root / "etc/systemd/system/activity-power.service"
        self.unit.parent.mkdir(parents=True)
        self.helper = self.root / "usr/local/lib/activity-charts/activity-power"
        self.record = self.helper.parent / ".power-v1"
        self.log = self.root / "changes"
        self.cwd = self.root / "integrations/systemd"
        self.cwd.mkdir(parents=True)
        self.script = self.cwd / "manage"
        source = (ROOT / "integrations/systemd/manage").read_text()
        source = (
            source.replace("/etc/systemd/", f"{self.root}/etc/systemd/")
            .replace("/usr/local/lib/", f"{self.root}/usr/local/lib/")
            .replace(
                "/{etc,run,usr/lib,usr/local/lib}",
                f"{self.root}/{{etc,run,usr/lib,usr/local/lib}}",
            )
        )
        source = source.replace("$EUID == 0", f"$EUID == {os.geteuid()}").replace(
            "'0:1", f"'{os.geteuid()}:1"
        )
        self.script.write_text(source)
        (self.root / "dist").mkdir()
        binary = self.root / "dist/activity-power"
        binary.write_text("test executable")
        binary.chmod(0o755)
        shutil.copy(ROOT / "integrations/systemd/activity-power.service", self.cwd)
        for cmd in ("id", "getent", "groupadd", "usermod", "systemctl"):
            path = self.root / cmd
            path.write_text("""#!/bin/bash
if [[ $1 == show ]]; then
  case $3 in
    FragmentPath) echo "$UNIT" ;;
    LoadState) echo not-found ;;
    NeedDaemonReload) echo no ;;
    DropInPaths) echo "$DROPIN" ;;
    ExecStart) echo "{ path=$HELPER ; }" ;;
    *) exit 1 ;;
  esac
elif [[ $1 == enable || $1 == restart || $1 == disable ]]; then
  echo "$1" >>"$LOG"
fi
""")
            path.chmod(0o755)

    def invoke(self, action, success=True, dropin=""):
        env = dict(
            PATH=f"{self.root}:/usr/bin:/bin",
            UNIT=str(self.unit),
            HELPER=str(self.helper),
            LOG=str(self.log),
            DROPIN=dropin,
        )
        result = subprocess.run(["bash", self.script, action, "test"], env=env, capture_output=True)
        self.assertEqual(result.returncode == 0, success, result.stderr)

    def test_owned_install_upgrade_remove(self):
        self.invoke("remove")
        self.assertFalse(self.log.exists())
        self.invoke("install")
        self.invoke("install")
        self.invoke("remove")
        self.assertEqual(self.log.read_text().splitlines(), ["enable", "restart"] * 2 + ["disable"])
        for path in (self.unit, self.helper, self.record):
            self.assertFalse(path.exists())

    def test_refuse_foreign_modified_missing_and_overrides(self):
        self.unit.write_text("other")
        self.invoke("install", False)
        self.invoke("remove", False)
        self.assertEqual(self.unit.read_text(), "other")
        self.unit.unlink()
        self.invoke("install")
        for action in ("install", "remove"):
            self.invoke(action, False, "override.conf")
        copy = self.root / "copy"
        shutil.copy2(self.helper, copy)
        copy.replace(self.helper)
        self.invoke("remove", False)
        self.unit.write_text("edited")
        self.invoke("install", False)
        self.record.unlink()
        self.invoke("remove", False)
        self.helper.unlink()
        self.helper.symlink_to(self.unit)
        self.invoke("install", False)
        self.assertEqual(self.log.read_text().splitlines(), ["enable", "restart"])
