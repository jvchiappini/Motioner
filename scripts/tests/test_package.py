"""Tests for scripts/package.py (T-PUB-0001)."""

from __future__ import annotations

import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))

import package  # noqa: E402


class PackageTests(unittest.TestCase):
    def test_version_comes_from_the_workspace_package(self) -> None:
        version = package.version_from_cargo(ROOT / "Cargo.toml")
        self.assertRegex(version, r"^\d+\.\d+\.\d+$")

    def test_stage_skips_caches_and_copies_examples(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            release = root / "release"
            release.mkdir()
            for name in package.EXECUTABLES:
                (release / name).write_bytes(b"exe")
            # Reuse the real assets/examples but make a tiny tree so the test
            # does not depend on the working copy contents.
            stage_root = root / "out"
            stage_root.mkdir()
            (root / "assets").mkdir()
            (root / "assets" / "a.txt").write_text("a", encoding="utf-8")
            (root / "examples").mkdir()
            (root / "examples" / "hello.motion").write_text("x", encoding="utf-8")
            (root / "examples" / "cache").mkdir()
            (root / "examples" / "cache" / "junk.bin").write_bytes(b"junk")
            original_root = package.ROOT
            package.ROOT = root
            try:
                staged = package.stage(release, stage_root, "9.9.9")
            finally:
                package.ROOT = original_root
            self.assertEqual(staged.name, "Motioner-9.9.9")
            self.assertTrue((staged / "motioner.exe").exists())
            self.assertTrue((staged / "examples" / "hello.motion").exists())
            self.assertFalse((staged / "examples" / "cache").exists())

    def test_zip_has_one_top_level_folder(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            staged = root / "Motioner-1.2.3"
            staged.mkdir()
            (staged / "motioner.exe").write_bytes(b"exe")
            (staged / "assets").mkdir()
            (staged / "assets" / "a.txt").write_text("a", encoding="utf-8")
            archive = package.build_zip(staged, root / "out.zip")
            with zipfile.ZipFile(archive) as zipped:
                names = zipped.namelist()
            self.assertIn("Motioner-1.2.3/motioner.exe", names)
            self.assertIn("Motioner-1.2.3/assets/a.txt", names)
            self.assertTrue(all(name.startswith("Motioner-1.2.3/") for name in names))


if __name__ == "__main__":
    unittest.main()
