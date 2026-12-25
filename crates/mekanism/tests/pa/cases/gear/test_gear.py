"""P83 offline PA unit tests for gear/HUD/shields — discovery, Java oracles, and asset audit.

Runs with Python's standard library only (no game binary or `.local/` resources).
When `MEKANISM_SRC` (or `./mekanism-src`) is present, also runs `tools/carry_over.py`
into a temporary directory to verify real carried HUD sprites, MekaSuit/gear textures, shield models,
keybind translation keys, and exact missing-asset diagnostics.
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

import case as gear_case  # noqa: E402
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
    "gear-mekasuit-hud-and-keys",
    "gear-tools-shield-and-glow-armor",
    "gear-jetpack-runners-and-scuba",
)


def _upstream_mekanism_src():
    env = os.environ.get("MEKANISM_SRC")
    if env and Path(env).is_dir():
        return Path(env)
    candidate = REPO / "mekanism-src"
    if candidate.is_dir():
        return candidate
    return None


class GearPACases(unittest.TestCase):
    def test_auto_discovers_all_gear_cases_and_stages_four_mod_set(self):
        discovered = discover()
        for name in EXPECTED_CASES:
            self.assertIn(name, discovered)
            entry, observer = discovered[name]
            self.assertIsInstance(entry, Scenario)
            self.assertEqual(observer, CASE_DIR / "observer.rs")
            self.assertTrue(observer.is_file())
            self.assertEqual(tuple(installed(entry, name)), gear_case.ALL_FOUR_MODS)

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
                    sorted([*gear_case.ALL_FOUR_MODS, "pa_observer"]),
                )
                runner_dest = root / f"runner-{name}"
                stage_runner(runner_dest, name)
                main_rs = (runner_dest / "src/main.rs").read_text()
                self.assertIn(f'Ok("{name}")', main_rs)
                self.assertIn("observer::hooks()", main_rs)

    def test_java_hud_keybind_and_glow_armor_oracles(self):
        self.assertEqual(gear_case.HUD_LAYER_COUNT, 4)
        self.assertEqual(gear_case.KEYBIND_COUNT, 10)
        self.assertEqual(len(gear_case.REQUIRED_KEYBIND_LANG_KEYS), 10)
        self.assertEqual(gear_case.GLOW_ARMOR_FULL_BRIGHT, 61680)

    def test_synthetic_gear_asset_audit(self):
        with TemporaryDirectory() as tmp:
            carried = Path(tmp) / "carried"
            for ref in (*gear_case.REQUIRED_HUD_SPRITES, *gear_case.REQUIRED_GEAR_ASSETS):
                p = gear_case._asset_path(carried, ref)
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_bytes(b"ok")
            en_us = carried / "mekanism/assets/mekanism/lang/en_us.json"
            en_us.parent.mkdir(parents=True, exist_ok=True)
            en_us.write_text(json.dumps({k: k for k in gear_case.REQUIRED_KEYBIND_LANG_KEYS}))

            report = gear_case.audit_gear_assets(carried, REPO)
            self.assertEqual(report["hud_missing"], [])
            self.assertEqual(report["gear_missing"], [])
            self.assertEqual(report["keybinds_missing"], [])
            self.assertEqual(len(report["hud_loaded"]), len(gear_case.REQUIRED_HUD_SPRITES))
            self.assertEqual(len(report["gear_loaded"]), len(gear_case.REQUIRED_GEAR_ASSETS))
            self.assertEqual(len(report["keybinds_present"]), 10)
            self.assertEqual(len(report["diagnostics"]), len(gear_case.KNOWN_GEAR_ASSET_DIAGNOSTICS))

    def test_carried_four_module_gear_hud_shields_and_keybinds(self):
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

            report = gear_case.audit_gear_assets(out, REPO)
            self.assertEqual(report["hud_missing"], [], report)
            self.assertEqual(report["gear_missing"], [], report)
            self.assertEqual(report["keybinds_missing"], [], report)
            tools = out / "mekanism_tools/assets/mekanismtools"
            palettes = carry_over.PREPARED / "data/minecraft/trim_material"
            vanilla = {"minecraft:" + p.stem for p in palettes.glob("*.json")}
            if vanilla:
                self.assertEqual(report["withheld_trimmed_armor"], 0)
                materials = vanilla | {
                    "mekanism:" + p.stem for p in
                    (out / "mekanism/data/mekanism/trim_material").glob("*.json")
                }
                for metal in ("bronze", "lapis_lazuli", "osmium", "refined_glowstone",
                              "refined_obsidian", "steel"):
                    for slot in ("helmet", "chestplate", "leggings", "boots"):
                        name = f"{metal}_{slot}"
                        node = json.loads((tools / f"items/{name}.json").read_text())["model"]
                        self.assertEqual(node["property"], "minecraft:trim_material")
                        self.assertEqual(node["fallback"]["model"], f"mekanismtools:item/{name}")
                        self.assertCountEqual([v["when"] for v in node["cases"]], materials)
                        for variant in node["cases"]:
                            model = variant["model"]["model"].removeprefix("mekanismtools:")
                            self.assertTrue((tools / f"models/{model}.json").is_file(), model)
            else:
                self.assertEqual(report["withheld_trimmed_armor"], 24)
            self.assertEqual(len(report["diagnostics"]), len(gear_case.KNOWN_GEAR_ASSET_DIAGNOSTICS))


if __name__ == "__main__":
    unittest.main()
