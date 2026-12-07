"""P53's PA sandbox tests: case discovery, staging, Java slot layout, and entity NBT verification.

Runs without a game binary, a Java checkout, or prepared resources (Python standard library only).
Expected values come from Java (`mekanism-src@ae01d09a2753`):
* `EntityRobit.java:220-246`: 27 general slots (`0..27`), energy slot (`27`), smelting input (`28`),
  smelting output (`29`).
* `RobitContainer.java` + `GuiRobitMain.java` / `GuiRobitInventory.java` / `GuiRobitSmelting.java`:
  three shipped menus (`main_robit.json`, `inventory_robit.json`, `smelting_robit.json`), while
  `CraftingRobitContainer` and `RepairRobitContainer` remain refused under B5.
"""
import json
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory
import unittest
import zlib

PA = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PA))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from case import (  # noqa: E402
    ATTACHMENTS_KEY,
    ENERGY_SLOT,
    GENERAL_SLOTS,
    ROBIT_ATTACHMENT_ID,
    ROBIT_ENTITY_ID,
    ROBIT_MENUS,
    SLOT_COUNT,
    SMELTING_INPUT_SLOT,
    SMELTING_OUTPUT_SLOT,
    find_robit_entity,
    verify_robit_nbt,
)
from runner_source import (  # noqa: E402
    Scenario,
    discover,
    installed,
    stage_packages,
    stage_runner,
)

MENUS_DIR = PA.parents[1] / "data" / "mekanism" / "sunrise" / "menu"


def _nbt_string(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def _nbt_field(kind, name, data):
    return bytes([kind]) + _nbt_string(name) + data


def _nbt_compound(*fields):
    return b"".join(fields) + b"\0"


def _nbt_byte(key, value):
    return _nbt_field(1, key, struct.pack(">b", value))


def _nbt_int(key, value):
    return _nbt_field(3, key, struct.pack(">i", value))


def _nbt_long(key, value):
    return _nbt_field(4, key, struct.pack(">q", value))


def _nbt_str(key, value):
    return _nbt_field(8, key, _nbt_string(value))


def _nbt_compounds(key, rows):
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def _nbt_slot(item_id, amount):
    if item_id is None:
        return _nbt_compound()
    return _nbt_compound(
        _nbt_field(10, "type", _nbt_compound(_nbt_str("id", item_id), _nbt_int("count", 1))),
        _nbt_long("amount", amount),
    )


def _write_synthetic_entity_region(directory, *, skin="mekanism:allay", energy=4500, progress=37,
                                   recipes_used=None, slot_overrides=None):
    """Build an Anvil `entities/r.-2.-1.mca` holding a saved `mekanism:robit` at chunk (-33, -1)."""
    slots = [None] * SLOT_COUNT
    if slot_overrides:
        for index, value in slot_overrides.items():
            slots[index] = value
    containers = [_nbt_slot(*entry) if entry is not None else _nbt_slot(None, 0) for entry in slots]

    used_fields = [
        _nbt_int(recipe_id, count)
        for recipe_id, count in (recipes_used or {"minecraft:iron_ingot_from_smelting_iron_ore": 1}).items()
    ]
    state = _nbt_compound(
        _nbt_str("security_mode", "public"),
        _nbt_byte("follow", 0),
        _nbt_byte("pickup_drops", 1),
        _nbt_byte("default_manually_selected", 0),
        _nbt_str("skin", skin),
        _nbt_long("energy", energy),
        _nbt_int("progress", progress),
        _nbt_field(10, "recipes_used", _nbt_compound(*used_fields)),
        _nbt_field(
            10,
            "components",
            _nbt_compound(
                _nbt_field(10, "mekanism:items", _nbt_compound(_nbt_compounds("containers", containers)))
            ),
        ),
    )
    ns, name = ROBIT_ATTACHMENT_ID.split(":", 1)
    envelope = _nbt_compound(_nbt_field(10, "value", state))
    robit = _nbt_compound(
        _nbt_str("id", ROBIT_ENTITY_ID),
        _nbt_field(
            10,
            ATTACHMENTS_KEY,
            _nbt_compound(_nbt_field(10, ns, _nbt_compound(_nbt_field(10, name, envelope)))),
        ),
    )
    root = _nbt_compound(_nbt_compounds("Entities", [robit]))
    payload = zlib.compress(b"\x0a\0\0" + root)
    # Chunk (-33, -1) is local (31, 31) in region (-2, -1).
    sectors = bytearray(3 * 4096)
    sectors[4092:4096] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197:8197 + len(payload)] = payload
    (directory / "r.-2.-1.mca").write_bytes(sectors)


class RobitPaCase(unittest.TestCase):
    def test_discovery_and_mod_set(self):
        cases = discover()
        self.assertIn("robit", cases)
        case, observer = cases["robit"]
        self.assertIsInstance(case, Scenario)
        self.assertEqual(observer, Path(__file__).resolve().with_name("observer.rs"))
        self.assertEqual(tuple(installed(case, "robit")), ("mekanism",))

    def test_staging_packages_and_runner(self):
        case, observer = discover()["robit"]
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            carried = root / "carried"
            for subdir in ("assets", "data"):
                (carried / "mekanism" / subdir).mkdir(parents=True)
            dest = root / "staged-mods"
            stage_packages(dest, carried, "robit", case)
            for menu_name in ROBIT_MENUS:
                rel = Path("data/mekanism/sunrise/menu") / f"{menu_name}.json"
                self.assertEqual(
                    (dest / "mekanism" / rel).read_bytes(),
                    (MENUS_DIR / f"{menu_name}.json").read_bytes(),
                )
            self.assertTrue((dest / "pa_observer/sunrise-mod.toml").is_file())

            runner_dir = root / "runner"
            stage_runner(runner_dir, "robit")
            main_rs = (runner_dir / "src/main.rs").read_text()
            self.assertIn(str(observer), main_rs)
            self.assertIn('Ok("robit")', main_rs)

    def test_java_slot_partition_and_shipped_menu_contracts(self):
        # EntityRobit.java:220-246: 0..27 general, 27 energy, 28 smelt input, 29 smelt output.
        self.assertEqual(list(GENERAL_SLOTS), list(range(0, 27)))
        self.assertEqual(ENERGY_SLOT, 27)
        self.assertEqual(SMELTING_INPUT_SLOT, 28)
        self.assertEqual(SMELTING_OUTPUT_SLOT, 29)
        self.assertEqual(SLOT_COUNT, 30)

        for menu_name, expected in ROBIT_MENUS.items():
            path = MENUS_DIR / f"{menu_name}.json"
            self.assertTrue(path.is_file(), path)
            actual = json.loads(path.read_text())
            self.assertEqual(actual, expected, f"{menu_name}.json drifted from Robit menu contract")

        # B5: blockless crafting and repair containers are intentionally absent from shipped menus.
        self.assertFalse((MENUS_DIR / "crafting_robit.json").exists())
        self.assertFalse((MENUS_DIR / "repair_robit.json").exists())

    def test_independent_entity_region_nbt_verification(self):
        with TemporaryDirectory() as tmp:
            entities_dir = Path(tmp)
            overrides = {
                0: ("minecraft:cobblestone", 12),
                26: ("minecraft:torch", 8),
                ENERGY_SLOT: ("minecraft:redstone", 4),
                SMELTING_INPUT_SLOT: ("minecraft:iron_ore", 2),
                SMELTING_OUTPUT_SLOT: ("minecraft:iron_ingot", 1),
            }
            _write_synthetic_entity_region(entities_dir, slot_overrides=overrides)
            entity = find_robit_entity(entities_dir, (-513, 70, -3))
            verify_robit_nbt(
                entity,
                expected_skin="mekanism:allay",
                expected_energy=4500,
                expected_progress=37,
                expected_recipes_used={"minecraft:iron_ingot_from_smelting_iron_ore": 1},
                expected_slots={
                    0: ("minecraft:cobblestone", 12),
                    1: None,
                    26: ("minecraft:torch", 8),
                    ENERGY_SLOT: ("minecraft:redstone", 4),
                    SMELTING_INPUT_SLOT: ("minecraft:iron_ore", 2),
                    SMELTING_OUTPUT_SLOT: ("minecraft:iron_ingot", 1),
                },
            )

            # Reject wrong skin, progress, energy, or slot contents.
            with self.assertRaises(AssertionError):
                verify_robit_nbt(entity, expected_skin="mekanism:robit")
            with self.assertRaises(AssertionError):
                verify_robit_nbt(entity, expected_progress=0)
            with self.assertRaises(AssertionError):
                verify_robit_nbt(entity, expected_slots={SMELTING_OUTPUT_SLOT: ("minecraft:gold_ingot", 1)})


if __name__ == "__main__":
    unittest.main()
