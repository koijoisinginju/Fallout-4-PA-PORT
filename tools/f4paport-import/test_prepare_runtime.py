"""Tests with synthetic paths and bytes; no game inputs required."""
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest

import prepare_runtime as prepare


class PrepareTests(unittest.TestCase):
    def test_install_fails_before_any_profile_access(self):
        args = SimpleNamespace(commit=True, isolated_next=True, prepare_id="request_123")
        with self.assertRaisesRegex(ValueError, "Approved v2 is not available"):
            prepare.prepare(args)

    def test_legacy_scene_selection_has_no_public_install_route(self):
        args = SimpleNamespace(commit=True, isolated_next=True, prepare_id="request_123",
                               approved_blend=Path("private.blend"))
        with self.assertRaisesRegex(ValueError, "Legacy approved scenes are unavailable"):
            prepare.prepare(args)

    def test_install_rejects_invalid_request_id(self):
        for value in ("a b", "x/y", "", None, "a" * 97):
            args = SimpleNamespace(commit=True, isolated_next=True, prepare_id=value)
            with self.assertRaisesRegex(ValueError, "valid launcher request ID"):
                prepare.prepare(args)

    def test_offline_build_id_is_relative_and_content_bound(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            manifest0 = prepare.candidate_manifest(root)
            p = root / "sample.txt"
            p.write_bytes(b"sample only")
            manifest1 = prepare.candidate_manifest(root)
            p.write_bytes(b"different synthetic data")
            manifest2 = prepare.candidate_manifest(root)
            self.assertEqual(manifest1["asset_level"], "offline-stock-donor-unapproved")
            self.assertEqual(list(manifest1["files"]), ["sample.txt"])
            self.assertNotEqual(manifest0["build_id"], manifest1["build_id"])
            self.assertNotEqual(manifest1["build_id"], manifest2["build_id"])


if __name__ == "__main__":
    unittest.main()
