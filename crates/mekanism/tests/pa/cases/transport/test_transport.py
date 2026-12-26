"""P73 offline sandbox vectors for PA/cases/transport: discovery, menus, Java tier/cooldown
constants, and negative-chunk Anvil region persistence for sorter + mid-transit transporter.

Runs offline with Python's standard library only (no game binary, Java checkout, or `.local/`).
Expected values come from `mekanism-src@ae01d09a2753`:
- `TileEntityLogisticalSorter.java:100-111, 116-171`
- `TransporterTier.java:32-35`
- `LogisticalTransporterBase.java:406-424`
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

from cases.transport.case import (  # noqa: E402
    JAVA_TRANSPORTER_TIERS,
    SORTER_BLOCK,
    SORTER_COOLDOWN_TICKS,
    SORTER_DEACTIVATE_AT_DELAY,
    SORTER_HANDLERS,
    SORTER_UPGRADES,
    ULTIMATE_TRANSPORTER,
    inspect_transport_routing_save,
    verify_sorter_state,
    verify_transporter_in_transit,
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


def _nbt_int_array(key, values):
    return _nbt_field(11, key, struct.pack(">i", len(values)) + struct.pack(f">{len(values)}i", *values))


def _nbt_compounds(key, rows):
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def _write_synthetic_transport_region(
    save_dir,
    sorter_pos,
    pipe_pos,
    *,
    persisted_sorter_items=False,
    in_transit_count=0,
    rr_pos_kind="q",
):
    region = save_dir / "dimensions/minecraft/overworld/region"
    region.mkdir(parents=True)

    sx, sy, sz = sorter_pos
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
            _nbt_field(10, "stored", _nbt_compound(iron_type, _nbt_long("amount", 1))),
        )
    ]
    sorter_fields = [
        _nbt_int("x", sx),
        _nbt_int("y", sy),
        _nbt_int("z", sz),
        _nbt_field(8, "id", _nbt_string(SORTER_BLOCK)),
        _nbt_field(1, "eject", bytes([1])),
        _nbt_field(1, "round_robin", bytes([1])),
        _nbt_field(1, "single_item", bytes([1])),
        _nbt_field(
            10,
            "rr_target",
            _nbt_compound(
                _nbt_long("position", -141012366266304)
                if rr_pos_kind == "q"
                else _nbt_int("position", 123456),
                _nbt_field(8, "side", _nbt_string("north")),
            ),
        ),
        _nbt_field(
            10,
            "component_upgrade",
            _nbt_compound(_nbt_compounds("items", upgrade_rows)),
        ),
    ]
    if persisted_sorter_items:
        sorter_fields.append(
            _nbt_compounds(
                "Items",
                [
                    _nbt_compound(
                        _nbt_field(1, "Slot", bytes([0])),
                        _nbt_int("count", 1),
                        _nbt_field(8, "id", _nbt_string("minecraft:stone")),
                    )
                ],
            )
        )

    px, py, pz = pipe_pos
    transit_rows = [
        _nbt_compound(
            _nbt_field(8, "color", _nbt_string("red")),
            _nbt_int("progress", 40),
            _nbt_long("original_location", 987654),
            _nbt_field(8, "path_type", _nbt_string("dest")),
            _nbt_field(
                10,
                "item",
                _nbt_compound(
                    _nbt_field(
                        10,
                        "type",
                        _nbt_compound(
                            _nbt_field(8, "id", _nbt_string("minecraft:iron_ingot")),
                            _nbt_int("count", 1),
                        ),
                    ),
                    _nbt_long("amount", 5),
                ),
            ),
        )
        for _ in range(in_transit_count)
    ]
    pipe_be = _nbt_compound(
        _nbt_int("x", px),
        _nbt_int("y", py),
        _nbt_int("z", pz),
        _nbt_field(8, "id", _nbt_string(ULTIMATE_TRANSPORTER)),
        _nbt_field(1, "redstone", bytes([0])),
        _nbt_field(1, "connections", bytes([0])),
        _nbt_field(1, "acceptors", bytes([0])),
        _nbt_int_array("connection", [0, 0, 0, 0, 0, 0]),
        _nbt_compounds("items", transit_rows),
    )

    def chest(x, z, count):
        rows = []
        if count:
            rows.append(_nbt_compound(
                _nbt_field(1, "Slot", bytes([0])),
                _nbt_int("count", count),
                _nbt_field(8, "id", _nbt_string("minecraft:stone")),
            ))
        return _nbt_compound(
            _nbt_int("x", x), _nbt_int("y", sy), _nbt_int("z", z),
            _nbt_field(8, "id", _nbt_string("minecraft:chest")),
            _nbt_compounds("Items", rows),
        )

    second_pipe = _nbt_compound(
        _nbt_int("x", px + 1), _nbt_int("y", py), _nbt_int("z", pz),
        _nbt_field(8, "id", _nbt_string(ULTIMATE_TRANSPORTER)),
        _nbt_int_array("connection", [0] * 6),
    )
    cx, cz = sx // 16, sz // 16
    root = _nbt_compound(
        _nbt_int("xPos", cx),
        _nbt_int("zPos", cz),
        _nbt_compounds("block_entities", [
            _nbt_compound(*sorter_fields), pipe_be, second_pipe,
            chest(sx - 1, sz, 0), chest(sx + 3, sz, 2), chest(sx + 2, sz + 1, 2),
        ]),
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


class TransportPACases(unittest.TestCase):
    def test_runner_discovers_transport_cases_and_stages_shipped_sorter_menu(self):
        cases = discover()
        for name, expected_type in (
            ("transport-sorter", Case),
            ("transport-routing-scenario", Scenario),
        ):
            self.assertIn(name, cases)
            case, observer = cases[name]
            self.assertIsInstance(case, expected_type)
            self.assertTrue(observer.is_file())
            self.assertEqual(observer.parent.name, "transport")

        with TemporaryDirectory() as tmp:
            carried = Path(tmp) / "carried"
            _dummy_carried(carried)
            for name in ("transport-sorter", "transport-routing-scenario"):
                dest = Path(tmp) / f"staged-{name}"
                stage_packages(dest, carried, name, cases[name][0])

    def test_shipped_sorter_menu_and_java_tier_and_delay_constants(self):
        menu = json.loads((MENUS / "logistical_sorter.json").read_text())
        self.assertEqual(menu["slots"], 3)
        self.assertEqual(menu["data_slots"], 8)

        # `TransporterTier.java:32-35`
        self.assertEqual(
            JAVA_TRANSPORTER_TIERS,
            {
                "basic": (1, 5),
                "advanced": (16, 10),
                "elite": (32, 20),
                "ultimate": (64, 50),
            },
        )
        # `TileEntityLogisticalSorter.java:116-156`
        self.assertEqual(SORTER_COOLDOWN_TICKS, 10)
        self.assertEqual(SORTER_DEACTIVATE_AT_DELAY, 6)

    def test_negative_chunk_region_verifies_sorter_and_mid_transit_transporter(self):
        sorter_pos = (-516, 64, -2)
        pipe_pos = (-515, 64, -2)
        witness = {
            "source": (-517, 64, -2),
            "sorter": sorter_pos,
            "pipe_a": pipe_pos,
            "pipe_b": (-514, 64, -2),
            "dest_east": (-513, 64, -2),
            "dest_south": (-514, 64, -1),
        }

        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            _write_synthetic_transport_region(save_dir, sorter_pos, pipe_pos)
            inspect_transport_routing_save(save_dir, witness)

            region = save_dir / "dimensions/minecraft/overworld/region"
            sorter_be = block_entity(region, sorter_pos, SORTER_BLOCK)
            verify_storage(sorter_be, SORTER_HANDLERS, SORTER_UPGRADES)
            verify_sorter_state(sorter_be, expect_rr_target=True)

        # A completed delivery cannot also retain an in-flight stack.
        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            _write_synthetic_transport_region(save_dir, sorter_pos, pipe_pos, in_transit_count=1)
            with self.assertRaises(AssertionError):
                inspect_transport_routing_save(save_dir, witness)
            region = save_dir / "dimensions/minecraft/overworld/region"
            pipe_be = block_entity(region, pipe_pos, ULTIMATE_TRANSPORTER)
            verify_transporter_in_transit(
                pipe_be,
                expected_stacks=[{"color": "red", "item": "minecraft:iron_ingot", "amount": 5}],
            )

            # Duplicated in-transit stack must fail!
            duplicated = deepcopy(pipe_be)
            duplicated["items"].append(deepcopy(duplicated["items"][0]))
            with self.assertRaises(AssertionError):
                verify_transporter_in_transit(
                    duplicated,
                    expected_stacks=[{"color": "red", "item": "minecraft:iron_ingot", "amount": 5}],
                )

            # Uppercase ITEMS key must fail!
            upper = deepcopy(pipe_be)
            upper["ITEMS"] = upper.pop("items")
            with self.assertRaises(AssertionError):
                verify_transporter_in_transit(
                    upper,
                    expected_stacks=[{"color": "red", "item": "minecraft:iron_ingot", "amount": 5}],
                )

            # Unexpected persisted `Items` on sorter must fail (`persists(ITEM) == false`).
            bad_sorter = deepcopy(sorter_be)
            bad_sorter["Items"] = [handler(0, "minecraft:stone", 1)]
            with self.assertRaises(AssertionError):
                verify_storage(bad_sorter, SORTER_HANDLERS, SORTER_UPGRADES)

        # Persisted `Items` on sorter in synthetic region must fail `inspect_transport_routing_save`.
        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            _write_synthetic_transport_region(
                save_dir, sorter_pos, pipe_pos, persisted_sorter_items=True
            )
            with self.assertRaises(AssertionError):
                inspect_transport_routing_save(save_dir, witness)

        # Wrong integer width for `rr_target.position` must fail.
        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            _write_synthetic_transport_region(save_dir, sorter_pos, pipe_pos, rr_pos_kind="i")
            with self.assertRaises(AssertionError):
                inspect_transport_routing_save(save_dir, witness)


if __name__ == "__main__":
    unittest.main()
