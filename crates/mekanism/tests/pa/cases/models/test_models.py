"""P83 offline PA unit tests for models & BERs — discovery, Java oracles, and 4-mod asset audit.

Runs with Python's standard library only (no game binary or `.local/` resources).
When `MEKANISM_SRC` (or `./mekanism-src`) is present, also runs `tools/carry_over.py`
into a temporary directory to audit every carried model, texture, atlas, and `robit_skin` across all
four modules (`mekanism`, `mekanismgenerators`, `mekanismtools`, `mekanismadditions`) alongside exact
B11 withheld diagnostics.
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

import case as models_case  # noqa: E402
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
    "models-dynamic-tank-and-multiblocks",
    "models-robit-cube-and-qio",
    "models-additions-balloons-and-babies",
)


def _upstream_mekanism_src():
    env = os.environ.get("MEKANISM_SRC")
    if env and Path(env).is_dir():
        return Path(env)
    candidate = REPO / "mekanism-src"
    if candidate.is_dir():
        return candidate
    return None


class ModelsPACases(unittest.TestCase):
    def test_auto_discovers_all_model_cases_and_stages_four_mod_set(self):
        discovered = discover()
        for name in EXPECTED_CASES:
            self.assertIn(name, discovered)
            entry, observer = discovered[name]
            self.assertIsInstance(entry, Scenario)
            self.assertEqual(observer, CASE_DIR / "observer.rs")
            self.assertTrue(observer.is_file())
            self.assertEqual(tuple(installed(entry, name)), models_case.ALL_FOUR_MODS)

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
                    sorted([*models_case.ALL_FOUR_MODS, "pa_observer"]),
                )
                runner_dest = root / f"runner-{name}"
                stage_runner(runner_dest, name)
                main_rs = (runner_dest / "src/main.rs").read_text()
                self.assertIn(f'Ok("{name}")', main_rs)
                self.assertIn("observer::hooks()", main_rs)

    def test_java_multiblock_and_entity_render_oracles(self):
        self.assertEqual(models_case.FISSION_GLOW_ARGB, 0x9976_E0EC)
        self.assertEqual(models_case.FUSION_CORE_ORIGIN, (0.5, -1.5, 0.5))
        self.assertEqual(models_case.FUSION_CORE_COUNT, 3)
        self.assertEqual(models_case.TURBINE_BASE_SPEED, 512.0)
        self.assertEqual(models_case.FLAME_LIFESPAN_TICKS, 80)

    def test_synthetic_four_module_model_asset_audit(self):
        with TemporaryDirectory() as tmp:
            carried = Path(tmp) / "carried"
            for ref in models_case.REQUIRED_MODEL_ASSETS:
                p = models_case._asset_path(carried, ref)
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_bytes(b"ok")
            for folder, rel in models_case.REQUIRED_VANILLA_ATLAS_OVERRIDES:
                p = carried / folder / rel
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text("{}")

            report = models_case.audit_model_assets(carried, REPO)
            self.assertEqual(report["required_missing"], [])
            self.assertEqual(report["atlases_missing"], [])
            self.assertEqual(len(report["required_loaded"]), len(models_case.REQUIRED_MODEL_ASSETS))
            self.assertEqual(
                len(report["atlases_present"]), len(models_case.REQUIRED_VANILLA_ATLAS_OVERRIDES)
            )
            self.assertGreater(report["total_textures"], 0)

    def test_carried_four_module_models_textures_atlases_and_b11_diagnostics(self):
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

            report = models_case.audit_model_assets(out, REPO)
            self.assertEqual(report["required_missing"], [], report)
            self.assertEqual(report["atlases_missing"], [], report)
            miner = out / "mekanism/assets/mekanism/blockstates/digital_miner.json"
            variants = json.loads(miner.read_text())["variants"]
            for facing in ("north", "south", "west", "east"):
                selector = variants[f"active=true,facing={facing}"]["sunrise:select"]
                self.assertEqual(selector["property"], "mekanism:holiday_selector")
                self.assertCountEqual([v["when"] for v in selector["cases"]], ["AprilFools", "May4"])
                for case in selector["cases"]:
                    self.assertEqual(case["apply"].get("y", 0), selector["fallback"].get("y", 0))
            self.assertEqual(report["robit_skin_count"], models_case.EXPECTED_ROBIT_SKIN_JSONS)
            self.assertEqual(
                report["withheld_b11_blockstates"],
                models_case.EXPECTED_WITHHELD_DYNAMIC_BLOCKSTATES,
            )
            self.assertEqual(
                report["withheld_gen_items"], models_case.EXPECTED_WITHHELD_GENERATORS_ITEMS
            )
            self.assertEqual(report["outside_glsl_shaders"], 4)
            # Every module has real carried PNG textures.
            for mod in ("mekanism", "mekanism_generators", "mekanism_tools", "mekanism_additions"):
                self.assertGreater(report["texture_counts"][mod], 0, mod)
            self.assertEqual(report["total_textures"], 1388)


if __name__ == "__main__":
    unittest.main()
