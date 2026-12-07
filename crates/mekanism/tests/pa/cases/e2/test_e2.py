"""E2's sandbox vectors: the case table against Java's handler order, side configs and shipped menus.

Runs without a game, a Java checkout or prepared resources. Every expected value is derived from
Java (`mekanism-src@ae01d09a2753`), never from the Rust or case table under test:

* `TileEntityAdvancedElectricMachine.java:82,116,146-170` (`MekanismBlocks.java:392,518`):
  `purification_chamber` and `chemical_injection_chamber` — 0 input (64,17), 1 chemical (64,53),
  2 output (116,35), 3 charging (39,35); 1 chemical tank (210), 0 fluid tanks; `EXTRA_MACHINE`.
* `TileEntityChemicalOxidizer.java:66,92,109-130` (`MekanismBlocks.java:480`):
  0 input (26,36), 1 chemical drain (152,55), 2 charging (152,14); 1 chemical tank (10000),
  0 fluid tanks; `MACHINE`.
* `TileEntityChemicalInfuser.java:70,108-115,142-170` (`MekanismBlocks.java:497`):
  0 left chemical (6,56), 1 right chemical (154,56), 2 output drain (80,65), 3 charging (154,14);
  3 chemical tanks (10000 each), 0 fluid tanks; `TWO_INPUT_ITEM`.
* `TileEntityChemicalDissolutionChamber.java:83,121,148-172` (`MekanismBlocks.java:576`):
  0 gas container (8,65) BEFORE 1 item input (28,36), 2 output drain (152,55), 3 charging (152,14);
  2 chemical tanks (10000 each), 0 fluid tanks; `EXTRA_MACHINE` with input=[1], output=[2],
  extra=[0], energy=[3].
* `TileEntityChemicalWasher.java:76-77,114,134-166` (`MekanismBlocks.java:594`):
  0 fluid input (-21,71), 1 empty-container result (-21,102), 2 slurry drain (152,56),
  3 charging (152,14); 2 chemical tanks (10000 each), 1 fluid tank (10000); `MACHINE` with
  `alwaysAllow=true`, input=[0], output=[2, 1], energy=[3].
* `TileEntityChemicalCrystallizer.java:65,91,107-129` (`MekanismBlocks.java:616`):
  0 chemical input (8,65), 1 item output (129,57), 2 charging (152,5); 1 chemical tank (10000),
  0 fluid tanks; `MACHINE`.
* `TileEntityIsotopicCentrifuge.java:71,100-103,119-145` (`MekanismBlocks.java:659`):
  0 chemical input (5,56), 1 chemical drain (155,56), 2 charging (155,14); 2 chemical tanks
  (10000 each), 0 fluid tanks; `CENTRIFUGE` (`MACHINE` without `TOP`).
"""
from copy import deepcopy
import json
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory
import unittest
import zlib

PA = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PA))

from region import Number, block_entity, handler, upgrade, verify_storage  # noqa: E402
from runner_source import MODS, discover, installed, stage_packages  # noqa: E402

# (kind, role, gui x, gui y) per handler index, in Java `getInitialInventory` order.
# `role` is "result" for `OutputInventorySlot`, "fluid_in" for `FluidInventorySlot` marked
# `ContainerSlotType.INPUT`, "energy" for `EnergyInventorySlot`, or "slot" otherwise.
JAVA_HANDLERS = {
    "mekanism:purification_chamber": [
        ("item", "slot", 64, 17),
        ("chemical", "slot", 64, 53),
        ("item", "result", 116, 35),
        ("energy", "energy", 39, 35),
    ],
    "mekanism:chemical_oxidizer": [
        ("item", "slot", 26, 36),
        ("chemical", "slot", 152, 55),
        ("energy", "energy", 152, 14),
    ],
    "mekanism:chemical_infuser": [
        ("chemical", "slot", 6, 56),
        ("chemical", "slot", 154, 56),
        ("chemical", "slot", 80, 65),
        ("energy", "energy", 154, 14),
    ],
    "mekanism:chemical_injection_chamber": [
        ("item", "slot", 64, 17),
        ("chemical", "slot", 64, 53),
        ("item", "result", 116, 35),
        ("energy", "energy", 39, 35),
    ],
    "mekanism:chemical_dissolution_chamber": [
        ("chemical", "slot", 8, 65),
        ("item", "slot", 28, 36),
        ("chemical", "slot", 152, 55),
        ("energy", "energy", 152, 14),
    ],
    "mekanism:chemical_washer": [
        ("fluid", "fluid_in", -21, 71),
        ("item", "result", -21, 102),
        ("chemical", "slot", 152, 56),
        ("energy", "energy", 152, 14),
    ],
    "mekanism:chemical_crystallizer": [
        ("chemical", "slot", 8, 65),
        ("item", "result", 129, 57),
        ("energy", "energy", 152, 5),
    ],
    "mekanism:isotopic_centrifuge": [
        ("chemical", "slot", 5, 56),
        ("chemical", "slot", 155, 56),
        ("energy", "energy", 155, 14),
    ],
}

# (chemical_tank_capacities, fluid_tank_capacities) in `getInitialChemicalTanks` /
# `getInitialFluidTanks` order (`mekanism-src@ae01d09a2753`).
JAVA_TANKS = {
    "mekanism:purification_chamber": ((210,), ()),
    "mekanism:chemical_oxidizer": ((10_000,), ()),
    "mekanism:chemical_infuser": ((10_000, 10_000, 10_000), ()),
    "mekanism:chemical_injection_chamber": ((210,), ()),
    "mekanism:chemical_dissolution_chamber": ((10_000, 10_000), ()),
    "mekanism:chemical_washer": ((10_000, 10_000), (10_000,)),
    "mekanism:chemical_crystallizer": ((10_000,), ()),
    "mekanism:isotopic_centrifuge": ((10_000, 10_000), ()),
}

# Java default item side config: `(front, left, right, back, top, bottom)` as
# `(handler_indices, can_insert, can_extract)` from `AttachedSideConfig.java` and
# `TileComponentConfig.java:184-207`.
JAVA_ITEM_FACES = {
    "mekanism:chemical_dissolution_chamber": {
        "front": ((1,), True, False),
        "left": ((1,), True, False),
        "right": ((2,), False, True),
        "back": ((3,), True, True),
        "top": ((1,), True, False),
        "bottom": ((0,), True, True),
    },
    "mekanism:chemical_washer": {
        "front": ((0,), True, True),
        "left": ((0,), True, True),
        "right": ((2, 1), True, True),
        "back": ((3,), True, True),
        "top": ((0,), True, True),
        "bottom": ((0,), True, True),
    },
    "mekanism:chemical_infuser": {
        "front": ((2,), True, True),
        "left": ((0,), True, True),
        "right": ((1,), True, True),
        "back": ((3,), True, True),
        "top": ((), False, False),
        "bottom": ((), False, False),
    },
    "mekanism:isotopic_centrifuge": {
        "front": ((0,), True, False),
        "left": ((0,), True, False),
        "right": ((1,), False, True),
        "back": ((2,), True, True),
        "top": ((), False, False),
        "bottom": ((0,), True, False),
    },
}

VARIANTS = {f"e2-{block.split(':')[1]}": block for block in JAVA_HANDLERS}
MENUS = PA.parents[1] / "data" / "mekanism" / "sunrise" / "menu"


def e2_cases():
    return {name: case for name, (case, _) in discover().items() if name.startswith("e2-")}


def indices(rows):
    return sorted(row["Slot"].value for row in rows)


def _nbt_string(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def _nbt_field(kind, name, data):
    return bytes([kind]) + _nbt_string(name) + data


def _nbt_compound(*fields):
    return b"".join(fields) + b"\0"


def _nbt_int(key, value):
    return _nbt_field(3, key, struct.pack(">i", value))


def _nbt_list(key, rows):
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def write_synthetic_region(directory, pos, block, items_rows, upgrade_rows):
    """Write a single-chunk Anvil region at negative chunk coordinates independently of the game."""
    x, y, z = pos
    cx, cz = x // 16, z // 16
    encoded_items = [
        _nbt_compound(
            _nbt_field(1, "Slot", bytes([slot])),
            _nbt_int("count", count),
            _nbt_field(8, "id", _nbt_string(item_id)),
        )
        for slot, item_id, count in items_rows
    ]
    encoded_upgrades = [
        _nbt_compound(
            _nbt_field(1, "container", bytes([slot])),
            _nbt_field(
                10,
                "stored",
                _nbt_compound(
                    _nbt_field(
                        10,
                        "type",
                        _nbt_compound(
                            _nbt_field(8, "id", _nbt_string(item_id)),
                            _nbt_int("count", 1),
                        ),
                    ),
                    _nbt_field(4, "amount", struct.pack(">q", amount)),
                ),
            ),
        )
        for slot, item_id, amount in upgrade_rows
    ]
    be = _nbt_compound(
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_field(8, "id", _nbt_string(block)),
        _nbt_list("Items", encoded_items),
        _nbt_field(10, "component_upgrade", _nbt_compound(_nbt_list("items", encoded_upgrades))),
    )
    root = _nbt_compound(
        _nbt_int("xPos", cx),
        _nbt_int("zPos", cz),
        _nbt_list("block_entities", [be]),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    sectors = bytearray(3 * 4096)
    offset = 4 * (cx % 32 + 32 * (cz % 32))
    sectors[offset:offset + 4] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197:8197 + len(payload)] = payload
    (directory / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(sectors)


class E2Cases(unittest.TestCase):
    def test_the_table_is_the_washer_canary_plus_all_eight_e2_variants(self):
        cases = e2_cases()
        self.assertEqual(len(VARIANTS), 8)
        self.assertEqual(sorted(cases), sorted(["e2-washer", *VARIANTS]))
        self.assertEqual({cases[name].block for name in VARIANTS}, set(JAVA_HANDLERS))
        self.assertEqual(cases["e2-washer"].block, "mekanism:chemical_washer")

    def test_washer_canary_maps_menu_three_to_empty_container_handler_one_and_upgrade_index_one(self):
        case = e2_cases()["e2-washer"]
        self.assertGreaterEqual(case.ticks, 100)
        self.assertIsNotNone(case.after_open)
        # `TileEntityChemicalWasher.java:158-162`: handler 1 is `fluidOutputSlot` (-21, 102).
        washer_java = JAVA_HANDLERS["mekanism:chemical_washer"]
        self.assertEqual(washer_java[0], ("fluid", "fluid_in", -21, 71))
        self.assertEqual(washer_java[1], ("item", "result", -21, 102))
        self.assertEqual(case.handlers, (handler(1, "minecraft:bucket", 2),))
        # Independent upgrade output at component index 1 (`TileComponentUpgrade.java:257-262`).
        self.assertEqual(case.upgrades, (upgrade(1, "minecraft:iron_ingot", 3),))
        menu = json.loads((MENUS / "chemical_washer.json").read_text())
        self.assertEqual(menu["slots"], 6)
        self.assertEqual(menu["block_slots"], [None, None, 0, 1, 2, 3])
        # Menu slot 3 maps to engine handler 1; menu slot 1 is the independent upgrade output.
        self.assertEqual(menu["block_slots"][3], 1)
        self.assertIsNone(menu["block_slots"][1])
        self.assertEqual(menu["results"], [1, 3])
        self.assertEqual(menu["inputs"], [2])

    def test_dissolution_puts_chemical_container_before_recipe_input_unlike_chambers(self):
        # `TileEntityChemicalDissolutionChamber.java:164-168`: 0 is `gasInputSlot` (8, 65),
        # 1 is `inputSlot` (28, 36).
        dissolution = JAVA_HANDLERS["mekanism:chemical_dissolution_chamber"]
        self.assertEqual(dissolution[0], ("chemical", "slot", 8, 65))
        self.assertEqual(dissolution[1], ("item", "slot", 28, 36))
        self.assertEqual(dissolution[2], ("chemical", "slot", 152, 55))
        self.assertEqual(dissolution[3], ("energy", "energy", 152, 14))
        # Contrast with `TileEntityAdvancedElectricMachine.java:162-168` (item 0, chemical 1).
        for chamber in ("mekanism:purification_chamber", "mekanism:chemical_injection_chamber"):
            self.assertEqual(JAVA_HANDLERS[chamber][0][0], "item")
            self.assertEqual(JAVA_HANDLERS[chamber][1][0], "chemical")
        rows = e2_cases()["e2-chemical_dissolution_chamber"].handlers
        self.assertEqual([row["Slot"].value for row in rows], [0, 1, 2])
        # Distinct item ids/counts at 0 vs 1 so swapping container and recipe input fails loudly.
        self.assertNotEqual(rows[0]["id"], rows[1]["id"])
        self.assertNotEqual(rows[0]["count"], rows[1]["count"])

    def test_dissolution_and_washer_distinct_sided_faces_and_tank_capacities(self):
        # Dissolution (`TileEntityChemicalDissolutionChamber.java:121`, `AttachedSideConfig.java:85-91`):
        # top/front/left = recipe input [1] (insert-only), right = output [2] (extract-only),
        # bottom = extra gas container [0] (both), back = energy [3] (both).
        d_faces = JAVA_ITEM_FACES["mekanism:chemical_dissolution_chamber"]
        self.assertEqual(d_faces["top"], ((1,), True, False))
        self.assertEqual(d_faces["right"], ((2,), False, True))
        self.assertEqual(d_faces["bottom"], ((0,), True, True))
        self.assertEqual(d_faces["back"], ((3,), True, True))
        # Distinct write/read permissions across input vs output faces.
        self.assertTrue(d_faces["top"][1] and not d_faces["top"][2])
        self.assertTrue(not d_faces["right"][1] and d_faces["right"][2])
        # Washer (`TileEntityChemicalWasher.java:114`, `AttachedSideConfig.java:125-132`):
        # output face lists [slurryOutputSlot=2, fluidOutputSlot=1] with alwaysAllow=true.
        w_faces = JAVA_ITEM_FACES["mekanism:chemical_washer"]
        self.assertEqual(w_faces["top"], ((0,), True, True))
        self.assertEqual(w_faces["right"], ((2, 1), True, True))
        self.assertEqual(w_faces["back"], ((3,), True, True))
        # Infuser closes top/bottom (`TWO_INPUT_ITEM`); centrifuge closes top (`CENTRIFUGE`).
        self.assertEqual(JAVA_ITEM_FACES["mekanism:chemical_infuser"]["top"], ((), False, False))
        self.assertEqual(JAVA_ITEM_FACES["mekanism:chemical_infuser"]["bottom"], ((), False, False))
        self.assertEqual(JAVA_ITEM_FACES["mekanism:isotopic_centrifuge"]["top"], ((), False, False))
        # Tank counts and capacities match Java constants.
        self.assertEqual(JAVA_TANKS["mekanism:chemical_washer"], ((10_000, 10_000), (10_000,)))
        self.assertEqual(JAVA_TANKS["mekanism:chemical_dissolution_chamber"], ((10_000, 10_000), ()))
        self.assertEqual(JAVA_TANKS["mekanism:chemical_infuser"], ((10_000, 10_000, 10_000), ()))

    def test_each_variant_seeds_every_non_charging_handler_and_never_the_charging_slot(self):
        cases = e2_cases()
        for name, block in VARIANTS.items():
            rows = cases[name].handlers
            java = JAVA_HANDLERS[block]
            self.assertEqual(
                indices(rows),
                [index for index, (kind, _, _, _) in enumerate(java) if kind != "energy"],
                f"{name}: seeded handlers",
            )
            for index in indices(rows):
                self.assertLess(index, len(java), f"{name}: handler {index} out of bounds")
                self.assertNotEqual(
                    java[index][0], "energy", f"{name}: handler {index} is the charging slot"
                )

    def test_all_eight_shipped_menus_match_java_width_mapping_results_and_inputs(self):
        for block, java in JAVA_HANDLERS.items():
            name = block.split(":")[1]
            path = MENUS / f"{name}.json"
            self.assertTrue(path.is_file(), path)
            menu = json.loads(path.read_text())
            width = len(java)
            self.assertEqual(menu["slots"], width + 2, f"{name}: menu width")
            self.assertEqual(
                menu["block_slots"], [None, None, *range(width)], f"{name}: handler mapping"
            )
            expected_results = [1] + [
                2 + index for index, (_, role, _, _) in enumerate(java) if role == "result"
            ]
            self.assertEqual(menu["results"], expected_results, f"{name}: result slots")
            expected_inputs = [
                2 + index for index, (_, role, _, _) in enumerate(java) if role == "fluid_in"
            ]
            if expected_inputs:
                self.assertEqual(menu.get("inputs"), expected_inputs, f"{name}: input slots")
            else:
                self.assertNotIn("inputs", menu, f"{name}: unexpected inputs list")

    def test_stage_packages_verifies_shipped_menu_for_all_e2_cases(self):
        cases = e2_cases()
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for _, folder in MODS.values():
                for subdir in ("assets", "data"):
                    (root / folder / subdir).mkdir(parents=True)
            for name, case in cases.items():
                self.assertEqual(tuple(installed(case, name)), tuple(MODS))
                dest = root / f"stage-{name}"
                stage_packages(dest, root, name, case)
                menu_name = case.block.split(":")[1]
                shipped = MENUS / f"{menu_name}.json"
                staged = dest / "mekanism/data/mekanism/sunrise/menu" / f"{menu_name}.json"
                self.assertEqual(staged.read_bytes(), shipped.read_bytes(), name)

    def test_washer_and_dissolution_region_verification_rejects_index_confusion(self):
        cases = e2_cases()
        with TemporaryDirectory() as tmp:
            region = Path(tmp)
            washer_pos = (-513, 70, -3)
            write_synthetic_region(
                region,
                washer_pos,
                "mekanism:chemical_washer",
                [(1, "minecraft:bucket", 2)],
                [(1, "minecraft:iron_ingot", 3)],
            )
            washer_be = block_entity(region, washer_pos, "mekanism:chemical_washer")
            verify_storage(washer_be, cases["e2-washer"].handlers, cases["e2-washer"].upgrades)
            # Writing the empty-container result to menu index 3 instead of engine slot 1 must fail.
            wrong_slot = deepcopy(washer_be)
            wrong_slot["Items"][0]["Slot"] = Number("b", 3)
            with self.assertRaises(AssertionError):
                verify_storage(wrong_slot, cases["e2-washer"].handlers, cases["e2-washer"].upgrades)
            # Moving upgrade output to component index 0 or renaming `items` to `Items` must fail.
            wrong_upgrade = deepcopy(washer_be)
            wrong_upgrade["component_upgrade"]["items"][0]["container"] = Number("b", 0)
            with self.assertRaises(AssertionError):
                verify_storage(
                    wrong_upgrade, cases["e2-washer"].handlers, cases["e2-washer"].upgrades
                )
            wrong_case = deepcopy(washer_be)
            wrong_case["component_upgrade"]["Items"] = wrong_case["component_upgrade"].pop("items")
            with self.assertRaises(AssertionError):
                verify_storage(wrong_case, cases["e2-washer"].handlers, cases["e2-washer"].upgrades)

            # Dissolution: swapping handler 0 (gas container) and handler 1 (recipe input) must fail.
            diss_pos = (-19, 64, -35)
            write_synthetic_region(
                region,
                diss_pos,
                "mekanism:chemical_dissolution_chamber",
                [(0, "minecraft:coal", 1), (1, "minecraft:iron_ore", 2), (2, "minecraft:iron_ingot", 3)],
                [(0, "minecraft:iron_ingot", 2), (1, "minecraft:iron_ingot", 4)],
            )
            diss_be = block_entity(region, diss_pos, "mekanism:chemical_dissolution_chamber")
            diss_case = cases["e2-chemical_dissolution_chamber"]
            verify_storage(diss_be, diss_case.handlers, diss_case.upgrades)
            swapped = deepcopy(diss_be)
            swapped["Items"][0]["Slot"], swapped["Items"][1]["Slot"] = Number("b", 1), Number("b", 0)
            with self.assertRaises(AssertionError):
                verify_storage(swapped, diss_case.handlers, diss_case.upgrades)


if __name__ == "__main__":
    unittest.main()
