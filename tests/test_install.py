import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class Installer(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        home = Path(tmp.name)
        self.repo = home / "checkout"
        self.repo.mkdir()
        for name in ("src", "tools", "integrations", "skills"):
            shutil.copytree(ROOT / name, self.repo / name)
        for name in ("install", "activity.example.toml", "Cargo.toml", "Cargo.lock"):
            shutil.copy2(ROOT / name, self.repo / name)
        (self.repo / "dist").mkdir()
        for binary in ("activity-install", "activity-charts"):
            shutil.copyfile(ROOT / "dist" / binary, self.repo / "dist" / binary)
            (self.repo / "dist" / binary).chmod(0o755)
        self.env = dict(
            HOME=tmp.name,
            TMPDIR=tmp.name,
            PATH=os.environ["PATH"],
            XDG_DATA_HOME=str(home / "data"),
            XDG_CONFIG_HOME=str(home / "config"),
        )
        self.launcher = home / ".local/bin/activity-charts"
        self.desktop = home / "data/applications/activity-charts.desktop"
        self.icon = home / "data/icons/hicolor/scalable/apps/activity-charts.svg"
        self.paths = (self.launcher, self.desktop, self.icon)

    def install(self, *args, success=True):
        result = subprocess.run(
            ["./install", *args],
            cwd=self.repo,
            env=self.env,
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode == 0, success, result)
        self.assertNotIn("Traceback", result.stderr)
        return result.stderr

    def test_preflight_all_destinations(self):
        for path in self.paths:
            with self.subTest(path=path):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"mine")
                self.assertIn(str(path), self.install("--omarchy", success=False))
                self.assertEqual(path.read_bytes(), b"mine")
                path.unlink()
                self.assertFalse(any(p.exists() for p in self.paths))

    def test_remove_without_integration(self):
        for path in self.paths[1:]:
            path.parent.mkdir(parents=True)
            path.write_bytes((self.repo / "integrations/omarchy" / path.name).read_bytes())
        self.install()
        self.install("--remove")
        self.assertFalse(self.launcher.exists())
        for path in self.paths[1:]:
            self.assertEqual(
                path.read_bytes(),
                (self.repo / "integrations/omarchy" / path.name).read_bytes(),
            )

    def test_remove_without_install(self):
        self.launcher.parent.mkdir(parents=True)
        self.launcher.write_text("mine")
        self.install("--remove")
        self.assertTrue(self.launcher.exists())

    def test_upgrade_refreshes_ownership_and_keeps_optional_records(self):
        self.install("--omarchy", "--skill")
        (self.repo / "integrations/omarchy" / self.icon.name).write_text("new icon")
        self.install("--omarchy")
        self.assertEqual(self.icon.read_text(), "new icon")
        self.install()
        self.install("--remove")
        self.install("--remove")
        self.assertFalse(any(path.exists() for path in self.paths))
        self.assertFalse(
            (Path(self.env["HOME"]) / ".agents/skills/activity-charts/SKILL.md").exists()
        )

    def test_modified_files_are_preserved(self):
        self.install("--omarchy")
        original = self.launcher.stat().st_ino
        self.desktop.write_text("my desktop")
        self.assertIn(str(self.desktop), self.install("--omarchy", success=False))
        self.assertEqual(self.launcher.stat().st_ino, original)
        self.launcher.write_text("my launcher")
        self.install("--remove")
        self.assertEqual(self.launcher.read_text(), "my launcher")
        self.assertEqual(self.desktop.read_text(), "my desktop")
        self.assertFalse(self.icon.exists())

    def test_replacements_and_symlinks_are_not_owned(self):
        self.install("--omarchy")
        other = self.repo / "copy"
        shutil.copy2(self.launcher, other)
        other.replace(self.launcher)
        self.desktop.unlink()
        self.desktop.symlink_to(self.repo / "integrations/omarchy" / self.desktop.name)
        self.icon.unlink()
        self.icon.symlink_to(other)
        self.install("--omarchy", success=False)
        self.install("--remove")
        self.assertTrue(self.launcher.exists())
        self.assertTrue(self.desktop.is_symlink())
        self.assertTrue(self.icon.is_symlink())
        self.assertFalse(other.exists())

    def test_symlinked_destination_directory(self):
        outside = self.repo / "elsewhere"
        outside.mkdir()
        self.desktop.parent.parent.mkdir()
        self.desktop.parent.symlink_to(outside, target_is_directory=True)
        self.install("--omarchy", success=False)
        self.assertFalse(any(outside.iterdir()))
        self.assertFalse(self.launcher.exists())

    def test_conflicting_skill_directory_does_not_strand_launcher(self):
        skill = Path(self.env["HOME"]) / ".agents/skills/activity-charts"
        self.install("--skill")
        (skill / "agents/openai.yaml").unlink()
        (skill / "agents").rmdir()
        (skill / "agents").write_text("mine")
        self.install("--skill", success=False)
        self.install("--remove")
        self.assertFalse(self.launcher.exists())
        self.assertEqual((skill / "agents").read_text(), "mine")

    def test_symlinked_receipt_is_not_trusted(self):
        self.install("--omarchy")
        receipt = Path(self.env["XDG_CONFIG_HOME"]) / "activity-charts/.install-v1.json"
        saved = receipt.rename(self.repo / "saved")
        receipt.symlink_to(saved)
        self.install("--omarchy", success=False)
        self.install("--remove", success=False)
        self.assertTrue(all(path.exists() for path in self.paths))
        self.assertTrue(receipt.is_symlink())

    def test_remove_must_be_explicit(self):
        self.install()
        self.install("--r", success=False)
        self.assertTrue(self.launcher.exists())

    def test_device_renumbering(self):
        self.install()
        receipt = Path(self.env["XDG_CONFIG_HOME"]) / "activity-charts/.install-v1.json"
        records = json.loads(receipt.read_text())
        entry = records["activity-charts-v1"][str(self.launcher)]
        btrfs = len(entry) == 5
        entry[0] = 54 if entry[0] != 54 else 55
        args = ("--previous-btrfs-device", str(entry[0]))
        del entry[4:]
        receipt.write_text(json.dumps(records))
        self.install(success=False)
        self.install(*args, success=btrfs)
        if btrfs:
            records = json.loads(receipt.read_text())
            entry = records["activity-charts-v1"][str(self.launcher)]
            self.assertEqual(len(entry), 5)
            entry[0] += 1
            receipt.write_text(json.dumps(records))
            self.install()
        other = self.repo / "copy"
        shutil.copy2(self.launcher, other)
        other.replace(self.launcher)
        self.install(*args, success=False)
        self.install("--remove")
        self.assertTrue(self.launcher.exists())
