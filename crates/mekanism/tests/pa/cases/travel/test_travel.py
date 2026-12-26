"""P73 offline sandbox vectors for PA/cases/travel: discovery, menus, Java cost/frame constants,
and negative-chunk Anvil region persistence.

Runs offline with Python's standard library only (no game binary, Java checkout, or `.local/`).
Expected values come from `mekanism-src@ae01d09a2753`:
- `TileEntityTeleporter.java:104-117, 150-154, 264-309, 352, 489-544, 568-586`
- `TileEntityQuantumEntangloporter.java:69-94`, `InventoryFrequency.java:174`
- `EntityRobit.java:409-429`
"""
from copy import deepcopy
import json
import math
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory
import unittest
import zlib

PA = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PA))

from cases.travel.case import (  # noqa: E402
    DECOY_FREQUENCY,
    ENTANGLOPORTER_BLOCK,
    ENTANGLOPORTER_HANDLERS,
    ENTANGLOPORTER_UPGRADES,
    NORTH_FRAME_OFFSETS,
    PAIR_FREQUENCY,
    TELEPORT_DELAY_TICKS,
    TELEPORTER_BASE_USAGE,
    TELEPORTER_BLOCK,
    TELEPORTER_DIMENSION_PENALTY,
    TELEPORTER_DISTANCE_USAGE,
    TELEPORTER_HANDLERS,
    TELEPORTER_UPGRADES,
    inspect_travel_pair_save,
    verify_teleporter_frequency_and_energy,
)
from region import Number, block_entity, handler, verify_storage  # noqa: E402
from runner_source import Case, MODS, Scenario, discover, stage_packages  # noqa: E402

MENUS = PA.parents[1] / "data" / "mekanism" / "sunrise" / "menu"


def _nbt_string(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def _nbt_field(kind, name, data):
    return bytes([kind]) + _nbt_string(name) + data


def _nbt_compound(*fields):
    return b"".join(fields) + b"\0"


def _nbt_int(key, value):
    return _nbt_field(3, key, struct.pack(">i", value))


def _nbt_long(key, value):
    return _nbt_field(4, key, struct.pack(">q", value))


def _nbt_compounds(key, rows):
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def _write_synthetic_travel_region(
    save_dir,
    source_pos,
    dest_pos,
    *,
    frequency=PAIR_FREQUENCY,
    energy_tag_kind="q",
    energy_amount=1_000,
    extra_handler=False,
):
    region = save_dir / "dimensions/minecraft/overworld/region"
    region.mkdir(parents=True)

    def _teleporter_be(pos, with_slots):
        x, y, z = pos
        fields = [
            _nbt_int("x", x),
            _nbt_int("y", y),
            _nbt_int("z", z),
            _nbt_field(8, "id", _nbt_string(TELEPORTER_BLOCK)),
            _nbt_field(8, "control_type", _nbt_string("disabled")),
            _nbt_field(
                10,
                "component_frequency",
                _nbt_compound(
                    _nbt_field(
                        10,
                        "teleporter",
                        _nbt_compound(
                            _nbt_field(11, "owner", struct.pack(">iiiii", 4, 0, 0, 0, 73)),
                            _nbt_field(8, "name", _nbt_string(frequency)),
                            _nbt_field(8, "security_mode", _nbt_string("public")),
                        ),
                    )
                ),
            ),
            _nbt_field(
                10,
                "energy_container",
                _nbt_compound(
                    _nbt_long("stored", energy_amount)
                    if energy_tag_kind == "q"
                    else _nbt_int("stored", energy_amount)
                ),
            ),
        ]
        if with_slots:
            items = [
                _nbt_compound(
                    _nbt_field(1, "Slot", bytes([0])),
                    _nbt_int("count", 1),
                    _nbt_field(8, "id", _nbt_string("minecraft:redstone")),
                )
            ]
            if extra_handler:
                items.append(
                    _nbt_compound(
                        _nbt_field(1, "Slot", bytes([1])),
                        _nbt_int("count", 1),
                        _nbt_field(8, "id", _nbt_string("minecraft:stone")),
                    )
                )
            iron_type = _nbt_field(
                10,
                "type",
                _nbt_compound(
                    _nbt_field(8, "id", _nbt_string("minecraft:iron_ingot")),
                    _nbt_int("count", 1),
                ),
            )
            upgrade_rows = [
                _nbt_compound(
                    _nbt_field(1, "container", bytes([1])),
                    _nbt_field(
                        10,
                        "stored",
                        _nbt_compound(iron_type, _nbt_long("amount", 2)),
                    ),
                )
            ]
            fields.append(_nbt_compounds("Items", items))
            fields.append(
                _nbt_field(
                    10,
                    "component_upgrade",
                    _nbt_compound(_nbt_compounds("items", upgrade_rows)),
                )
            )
        return _nbt_compound(*fields)

    cx, cz = source_pos[0] // 16, source_pos[2] // 16
    assert (dest_pos[0] // 16, dest_pos[2] // 16) == (cx, cz)
    root = _nbt_compound(
        _nbt_int("xPos", cx),
        _nbt_int("zPos", cz),
        _nbt_compounds(
            "block_entities",
            [_teleporter_be(source_pos, True), _teleporter_be(dest_pos, False)],
        ),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    sectors = bytearray(3 * 4096)
    loc_offset = 4 * ((cx % 32) + 32 * (cz % 32))
    sectors[loc_offset : loc_offset + 4] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197 : 8197 + len(payload)] = payload
    (region / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(sectors)


def _dummy_carried(root):
    for _, folder in MODS.values():
        for subdir in ("assets", "data"):
            (root / folder / subdir).mkdir(parents=True, exist_ok=True)


class TravelPACases(unittest.TestCase):
    def test_runner_discovers_all_travel_cases_and_stages_shipped_menus(self):
        cases = discover()
        for name, expected_type in (
            ("travel-teleporter", Case),
            ("travel-entangloporter", Case),
            ("travel-pair-scenario", Scenario),
        ):
            self.assertIn(name, cases)
            case, observer = cases[name]
            self.assertIsInstance(case, expected_type)
            self.assertTrue(observer.is_file())
            self.assertEqual(observer.parent.name, "travel")

        with TemporaryDirectory() as tmp:
            carried = Path(tmp) / "carried"
            _dummy_carried(carried)
            for name in ("travel-teleporter", "travel-entangloporter", "travel-pair-scenario"):
                dest = Path(tmp) / f"staged-{name}"
                stage_packages(dest, carried, name, cases[name][0])

    def test_shipped_travel_menus_and_java_cost_constants(self):
        tele_menu = json.loads((MENUS / "teleporter.json").read_text())
        # `TileEntityTeleporter.java:150-154` + 2 upgrade slots = 3 slots, 9 data_slots.
        self.assertEqual(tele_menu["slots"], 3)
        self.assertEqual(tele_menu["data_slots"], 9)

        qe_menu = json.loads((MENUS / "quantum_entangloporter.json").read_text())
        # `quantum_entangloporter.json`: 2 upgrade slots, 12 data_slots, [null, null] block_slots.
        self.assertEqual(qe_menu["slots"], 2)
        self.assertEqual(qe_menu["data_slots"], 12)
        self.assertEqual(qe_menu["results"], [1])
        self.assertEqual(qe_menu["block_slots"], [None, None])

        # `TileEntityTeleporter.java:568-586`: 9 distinct frame offsets.
        self.assertEqual(len(NORTH_FRAME_OFFSETS), 9)
        self.assertEqual(len(set(NORTH_FRAME_OFFSETS)), 9)

        # `TileEntityTeleporter.java:352, 489-544`: entity at (0.5, 64, -1.5) -> (5, 64, 0)
        # with 1 passenger: (100 + round(2 * sqrt(22.5))) * 2 = 109 * 2 = 218 J.
        self.assertEqual(TELEPORT_DELAY_TICKS, 5)
        self.assertEqual(TELEPORTER_BASE_USAGE, 100)
        self.assertEqual(TELEPORTER_DISTANCE_USAGE, 2)
        self.assertEqual(TELEPORTER_DIMENSION_PENALTY, 10_000)
        dist = math.sqrt((0.5 - 5.0) ** 2 + (64.0 - 64.0) ** 2 + (-1.5 - 0.0) ** 2)
        single_cost = TELEPORTER_BASE_USAGE + round(TELEPORTER_DISTANCE_USAGE * dist)
        self.assertEqual(single_cost, 109)
        self.assertEqual(single_cost * 2, 218)

    def test_negative_chunk_region_verifies_pair_and_rejects_wrong_frequency_or_width(self):
        # Chunk (-33, -1) in region r.-2.-1.mca (negative coordinates).
        source_pos = (-520, 64, -4)
        dest_pos = (-515, 64, -4)
        witness = {"source": source_pos, "dest": dest_pos}

        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            _write_synthetic_travel_region(save_dir, source_pos, dest_pos)
            inspect_travel_pair_save(save_dir, witness)

            be = block_entity(
                save_dir / "dimensions/minecraft/overworld/region",
                source_pos,
                TELEPORTER_BLOCK,
            )
            verify_storage(be, TELEPORTER_HANDLERS, TELEPORTER_UPGRADES)
            verify_teleporter_frequency_and_energy(
                be, expected_frequency=PAIR_FREQUENCY, expected_energy=1_000
            )

            # Uppercase `Items` in component_upgrade must fail.
            bad_upgrade = deepcopy(be)
            bad_upgrade["component_upgrade"]["Items"] = bad_upgrade["component_upgrade"].pop("items")
            with self.assertRaises(AssertionError):
                verify_storage(bad_upgrade, TELEPORTER_HANDLERS, TELEPORTER_UPGRADES)

            # Extra handler slot must fail.
            extra = deepcopy(be)
            extra["Items"].append(handler(1, "minecraft:stone", 1))
            with self.assertRaises(AssertionError):
                verify_storage(extra, TELEPORTER_HANDLERS, TELEPORTER_UPGRADES)

        for amount in (999, 1_001):
            with self.subTest(amount=amount), TemporaryDirectory() as tmp:
                save_dir = Path(tmp)
                _write_synthetic_travel_region(save_dir, source_pos, dest_pos, energy_amount=amount)
                with self.assertRaises(AssertionError):
                    inspect_travel_pair_save(save_dir, witness)

        # Decoy frequency must be rejected.
        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            _write_synthetic_travel_region(
                save_dir, source_pos, dest_pos, frequency=DECOY_FREQUENCY
            )
            with self.assertRaises(AssertionError):
                inspect_travel_pair_save(save_dir, witness)

        # Wrong integer width (Int instead of Long for energy_container.stored) must be rejected.
        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            _write_synthetic_travel_region(save_dir, source_pos, dest_pos, energy_tag_kind="i")
            with self.assertRaises(AssertionError):
                inspect_travel_pair_save(save_dir, witness)

        # Extra occupied handler row in synthetic region must be rejected.
        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            _write_synthetic_travel_region(save_dir, source_pos, dest_pos, extra_handler=True)
            with self.assertRaises(AssertionError):
                inspect_travel_pair_save(save_dir, witness)

    def test_entangloporter_empty_items_and_upgrade_storage_contract(self):
        entity = {
            "id": ENTANGLOPORTER_BLOCK,
            "Items": [],
            "component_upgrade": {
                "items": [
                    {
                        "container": Number("b", 1),
                        "stored": {
                            "type": {"id": "minecraft:iron_ingot", "count": Number("i", 1)},
                            "amount": Number("q", 2),
                        },
                    }
                ]
            },
        }
        verify_storage(entity, ENTANGLOPORTER_HANDLERS, ENTANGLOPORTER_UPGRADES)
        with self.assertRaises(AssertionError):
            bad = deepcopy(entity)
            bad["Items"].append(handler(0, "minecraft:stone", 1))
            verify_storage(bad, ENTANGLOPORTER_HANDLERS, ENTANGLOPORTER_UPGRADES)


if __name__ == "__main__":
    unittest.main()
