"""P41 (E3b) offline sandbox vectors: case discovery, shipped menus, staging, and Anvil `.mca`.

Runs without a game, a Java checkout, or prepared resources. Every expected value is derived
independently from Mekanism Java (`mekanism-src@ae01d09a2753`):

* `TileEntityDigitalMiner.java:218-237, 830-841`:
  27 main slots (`0..26`) at `(8 + 18 * (i % 9), 92 + 18 * (i // 9))` exposed on `TOP`
  (insert-only, replacement stock) and rotated `BACK` (extract-only, non-replacement mined items);
  energy slot `27` at `(152, 20)` added without relative sides (excluded from sided automation);
  22 tracked data slots.
* `DigitalMinerConfigContainer.java:24-32`:
  `addSlots` adds zero tile slots (`slots == 0`), 14 data slots (9 base + 5 config), no
  `block_slots`, no `results`.
* `TileEntityFormulaicAssemblicator.java:133-140, 152-201`:
  35 tile slots — formula `0` at `(6, 26)` (`EXTRA` on `BOTTOM`), stock `1..18` at
  `(8 + 18 * (i % 9), 98 + 18 * (i // 9))` (`INPUT` on `FRONT`/`LEFT`/`TOP`, insert-only),
  crafting grid `19..27` at `(26 + 18 * (i % 3), 17 + 18 * (i // 3))` (internal/manual), results
  `28..33` at `(116 + 18 * (i % 2), 17 + 18 * (i // 2))` (`OUTPUT` on `RIGHT`, extract-only),
  energy `34` at `(152, 76)` (`ENERGY` on `BACK`, insert+extract); 17 tracked data slots.
* `TileComponentUpgrade.java:257-262`:
  independent upgrade window at menu slots `0` (input) and `1` (output), persisted under
  lowercase `component_upgrade.items` with `container` byte `0` / `1`.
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

MENUS = PA.parents[1] / "data" / "mekanism" / "sunrise" / "menu"

# Java `TileEntityDigitalMiner.java:218-237`: 27 main + 1 energy.
JAVA_MINER_SLOTS = [
    ("main", 8 + 18 * (i % 9), 92 + 18 * (i // 9)) for i in range(27)
] + [("energy", 152, 20)]

# Java `TileEntityFormulaicAssemblicator.java:152-201`:
# formula 0, stock 1..18, crafting grid 19..27, results 28..33, energy 34.
JAVA_ASSEMBLER_SLOTS = (
    [("formula", 6, 26)]
    + [("stock", 8 + 18 * (i % 9), 98 + 18 * (i // 9)) for i in range(18)]
    + [("grid", 26 + 18 * (i % 3), 17 + 18 * (i // 3)) for i in range(9)]
    + [("result", 116 + 18 * (i % 2), 17 + 18 * (i // 2)) for i in range(6)]
    + [("energy", 152, 76)]
)

# Java default item faces: `(handler_indices, can_insert, can_extract)`.
JAVA_E3B_FACES = {
    "mekanism:digital_miner": {
        "front": ((), False, False),
        "left": ((), False, False),
        "right": ((), False, False),
        "back": (tuple(range(27)), False, True),
        "top": (tuple(range(27)), True, False),
        "bottom": ((), False, False),
    },
    "mekanism:formulaic_assemblicator": {
        "front": (tuple(range(1, 19)), True, False),
        "left": (tuple(range(1, 19)), True, False),
        "right": (tuple(range(28, 34)), False, True),
        "back": ((34,), True, True),
        "top": (tuple(range(1, 19)), True, False),
        "bottom": ((0,), True, True),
    },
}

EXPECTED_CASES = (
    "e3b-digital_miner",
    "e3b-digital_miner_config",
    "e3b-formulaic_assemblicator",
)


def e3b_cases():
    return {name: case for name, (case, _) in discover().items() if name.startswith("e3b-")}


def _nbt_string(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def _nbt_field(kind, name, data):
    return bytes([kind]) + _nbt_string(name) + data


def _nbt_compound(*fields):
    return b"".join(fields) + b"\0"


def _nbt_int(key, value):
    return _nbt_field(3, key, struct.pack(">i", value))


def _nbt_list(key, rows, elem_kind=10):
    return _nbt_field(9, key, struct.pack(">Bi", elem_kind, len(rows)) + b"".join(rows))


def _encode_nbt_value(value):
    """Encode a Python dict/list/str/Number tree into `(nbt_tag_kind, payload_bytes)`."""
    if isinstance(value, Number):
        kind = {"b": 1, "h": 2, "i": 3, "q": 4, "f": 5, "d": 6}[value.kind]
        return kind, struct.pack(">" + value.kind, value.value)
    if isinstance(value, str):
        return 8, _nbt_string(value)
    if isinstance(value, dict):
        fields = []
        for key, item in value.items():
            kind, payload = _encode_nbt_value(item)
            fields.append(_nbt_field(kind, key, payload))
        return 10, _nbt_compound(*fields)
    if isinstance(value, list):
        if not value:
            return 9, struct.pack(">Bi", 0, 0)
        encoded = [_encode_nbt_value(item) for item in value]
        elem_kind = encoded[0][0]
        if any(kind != elem_kind for kind, _ in encoded):
            raise TypeError(f"heterogeneous NBT list: {value!r}")
        return 9, struct.pack(">Bi", elem_kind, len(encoded)) + b"".join(p for _, p in encoded)
    raise TypeError(f"unsupported NBT value: {value!r}")


def write_synthetic_region(directory, pos, block, items_rows, upgrade_rows):
    """Write a single-chunk Anvil `.mca` region independently of the game (supports component patches)."""
    x, y, z = pos
    cx, cz = x // 16, z // 16
    encoded_items = []
    for row in items_rows:
        slot, item_id, count = row[0], row[1], row[2]
        patch = row[3] if len(row) > 3 else None
        fields = [
            _nbt_field(1, "Slot", bytes([slot])),
            _nbt_int("count", count),
            _nbt_field(8, "id", _nbt_string(item_id)),
        ]
        if patch is not None:
            kind, payload = _encode_nbt_value(patch)
            assert kind == 10
            fields.append(_nbt_field(10, "components", payload))
        encoded_items.append(_nbt_compound(*fields))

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


class E3bCases(unittest.TestCase):
    def test_auto_discovery_via_discover_and_run_py_list(self):
        cases = e3b_cases()
        self.assertEqual(sorted(cases), sorted(EXPECTED_CASES))
        self.assertEqual(cases["e3b-digital_miner"].block, "mekanism:digital_miner")
        self.assertEqual(cases["e3b-digital_miner_config"].block, "mekanism:digital_miner")
        self.assertEqual(
            cases["e3b-digital_miner_config"].menu, "mekanism:digital_miner_config"
        )
        self.assertEqual(
            cases["e3b-formulaic_assemblicator"].block, "mekanism:formulaic_assemblicator"
        )
        # Verify real CLI auto-discovery through `run.py --list`.
        listing = subprocess.run(
            [sys.executable, "-B", str(PA / "run.py"), "--list"],
            check=True,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        listed = listing.stdout.splitlines()
        for name in EXPECTED_CASES:
            self.assertIn(name, listed, f"run.py --list omitted {name}")

    def test_all_three_shipped_e3b_menu_jsons_match_java_contracts(self):
        # 1. `digital_miner.json` (`TileEntityDigitalMiner.java:218-237`):
        #    2 upgrade slots + 28 tile slots (27 main + 1 energy) = 30 slots, 22 data slots,
        #    only upgrade output slot 1 in `results`.
        miner_menu = json.loads((MENUS / "digital_miner.json").read_text())
        self.assertEqual(len(JAVA_MINER_SLOTS), 28)
        self.assertEqual(miner_menu["slots"], 30)
        self.assertEqual(miner_menu["data_slots"], 22)
        self.assertEqual(miner_menu["results"], [1])
        self.assertEqual(miner_menu["block_slots"], [None, None, *range(28)])

        # 2. `digital_miner_config.json` (`DigitalMinerConfigContainer.java:24-32`):
        #    ZERO tile slots, 14 data slots (9 base + 5 config), no `block_slots`, no `results`.
        config_menu = json.loads((MENUS / "digital_miner_config.json").read_text())
        self.assertEqual(config_menu["slots"], 0)
        self.assertEqual(config_menu["data_slots"], 14)
        self.assertNotIn("block_slots", config_menu)
        self.assertNotIn("results", config_menu)

        # 3. `formulaic_assemblicator.json` (`TileEntityFormulaicAssemblicator.java:152-201`):
        #    2 upgrade slots + 35 tile slots = 37 slots, 17 data slots;
        #    results are menu slot 1 (upgrade output) plus menu slots 30..35 (handlers 28..33).
        assembler_menu = json.loads((MENUS / "formulaic_assemblicator.json").read_text())
        self.assertEqual(len(JAVA_ASSEMBLER_SLOTS), 35)
        self.assertEqual(assembler_menu["slots"], 37)
        self.assertEqual(assembler_menu["data_slots"], 17)
        self.assertEqual(assembler_menu["block_slots"], [None, None, *range(35)])
        expected_results = [1] + [
            2 + idx for idx, (kind, _, _) in enumerate(JAVA_ASSEMBLER_SLOTS) if kind == "result"
        ]
        self.assertEqual(expected_results, [1, 30, 31, 32, 33, 34, 35])
        self.assertEqual(assembler_menu["results"], expected_results)

    def test_stage_packages_verifies_all_three_shipped_e3b_menus(self):
        cases = e3b_cases()
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for _, folder in MODS.values():
                for subdir in ("assets", "data"):
                    (root / folder / subdir).mkdir(parents=True)
            for name, case in cases.items():
                self.assertEqual(tuple(installed(case, name)), tuple(MODS))
                dest = root / f"stage-{name}"
                stage_packages(dest, root, name, case)
                menu_name = (case.menu or case.block).split(":")[1]
                shipped = MENUS / f"{menu_name}.json"
                staged = dest / "mekanism/data/mekanism/sunrise/menu" / f"{menu_name}.json"
                self.assertEqual(staged.read_bytes(), shipped.read_bytes(), name)

    def test_digital_miner_vectors_sparse_stock_back_hopper_and_excluded_energy_slot(self):
        cases = e3b_cases()
        miner = cases["e3b-digital_miner"]
        config = cases["e3b-digital_miner_config"]
        self.assertIsNotNone(miner.after_open, "back-hopper setup hook must be attached")

        # Java faces (`TileEntityDigitalMiner.java:224-237`): Top insert-only 0..26, Back
        # extract-only 0..26, energy slot 27 excluded from every side.
        faces = JAVA_E3B_FACES["mekanism:digital_miner"]
        self.assertEqual(faces["top"], (tuple(range(27)), True, False))
        self.assertEqual(faces["back"], (tuple(range(27)), False, True))
        for closed in ("front", "left", "right", "bottom"):
            self.assertEqual(faces[closed], ((), False, False), closed)
        for face_slots, _, _ in faces.values():
            self.assertNotIn(27, face_slots, "energy slot 27 must be excluded from sided automation")

        # Sparse main slots only, never energy slot 27, independent upgrade output at index 1.
        miner_slots = [row["Slot"].value for row in miner.handlers]
        self.assertEqual(miner_slots, [0, 3, 14, 26])
        self.assertNotIn(27, miner_slots)
        self.assertEqual(miner.upgrades, (upgrade(1, "minecraft:iron_ingot", 3),))

        config_slots = [row["Slot"].value for row in config.handlers]
        self.assertEqual(config_slots, [0, 13])
        self.assertNotIn(27, config_slots)
        self.assertEqual(config.upgrades, (upgrade(1, "minecraft:iron_ingot", 3),))

    def test_assemblicator_vectors_slot_partition_sparse_holes_and_formula_patch(self):
        assembler = e3b_cases()["e3b-formulaic_assemblicator"]

        # Exact Java partition (`TileEntityFormulaicAssemblicator.java:133-140, 152-201`):
        # 0 formula, 1..18 stock (18), 19..27 grid (9), 28..33 results (6), 34 energy (1).
        self.assertEqual(JAVA_ASSEMBLER_SLOTS[0], ("formula", 6, 26))
        self.assertTrue(all(kind == "stock" for kind, _, _ in JAVA_ASSEMBLER_SLOTS[1:19]))
        self.assertTrue(all(kind == "grid" for kind, _, _ in JAVA_ASSEMBLER_SLOTS[19:28]))
        self.assertTrue(all(kind == "result" for kind, _, _ in JAVA_ASSEMBLER_SLOTS[28:34]))
        self.assertEqual(JAVA_ASSEMBLER_SLOTS[34], ("energy", 152, 76))

        # Sided faces: front/left/top = stock 1..18 insert-only; right = results 28..33 extract-only;
        # back = energy [34]; bottom = formula [0] (EXTRA).
        faces = JAVA_E3B_FACES["mekanism:formulaic_assemblicator"]
        self.assertEqual(faces["top"], (tuple(range(1, 19)), True, False))
        self.assertEqual(faces["right"], (tuple(range(28, 34)), False, True))
        self.assertEqual(faces["back"], ((34,), True, True))
        self.assertEqual(faces["bottom"], ((0,), True, True))

        # Sparse rows with holes in stock (1, 5), grid (19), and results (28, 31); no energy slot 34.
        by_slot = {row["Slot"].value: row for row in assembler.handlers}
        self.assertEqual(sorted(by_slot), [0, 1, 5, 19, 28, 31])
        self.assertNotIn(34, by_slot)
        # Slot 0 carries the component-bearing Crafting Formula (`mekanism:formula`).
        formula_row = by_slot[0]
        self.assertEqual(formula_row["id"], "mekanism:crafting_formula")
        self.assertEqual(formula_row["count"], Number("i", 1))
        formula_comp = formula_row["components"]["mekanism:formula"]
        self.assertEqual(len(formula_comp["items"]), 9)
        self.assertEqual(
            formula_comp["items"][0], {"id": "minecraft:oak_log", "count": Number("i", 1)}
        )
        self.assertEqual(formula_comp["items"][1:], [{}] * 8)
        # Independent upgrade output at component index 1.
        self.assertEqual(assembler.upgrades, (upgrade(1, "minecraft:iron_ingot", 3),))

    def test_synthetic_negative_chunk_region_verification_for_miner_and_assemblicator(self):
        cases = e3b_cases()
        with TemporaryDirectory() as tmp:
            region = Path(tmp)

            # 1. Digital Miner at negative chunk coordinates (-513, 70, -3) -> chunk (-33, -1).
            miner_pos = (-513, 70, -3)
            miner_case = cases["e3b-digital_miner"]
            write_synthetic_region(
                region,
                miner_pos,
                "mekanism:digital_miner",
                [
                    (0, "minecraft:cobblestone", 4),
                    (3, "minecraft:raw_iron", 4),
                    (14, "minecraft:cobblestone", 2),
                    (26, "minecraft:diamond", 2),
                ],
                [(1, "minecraft:iron_ingot", 3)],
            )
            miner_be = block_entity(region, miner_pos, "mekanism:digital_miner")
            verify_storage(miner_be, miner_case.handlers, miner_case.upgrades)

            # Mutating slot 26 to energy slot 27 must fail.
            extra_energy = deepcopy(miner_be)
            extra_energy["Items"][-1]["Slot"] = Number("b", 27)
            with self.assertRaises(AssertionError):
                verify_storage(extra_energy, miner_case.handlers, miner_case.upgrades)

            # Moving upgrade output to component index 0 or renaming `items` to `Items` must fail.
            wrong_upgrade = deepcopy(miner_be)
            wrong_upgrade["component_upgrade"]["items"][0]["container"] = Number("b", 0)
            with self.assertRaises(AssertionError):
                verify_storage(wrong_upgrade, miner_case.handlers, miner_case.upgrades)

            upper_upgrade = deepcopy(miner_be)
            upper_upgrade["component_upgrade"]["Items"] = upper_upgrade["component_upgrade"].pop(
                "items"
            )
            with self.assertRaises(AssertionError):
                verify_storage(upper_upgrade, miner_case.handlers, miner_case.upgrades)

            # 2. Digital Miner Config at negative chunk coordinates (-33, 68, -65) -> chunk (-3, -5).
            config_pos = (-33, 68, -65)
            config_case = cases["e3b-digital_miner_config"]
            write_synthetic_region(
                region,
                config_pos,
                "mekanism:digital_miner",
                [(0, "minecraft:cobblestone", 3), (13, "minecraft:raw_iron", 2)],
                [(1, "minecraft:iron_ingot", 3)],
            )
            config_be = block_entity(region, config_pos, "mekanism:digital_miner")
            verify_storage(config_be, config_case.handlers, config_case.upgrades)

            # 3. Formulaic Assemblicator at negative chunk coordinates (-19, 64, -35) -> chunk (-2, -3).
            asm_pos = (-19, 64, -35)
            asm_case = cases["e3b-formulaic_assemblicator"]
            formula_patch = asm_case.handlers[0]["components"]
            write_synthetic_region(
                region,
                asm_pos,
                "mekanism:formulaic_assemblicator",
                [
                    (0, "mekanism:crafting_formula", 1, formula_patch),
                    (1, "minecraft:oak_log", 2),
                    (5, "minecraft:oak_log", 1),
                    (19, "minecraft:oak_log", 1),
                    (28, "minecraft:oak_planks", 4),
                    (31, "minecraft:oak_planks", 2),
                ],
                [(1, "minecraft:iron_ingot", 3)],
            )
            asm_be = block_entity(region, asm_pos, "mekanism:formulaic_assemblicator")
            verify_storage(asm_be, asm_case.handlers, asm_case.upgrades)

            # Dropping the Crafting Formula's `mekanism:formula` component patch must fail.
            unpatched_formula = deepcopy(asm_be)
            del unpatched_formula["Items"][0]["components"]
            with self.assertRaises(AssertionError):
                verify_storage(unpatched_formula, asm_case.handlers, asm_case.upgrades)

            # Mutating the encoded ingredient inside `mekanism:formula` must fail.
            wrong_formula = deepcopy(asm_be)
            wrong_formula["Items"][0]["components"]["mekanism:formula"]["items"][0]["id"] = (
                "minecraft:birch_log"
            )
            with self.assertRaises(AssertionError):
                verify_storage(wrong_formula, asm_case.handlers, asm_case.upgrades)

            # Writing a result to menu index 30 instead of engine handler slot 28 must fail.
            wrong_result_slot = deepcopy(asm_be)
            for row in wrong_result_slot["Items"]:
                if row["Slot"] == Number("b", 28):
                    row["Slot"] = Number("b", 30)
            with self.assertRaises(AssertionError):
                verify_storage(wrong_result_slot, asm_case.handlers, asm_case.upgrades)

            # A rejected write surviving into a sparse hole (e.g. slot 2) must fail.
            leaked_rejected = deepcopy(asm_be)
            leaked_rejected["Items"].append(handler(2, "minecraft:cobblestone", 1))
            with self.assertRaises(AssertionError):
                verify_storage(leaked_rejected, asm_case.handlers, asm_case.upgrades)


if __name__ == "__main__":
    unittest.main()
