"""P72 offline PA unit tests for stations: discovery, menus, Java constants, and Anvil region NBT.

Runs with Python's standard library only (no game binary, Java checkout, or `.local/` resources).
Expected values come from `mekanism-src@ae01d09a2753`:
* `TileEntityModificationStation.java:46,78-155` & `UsageConfig.java:97-98`: 3 slots (0 module,
  1 container, 2 energy), 10 ticks x 10 FE/tick, `progress` Int + `energy_container.stored` Long.
* `TileEntitySecurityDesk.java:42-145`: 2 slots, owner-only `BLOCK_OWNER`, `components."mekanism:owner"`
  & `components."mekanism:security"`, offline profile trusted list.
* `GiveGearCommand.java:81-90`, `GeneratorsModules.java:15-24`, `GearConfig.java:299,305`:
  solar_recharging_unit & geothermal_generator_unit (max 8 each), helmet 102,400 FE, pants 128,000 FE.
* `GeneratorsBuilders.java:40`: every rotor built by `/mek build turbine[-mini]` starts with 2 blades.
"""
from copy import deepcopy
import json
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory
import unittest
import zlib

CASE_DIR = Path(__file__).resolve().parent
PA = CASE_DIR.parents[1]
sys.path.insert(0, str(PA))
sys.path.insert(0, str(CASE_DIR))

import case as stations_case  # noqa: E402
from region import Number, handler  # noqa: E402
from runner_source import (  # noqa: E402
    Case,
    MODS,
    Scenario,
    discover,
    installed,
    stage_packages,
    stage_runner,
)

CORE_MENUS = PA.parents[1] / "data" / "mekanism" / "sunrise" / "menu"

EXPECTED_CASES = {
    "stations-modification": (Case, ("mekanism", "mekanismgenerators")),
    "stations-security-desk": (Scenario, ("mekanism",)),
    "stations-givegear": (Scenario, ("mekanism", "mekanismgenerators")),
    "stations-build-turbine": (Scenario, ("mekanism", "mekanismgenerators")),
}


def _nbt_str(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def _nbt_field(kind, name, data):
    return bytes([kind]) + _nbt_str(name) + data


def _nbt_compound(*fields):
    return b"".join(fields) + b"\0"


def _nbt_byte(key, value):
    return _nbt_field(1, key, struct.pack(">b", value))


def _nbt_int(key, value):
    return _nbt_field(3, key, struct.pack(">i", value))


def _nbt_long(key, value):
    return _nbt_field(4, key, struct.pack(">q", value))


def _nbt_string(key, value):
    return _nbt_field(8, key, _nbt_str(value))


def _nbt_int_array(key, values):
    return _nbt_field(11, key, struct.pack(">i" + "i" * len(values), len(values), *values))


def _nbt_compounds(key, rows):
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def _write_chunk(save_dir, cx, cz, block_entities):
    region = save_dir / "dimensions/minecraft/overworld/region"
    region.mkdir(parents=True, exist_ok=True)
    root = _nbt_compound(
        _nbt_int("xPos", cx),
        _nbt_int("zPos", cz),
        _nbt_compounds("block_entities", block_entities),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    rx, rz = cx // 32, cz // 32
    lx, lz = cx % 32, cz % 32
    sectors = bytearray(3 * 4096)
    offset = 4 * (lx + 32 * lz)
    sectors[offset : offset + 4] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197 : 8197 + len(payload)] = payload
    (region / f"r.{rx}.{rz}.mca").write_bytes(sectors)


def _be(pos, block_id, *extra):
    x, y, z = pos
    return _nbt_compound(
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_string("id", block_id),
        *extra,
    )


def _modification_station_be(
    pos,
    *,
    solar_installed=7,
    energy_tag="q",
    energy_value=100,
    progress_tag="i",
    progress_value=0,
    extra_slot=False,
):
    slot0 = _nbt_compound(
        _nbt_byte("Slot", 0),
        _nbt_string("id", "mekanism:module"),
        _nbt_int("count", 2),
        _nbt_field(
            10,
            "components",
            _nbt_compound(_nbt_string("mekanism:module_type", stations_case.SOLAR_UNIT_ID)),
        ),
    )
    module_entry = _nbt_compound(
        _nbt_string("type", stations_case.SOLAR_UNIT_ID),
        _nbt_int("amount", solar_installed),
        _nbt_compounds(
            "config",
            [_nbt_compound(_nbt_string("name", "mekanism:enabled"), _nbt_byte("value", 1))],
        ),
    )
    slot1 = _nbt_compound(
        _nbt_byte("Slot", 1),
        _nbt_string("id", "mekanism:mekasuit_helmet"),
        _nbt_int("count", 1),
        _nbt_field(
            10,
            "components",
            _nbt_compound(
                _nbt_field(
                    10,
                    "mekanism:module_container",
                    _nbt_compound(
                        _nbt_compounds("modules", [module_entry]),
                        _nbt_field(
                            10,
                            "enchantments",
                            _nbt_compound(
                                _nbt_field(10, "levels", _nbt_compound()),
                                _nbt_byte("show_in_tooltip", 1),
                            ),
                        ),
                    ),
                )
            ),
        ),
    )
    items = [slot0, slot1]
    if extra_slot:
        items.append(
            _nbt_compound(
                _nbt_byte("Slot", 2),
                _nbt_string("id", "minecraft:redstone"),
                _nbt_int("count", 1),
            )
        )
    energy_field = (
        _nbt_long("stored", energy_value)
        if energy_tag == "q"
        else _nbt_int("stored", energy_value)
    )
    progress_field = (
        _nbt_int("progress", progress_value)
        if progress_tag == "i"
        else _nbt_long("progress", progress_value)
    )
    return _be(
        pos,
        stations_case.MODIFICATION_STATION_BLOCK,
        _nbt_compounds("Items", items),
        progress_field,
        _nbt_field(10, "energy_container", _nbt_compound(energy_field)),
        _nbt_field(
            10,
            "component_security",
            _nbt_compound(
                _nbt_int_array("owner", [0, 0, 0, 7]),
                _nbt_string("security_mode", "private"),
            ),
        ),
    )


class StationsPACases(unittest.TestCase):
    def test_auto_discovers_all_four_station_cases_and_stages_runner(self):
        discovered = discover()
        for name, (expected_cls, expected_mods) in EXPECTED_CASES.items():
            self.assertIn(name, discovered)
            entry, observer = discovered[name]
            self.assertIsInstance(entry, expected_cls)
            self.assertEqual(observer, CASE_DIR / "observer.rs")
            self.assertTrue(observer.is_file())
            self.assertEqual(tuple(installed(entry, name)), expected_mods)

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            carried = root / "carried"
            for _, folder in MODS.values():
                for subdir in ("assets", "data"):
                    (carried / folder / subdir).mkdir(parents=True, exist_ok=True)
            for name in EXPECTED_CASES:
                entry, _ = discovered[name]
                pkg_dest = root / f"pkgs-{name}"
                stage_packages(pkg_dest, carried, name, entry)
                self.assertTrue((pkg_dest / "mekanism/sunrise-mod.toml").is_file())
                self.assertTrue((pkg_dest / "pa_observer/sunrise-mod.toml").is_file())
                runner_dest = root / f"runner-{name}"
                stage_runner(runner_dest, name)
                main_rs = (runner_dest / "src/main.rs").read_text()
                self.assertIn(f'Ok("{name}")', main_rs)
                self.assertIn("observer::hooks()", main_rs)
                if "mekanismgenerators" in EXPECTED_CASES[name][1]:
                    self.assertIn("mekanism_generators_mod::hooks()", main_rs)

    def test_shipped_station_menus_and_java_oracles(self):
        for menu_name, expected in stations_case.STATION_MENUS.items():
            path = CORE_MENUS / f"{menu_name}.json"
            self.assertTrue(path.is_file(), path)
            actual = json.loads(path.read_text())
            self.assertEqual(actual, expected, menu_name)

        self.assertEqual(stations_case.STATION_TICKS_REQUIRED, 10)
        self.assertEqual(stations_case.STATION_ENERGY_PER_TICK, 10)
        self.assertEqual(stations_case.ADDON_MODULE_MAX_STACK, 8)
        self.assertEqual(stations_case.HELMET_UPGRADED_ENERGY, 102_400)
        self.assertEqual(stations_case.LEGGINGS_UPGRADED_ENERGY, 128_000)
        self.assertEqual(stations_case.BUILT_ROTOR_BLADES, 2)

    def test_modification_station_negative_chunk_persistence_and_strict_rejections(self):
        # Negative chunk (-3, -2): x in [-48, -33], z in [-32, -17].
        pos = (-40, 64, -24)
        with TemporaryDirectory() as tmp:
            save = Path(tmp)
            _write_chunk(save, -3, -2, [_modification_station_be(pos)])
            be = stations_case.inspect_modification_station_save(
                save, pos, expected_energy=100, expected_progress=0, require_owner=True
            )
            self.assertEqual(be["energy_container"]["stored"], Number("q", 100))

            # Wrong installed count inside component patch (8 instead of 7) must fail.
            _write_chunk(save, -3, -2, [_modification_station_be(pos, solar_installed=8)])
            with self.assertRaises(AssertionError):
                stations_case.inspect_modification_station_save(save, pos)

            # Wrong NBT integer width on energy_container.stored (Int instead of Long) must fail.
            _write_chunk(save, -3, -2, [_modification_station_be(pos, energy_tag="i")])
            with self.assertRaises(AssertionError):
                stations_case.inspect_modification_station_save(save, pos)

            # Wrong NBT integer width on progress (Long instead of Int) must fail.
            _write_chunk(save, -3, -2, [_modification_station_be(pos, progress_tag="q")])
            with self.assertRaises(AssertionError):
                stations_case.inspect_modification_station_save(save, pos)

            # Extra occupied slot in Items must fail.
            _write_chunk(save, -3, -2, [_modification_station_be(pos, extra_slot=True)])
            with self.assertRaises(AssertionError):
                stations_case.inspect_modification_station_save(save, pos)

    def test_security_desk_negative_chunk_persistence_and_rejections(self):
        desk_pos = (-36, 64, -20)
        witness = {"desk": desk_pos}
        with TemporaryDirectory() as tmp:
            save = Path(tmp)
            _write_chunk(
                save,
                -3,
                -2,
                [
                    _be(
                        desk_pos,
                        stations_case.SECURITY_DESK_BLOCK,
                        _nbt_field(
                            10,
                            "component_security",
                            _nbt_compound(
                                _nbt_int_array("owner", [0, 0, 0, 7]),
                                _nbt_string("security_mode", "trusted"),
                            ),
                        ),
                        _nbt_field(
                            10,
                            "components",
                            _nbt_compound(
                                _nbt_int_array("mekanism:owner", [0, 0, 0, 7]),
                                _nbt_string("mekanism:security", "trusted"),
                            ),
                        ),
                    )
                ],
            )
            stations_case.inspect_security_desk_save(save, witness)

            # Invalid security mode must fail.
            _write_chunk(
                save,
                -3,
                -2,
                [
                    _be(
                        desk_pos,
                        stations_case.SECURITY_DESK_BLOCK,
                        _nbt_field(
                            10,
                            "components",
                            _nbt_compound(
                                _nbt_int_array("mekanism:owner", [0, 0, 0, 7]),
                                _nbt_string("mekanism:security", "bogus"),
                            ),
                        ),
                    )
                ],
            )
            with self.assertRaises(AssertionError):
                stations_case.inspect_security_desk_save(save, witness)

            # Malformed owner UUID (3 ints instead of 4) must fail.
            _write_chunk(
                save,
                -3,
                -2,
                [
                    _be(
                        desk_pos,
                        stations_case.SECURITY_DESK_BLOCK,
                        _nbt_field(
                            10,
                            "components",
                            _nbt_compound(
                                _nbt_int_array("mekanism:owner", [0, 0, 7]),
                                _nbt_string("mekanism:security", "private"),
                            ),
                        ),
                    )
                ],
            )
            with self.assertRaises(AssertionError):
                stations_case.inspect_security_desk_save(save, witness)

    def test_build_turbine_rotor_two_blades_at_negative_chunk(self):
        rotor_pos = (-20, 65, -8)
        witness = {"rotor": rotor_pos}
        with TemporaryDirectory() as tmp:
            save = Path(tmp)
            _write_chunk(
                save,
                -2,
                -1,
                [
                    _be(
                        rotor_pos,
                        stations_case.TURBINE_ROTOR_BLOCK,
                        _nbt_int("blades", 2),
                        _nbt_int("position", 0),
                    )
                ],
            )
            stations_case.inspect_build_turbine_save(save, witness)

            # Rotor with 1 blade instead of Java's 2 must fail.
            _write_chunk(
                save,
                -2,
                -1,
                [
                    _be(
                        rotor_pos,
                        stations_case.TURBINE_ROTOR_BLOCK,
                        _nbt_int("blades", 1),
                        _nbt_int("position", 0),
                    )
                ],
            )
            with self.assertRaises(AssertionError):
                stations_case.inspect_build_turbine_save(save, witness)

            # Guard against invented extra handler rows in MODIFICATION_HANDLERS.
            bad_handlers = list(deepcopy(stations_case.MODIFICATION_HANDLERS))
            bad_handlers.append(handler(2, "minecraft:stone", 1))
            self.assertEqual(len(bad_handlers), 3)


if __name__ == "__main__":
    unittest.main()
