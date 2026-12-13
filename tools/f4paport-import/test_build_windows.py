"""Offline tests for the Windows bootstrap (no downloads, build, or game launch)."""
import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import build_windows as build


class BootstrapTests(unittest.TestCase):
    def test_addon_selection_and_pin(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            archive = root / "addon.zip"
            with ZipFile(archive, "w") as bundle:
                for name in ("__init__.py", "NiflyDLL.dll", "hkx/anim_fo4.py",
                             "skeletons/FO4/skeleton.nif", "blender_assets/scene.blend"):
                    bundle.writestr("io_scene_nifly/" + name, b"fixture")
            pin = ("https://example.invalid/addon.zip", hashlib.sha256(archive.read_bytes()).hexdigest())
            self.assertEqual(build.verified_archive(root, pin, root), archive)
            with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                build.verified_archive(root, (pin[0], "0" * 64), root)
            dest = root / "addon"
            build.select_zip(archive, dest, build.pynifly_member)
            self.assertEqual(sorted(p.relative_to(dest).as_posix() for p in dest.rglob("*") if p.is_file()),
                             ["NiflyDLL.dll", "__init__.py", "hkx/anim_fo4.py"])
            build.checked_tree(dest)

    def test_unsafe_archive_path_aborts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            archive = root / "bad.zip"
            with ZipFile(archive, "w") as bundle:
                bundle.writestr("io_scene_nifly/../../outside.py", "bad")
            with self.assertRaisesRegex(ValueError, "Unsafe archive path"):
                build.select_zip(archive, root / "addon", build.pynifly_member)
            self.assertFalse((root / "outside.py").exists())

    def test_cargo_targets_and_profiles(self):
        root = Path.cwd()
        with patch.object(build.subprocess, "run") as run:
            main, engine = build.build(root, "cargo", "release", root.parent / "scratch", 5)
        self.assertEqual(main, root.parent / "scratch/main" / build.TARGET / "release")
        self.assertEqual(engine, root.parent / "scratch/engine" / build.TARGET / "release")
        commands = [call.args[0] for call in run.call_args_list]
        self.assertEqual(commands[0][-8:], ["-p", "fnvtool", "--bin", "fnvtool",
                                            "-p", "nvf-launcher", "--bin", "nvforever-launcher"])
        self.assertEqual(commands[1][-4:], ["-p", "nvforever", "--bin", "nvforever"])
        for command in commands:
            self.assertIn("--locked", command)
            self.assertIn("--release", command)


if __name__ == "__main__":
    unittest.main()
