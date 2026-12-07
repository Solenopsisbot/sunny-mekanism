"""E16's offline sandbox vectors: QIO Importer, Exporter, Drive Array control, Dashboard, and Redstone Adapter.

Runs without a game, a Java checkout or prepared resources. Every expected value is derived from
Java (`mekanism-src@ae01d09a2753`), never from the Rust or case table under test:

* `MekanismBlocks.java:911-943`, `MekanismBlockTypes.java:658-699`: the five QIO blocks in Java's
  declaration order (`qio_drive_array`, `qio_dashboard`, `qio_importer`, `qio_exporter`,
  `qio_redstone_adapter`).
* `MekanismContainerTypes.java:147-151,165` & `MekanismTileContainer.java:77-90`:
  - `qio_drive_array`: 12 drive slots (`TileEntityQIODriveArray.java:41,55-66`, 2×6 grid), no
    upgrades, 2 data slots (`security` + `active`).
  - `qio_dashboard`: 30 slots (`TileEntityQIODashboard.java:45-60`,
    `QIOItemViewerContainer.java:185-194`, 3×(9 inputs + 1 output)), results `[9, 19, 29]`,
    no upgrades, 3 data slots (`security` + `active` + `insert_into_frequency`).
  - `qio_importer`: 2 upgrade slots only (`block_slots: [null, null]`, result `[1]`, 0 persistent
    handlers; `TileEntityMekanism.java:1229-1231`), 6 data slots (`security` + redstone(3) +
    `active` + `import_without_filter`).
  - `qio_exporter`: 2 upgrade slots only (`block_slots: [null, null]`, result `[1]`, 0 persistent
    handlers; `TileEntityQIOExporter.java:86-97` adds 1 back `InternalInventorySlot` whose
    `createContainerSlot` returns `null` (`InternalInventorySlot.java:15-23`) and `persists(ITEM)`
    returns `false`), 7 data slots (`security` + redstone(3) + `active` +
    `export_without_filter` + `round_robin`).
  - `qio_redstone_adapter`: 0 slots, no upgrades, 8 data slots (`security` + `active` +
    `count`(2) + `fuzzy` + `inverted` + `stored_count`(2), plus payload `item_type`).
  - `qio_frequency_select_tile`: 0 slots, 0 data slots, `player_inventory: false`.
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

# Independent Java specification for all five E16 blocks (`mekanism-src@ae01d09a2753`).
JAVA_E16 = {
    "mekanism:qio_drive_array": {
        "slots": 12,
        "data_slots": 2,
        "results": None,
        "block_slots": None,
        "persistent_handlers": 12,
        "transient_handlers": 0,
        "supports_upgrades": False,
        "back_items_face": False,
    },
    "mekanism:qio_dashboard": {
        "slots": 30,
        "data_slots": 3,
        "results": [9, 19, 29],
        "block_slots": None,
        "persistent_handlers": 30,
        "transient_handlers": 0,
        "supports_upgrades": False,
        "back_items_face": False,
    },
    "mekanism:qio_importer": {
        "slots": 2,
        "data_slots": 6,
        "results": [1],
        "block_slots": [None, None],
        "persistent_handlers": 0,
        "transient_handlers": 0,
        "supports_upgrades": True,
        "back_items_face": False,
    },
    "mekanism:qio_exporter": {
        "slots": 2,
        "data_slots": 7,
        "results": [1],
        "block_slots": [None, None],
        "persistent_handlers": 0,
        "transient_handlers": 1,
        "supports_upgrades": True,
        "back_items_face": True,
    },
    "mekanism:qio_redstone_adapter": {
        "slots": 0,
        "data_slots": 8,
        "results": None,
        "block_slots": None,
        "persistent_handlers": 0,
        "transient_handlers": 0,
        "supports_upgrades": False,
        "back_items_face": False,
    },
}

EXPECTED_CASES = {f"e16-{block.split(':')[1]}": block for block in JAVA_E16}

# Independent drive component patch vector matching `case.py` and Java's `DriveMetadata` /
# `DriveContents` codecs (`MekanismItems.java:116`: base drive = 16 000 count, 128 types).
DRIVE_SLOT = 5
DRIVE_UUID_MSB = 0x0123456789ABCDEF
DRIVE_UUID_LSB = 0x1122334455667788
DRIVE_STORED_COUNT = 42
EXPECTED_DRIVE_PATCH = {
    "mekanism:drive_metadata": {
        "count": Number("q", DRIVE_STORED_COUNT),
        "types": Number("i", 1),
        "capacity": {
            "count": Number("q", 16_000),
            "types": Number("i", 128),
        },
    },
    "mekanism:drive_contents": (
        "q",
        struct.pack(">3q", DRIVE_UUID_MSB, DRIVE_UUID_LSB, DRIVE_STORED_COUNT),
    ),
}


def e16_cases():
    return {name: case for name, (case, _) in discover().items() if name.startswith("e16-")}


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


def _encode_nbt_value(key, value):
    if isinstance(value, Number):
        kinds = {"b": 1, "h": 2, "i": 3, "q": 4, "f": 5, "d": 6}
        return _nbt_field(kinds[value.kind], key, struct.pack(">" + value.kind, value.value))
    if isinstance(value, str):
        return _nbt_field(8, key, _nbt_string(value))
    if isinstance(value, dict):
        return _nbt_field(
            10,
            key,
            _nbt_compound(*(_encode_nbt_value(k, v) for k, v in value.items())),
        )
    if isinstance(value, tuple) and len(value) == 2 and value[0] in ("b", "i", "q"):
        fmt, raw = value
        kinds = {"b": 7, "i": 11, "q": 12}
        width = struct.calcsize(fmt)
        assert len(raw) % width == 0
        return _nbt_field(kinds[fmt], key, struct.pack(">i", len(raw) // width) + raw)
    raise TypeError(f"unsupported NBT test value for {key!r}: {value!r}")


def _encode_item_row(slot, item_id, count, patch=None):
    fields = [
        _nbt_field(1, "Slot", struct.pack(">b", slot)),
        _nbt_int("count", count),
        _nbt_field(8, "id", _nbt_string(item_id)),
    ]
    if patch is not None:
        fields.append(_encode_nbt_value("components", patch))
    return _nbt_compound(*fields)


def _encode_upgrade_row(slot, item_id, amount, patch=None):
    type_fields = [
        _nbt_field(8, "id", _nbt_string(item_id)),
        _nbt_int("count", 1),
    ]
    if patch is not None:
        type_fields.append(_encode_nbt_value("components", patch))
    return _nbt_compound(
        _nbt_field(1, "container", struct.pack(">b", slot)),
        _nbt_field(
            10,
            "stored",
            _nbt_compound(
                _nbt_field(10, "type", _nbt_compound(*type_fields)),
                _nbt_field(4, "amount", struct.pack(">q", amount)),
            ),
        ),
    )


def _encode_be(pos, block, items_rows=None, upgrade_rows=None):
    x, y, z = pos
    fields = [
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_field(8, "id", _nbt_string(block)),
    ]
    if items_rows is not None:
        fields.append(_nbt_list("Items", [_encode_item_row(*row) for row in items_rows]))
    if upgrade_rows is not None:
        fields.append(
            _nbt_field(
                10,
                "component_upgrade",
                _nbt_compound(
                    _nbt_list("items", [_encode_upgrade_row(*row) for row in upgrade_rows])
                ),
            )
        )
    return _nbt_compound(*fields)


def write_synthetic_region(directory, chunk_pos, entities):
    """Write a single-chunk Anvil `.mca` region at `chunk_pos` independently of the game."""
    cx, cz = chunk_pos
    root = _nbt_compound(
        _nbt_int("xPos", cx),
        _nbt_int("zPos", cz),
        _nbt_list("block_entities", entities),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    sectors = bytearray(3 * 4096)
    offset = 4 * (cx % 32 + 32 * (cz % 32))
    sectors[offset:offset + 4] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197:8197 + len(payload)] = payload
    (directory / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(sectors)


class E16Cases(unittest.TestCase):
    def test_auto_discovery_via_discover_and_run_py_list(self):
        discovered = discover()
        e16 = {name: entry for name, entry in discovered.items() if name.startswith("e16-")}
        self.assertEqual(sorted(e16), sorted(EXPECTED_CASES))
        expected_observer = Path(__file__).resolve().with_name("observer.rs")
        for name, block in EXPECTED_CASES.items():
            case, observer = e16[name]
            self.assertEqual(case.block, block, name)
            self.assertEqual(observer, expected_observer, name)

        listed = subprocess.run(
            [sys.executable, "-B", str(PA / "run.py"), "--list"],
            check=True,
            text=True,
            stdout=subprocess.PIPE,
        )
        names = listed.stdout.splitlines()
        for name in EXPECTED_CASES:
            self.assertIn(name, names, f"{name} missing from run.py --list")

    def test_all_shipped_e16_menus_match_java_contracts(self):
        for block, spec in JAVA_E16.items():
            menu_name = block.split(":")[1]
            path = MENUS / f"{menu_name}.json"
            self.assertTrue(path.is_file(), f"missing shipped menu {path}")
            menu = json.loads(path.read_text())
            self.assertEqual(menu["slots"], spec["slots"], f"{menu_name}: slots")
            self.assertEqual(menu["data_slots"], spec["data_slots"], f"{menu_name}: data_slots")
            if spec["results"] is None:
                self.assertNotIn("results", menu, f"{menu_name}: unexpected results")
            else:
                self.assertEqual(menu.get("results"), spec["results"], f"{menu_name}: results")
            if spec["block_slots"] is None:
                self.assertNotIn("block_slots", menu, f"{menu_name}: unexpected block_slots")
            else:
                self.assertEqual(
                    menu.get("block_slots"), spec["block_slots"], f"{menu_name}: block_slots"
                )
                # No persistent handler slots in either QIO transfer menu (`[null, null]`).
                self.assertTrue(all(slot is None for slot in menu["block_slots"]), menu_name)

        # Frequency selector window (`MekanismContainerTypes.java:165`): 0 slots, 0 data slots,
        # `player_inventory: false`.
        freq_menu = json.loads((MENUS / "qio_frequency_select_tile.json").read_text())
        self.assertEqual(freq_menu["slots"], 0)
        self.assertEqual(freq_menu["data_slots"], 0)
        self.assertIs(freq_menu["player_inventory"], False)

    def test_stage_packages_verifies_all_shipped_e16_menus_byte_identically(self):
        cases = e16_cases()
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

    def test_transfer_cases_keep_empty_handlers_and_upgrade_index_one_while_drive_array_persists(
        self,
    ):
        cases = e16_cases()
        for name in ("e16-qio_importer", "e16-qio_exporter"):
            case = cases[name]
            self.assertEqual(case.handlers, (), f"{name}: must have no persistent handler rows")
            self.assertEqual(
                case.upgrades,
                (upgrade(1, "minecraft:iron_ingot", 3),),
                f"{name}: upgrade output solely at component index 1",
            )

        drive_case = cases["e16-qio_drive_array"]
        self.assertEqual(
            drive_case.handlers,
            (handler(DRIVE_SLOT, "mekanism:qio_drive_base", 1, EXPECTED_DRIVE_PATCH),),
        )
        self.assertEqual(drive_case.upgrades, (), "drive array declares no upgrade support")

        dashboard_case = cases["e16-qio_dashboard"]
        dashboard_slots = [row["Slot"].value for row in dashboard_case.handlers]
        self.assertEqual(dashboard_slots, [0, 10])
        for result_slot in (9, 19, 29):
            self.assertNotIn(result_slot, dashboard_slots)
        self.assertEqual(dashboard_case.upgrades, ())

        adapter_case = cases["e16-qio_redstone_adapter"]
        self.assertEqual(adapter_case.handlers, ())
        self.assertEqual(adapter_case.upgrades, ())

    def test_negative_chunk_region_rejects_buffer_rows_in_exporter_and_importer(self):
        cases = e16_cases()
        # Chunk (-33, -1) -> region r.-2.-1.mca (negative x and z chunk coordinates).
        exporter_pos = (-513, 70, -3)
        importer_pos = (-514, 70, -3)
        with TemporaryDirectory() as tmp:
            region = Path(tmp)
            write_synthetic_region(
                region,
                (-33, -1),
                [
                    # Exporter: NO `Items` key at all; `component_upgrade.items` has ONLY index 1.
                    _encode_be(
                        exporter_pos,
                        "mekanism:qio_exporter",
                        items_rows=None,
                        upgrade_rows=[(1, "minecraft:iron_ingot", 3)],
                    ),
                    # Importer: NO `Items` key at all; `component_upgrade.items` has ONLY index 1.
                    _encode_be(
                        importer_pos,
                        "mekanism:qio_importer",
                        items_rows=None,
                        upgrade_rows=[(1, "minecraft:iron_ingot", 3)],
                    ),
                ],
            )
            exporter_be = block_entity(region, exporter_pos, "mekanism:qio_exporter")
            importer_be = block_entity(region, importer_pos, "mekanism:qio_importer")
            self.assertNotIn("Items", exporter_be)
            self.assertNotIn("Items", importer_be)

            exp_case = cases["e16-qio_exporter"]
            imp_case = cases["e16-qio_importer"]
            verify_storage(exporter_be, exp_case.handlers, exp_case.upgrades)
            verify_storage(importer_be, imp_case.handlers, imp_case.upgrades)

            # A leaked transient buffer row in exporter `Items` MUST fail verification!
            leaked_buffer = deepcopy(exporter_be)
            leaked_buffer["Items"] = [handler(0, "minecraft:stone", 4)]
            with self.assertRaises(AssertionError):
                verify_storage(leaked_buffer, exp_case.handlers, exp_case.upgrades)

            # A stray `Items` row in importer MUST fail verification!
            leaked_importer = deepcopy(importer_be)
            leaked_importer["Items"] = [handler(0, "minecraft:stone", 1)]
            with self.assertRaises(AssertionError):
                verify_storage(leaked_importer, imp_case.handlers, imp_case.upgrades)

            # Shifting upgrade output from component index 1 to 0 MUST fail!
            wrong_index = deepcopy(exporter_be)
            wrong_index["component_upgrade"]["items"][0]["container"] = Number("b", 0)
            with self.assertRaises(AssertionError):
                verify_storage(wrong_index, exp_case.handlers, exp_case.upgrades)

            # Leaving an extra upgrade input row at component index 0 MUST fail!
            extra_upgrade = deepcopy(exporter_be)
            extra_upgrade["component_upgrade"]["items"].append(
                upgrade(0, "minecraft:iron_ingot", 2)
            )
            with self.assertRaises(AssertionError):
                verify_storage(extra_upgrade, exp_case.handlers, exp_case.upgrades)

            # Uppercase `component_upgrade.Items` MUST fail!
            wrong_case = deepcopy(exporter_be)
            wrong_case["component_upgrade"]["Items"] = wrong_case["component_upgrade"].pop("items")
            with self.assertRaises(AssertionError):
                verify_storage(wrong_case, exp_case.handlers, exp_case.upgrades)

    def test_negative_chunk_region_verifies_drive_array_control_slot_and_component_patch(self):
        cases = e16_cases()
        drive_case = cases["e16-qio_drive_array"]
        drive_pos = (-515, 70, -3)
        with TemporaryDirectory() as tmp:
            region = Path(tmp)
            write_synthetic_region(
                region,
                (-33, -1),
                [
                    _encode_be(
                        drive_pos,
                        "mekanism:qio_drive_array",
                        items_rows=[
                            (DRIVE_SLOT, "mekanism:qio_drive_base", 1, EXPECTED_DRIVE_PATCH)
                        ],
                        upgrade_rows=None,
                    ),
                ],
            )
            drive_be = block_entity(region, drive_pos, "mekanism:qio_drive_array")
            verify_storage(drive_be, drive_case.handlers, drive_case.upgrades)

            # Dropping the occupied drive row (treating it like a transient slot) MUST fail!
            missing_drive = deepcopy(drive_be)
            missing_drive["Items"] = []
            with self.assertRaises(AssertionError):
                verify_storage(missing_drive, drive_case.handlers, drive_case.upgrades)

            # Moving the drive to the wrong slot index (5 -> 0) MUST fail!
            wrong_slot = deepcopy(drive_be)
            wrong_slot["Items"][0]["Slot"] = Number("b", 0)
            with self.assertRaises(AssertionError):
                verify_storage(wrong_slot, drive_case.handlers, drive_case.upgrades)

            # Mutating `mekanism:drive_metadata.count` value OR NBT tag width (`q` -> `i`) MUST fail!
            wrong_count = deepcopy(drive_be)
            wrong_count["Items"][0]["components"]["mekanism:drive_metadata"]["count"] = Number(
                "q", 43
            )
            with self.assertRaises(AssertionError):
                verify_storage(wrong_count, drive_case.handlers, drive_case.upgrades)

            wrong_width = deepcopy(drive_be)
            wrong_width["Items"][0]["components"]["mekanism:drive_metadata"]["count"] = Number(
                "i", DRIVE_STORED_COUNT
            )
            with self.assertRaises(AssertionError):
                verify_storage(wrong_width, drive_case.handlers, drive_case.upgrades)

            # Mutating `mekanism:drive_contents` LongArray payload MUST fail!
            wrong_contents = deepcopy(drive_be)
            wrong_contents["Items"][0]["components"]["mekanism:drive_contents"] = (
                "q",
                struct.pack(">3q", DRIVE_UUID_MSB, DRIVE_UUID_LSB, 99),
            )
            with self.assertRaises(AssertionError):
                verify_storage(wrong_contents, drive_case.handlers, drive_case.upgrades)

            # Adding an unexpected upgrade row to a drive array MUST fail!
            extra_upgrade = deepcopy(drive_be)
            extra_upgrade["component_upgrade"] = {
                "items": [upgrade(1, "minecraft:iron_ingot", 1)]
            }
            with self.assertRaises(AssertionError):
                verify_storage(extra_upgrade, drive_case.handlers, drive_case.upgrades)

    def test_negative_chunk_region_verifies_dashboard_and_redstone_adapter(self):
        cases = e16_cases()
        dash_pos = (-19, 64, -35)
        adapter_pos = (-20, 64, -35)
        with TemporaryDirectory() as tmp:
            region = Path(tmp)
            # Chunk (-2, -3) -> region r.-1.-1.mca.
            write_synthetic_region(
                region,
                (-2, -3),
                [
                    _encode_be(
                        dash_pos,
                        "mekanism:qio_dashboard",
                        items_rows=[
                            (0, "minecraft:cobblestone", 2),
                            (10, "minecraft:stick", 1),
                        ],
                        upgrade_rows=None,
                    ),
                    _encode_be(
                        adapter_pos,
                        "mekanism:qio_redstone_adapter",
                        items_rows=None,
                        upgrade_rows=None,
                    ),
                ],
            )
            dash_be = block_entity(region, dash_pos, "mekanism:qio_dashboard")
            adapter_be = block_entity(region, adapter_pos, "mekanism:qio_redstone_adapter")
            dash_case = cases["e16-qio_dashboard"]
            adapter_case = cases["e16-qio_redstone_adapter"]

            verify_storage(dash_be, dash_case.handlers, dash_case.upgrades)
            verify_storage(adapter_be, adapter_case.handlers, adapter_case.upgrades)

            # Stray crafting output at result slot 9 MUST fail!
            stray_result = deepcopy(dash_be)
            stray_result["Items"].append(handler(9, "minecraft:stick", 4))
            with self.assertRaises(AssertionError):
                verify_storage(stray_result, dash_case.handlers, dash_case.upgrades)

            # Stray `Items` row on 0-slot redstone adapter MUST fail!
            stray_adapter = deepcopy(adapter_be)
            stray_adapter["Items"] = [handler(0, "minecraft:redstone", 1)]
            with self.assertRaises(AssertionError):
                verify_storage(stray_adapter, adapter_case.handlers, adapter_case.upgrades)


if __name__ == "__main__":
    unittest.main()
