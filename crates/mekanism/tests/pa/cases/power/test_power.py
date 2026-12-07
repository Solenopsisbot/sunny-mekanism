"""P73 offline sandbox vectors for PA/cases/power: discovery, shipped energy_cube menu,
Java CableTier & EnergyCubeTier constants, and cross-dimension Anvil region persistence.

Runs offline with Python's standard library only (no game binary, Java checkout, or `.local/`).
Expected values come from `mekanism-src@ae01d09a2753`:
- `CableTier.java:29-32`
- `EnergyCubeTier.java:28-32, 50-52`
- `TileEntityEnergyCube.java:82-106`
- `GuiEnergyCube.java:31-34`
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

from cases.power.case import (  # noqa: E402
    BASIC_ENERGY_CUBE,
    BASIC_UNIVERSAL_CABLE,
    CHARGE_SLOT_XY,
    DISCHARGE_SLOT_XY,
    ENERGY_CUBE_HANDLERS,
    ENERGY_CUBE_UPGRADES,
    JAVA_CABLE_TIERS,
    JAVA_ENERGY_CUBE_TIERS,
    inspect_cable_cube_save,
    verify_energy_cube_saved,
    verify_universal_cable_saved,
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
    return _nbt_field(
        11,
        key,
        struct.pack(">i", len(values)) + struct.pack(f">{len(values)}i", *values),
    )


def _nbt_compounds(key, rows):
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def _write_chunk(region_dir, cx, cz, block_entities):
    region_dir.mkdir(parents=True, exist_ok=True)
    root = _nbt_compound(
        _nbt_int("xPos", cx),
        _nbt_int("zPos", cz),
        _nbt_compounds("block_entities", block_entities),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    sectors = bytearray(3 * 4096)
    loc_offset = 4 * ((cx % 32) + 32 * (cz % 32))
    sectors[loc_offset : loc_offset + 4] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197 : 8197 + len(payload)] = payload
    (region_dir / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(sectors)


def _cube_be(pos, energy, *, energy_tag_kind="q"):
    x, y, z = pos
    fields = [
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_field(8, "id", _nbt_string(BASIC_ENERGY_CUBE)),
    ]
    if energy > 0:
        tag = _nbt_long("mekanism:energy", energy) if energy_tag_kind == "q" else _nbt_int("mekanism:energy", energy)
        fields.append(_nbt_field(10, "components", _nbt_compound(tag)))
    return _nbt_compound(*fields)


def _cable_be(pos, energy, *, energy_tag_kind="q"):
    x, y, z = pos
    return _nbt_compound(
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_field(8, "id", _nbt_string(BASIC_UNIVERSAL_CABLE)),
        _nbt_field(1, "redstone", bytes([0])),
        _nbt_field(1, "connections", bytes([1 << 5])),
        _nbt_field(1, "acceptors", bytes([1 << 4])),
        _nbt_int_array("connection", [0, 0, 0, 0, 0, 0]),
        _nbt_long("energy", energy) if energy_tag_kind == "q" else _nbt_int("energy", energy),
    )


def _dummy_carried(root):
    for _, folder in MODS.values():
        for subdir in ("assets", "data"):
            (root / folder / subdir).mkdir(parents=True, exist_ok=True)


class PowerPACases(unittest.TestCase):
    def test_runner_discovers_power_cases_and_stages_shipped_energy_cube_menu(self):
        cases = discover()
        for name, expected_type in (
            ("power-energy-cube", Case),
            ("power-cable-cube-scenario", Scenario),
        ):
            self.assertIn(name, cases)
            case, observer = cases[name]
            self.assertIsInstance(case, expected_type)
            self.assertTrue(observer.is_file())
            self.assertEqual(observer.parent.name, "power")

        with TemporaryDirectory() as tmp:
            carried = Path(tmp) / "carried"
            _dummy_carried(carried)
            for name in ("power-energy-cube", "power-cable-cube-scenario"):
                dest = Path(tmp) / f"staged-{name}"
                stage_packages(dest, carried, name, cases[name][0])

    def test_shipped_energy_cube_menu_and_java_tier_constants(self):
        menu = json.loads((MENUS / "energy_cube.json").read_text())
        self.assertEqual(menu["slots"], 2)
        self.assertEqual(menu["data_slots"], 6)
        self.assertTrue(menu["player_equipment"])

        # `CableTier.java:29-32`
        self.assertEqual(
            JAVA_CABLE_TIERS,
            {
                "basic": 8_000,
                "advanced": 128_000,
                "elite": 1_024_000,
                "ultimate": 8_192_000,
            },
        )
        # `EnergyCubeTier.java:28-32, 50-52`
        self.assertEqual(
            JAVA_ENERGY_CUBE_TIERS,
            {
                "basic": (5_000, 500),
                "advanced": (10_000, 1_000),
                "elite": (25_000, 2_500),
                "ultimate": (75_000, 2_147_483_647),
                "creative": (9_223_372_036_854_775_807, 2_147_483_647),
            },
        )
        # `TileEntityEnergyCube.java:84-85`
        self.assertEqual(DISCHARGE_SLOT_XY, (17, 35))
        self.assertEqual(CHARGE_SLOT_XY, (143, 35))

    def test_cross_dimension_negative_chunk_region_persistence_and_rejection(self):
        # Negative chunk (-33, -1) in region r.-2.-1.mca in BOTH overworld and nether!
        cable_pos = (-516, 64, -3)
        cube_pos = (-515, 64, -3)
        cx, cz = cable_pos[0] // 16, cable_pos[2] // 16
        witness = {
            "src_cube": (-517, 64, -3),
            "cable_a": cable_pos,
            "cable_b": (-515, 64, -2),
            "dst_cube": cube_pos,
            "nether_cube": cube_pos,
            "expected_dst_energy": 5_000,
            "expected_cable_energy": 600,
        }

        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            _write_chunk(
                save_dir / "dimensions/minecraft/overworld/region",
                cx,
                cz,
                [_cable_be(cable_pos, 600), _cube_be(cube_pos, 5_000)],
            )
            _write_chunk(
                save_dir / "dimensions/minecraft/the_nether/region",
                cx,
                cz,
                [_cube_be(cube_pos, 0)],
            )
            inspect_cable_cube_save(save_dir, witness)

            overworld = save_dir / "dimensions/minecraft/overworld/region"
            cube_be = block_entity(overworld, cube_pos, BASIC_ENERGY_CUBE)
            verify_energy_cube_saved(cube_be, expected_energy=5_000)
            cable_be = block_entity(overworld, cable_pos, BASIC_UNIVERSAL_CABLE)
            verify_universal_cable_saved(cable_be, expected_energy=600)

            # Extra inventory row on energy cube must fail `verify_storage`.
            bad_cube = deepcopy(cube_be)
            bad_cube["Items"] = [handler(0, "minecraft:stone", 1)]
            with self.assertRaises(AssertionError):
                verify_storage(bad_cube, ENERGY_CUBE_HANDLERS, ENERGY_CUBE_UPGRADES)

            # Wrong cable share must fail.
            with self.assertRaises(AssertionError):
                verify_universal_cable_saved(cable_be, expected_energy=599)

        # Cross-dimension leakage (nether cube non-zero) must fail!
        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            _write_chunk(
                save_dir / "dimensions/minecraft/overworld/region",
                cx,
                cz,
                [_cable_be(cable_pos, 600), _cube_be(cube_pos, 5_000)],
            )
            _write_chunk(
                save_dir / "dimensions/minecraft/the_nether/region",
                cx,
                cz,
                [_cube_be(cube_pos, 100)],
            )
            with self.assertRaises(AssertionError):
                inspect_cable_cube_save(save_dir, witness)

        # Wrong NBT integer width (Int instead of Long) must fail for both cube and cable!
        for cube_kind, cable_kind in (("i", "q"), ("q", "i")):
            with self.subTest(cube_kind=cube_kind, cable_kind=cable_kind):
                with TemporaryDirectory() as tmp:
                    save_dir = Path(tmp)
                    _write_chunk(
                        save_dir / "dimensions/minecraft/overworld/region",
                        cx,
                        cz,
                        [
                            _cable_be(cable_pos, 600, energy_tag_kind=cable_kind),
                            _cube_be(cube_pos, 5_000, energy_tag_kind=cube_kind),
                        ],
                    )
                    _write_chunk(
                        save_dir / "dimensions/minecraft/the_nether/region",
                        cx,
                        cz,
                        [_cube_be(cube_pos, 0)],
                    )
                    with self.assertRaises(AssertionError):
                        inspect_cable_cube_save(save_dir, witness)


if __name__ == "__main__":
    unittest.main()
