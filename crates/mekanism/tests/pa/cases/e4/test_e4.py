"""E4's sandbox vectors: all 36 tier-major factory layouts, sparse canaries, and Anvil regions.

Runs without a game, a Java checkout or prepared resources. Every expected value is derived
independently from Java (`mekanism-src@ae01d09a2753`), never from the Rust or case table under test:

* `MekanismBlocks.java:209-213`: tier-major registration order (`FactoryTier.VALUES` ×
  `FactoryType.VALUES`), 4 tiers × 9 kinds = 36 factory blocks.
* `FactoryTier.java:17-20`: `basic`=3, `advanced`=5, `elite`=7, `ultimate`=9 processes.
* `TileEntityItemToItemFactory.java:46-69`, `TileEntitySawingFactory.java:92-119, 171`:
  `baseX = (55, 35, 29, 27)`, `baseXMult = (38, 26, 19, 19)`, input at `(x, 13)`, output at
  `(x, 57)`, sawing secondary output at `(x, 77)`.
* `TileEntityCombiningFactory.java:78-87`,
  `TileEntityItemStackChemicalToItemStackFactory.java:133-157`: shared extra / chemical slot at
  `(7, 57)`; chemical tank capacity = `processes * (1000 if infusing else 210)`.
* `TileEntityFactory.java:142-155, 203-215, 527-536`: trailing energy slot at `(7, 13)`, default
  sided config (`ELECTRIC_MACHINE` vs `EXTRA_MACHINE`), and container trackers.
* `MekanismContainerTypes.java:156`, `MekanismTileContainer.java:71-90`,
  `TileComponentUpgrade.java:257-262`: upgrade prefix 2 (component indices 0 and 1) ahead of
  every factory's handler slots.
"""
from copy import deepcopy
import json
from pathlib import Path
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
import zlib

PA = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PA))

from region import Number, block_entity, handler, upgrade, verify_storage  # noqa: E402
from runner_source import MODS, discover, installed, stage_packages  # noqa: E402

# Independent Java tier table (`FactoryTier.java:17-20`, `TileEntityItemToItemFactory.java:47-48`,
# `FactoryContainer.java:27`).
JAVA_TIERS = (
    ("basic", 3, 55, 38),
    ("advanced", 5, 35, 26),
    ("elite", 7, 29, 19),
    ("ultimate", 9, 27, 19),
)

# Independent Java factory kind table (`FactoryType.java:31-39`, `MekanismBlocks.java:1121-1126`):
# (kind, sawing, extra_item, chemical_tank, chem_per_process, error_count, side_config)
JAVA_KINDS = (
    ("smelting", False, False, False, 0, 4, "ELECTRIC_MACHINE"),
    ("enriching", False, False, False, 0, 4, "ELECTRIC_MACHINE"),
    ("crushing", False, False, False, 0, 4, "ELECTRIC_MACHINE"),
    ("compressing", False, True, True, 210, 5, "EXTRA_MACHINE"),
    ("combining", False, True, False, 0, 5, "EXTRA_MACHINE"),
    ("purifying", False, True, True, 210, 5, "EXTRA_MACHINE"),
    ("injecting", False, True, True, 210, 5, "EXTRA_MACHINE"),
    ("infusing", False, True, True, 1000, 5, "EXTRA_MACHINE"),
    ("sawing", True, False, False, 0, 5, "ELECTRIC_MACHINE"),
)

CANARIES = ("e4-sawing", "e4-enriching")
MENUS = PA.parents[1] / "data" / "mekanism" / "sunrise" / "menu"


def java_factory_spec(tier_name, processes, base_x, mult_x, kind_row):
    """Derive exact Java handler slots, menu layout, results, data_slots, and default faces."""
    kind, sawing, extra_slot, chem_tank, chem_per_proc, err_count, side_cfg = kind_row
    handlers = []
    inputs = []
    outputs = []
    for p in range(processes):
        x = base_x + p * mult_x
        in_idx = len(handlers)
        handlers.append(("input", x, 13))
        inputs.append(in_idx)
        out_idx = len(handlers)
        handlers.append(("result", x, 57))
        outputs.append(out_idx)
        if sawing:
            sec_idx = len(handlers)
            handlers.append(("secondary_result", x, 77))
            outputs.append(sec_idx)
    extra_idx = None
    if extra_slot:
        extra_idx = len(handlers)
        handlers.append(("chemical_extra" if chem_tank else "item_extra", 7, 57))
    energy_idx = len(handlers)
    handlers.append(("energy", 7, 13))

    width = len(handlers)
    prefix = 2
    menu_slots = prefix + width
    block_slots = [None, None] + list(range(width))
    results = [1] + [prefix + i for i, (role, _, _) in enumerate(handlers) if "result" in role]
    # `TileEntityFactory.addContainerTrackers` (`TileEntityFactory.java:527-536`):
    # base (9, or 11 with chemical tank) + P progress + P * err_count + 5 tail
    # (`lastUsage` i64 = 2, `sorting` = 1, `ticksRequired` = 1, `hasXpContainment` = 1).
    base_data = 11 if chem_tank else 9
    data_slots = base_data + processes + processes * err_count + 5

    # Default item faces (`AttachedSideConfig.java:236-237`, `TileEntityFactory.java:142-155`).
    bottom_slots = (extra_idx,) if extra_idx is not None else tuple(inputs)
    bottom_extract = extra_idx is not None
    faces = {
        "front": (tuple(inputs), True, False),
        "left": (tuple(inputs), True, False),
        "right": (tuple(outputs), False, True),
        "back": ((energy_idx,), True, True),
        "top": (tuple(inputs), True, False),
        "bottom": (bottom_slots, True, bottom_extract),
    }
    return {
        "block": f"mekanism:{tier_name}_{kind}_factory",
        "name": f"{tier_name}_{kind}_factory",
        "processes": processes,
        "sawing": sawing,
        "extra_idx": extra_idx,
        "energy_idx": energy_idx,
        "chem_capacity": processes * chem_per_proc,
        "side_cfg": side_cfg,
        "handlers": handlers,
        "width": width,
        "menu_slots": menu_slots,
        "block_slots": block_slots,
        "results": results,
        "data_slots": data_slots,
        "faces": faces,
    }


ALL_36_SPECS = [
    java_factory_spec(tier_name, procs, bx, mx, kind_row)
    for tier_name, procs, bx, mx in JAVA_TIERS
    for kind_row in JAVA_KINDS
]


def e4_cases():
    return {name: case for name, (case, _) in discover().items() if name.startswith("e4-")}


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


def write_synthetic_factory_region(
    directory,
    pos,
    block,
    items_rows,
    upgrade_rows,
    sorting=1,
    cache_progress=(),
):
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
    be_fields = [
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_field(8, "id", _nbt_string(block)),
        _nbt_field(1, "sorting", bytes([sorting])),
        _nbt_list("Items", encoded_items),
        _nbt_field(
            10,
            "component_upgrade",
            _nbt_compound(_nbt_list("items", encoded_upgrades)),
        ),
    ]
    for index, ticks in enumerate(cache_progress):
        be_fields.append(_nbt_field(10, f"cache{index}", _nbt_compound(_nbt_int("progress", ticks))))

    be = _nbt_compound(*be_fields)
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


class E4Cases(unittest.TestCase):
    def test_auto_discovery_via_run_py_list_and_all_36_tier_major_variants(self):
        cases = e4_cases()
        expected_variants = [f"e4-{spec['name']}" for spec in ALL_36_SPECS]
        self.assertEqual(len(expected_variants), 36)
        self.assertEqual(list(cases), [*CANARIES, *expected_variants])
        self.assertEqual(cases["e4-sawing"].block, "mekanism:basic_sawing_factory")
        self.assertEqual(cases["e4-enriching"].block, "mekanism:basic_enriching_factory")
        # Tier-major boundaries (`MekanismBlocks.java:209-213`).
        self.assertEqual(expected_variants[0], "e4-basic_smelting_factory")
        self.assertEqual(expected_variants[8], "e4-basic_sawing_factory")
        self.assertEqual(expected_variants[9], "e4-advanced_smelting_factory")
        self.assertEqual(expected_variants[18], "e4-elite_smelting_factory")
        self.assertEqual(expected_variants[27], "e4-ultimate_smelting_factory")
        self.assertEqual(expected_variants[35], "e4-ultimate_sawing_factory")

        out = subprocess.check_output(
            [sys.executable, "-B", str(PA / "run.py"), "--list"], text=True
        )
        listed = set(out.splitlines())
        for name in cases:
            self.assertIn(name, listed, f"{name} missing from run.py --list")

    def test_all_36_shipped_factory_menus_match_java_widths_lanes_extra_energy_and_results(self):
        cases = e4_cases()
        for spec in ALL_36_SPECS:
            name = spec["name"]
            path = MENUS / f"{name}.json"
            self.assertTrue(path.is_file(), f"missing shipped menu {path}")
            menu = json.loads(path.read_text())
            self.assertEqual(menu["slots"], spec["menu_slots"], f"{name}: slots")
            self.assertEqual(menu["data_slots"], spec["data_slots"], f"{name}: data_slots")
            self.assertEqual(menu["block_slots"], spec["block_slots"], f"{name}: block_slots")
            self.assertEqual(menu["results"], spec["results"], f"{name}: results")
            # Upgrade window occupies menu slots 0 and 1 (null in block_slots); upgrade output 1
            # is always the first result slot, independent of handler results (`2..`).
            self.assertIsNone(menu["block_slots"][0], f"{name}: upgrade input")
            self.assertIsNone(menu["block_slots"][1], f"{name}: upgrade output")
            self.assertEqual(menu["results"][0], 1, f"{name}: upgrade output result 1")

            # Verify variant case seeds sparse lanes (middle lane 1 empty, energy slot unseeded,
            # extra slot occupied when present, both upgrade rows seeded).
            variant = cases[f"e4-{name}"]
            self.assertEqual(variant.block, spec["block"])
            self.assertEqual(len(variant.upgrades), 2, f"{name}: 2 upgrade seeds")
            seeded_slots = {row["Slot"].value for row in variant.handlers}
            stride = 3 if spec["sawing"] else 2
            for lane1_slot in range(stride, 2 * stride):
                self.assertNotIn(lane1_slot, seeded_slots, f"{name}: lane 1 must stay empty")
            self.assertNotIn(spec["energy_idx"], seeded_slots, f"{name}: energy slot unseeded")
            if spec["extra_idx"] is not None:
                self.assertIn(spec["extra_idx"], seeded_slots, f"{name}: extra slot seeded")
            if spec["sawing"]:
                # Primary and secondary outputs in lane 0 (1, 2) and last lane.
                self.assertIn(1, seeded_slots)
                self.assertIn(2, seeded_slots)
                last = (spec["processes"] - 1) * 3
                self.assertIn(last + 1, seeded_slots)
                self.assertIn(last + 2, seeded_slots)

    def test_java_sided_face_contracts_across_all_36_factories(self):
        for spec in ALL_36_SPECS:
            name = spec["name"]
            faces = spec["faces"]
            stride = 3 if spec["sawing"] else 2
            expected_inputs = tuple(p * stride for p in range(spec["processes"]))
            expected_outputs = tuple(
                idx
                for p in range(spec["processes"])
                for idx in ((p * 3 + 1, p * 3 + 2) if spec["sawing"] else (p * 2 + 1,))
            )
            self.assertEqual(faces["top"], (expected_inputs, True, False), f"{name}: top")
            self.assertEqual(faces["front"], (expected_inputs, True, False), f"{name}: front")
            self.assertEqual(faces["left"], (expected_inputs, True, False), f"{name}: left")
            self.assertEqual(faces["right"], (expected_outputs, False, True), f"{name}: right")
            self.assertEqual(faces["back"], ((spec["energy_idx"],), True, True), f"{name}: back")
            if spec["extra_idx"] is not None:
                self.assertEqual(spec["side_cfg"], "EXTRA_MACHINE", name)
                self.assertEqual(faces["bottom"], ((spec["extra_idx"],), True, True), f"{name}: bottom")
            else:
                self.assertEqual(spec["side_cfg"], "ELECTRIC_MACHINE", name)
                self.assertEqual(faces["bottom"], (expected_inputs, True, False), f"{name}: bottom")

    def test_sparse_canaries_enforce_empty_lanes_secondary_output_and_upgrade_index_one(self):
        cases = e4_cases()

        # 1. `e4-sawing`: sparse Basic Sawing Factory (width 10, menu 12, results [1,3,4,6,7,9,10]).
        sawing = cases["e4-sawing"]
        self.assertGreaterEqual(sawing.ticks, 400)
        self.assertIsNotNone(sawing.after_open)
        self.assertEqual(
            sawing.handlers,
            (
                handler(0, "minecraft:stone", 1),
                handler(7, "minecraft:oak_planks", 1),
                handler(8, "minecraft:stick", 3),
            ),
        )
        self.assertEqual(sawing.upgrades, (upgrade(1, "minecraft:iron_ingot", 3),))
        saw_menu = json.loads((MENUS / "basic_sawing_factory.json").read_text())
        self.assertEqual(saw_menu["slots"], 12)
        self.assertEqual(saw_menu["data_slots"], 32)
        self.assertEqual(saw_menu["block_slots"][9], 7)
        self.assertEqual(saw_menu["block_slots"][10], 8)
        self.assertEqual(saw_menu["results"], [1, 3, 4, 6, 7, 9, 10])

        # 2. `e4-enriching`: sparse Basic Enriching Factory (width 7, menu 9, results [1,3,5,7]).
        enriching = cases["e4-enriching"]
        self.assertGreaterEqual(enriching.ticks, 400)
        self.assertIsNotNone(enriching.after_open)
        self.assertEqual(enriching.handlers, (handler(5, "minecraft:clay_ball", 2),))
        self.assertEqual(enriching.upgrades, (upgrade(1, "minecraft:iron_ingot", 3),))
        enr_menu = json.loads((MENUS / "basic_enriching_factory.json").read_text())
        self.assertEqual(enr_menu["slots"], 9)
        self.assertEqual(enr_menu["data_slots"], 29)
        self.assertEqual(enr_menu["block_slots"][7], 5)
        self.assertEqual(enr_menu["results"], [1, 3, 5, 7])

    def test_stage_packages_verifies_all_38_e4_cases_and_shipped_menus(self):
        cases = e4_cases()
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

    def test_synthetic_negative_chunk_regions_verify_sparse_sawing_and_enriching(self):
        cases = e4_cases()
        with TemporaryDirectory() as tmp:
            region = Path(tmp)

            # 1. Sparse Basic Sawing Factory at negative chunk (-33, -1):
            # occupied Items slots {0, 7, 8}, empty Process 1 {3, 4, 5}, sorting=1b,
            # cache0..cache2, and independent component_upgrade.items container == 1.
            saw_pos = (-513, 70, -3)
            write_synthetic_factory_region(
                region,
                saw_pos,
                "mekanism:basic_sawing_factory",
                items_rows=[
                    (8, "minecraft:stick", 3),
                    (0, "minecraft:stone", 1),
                    (7, "minecraft:oak_planks", 1),
                ],
                upgrade_rows=[(1, "minecraft:iron_ingot", 3)],
                sorting=1,
                cache_progress=(0, 0, 0),
            )
            saw_be = block_entity(region, saw_pos, "mekanism:basic_sawing_factory")
            verify_storage(saw_be, cases["e4-sawing"].handlers, cases["e4-sawing"].upgrades)
            self.assertEqual(saw_be["sorting"], Number("b", 1))
            self.assertEqual(saw_be["component_upgrade"]["items"][0]["container"], Number("b", 1))
            for i in range(3):
                self.assertEqual(saw_be[f"cache{i}"]["progress"], Number("i", 0))

            # Populating empty lane 1 (slot 3) must fail storage verification.
            polluted_lane1 = deepcopy(saw_be)
            polluted_lane1["Items"].append(handler(3, "minecraft:stone", 1))
            with self.assertRaises(AssertionError):
                verify_storage(
                    polluted_lane1, cases["e4-sawing"].handlers, cases["e4-sawing"].upgrades
                )

            # Writing menu indices (9, 10) instead of engine handler indices (7, 8) must fail.
            menu_indexed = deepcopy(saw_be)
            for row in menu_indexed["Items"]:
                if row["Slot"].value == 7:
                    row["Slot"] = Number("b", 9)
                elif row["Slot"].value == 8:
                    row["Slot"] = Number("b", 10)
            with self.assertRaises(AssertionError):
                verify_storage(
                    menu_indexed, cases["e4-sawing"].handlers, cases["e4-sawing"].upgrades
                )

            # Extra upgrade row at container 0 or uppercase `component_upgrade.Items` must fail.
            extra_upgrade = deepcopy(saw_be)
            extra_upgrade["component_upgrade"]["items"].append(upgrade(0, "minecraft:iron_ingot", 2))
            with self.assertRaises(AssertionError):
                verify_storage(
                    extra_upgrade, cases["e4-sawing"].handlers, cases["e4-sawing"].upgrades
                )
            bad_key = deepcopy(saw_be)
            bad_key["component_upgrade"]["Items"] = bad_key["component_upgrade"].pop("items")
            with self.assertRaises(AssertionError):
                verify_storage(bad_key, cases["e4-sawing"].handlers, cases["e4-sawing"].upgrades)

            # Wrong NBT integer width on `Slot` or `count` must fail.
            bad_width = deepcopy(saw_be)
            bad_width["Items"][0]["count"] = Number("b", 3)
            with self.assertRaises(AssertionError):
                verify_storage(bad_width, cases["e4-sawing"].handlers, cases["e4-sawing"].upgrades)

            # 2. Sparse Basic Enriching Factory at negative chunk (-2, -3):
            # occupied Items slot {5}, empty lanes 0 & 1 {0..3}, sorting=1b, upgrade index 1.
            enr_pos = (-19, 64, -35)
            write_synthetic_factory_region(
                region,
                enr_pos,
                "mekanism:basic_enriching_factory",
                items_rows=[(5, "minecraft:clay_ball", 2)],
                upgrade_rows=[(1, "minecraft:iron_ingot", 3)],
                sorting=1,
                cache_progress=(0, 0, 0),
            )
            enr_be = block_entity(region, enr_pos, "mekanism:basic_enriching_factory")
            verify_storage(enr_be, cases["e4-enriching"].handlers, cases["e4-enriching"].upgrades)
            self.assertEqual(enr_be["sorting"], Number("b", 1))
            self.assertEqual(enr_be["component_upgrade"]["items"][0]["container"], Number("b", 1))

            # Wrong remaining count (e.g. un-extracted 4 instead of 2) must fail.
            wrong_count = deepcopy(enr_be)
            wrong_count["Items"][0]["count"] = Number("i", 4)
            with self.assertRaises(AssertionError):
                verify_storage(
                    wrong_count, cases["e4-enriching"].handlers, cases["e4-enriching"].upgrades
                )


if __name__ == "__main__":
    unittest.main()
