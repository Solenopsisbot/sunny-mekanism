"""P47 simple generator PA sandbox vectors: case table against Java and shipped menus.

Runs without a game, a Java checkout or prepared resources. Expected values come from Java
(`mekanism-src@ae01d09a2753`):

* `TileEntityBioGenerator.java:73-80`: fuel (17, 35), energy (143, 35); `data_slots = 10`.
* `TileEntityGasGenerator.java:67-74`: fuel (17, 35), energy (143, 35); `data_slots = 11`.
* `TileEntityHeatGenerator.java:107-117`: fuel (17, 35), energy (143, 35); `data_slots = 16`.
* `TileEntitySolarGenerator.java:52-56`: energy (143, 35); `data_slots = 7`.
* `TileEntityAdvancedSolarGenerator.java`: inherits `TileEntitySolarGenerator`; `data_slots = 7`.
* `TileEntityWindGenerator.java:48-52`: energy (143, 35); `data_slots = 7`.
* `GeneratorsContainerTypes.java`: all six declare `.armorSideBar(-20, 11, 0)` (`player_equipment: true`)
  and carry no `component_upgrade` window.
"""
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest

PA = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PA))

from region import Number, handler, verify_storage  # noqa: E402
from runner_source import MODS, discover, installed, stage_packages  # noqa: E402

# block id -> (handlers [(kind, gui_x, gui_y), ...], data_slots)
JAVA = {
    "mekanismgenerators:bio_generator": (
        [("fuel", 17, 35), ("energy", 143, 35)],
        10,
    ),
    "mekanismgenerators:gas_burning_generator": (
        [("fuel", 17, 35), ("energy", 143, 35)],
        11,
    ),
    "mekanismgenerators:heat_generator": (
        [("fuel", 17, 35), ("energy", 143, 35)],
        16,
    ),
    "mekanismgenerators:solar_generator": (
        [("energy", 143, 35)],
        7,
    ),
    "mekanismgenerators:advanced_solar_generator": (
        [("energy", 143, 35)],
        7,
    ),
    "mekanismgenerators:wind_generator": (
        [("energy", 143, 35)],
        7,
    ),
}

EXPECTED_NAMES = {f"generators-{block.split(':')[1]}": block for block in JAVA}
MENUS = (
    PA.parents[2]
    / "mekanism-generators-mod"
    / "data"
    / "mekanismgenerators"
    / "sunrise"
    / "menu"
)


def generator_cases():
    return {
        name: case
        for name, (case, _) in discover().items()
        if name.startswith("generators-")
    }


def indices(rows):
    return sorted(row["Slot"].value for row in rows)


class GeneratorCases(unittest.TestCase):
    def test_discovers_all_six_simple_generators_with_core_and_addon_mods(self):
        cases = generator_cases()
        self.assertEqual(sorted(cases), sorted(EXPECTED_NAMES))
        for name, block in EXPECTED_NAMES.items():
            case = cases[name]
            self.assertEqual(case.block, block)
            self.assertEqual(case.upgrades, ())
            self.assertEqual(
                tuple(installed(case, name)),
                ("mekanism", "mekanismgenerators"),
            )

    def test_handler_indices_and_sparse_coverage_match_java(self):
        cases = generator_cases()
        for name, block in EXPECTED_NAMES.items():
            java_slots, _ = JAVA[block]
            slot_indices = indices(cases[name].handlers)
            self.assertTrue(slot_indices, f"{name}: must seed at least one row")
            for idx in slot_indices:
                self.assertGreaterEqual(idx, 0)
                self.assertLess(idx, len(java_slots), f"{name}: slot {idx} out of range")
        # Two-slot sparse coverage: slot 0 only, slot 1 only, and both slots.
        self.assertEqual(indices(cases["generators-bio_generator"].handlers), [0])
        self.assertEqual(
            indices(cases["generators-gas_burning_generator"].handlers), [1]
        )
        self.assertEqual(indices(cases["generators-heat_generator"].handlers), [0, 1])

    def test_shipped_menus_match_java_slot_and_data_slot_counts(self):
        for block, (java_slots, data_slots) in JAVA.items():
            name = block.split(":")[1]
            path = MENUS / f"{name}.json"
            self.assertTrue(path.is_file(), path)
            menu = json.loads(path.read_text())
            self.assertEqual(menu["slots"], len(java_slots), f"{name}: slots")
            self.assertEqual(menu["data_slots"], data_slots, f"{name}: data_slots")
            self.assertTrue(menu.get("player_equipment"), f"{name}: armor sidebar")
            self.assertNotIn("block_slots", menu, f"{name}: no upgrade offset")

    def test_stage_packages_stages_core_addon_and_shipped_menus(self):
        cases = generator_cases()
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for mod in ("mekanism", "mekanismgenerators"):
                _, folder = MODS[mod]
                for subdir in ("assets", "data"):
                    (root / folder / subdir).mkdir(parents=True)
                (root / folder / "data/carried-marker").write_text(folder)
            for name, case in cases.items():
                dest = root / f"staged-{name}"
                stage_packages(dest, root, name, case)
                menu_name = case.block.split(":")[1] + ".json"
                staged_menu = (
                    dest
                    / "mekanismgenerators"
                    / "data/mekanismgenerators/sunrise/menu"
                    / menu_name
                )
                self.assertEqual(
                    staged_menu.read_bytes(),
                    (MENUS / menu_name).read_bytes(),
                    name,
                )
                self.assertTrue((dest / "mekanism/sunrise-mod.toml").is_file())
                self.assertTrue(
                    (dest / "mekanismgenerators/sunrise-mod.toml").is_file()
                )
                self.assertTrue((dest / "pa_observer/sunrise-mod.toml").is_file())

    def test_verify_storage_enforces_sparse_items_and_absent_upgrade_window(self):
        case = generator_cases()["generators-gas_burning_generator"]
        entity = {
            "id": case.block,
            "Items": [handler(1, "minecraft:iron_ingot", 2)],
        }
        verify_storage(entity, case.handlers, case.upgrades)
        # An unexpected slot 0 breaks the sparse expectation.
        entity_extra = {
            "id": case.block,
            "Items": [
                handler(0, "minecraft:stone", 1),
                handler(1, "minecraft:iron_ingot", 2),
            ],
        }
        with self.assertRaises(AssertionError):
            verify_storage(entity_extra, case.handlers, case.upgrades)
        # An unexpected upgrade row fails because simple generators have no upgrade window.
        entity_upgrade = {
            "id": case.block,
            "Items": [handler(1, "minecraft:iron_ingot", 2)],
            "component_upgrade": {
                "items": [
                    {
                        "container": Number("b", 0),
                        "stored": {
                            "type": {
                                "id": "minecraft:iron_ingot",
                                "count": Number("i", 1),
                            },
                            "amount": Number("q", 1),
                        },
                    }
                ]
            },
        }
        with self.assertRaises(AssertionError):
            verify_storage(entity_upgrade, case.handlers, case.upgrades)


if __name__ == "__main__":
    unittest.main()
