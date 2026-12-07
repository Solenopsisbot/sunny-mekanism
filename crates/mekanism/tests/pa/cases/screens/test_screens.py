"""P83 offline PA unit tests for client screens — discovery, menus, Java oracles, and asset audit.

Runs with Python's standard library only (no game binary or `.local/` resources).
When `MEKANISM_SRC` (or `./mekanism-src`) is present, also runs `tools/carry_over.py`
into a temporary directory to audit every real carried GUI texture/sprite and missing-asset diagnostic.
"""
import contextlib
import io
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

CASE_DIR = Path(__file__).resolve().parent
PA = CASE_DIR.parents[1]
sys.path.insert(0, str(PA))
sys.path.insert(0, str(CASE_DIR))

import case as screens_case  # noqa: E402
from runner_source import (  # noqa: E402
    MODS,
    ROOT,
    Scenario,
    discover,
    installed,
    stage_packages,
    stage_runner,
)

REPO = ROOT
sys.path.insert(0, str(REPO / "tools"))

EXPECTED_CASES = (
    "screens-e1-and-factory",
    "screens-qio-and-robit",
    "screens-reactor-and-viewer",
)


def _upstream_mekanism_src():
    env = os.environ.get("MEKANISM_SRC")
    if env and Path(env).is_dir():
        return Path(env)
    candidate = REPO / "mekanism-src"
    if candidate.is_dir():
        return candidate
    return None


class ScreensPACases(unittest.TestCase):
    def test_auto_discovers_all_screen_cases_and_stages_four_mod_set(self):
        discovered = discover()
        for name in EXPECTED_CASES:
            self.assertIn(name, discovered)
            entry, observer = discovered[name]
            self.assertIsInstance(entry, Scenario)
            self.assertEqual(observer, CASE_DIR / "observer.rs")
            self.assertTrue(observer.is_file())
            self.assertEqual(tuple(installed(entry, name)), screens_case.ALL_FOUR_MODS)

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            carried = root / "carried"
            for _, folder in MODS.values():
                for subdir in ("assets", "data"):
                    (carried / folder / subdir).mkdir(parents=True, exist_ok=True)
            for name in EXPECTED_CASES:
                entry, _ = discovered[name]
                pkg_dest = root / f"pkgs-{name}"
                stage_packages(pkg_dest, carried, name, entry)
                self.assertEqual(
                    sorted(p.name for p in pkg_dest.iterdir()),
                    sorted([*screens_case.ALL_FOUR_MODS, "pa_observer"]),
                )
                runner_dest = root / f"runner-{name}"
                stage_runner(runner_dest, name)
                main_rs = (runner_dest / "src/main.rs").read_text()
                self.assertIn(f'Ok("{name}")', main_rs)
                self.assertIn("observer::hooks()", main_rs)

    def test_java_slot_scroll_filter_and_special_colors_oracles(self):
        # `GuiSlotScroll.java:168-181`: 1px border returns None, inner pixels map cleanly.
        rect = (8, 18, 162, 72)
        self.assertIsNone(screens_case.slot_scroll_index_at(rect, 8, 4, 0.0, (8, 18), 48))
        self.assertIsNone(screens_case.slot_scroll_index_at(rect, 8, 4, 0.0, (25, 35), 48))
        self.assertEqual(screens_case.slot_scroll_index_at(rect, 8, 4, 0.0, (9, 19), 48), 0)
        self.assertEqual(screens_case.slot_scroll_index_at(rect, 8, 4, 1.0, (9, 19), 48), 16)
        self.assertIsNone(screens_case.slot_scroll_index_at(rect, 8, 4, 1.0, (136, 74), 47))

        # P55 `filter_row_selection` (`GuiScrollableElement.java:86-88,104-106`).
        self.assertEqual(screens_case.filter_row_selection(5, 3, 0.0), 0)
        self.assertEqual(screens_case.filter_row_selection(5, 3, 0.5), 1)
        self.assertEqual(screens_case.filter_row_selection(5, 3, 1.0), 2)
        self.assertEqual(screens_case.filter_row_selection(2, 3, 1.0), 0)
        self.assertEqual(screens_case.SPECIAL_COLORS_GUI_OBJECT_COUNT, 30)

    def test_shipped_menus_and_synthetic_gui_asset_audit(self):
        with TemporaryDirectory() as tmp:
            carried = Path(tmp) / "carried"
            for ref in screens_case.REQUIRED_SCREEN_SPRITES:
                p = screens_case._asset_path(carried, ref)
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_bytes(b"\x89PNG\r\n\x1a\n")
            report = screens_case.audit_screen_assets(carried, REPO)
            self.assertEqual(report["menus_missing"], [])
            self.assertEqual(
                len(report["menus_present"]), len(screens_case.REQUIRED_SCREEN_MENUS)
            )
            self.assertEqual(len(report["held_b5_absent"]), len(screens_case.HELD_B5_MENUS))
            self.assertEqual(report["sprites_missing"], [])
            self.assertEqual(
                len(report["sprites_loaded"]), len(screens_case.REQUIRED_SCREEN_SPRITES)
            )
            self.assertEqual(
                len(report["known_missing_diagnostics"]),
                len(screens_case.KNOWN_MISSING_SCREEN_SPRITES),
            )

    def test_carried_four_module_gui_textures_and_missing_asset_diagnostics(self):
        src = _upstream_mekanism_src()
        if src is None:
            self.skipTest("MEKANISM_SRC not present in offline environment")
        import carry_over

        with TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            out = tmp_path / "mods"
            inv = tmp_path / "inv.json"
            inv.write_text(json.dumps({"mekanism": {"item": {"java_registry": "present", "rows": []}}}))
            with patch.multiple(carry_over, SRC=src, OUT=out, REGISTRY_INVENTORY=inv), \
                    contextlib.redirect_stdout(io.StringIO()):
                carry_over.Carry(False).run()

            report = screens_case.audit_screen_assets(out, REPO)
            self.assertEqual(report["menus_missing"], [], report)
            self.assertEqual(report["sprites_missing"], [], report)
            self.assertGreater(report["gui_texture_count"], 200)
            self.assertEqual(
                len(report["known_missing_diagnostics"]),
                len(screens_case.KNOWN_MISSING_SCREEN_SPRITES),
            )


if __name__ == "__main__":
    unittest.main()
