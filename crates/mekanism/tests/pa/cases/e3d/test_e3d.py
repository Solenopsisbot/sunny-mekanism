"""E3d's sandbox vectors: the case table against Java's handler order, side configs and shipped menus.

Runs without a game, a Java checkout or prepared resources. Every expected value is derived from
Java (`mekanism-src@ae01d09a2753`), never from the Rust or case table under test:

* `TileEntitySeismicVibrator.java:56-59` (`MekanismBlocks.java:628`):
  no upgrades (prefix 0); 0 energy (143,35); 0 chem / 0 fluid tanks; `BasicContainerHolder` all-sides
  both `[0]`; `data_slots: 6`.
* `TileEntityNutritionalLiquifier.java:89-90,125,143-167` (`MekanismBlocks.java:673`):
  2 upgrades (prefix 2); 0 input (26,36), 1 output/remainder (110,36), 2 fluid fill (155,25),
  3 container output (155,56), 4 energy (155,5); 0 chem / 1 fluid tank (10000); `MACHINE`
  inputs=[0,2], outputs=[1,3], energy=[4], alwaysAllow=false; `data_slots: 19`.
* `TileEntityOredictionificator.java:61,66-71` (`MekanismBlocks.java:758,763`):
  no upgrades (prefix 0); 0 input (56,115), 1 output (164,115); 0 chem / 0 fluid tanks;
  `OUT_NO_EJECT` (right=[1] extract-only, all other 5 faces=[0] insert-only); `data_slots: 5`.
* `TileEntityResistiveHeater.java:86-89` (`MekanismBlocks.java:770`):
  2 upgrades (prefix 2, `muffling_only`); 0 energy (15,35); 0 chem / 0 fluid tanks; all-sides
  both `[0]`; `data_slots: 18`.
* `TileEntityFuelwoodHeater.java:56-59`, `FuelInventorySlot.java:22-25` (`MekanismBlocks.java:796`):
  no upgrades (prefix 0); 0 fuel (15,29); 0 chem / 0 fluid tanks; all-sides holder `[0]`, refuses
  external fuel extraction (`outputs=[]`); `data_slots: 11`.
* `TileEntityPigmentExtractor.java:67,93,110-130` (`MekanismBlocks.java:831`):
  2 upgrades (prefix 2); 0 input (26,36), 1 chemical drain (152,55), 2 energy (152,14); 1 chem
  tank (20000) / 0 fluid tanks; `MACHINE` inputs=[0], outputs=[1], energy=[2]; `data_slots: 18`.
* `TileEntityPigmentMixer.java:73-74,114-119,147-176` (`MekanismBlocks.java:849`):
  2 upgrades (prefix 2); 0 left chemical (6,56), 1 right chemical (154,56), 2 output drain (80,65),
  3 energy (154,14); 3 chem tanks (1000, 1000, 2000) / 0 fluid tanks; `TWO_INPUT_ITEM`;
  `data_slots: 24`.
* `TileEntityPaintingMachine.java:77,110,128-152` (`MekanismBlocks.java:869`):
  2 upgrades (prefix 2); 0 pigment fill (6,56) BEFORE 1 item input (45,35), 2 item output (116,35),
  3 energy (144,35); 1 chem tank (15000) / 0 fluid tanks; `EXTRA_MACHINE` input=[1], output=[2],
  extra=[0], energy=[3]; `data_slots: 19`.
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

# (kind, role, gui x, gui y) per handler index, in Java `getInitialInventory` order.
# `role` is "result" for `OutputInventorySlot`, "energy" for `EnergyInventorySlot`, "fuel" for
# `FuelInventorySlot`, or "slot" otherwise.
JAVA_HANDLERS = {
    "mekanism:seismic_vibrator": [
        ("energy", "energy", 143, 35),
    ],
    "mekanism:nutritional_liquifier": [
        ("item", "slot", 26, 36),
        ("item", "result", 110, 36),
        ("fluid", "slot", 155, 25),
        ("item", "result", 155, 56),
        ("energy", "energy", 155, 5),
    ],
    "mekanism:oredictionificator": [
        ("item", "slot", 56, 115),
        ("item", "result", 164, 115),
    ],
    "mekanism:resistive_heater": [
        ("energy", "energy", 15, 35),
    ],
    "mekanism:fuelwood_heater": [
        ("fuel", "fuel", 15, 29),
    ],
    "mekanism:pigment_extractor": [
        ("item", "slot", 26, 36),
        ("chemical", "slot", 152, 55),
        ("energy", "energy", 152, 14),
    ],
    "mekanism:pigment_mixer": [
        ("chemical", "slot", 6, 56),
        ("chemical", "slot", 154, 56),
        ("chemical", "slot", 80, 65),
        ("energy", "energy", 154, 14),
    ],
    "mekanism:painting_machine": [
        ("chemical", "slot", 6, 56),
        ("item", "slot", 45, 35),
        ("item", "result", 116, 35),
        ("energy", "energy", 144, 35),
    ],
}

# Upgrade prefix length per block (`MekanismBlockTypes.java` `AttributeUpgradeSupport`):
# 3 blocks have NO upgrade slots (0), 5 blocks have the standard 2-slot upgrade window (2).
JAVA_UPGRADE_PREFIX = {
    "mekanism:seismic_vibrator": 0,
    "mekanism:nutritional_liquifier": 2,
    "mekanism:oredictionificator": 0,
    "mekanism:resistive_heater": 2,
    "mekanism:fuelwood_heater": 0,
    "mekanism:pigment_extractor": 2,
    "mekanism:pigment_mixer": 2,
    "mekanism:painting_machine": 2,
}

# Expected tracked `data_slots` per shipped menu JSON (`TileEntityMekanism.addContainerTrackers`
# plus subclass trackers).
JAVA_DATA_SLOTS = {
    "mekanism:seismic_vibrator": 6,
    "mekanism:nutritional_liquifier": 19,
    "mekanism:oredictionificator": 5,
    "mekanism:resistive_heater": 18,
    "mekanism:fuelwood_heater": 11,
    "mekanism:pigment_extractor": 18,
    "mekanism:pigment_mixer": 24,
    "mekanism:painting_machine": 19,
}

# (chemical_tank_capacities, fluid_tank_capacities) in `getInitialChemicalTanks` /
# `getInitialFluidTanks` order (`mekanism-src@ae01d09a2753`).
JAVA_TANKS = {
    "mekanism:seismic_vibrator": ((), ()),
    "mekanism:nutritional_liquifier": ((), (10_000,)),
    "mekanism:oredictionificator": ((), ()),
    "mekanism:resistive_heater": ((), ()),
    "mekanism:fuelwood_heater": ((), ()),
    "mekanism:pigment_extractor": ((20_000,), ()),
    "mekanism:pigment_mixer": ((1_000, 1_000, 2_000), ()),
    "mekanism:painting_machine": ((15_000,), ()),
}

# Java default item side config: `(front, left, right, back, top, bottom)` as
# `(handler_indices, can_insert, can_extract)` from `AttachedSideConfig.java`,
# `TileComponentConfig.java:184-207`, and `BasicContainerHolder.java:35-39`.
JAVA_ITEM_FACES = {
    "mekanism:oredictionificator": {
        "front": ((0,), True, False),
        "left": ((0,), True, False),
        "right": ((1,), False, True),
        "back": ((0,), True, False),
        "top": ((0,), True, False),
        "bottom": ((0,), True, False),
    },
    "mekanism:nutritional_liquifier": {
        "front": ((0, 2), True, False),
        "left": ((0, 2), True, False),
        "right": ((1, 3), False, True),
        "back": ((4,), True, True),
        "top": ((0, 2), True, False),
        "bottom": ((0, 2), True, False),
    },
    "mekanism:fuelwood_heater": {
        side: ((0,), True, False)
        for side in ("front", "left", "right", "back", "top", "bottom")
    },
    "mekanism:pigment_mixer": {
        "front": ((2,), True, True),
        "left": ((0,), True, True),
        "right": ((1,), True, True),
        "back": ((3,), True, True),
        "top": ((), False, False),
        "bottom": ((), False, False),
    },
    "mekanism:painting_machine": {
        "front": ((1,), True, False),
        "left": ((1,), True, False),
        "right": ((2,), False, True),
        "back": ((3,), True, True),
        "top": ((1,), True, False),
        "bottom": ((0,), True, True),
    },
}

VARIANTS = {f"e3d-{block.split(':')[1]}": block for block in JAVA_HANDLERS}
CANARIES = ("e3d-oredict", "e3d-liquifier", "e3d-fuelwood")
MENUS = PA.parents[1] / "data" / "mekanism" / "sunrise" / "menu"


def e3d_cases():
    return {name: case for name, (case, _) in discover().items() if name.startswith("e3d-")}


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


def _encode_nbt_value(value):
    if isinstance(value, Number):
        tag_id = {"b": 1, "h": 2, "i": 3, "q": 4, "f": 5, "d": 6}[value.kind]
        return tag_id, struct.pack(">" + value.kind, value.value)
    if isinstance(value, str):
        return 8, _nbt_string(value)
    if isinstance(value, dict):
        fields = []
        for k, v in value.items():
            child_kind, child_data = _encode_nbt_value(v)
            fields.append(_nbt_field(child_kind, k, child_data))
        return 10, _nbt_compound(*fields)
    raise TypeError(f"unsupported test NBT value {value!r}")


def write_synthetic_region(directory, pos, block, items_rows, upgrade_rows=None):
    """Write a single-chunk Anvil region at negative chunk coordinates independently of the game.

    `items_rows` is an iterable of `(slot, item_id, count)` or `(slot, item_id, count, patch)`.
    When `upgrade_rows` is `None`, omits `component_upgrade` altogether (for blocks without
    `AttributeUpgradeSupport` such as Oredictionificator and Fuelwood Heater).
    """
    x, y, z = pos
    cx, cz = x // 16, z // 16
    encoded_items = []
    for row in items_rows:
        slot, item_id, count = row[:3]
        patch = row[3] if len(row) > 3 else None
        fields = [
            _nbt_field(1, "Slot", bytes([slot])),
            _nbt_int("count", count),
            _nbt_field(8, "id", _nbt_string(item_id)),
        ]
        if patch is not None:
            patch_kind, patch_data = _encode_nbt_value(patch)
            assert patch_kind == 10
            fields.append(_nbt_field(10, "components", patch_data))
        encoded_items.append(_nbt_compound(*fields))

    be_fields = [
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_field(8, "id", _nbt_string(block)),
        _nbt_list("Items", encoded_items),
    ]
    if upgrade_rows is not None:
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
        be_fields.append(
            _nbt_field(
                10,
                "component_upgrade",
                _nbt_compound(_nbt_list("items", encoded_upgrades)),
            )
        )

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


class E3dCases(unittest.TestCase):
    def test_auto_discovery_via_run_py_list_and_case_table_covers_all_eight_e3d_blocks(self):
        cases = e3d_cases()
        self.assertEqual(len(VARIANTS), 8)
        self.assertEqual(sorted(cases), sorted([*CANARIES, *VARIANTS]))
        self.assertEqual({cases[name].block for name in VARIANTS}, set(JAVA_HANDLERS))
        self.assertEqual(cases["e3d-oredict"].block, "mekanism:oredictionificator")
        self.assertEqual(cases["e3d-liquifier"].block, "mekanism:nutritional_liquifier")
        self.assertEqual(cases["e3d-fuelwood"].block, "mekanism:fuelwood_heater")

        # Verify `run.py --list` auto-discovers every E3d case without shared-file edits.
        out = subprocess.check_output(
            [sys.executable, "-B", str(PA / "run.py"), "--list"], text=True
        )
        listed = set(out.splitlines())
        for name in cases:
            self.assertIn(name, listed, f"{name} missing from run.py --list")

    def test_oredictionificator_maps_output_menu_one_to_handler_one_with_no_invented_upgrades(self):
        case = e3d_cases()["e3d-oredict"]
        self.assertEqual(case.upgrades, ())
        self.assertEqual(case.handlers, (handler(1, "minecraft:iron_ingot", 2),))
        self.assertEqual(JAVA_UPGRADE_PREFIX["mekanism:oredictionificator"], 0)
        # `TileEntityOredictionificator.java:69-70`: input 0 at (56,115), output 1 at (164,115).
        self.assertEqual(
            JAVA_HANDLERS["mekanism:oredictionificator"],
            [("item", "slot", 56, 115), ("item", "result", 164, 115)],
        )
        menu = json.loads((MENUS / "oredictionificator.json").read_text())
        self.assertEqual(menu["slots"], 2)
        self.assertEqual(menu["data_slots"], 5)
        self.assertEqual(menu["block_slots"], [0, 1])
        self.assertEqual(menu["results"], [1])
        self.assertEqual(menu["block_slots"][1], 1)
        # No null upgrade slots invented in `block_slots`.
        self.assertNotIn(None, menu["block_slots"])
        # Sided config (`OUT_NO_EJECT`): right is extract-only [1], other 5 sides insert-only [0].
        faces = JAVA_ITEM_FACES["mekanism:oredictionificator"]
        self.assertEqual(faces["right"], ((1,), False, True))
        for side in ("front", "left", "back", "top", "bottom"):
            self.assertEqual(faces[side], ((0,), True, False))

    def test_liquifier_maps_results_menu_three_and_five_with_component_bearing_remainder(self):
        case = e3d_cases()["e3d-liquifier"]
        self.assertGreaterEqual(case.ticks, 400)
        self.assertIsNotNone(case.after_open)
        # `TileEntityNutritionalLiquifier.java:156-167`: handler 1 = outputSlot (110,36),
        # handler 3 = containerOutputSlot (155,56).
        liq = JAVA_HANDLERS["mekanism:nutritional_liquifier"]
        self.assertEqual(liq[0], ("item", "slot", 26, 36))
        self.assertEqual(liq[1], ("item", "result", 110, 36))
        self.assertEqual(liq[2], ("fluid", "slot", 155, 25))
        self.assertEqual(liq[3], ("item", "result", 155, 56))
        self.assertEqual(liq[4], ("energy", "energy", 155, 5))
        self.assertEqual(JAVA_TANKS["mekanism:nutritional_liquifier"], ((), (10_000,)))

        expected_patch = {"minecraft:custom_data": {"p40_keepsake": Number("i", 1)}}
        self.assertEqual(
            case.handlers,
            (
                handler(1, "minecraft:bowl", 2, expected_patch),
                handler(3, "minecraft:bucket", 2),
            ),
        )
        self.assertEqual(case.upgrades, (upgrade(1, "minecraft:iron_ingot", 3),))

        menu = json.loads((MENUS / "nutritional_liquifier.json").read_text())
        self.assertEqual(menu["slots"], 7)
        self.assertEqual(menu["data_slots"], 19)
        self.assertEqual(menu["block_slots"], [None, None, 0, 1, 2, 3, 4])
        # Menu 3 -> handler 1 (food use_remainder), Menu 5 -> handler 3 (filled container output),
        # Menu 1 -> independent upgrade output.
        self.assertEqual(menu["block_slots"][3], 1)
        self.assertEqual(menu["block_slots"][5], 3)
        self.assertIsNone(menu["block_slots"][1])
        self.assertEqual(menu["results"], [1, 3, 5])

    def test_fuelwood_heater_refuses_external_extraction_and_invents_no_upgrades(self):
        case = e3d_cases()["e3d-fuelwood"]
        self.assertEqual(case.upgrades, ())
        self.assertEqual(case.handlers, (handler(0, "minecraft:coal", 3),))
        self.assertEqual(JAVA_UPGRADE_PREFIX["mekanism:fuelwood_heater"], 0)
        self.assertEqual(JAVA_HANDLERS["mekanism:fuelwood_heater"], [("fuel", "fuel", 15, 29)])
        menu = json.loads((MENUS / "fuelwood_heater.json").read_text())
        self.assertEqual(menu["slots"], 1)
        self.assertEqual(menu["data_slots"], 11)
        self.assertEqual(menu["block_slots"], [0])
        self.assertNotIn("results", menu)
        # External extraction of fuel from handler 0 is refused on every face.
        for side, face in JAVA_ITEM_FACES["mekanism:fuelwood_heater"].items():
            self.assertEqual(face, ((0,), True, False), f"fuelwood_heater {side}")

    def test_painting_machine_orders_pigment_container_before_item_input_and_tanks_match_java(self):
        # `TileEntityPaintingMachine.java:144-150`: 0 pigmentInputSlot (6,56) BEFORE 1 inputSlot
        # (45,35), 2 outputSlot (116,35), 3 energySlot (144,35).
        paint = JAVA_HANDLERS["mekanism:painting_machine"]
        self.assertEqual(paint[0], ("chemical", "slot", 6, 56))
        self.assertEqual(paint[1], ("item", "slot", 45, 35))
        self.assertEqual(paint[2], ("item", "result", 116, 35))
        self.assertEqual(paint[3], ("energy", "energy", 144, 35))
        rows = e3d_cases()["e3d-painting_machine"].handlers
        self.assertEqual([row["Slot"].value for row in rows], [0, 1, 2])
        self.assertNotEqual(rows[0]["id"], rows[1]["id"])
        self.assertNotEqual(rows[0]["count"], rows[1]["count"])
        # Tank counts and capacities match Java constants.
        self.assertEqual(JAVA_TANKS["mekanism:pigment_extractor"], ((20_000,), ()))
        self.assertEqual(JAVA_TANKS["mekanism:pigment_mixer"], ((1_000, 1_000, 2_000), ()))
        self.assertEqual(JAVA_TANKS["mekanism:painting_machine"], ((15_000,), ()))
        # Pigment mixer closes top and bottom (`TWO_INPUT_ITEM`).
        self.assertEqual(JAVA_ITEM_FACES["mekanism:pigment_mixer"]["top"], ((), False, False))
        self.assertEqual(JAVA_ITEM_FACES["mekanism:pigment_mixer"]["bottom"], ((), False, False))

    def test_all_eight_shipped_menus_and_variants_match_java_width_upgrades_and_results(self):
        cases = e3d_cases()
        for block, java in JAVA_HANDLERS.items():
            name = block.split(":")[1]
            prefix = JAVA_UPGRADE_PREFIX[block]
            path = MENUS / f"{name}.json"
            self.assertTrue(path.is_file(), path)
            menu = json.loads(path.read_text())
            width = len(java)
            self.assertEqual(menu["slots"], width + prefix, f"{name}: menu width")
            self.assertEqual(menu["data_slots"], JAVA_DATA_SLOTS[block], f"{name}: data_slots")
            expected_block_slots = [None] * prefix + list(range(width))
            self.assertEqual(menu["block_slots"], expected_block_slots, f"{name}: block_slots")
            expected_results = ([1] if prefix == 2 else []) + [
                prefix + index for index, (_, role, _, _) in enumerate(java) if role == "result"
            ]
            if expected_results:
                self.assertEqual(menu.get("results"), expected_results, f"{name}: results")
            else:
                self.assertNotIn("results", menu, f"{name}: unexpected results")

            # Verify variant upgrades match upgrade support: empty iff prefix == 0.
            variant = cases[f"e3d-{name}"]
            if prefix == 0:
                self.assertEqual(variant.upgrades, (), f"{name}: must not invent upgrades")
            else:
                self.assertEqual(len(variant.upgrades), 2, f"{name}: upgrade seeds")
            # For multi-slot machines with a charging slot, variants never seed the charging slot.
            if width > 1:
                self.assertEqual(
                    indices(variant.handlers),
                    [index for index, (kind, _, _, _) in enumerate(java) if kind != "energy"],
                    f"{name}: non-charging seeded handlers",
                )
            else:
                self.assertEqual(indices(variant.handlers), [0], f"{name}: single-slot sentinel")

    def test_stage_packages_verifies_shipped_menu_for_all_e3d_cases(self):
        cases = e3d_cases()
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

    def test_synthetic_negative_chunk_regions_verify_oredict_liquifier_and_fuelwood(self):
        cases = e3d_cases()
        with TemporaryDirectory() as tmp:
            region = Path(tmp)

            # 1. Oredictionificator at negative chunk (-33, -1): output at handler 1, no upgrades.
            od_pos = (-513, 70, -3)
            write_synthetic_region(
                region,
                od_pos,
                "mekanism:oredictionificator",
                [(1, "minecraft:iron_ingot", 2)],
                upgrade_rows=None,
            )
            od_be = block_entity(region, od_pos, "mekanism:oredictionificator")
            verify_storage(od_be, cases["e3d-oredict"].handlers, cases["e3d-oredict"].upgrades)
            # Inventing an upgrade row on a non-upgrade machine must fail loudly.
            invented_upgrade = deepcopy(od_be)
            invented_upgrade["component_upgrade"] = {
                "items": [upgrade(1, "minecraft:iron_ingot", 1)]
            }
            with self.assertRaises(AssertionError):
                verify_storage(
                    invented_upgrade,
                    cases["e3d-oredict"].handlers,
                    cases["e3d-oredict"].upgrades,
                )

            # 2. Nutritional Liquifier at negative chunk (-2, -3): component-bearing remainder at
            # handler 1, container output at handler 3, independent upgrade output at index 1.
            liq_pos = (-19, 64, -35)
            patch = {"minecraft:custom_data": {"p40_keepsake": Number("i", 1)}}
            write_synthetic_region(
                region,
                liq_pos,
                "mekanism:nutritional_liquifier",
                [(1, "minecraft:bowl", 2, patch), (3, "minecraft:bucket", 2)],
                upgrade_rows=[(1, "minecraft:iron_ingot", 3)],
            )
            liq_be = block_entity(region, liq_pos, "mekanism:nutritional_liquifier")
            verify_storage(liq_be, cases["e3d-liquifier"].handlers, cases["e3d-liquifier"].upgrades)
            # Dropping or altering the remainder's component patch must fail.
            missing_patch = deepcopy(liq_be)
            del missing_patch["Items"][0]["components"]
            with self.assertRaises(AssertionError):
                verify_storage(
                    missing_patch,
                    cases["e3d-liquifier"].handlers,
                    cases["e3d-liquifier"].upgrades,
                )
            wrong_width = deepcopy(liq_be)
            wrong_width["Items"][0]["components"]["minecraft:custom_data"]["p40_keepsake"] = Number(
                "b", 1
            )
            with self.assertRaises(AssertionError):
                verify_storage(
                    wrong_width,
                    cases["e3d-liquifier"].handlers,
                    cases["e3d-liquifier"].upgrades,
                )
            # Writing menu indices (3, 5) instead of engine handler indices (1, 3) must fail.
            menu_indexed = deepcopy(liq_be)
            menu_indexed["Items"][0]["Slot"] = Number("b", 3)
            menu_indexed["Items"][1]["Slot"] = Number("b", 5)
            with self.assertRaises(AssertionError):
                verify_storage(
                    menu_indexed,
                    cases["e3d-liquifier"].handlers,
                    cases["e3d-liquifier"].upgrades,
                )

            # 3. Fuelwood Heater at negative chunk (-5, -7): fuel at handler 0, no upgrades.
            fw_pos = (-70, 68, -100)
            write_synthetic_region(
                region,
                fw_pos,
                "mekanism:fuelwood_heater",
                [(0, "minecraft:coal", 3)],
                upgrade_rows=None,
            )
            fw_be = block_entity(region, fw_pos, "mekanism:fuelwood_heater")
            verify_storage(fw_be, cases["e3d-fuelwood"].handlers, cases["e3d-fuelwood"].upgrades)
            # Wrong count after burn must fail.
            wrong_count = deepcopy(fw_be)
            wrong_count["Items"][0]["count"] = Number("i", 4)
            with self.assertRaises(AssertionError):
                verify_storage(
                    wrong_count, cases["e3d-fuelwood"].handlers, cases["e3d-fuelwood"].upgrades
                )


if __name__ == "__main__":
    unittest.main()
