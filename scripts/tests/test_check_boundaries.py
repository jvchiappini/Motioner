"""Tests for ``scripts/check_boundaries.py``.

Run with ``python -m unittest discover -s scripts/tests``. The gate runs the
check itself; these tests pin the rule that `motioner_ui` is the one crate that
may use `guimaker*` and that every other crate forbids it (D-0064).
"""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import check_boundaries


class GuimakerBoundaryTest(unittest.TestCase):
    def test_motioner_ui_may_use_any_guimaker_crate(self) -> None:
        self.assertEqual(
            check_boundaries._violations("motioner_ui", {"guimaker", "guimaker_ferrous"}),
            [],
        )

    def test_other_crates_forbid_guimaker(self) -> None:
        self.assertEqual(
            check_boundaries._violations("motioner_render", {"guimaker"}),
            ["motioner_render must not depend on guimaker"],
        )
        self.assertIn(
            "motioner_core must not depend on guimaker_ferrous",
            check_boundaries._violations("motioner_core", {"guimaker_ferrous"}),
        )

    def test_guimaker_is_a_forbidden_prefix(self) -> None:
        self.assertTrue(check_boundaries._external_violation("motioner_app", "guimaker"))
        self.assertTrue(
            check_boundaries._external_violation("motioner_app", "guimaker_ferrous")
        )
        self.assertFalse(check_boundaries._external_violation("motioner_ui", "guimaker"))

    def test_egui_and_eframe_stay_forbidden_everywhere(self) -> None:
        for name in ("motioner_ui", "motioner_render", "motioner_app"):
            self.assertTrue(check_boundaries._external_violation(name, "egui"))
            self.assertTrue(check_boundaries._external_violation(name, "eframe"))


if __name__ == "__main__":
    unittest.main()
