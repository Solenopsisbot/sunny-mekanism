"""P74 offline sandbox vectors for PA/cases/formed_core.

Runs offline with Python's standard library only (no game binary, Java checkout, or `.local/`).
Verifies:
- Automatic case discovery via `runner_source.discover` and `run.py --list` for all five core
  multiblock structures.
- `runner_source.stage_packages` staging core mod, `pa_observer`, and all seven shipped core
  multiblock menu JSONs (five main + two stats: `boiler_stats`, `matrix_stats`).
- Exact Java menu contracts (`MekanismContainerTypes.java:116, 142, 152, 160-168`) for slots,
  `data_slots`, `inputs`, `results`, `player_inventory`, and `player_equipment`.
- Synthetic Anvil `.mca` region persistence at negative chunk coordinates via `region.block_entity`,
  `region.verify_storage`, `inventory_id` UUID validation, `EnergyContainers` persistence on
  induction cells and SPS ports, and rejection of duplicated `Items`, missing/zero `inventory_id`,
  or malformed energy tags.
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

from cases.formed_core.case import (  # noqa: E402
    CORE_STRUCTURES,
    SHIPPED_MENUS,
    SPS_ALLOWED_GRID,
    inspect_boiler_save,
    inspect_dynamic_tank_save,
    inspect_evaporation_save,
    inspect_matrix_save,
    inspect_sps_save,
    verify_energy_container,
    verify_inventory_id,
)
from region import Number, block_entity, handler, verify_storage  # noqa: E402
from runner_source import MODS, Scenario, discover, installed, stage_packages  # noqa: E402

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
        struct.pack(">i", len(values)) + b"".join(struct.pack(">i", v) for v in values),
    )


def _nbt_compounds(key, rows):
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def _write_region(save_dir, cx, cz, block_entities):
    region = save_dir / "dimensions/minecraft/overworld/region"
    region.mkdir(parents=True, exist_ok=True)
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
    (region / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(sectors)


def _casing_be(pos, block_id, uuid_ints=(0x11223344, 0x55667788, 0x12345678, 0x01020304), extra=()):
    x, y, z = pos
    fields = [
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_field(8, "id", _nbt_string(block_id)),
    ]
    if uuid_ints is not None:
        fields.append(_nbt_int_array("inventory_id", uuid_ints))
    fields.extend(extra)
    return _nbt_compound(*fields)


def _energy_container_field(stored):
    return _nbt_field(10, "energy_container", _nbt_compound(_nbt_long("stored", stored)))


class FormedCorePACases(unittest.TestCase):
    def test_runner_discovers_all_five_core_multiblock_cases(self):
        cases = discover()
        for name in CORE_STRUCTURES:
            self.assertIn(name, cases, f"{name} must be discovered by PA runner")
            case, observer = cases[name]
            self.assertIsInstance(case, Scenario, name)
            self.assertTrue(observer.is_file(), f"missing observer for {name}")
            self.assertEqual(observer.parent.name, "formed_core")
            self.assertEqual(tuple(installed(case, name)), ("mekanism",))

        listed = subprocess.run(
            [sys.executable, "-B", str(PA / "run.py"), "--list"],
            check=True,
            text=True,
            stdout=subprocess.PIPE,
        ).stdout.splitlines()
        for name in CORE_STRUCTURES:
            self.assertIn(name, listed, f"run.py --list omitted {name}")

    def test_all_seven_shipped_core_multiblock_menus_match_java_contracts(self):
        for menu_name, expected in SHIPPED_MENUS.items():
            path = MENUS / f"{menu_name}.json"
            self.assertTrue(path.is_file(), f"missing shipped menu {path}")
            menu = json.loads(path.read_text())
            self.assertEqual(menu["slots"], expected["slots"], f"{menu_name}: slots")
            self.assertEqual(menu["data_slots"], expected["data_slots"], f"{menu_name}: data_slots")
            self.assertEqual(
                menu.get("player_inventory", True),
                expected["player_inventory"],
                f"{menu_name}: player_inventory",
            )
            self.assertEqual(
                menu.get("player_equipment", False),
                expected["player_equipment"],
                f"{menu_name}: player_equipment",
            )
            if "inputs" in expected:
                self.assertEqual(menu.get("inputs"), expected["inputs"], f"{menu_name}: inputs")
            if "results" in expected:
                self.assertEqual(menu.get("results"), expected["results"], f"{menu_name}: results")
            self.assertNotIn("block_slots", menu, f"{menu_name}: multiblocks use PlaceProvider, not block_slots")

    def test_stage_packages_ships_all_seven_core_multiblock_menus(self):
        cases = discover()
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            _, folder = MODS["mekanism"]
            for subdir in ("assets", "data"):
                (root / folder / subdir).mkdir(parents=True)
            (root / folder / "data/carried-marker").write_text("mekanism")

            for name in CORE_STRUCTURES:
                case, _ = cases[name]
                dest = root / f"staged-{name}"
                stage_packages(dest, root, name, case)
                self.assertTrue((dest / "mekanism/sunrise-mod.toml").is_file())
                self.assertTrue((dest / "pa_observer/sunrise-mod.toml").is_file())
                for menu_name in SHIPPED_MENUS:
                    staged = dest / "mekanism/data/mekanism/sunrise/menu" / f"{menu_name}.json"
                    shipped = MENUS / f"{menu_name}.json"
                    self.assertEqual(staged.read_bytes(), shipped.read_bytes(), f"{name}: {menu_name}")

    def test_sps_allowed_grid_matches_java_chamfered_7x7_shape(self):
        # `SPSValidator.ALLOWED_GRID` (`SPSValidator.java:31-51`): 12 ignored corners per face.
        self.assertEqual(len(SPS_ALLOWED_GRID), 7)
        for row in SPS_ALLOWED_GRID:
            self.assertEqual(len(row), 7)
        self.assertEqual(SPS_ALLOWED_GRID[0][0], 0)
        self.assertEqual(SPS_ALLOWED_GRID[0][2], 1)
        self.assertEqual(SPS_ALLOWED_GRID[2][2], 2)
        self.assertEqual(SPS_ALLOWED_GRID[3][3], 2)
        ignored_count = sum(cell == 0 for row in SPS_ALLOWED_GRID for cell in row)
        self.assertEqual(ignored_count, 12)

    def test_synthetic_negative_chunk_region_verifies_all_five_core_structures(self):
        # Negative chunk (-33, -1) -> local (31, 31) in r.-2.-1.mca (`x in [-528..-513], z in [-16..-1]`).
        cx, cz = -33, -1
        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            tank_pos = (-528, 64, -16)
            boiler_pos = (-525, 64, -16)
            matrix_ctrl = (-522, 64, -16)
            matrix_cell = (-521, 65, -15)
            evap_ctrl = (-519, 64, -16)
            sps_ctrl = (-516, 64, -16)
            sps_port = (-515, 67, -10)

            _write_region(
                save_dir,
                cx,
                cz,
                [
                    _casing_be(tank_pos, "mekanism:dynamic_tank"),
                    _casing_be(boiler_pos, "mekanism:boiler_casing"),
                    _casing_be(matrix_ctrl, "mekanism:induction_casing"),
                    _casing_be(
                        matrix_cell,
                        "mekanism:basic_induction_cell",
                        uuid_ints=None,
                        extra=(_energy_container_field(123_456),),
                    ),
                    _casing_be(evap_ctrl, "mekanism:thermal_evaporation_controller"),
                    _casing_be(sps_ctrl, "mekanism:sps_casing"),
                    _casing_be(
                        sps_port,
                        "mekanism:sps_port",
                        uuid_ints=None,
                        extra=(_energy_container_field(1_000_000),),
                    ),
                ],
            )

            inspect_dynamic_tank_save(save_dir, {"controller_pos": tank_pos})
            inspect_boiler_save(save_dir, {"controller_pos": boiler_pos})
            inspect_matrix_save(save_dir, {"controller_pos": matrix_ctrl, "cell_pos": matrix_cell})
            inspect_evaporation_save(save_dir, {"controller_pos": evap_ctrl})
            inspect_sps_save(save_dir, {"controller_pos": sps_ctrl, "port_pos": sps_port})

            # Verify direct block_entity check rejects duplicated Items on a multiblock casing
            # (`TileEntityMultiblock.java:320-329`: persists(ITEM) == false).
            region = save_dir / "dimensions/minecraft/overworld/region"
            tank_be = block_entity(region, tank_pos, "mekanism:dynamic_tank")
            verify_storage(tank_be, (), ())
            with_items = deepcopy(tank_be)
            with_items["Items"] = [handler(0, "minecraft:stone", 1)]
            with self.assertRaises(AssertionError):
                verify_storage(with_items, (), ())

            # Verify missing or all-zero inventory_id is rejected.
            missing_id = deepcopy(tank_be)
            del missing_id["inventory_id"]
            with self.assertRaises(AssertionError):
                verify_inventory_id(missing_id, tank_pos)

            zero_id = deepcopy(tank_be)
            zero_id["inventory_id"] = ("i", b"\x00" * 16)
            with self.assertRaises(AssertionError):
                verify_inventory_id(zero_id, tank_pos)

            # Verify wrong energy tag width (int instead of long) is rejected.
            cell_be = block_entity(region, matrix_cell, "mekanism:basic_induction_cell")
            verify_energy_container(cell_be, matrix_cell, "mekanism:basic_induction_cell")
            bad_energy = deepcopy(cell_be)
            bad_energy["energy_container"]["stored"] = Number("i", 123_456)
            with self.assertRaises(AssertionError):
                verify_energy_container(bad_energy, matrix_cell, "mekanism:basic_induction_cell")


if __name__ == "__main__":
    unittest.main()
