"""P75 formed generator PA offline unit tests: discovery, shipped menus, Java oracles, and region NBT.

Runs with only Python's standard library (no game binary, Java checkout, or prepared resources).
Expected values come from Mekanism Java (`mekanism-src@ae01d09a2753`):
* `GeneratorsBuilders.java:18-120`: `TurbineBuilder` (17x18x17 / mini 5x5x5, 2 blades per rotor),
  `FissionReactorBuilder` (18x18x18 checkerboard), `FusionReactorBuilder` (5x5x5, controller (2,4,2)).
* `TurbineValidator.java:57-102`: odd length/width, centered complex and rotor column.
* `TileEntityFissionReactorLogicAdapter.java:61-101,152-181`: `logic_type`, `control_type` (only
  `high`/`low`), `redstone` byte.
* `FusionReactorValidator.java:26-61`: 5x5x5 `ALLOWED_GRID` diamond wall and single controller.
* `GeneratorsContainerTypes.java:25-42`: 10 formed multiblock menus.
"""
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

import case as formed_case  # noqa: E402
from runner_source import MODS, Scenario, discover, installed, stage_packages, stage_runner  # noqa: E402

MENUS = (
    PA.parents[2]
    / "mekanism-generators-mod"
    / "data"
    / "mekanismgenerators"
    / "sunrise"
    / "menu"
)

EXPECTED_CASES = (
    "formed-generators-fission",
    "formed-generators-fusion",
    "formed-generators-turbine",
)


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


class FormedGeneratorsPA(unittest.TestCase):
    def test_auto_discovered_all_three_formed_generator_scenarios(self):
        discovered = discover()
        for name in EXPECTED_CASES:
            self.assertIn(name, discovered)
            scenario, observer = discovered[name]
            self.assertIsInstance(scenario, Scenario)
            self.assertEqual(observer, CASE_DIR / "observer.rs")
            self.assertTrue(observer.is_file())
            self.assertEqual(
                tuple(installed(scenario, name)),
                ("mekanism", "mekanismgenerators"),
            )

    def test_all_ten_shipped_formed_generator_menus_match_java(self):
        self.assertEqual(len(formed_case.FORMED_MENUS), 10)
        for name, (slots, data_slots, player_inv) in formed_case.FORMED_MENUS.items():
            path = MENUS / f"{name}.json"
            self.assertTrue(path.is_file(), path)
            menu = json.loads(path.read_text())
            self.assertEqual(menu["slots"], slots, f"{name}: slots")
            self.assertEqual(menu["data_slots"], data_slots, f"{name}: data_slots")
            actual_inv = menu.get("player_inventory", True)
            self.assertEqual(actual_inv, player_inv, f"{name}: player_inventory")

    def test_java_fusion_diamond_and_rotor_oracles(self):
        # `FusionReactorValidator.java:26-45`: 5x5x5 diamond has 66 shell positions (13 on each
        # of the 6 faces minus 12 shared edge midpoints = 6*13 - 12 = 66) and controller at (2, 4, 2).
        shell = set()
        for x in range(5):
            for y in range(5):
                for z in range(5):
                    d = (abs(x - 2), abs(y - 2), abs(z - 2))
                    if 2 in d and sum(d) <= 4:
                        shell.add((x, y, z))
        self.assertEqual(len(shell), 66)
        self.assertIn((2, 4, 2), shell)
        self.assertEqual(formed_case.BUILT_ROTOR_BLADES, 2)
        # `ALLOWED_GRID` has 13 non-ignored cells per 5x5 face (4 FRAME + 9 OTHER).
        non_ignored = sum(
            1 for row in formed_case.FUSION_ALLOWED_GRID for cell in row if cell != 0
        )
        self.assertEqual(non_ignored, 13)

    def test_stage_packages_and_stage_runner_for_all_three_cases(self):
        discovered = discover()
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            carried = root / "carried"
            for mod in ("mekanism", "mekanismgenerators"):
                _, folder = MODS[mod]
                for subdir in ("assets", "data"):
                    (carried / folder / subdir).mkdir(parents=True)
            for name in EXPECTED_CASES:
                scenario, _ = discovered[name]
                pkg_dest = root / f"pkgs-{name}"
                stage_packages(pkg_dest, carried, name, scenario)
                self.assertTrue((pkg_dest / "mekanism/sunrise-mod.toml").is_file())
                self.assertTrue((pkg_dest / "mekanismgenerators/sunrise-mod.toml").is_file())
                self.assertTrue((pkg_dest / "pa_observer/sunrise-mod.toml").is_file())
                for menu_name in formed_case.FORMED_MENUS:
                    staged = (
                        pkg_dest
                        / "mekanismgenerators/data/mekanismgenerators/sunrise/menu"
                        / f"{menu_name}.json"
                    )
                    self.assertEqual(
                        staged.read_bytes(),
                        (MENUS / f"{menu_name}.json").read_bytes(),
                        f"{name}: {menu_name}",
                    )
                runner_dest = root / f"runner-{name}"
                stage_runner(runner_dest, name)
                main_rs = (runner_dest / "src/main.rs").read_text()
                self.assertIn(f'Ok("{name}")', main_rs)
                self.assertIn("mekanism_generators_mod::hooks()", main_rs)
                self.assertIn("observer::hooks()", main_rs)

    def test_inspect_turbine_save_enforces_two_blades_at_negative_chunk(self):
        # Chunk (-2, -1) covers x in [-32, -17], z in [-16, -1].
        rotor = (-20, 65, -8)
        valve = (-22, 65, -8)
        witness = {"rotor": rotor, "valve": valve}
        with TemporaryDirectory() as tmp:
            save = Path(tmp)
            _write_chunk(
                save,
                -2,
                -1,
                [
                    _be(
                        rotor,
                        "mekanismgenerators:turbine_rotor",
                        _nbt_int("blades", 2),
                        _nbt_int("position", 0),
                    ),
                    _be(valve, "mekanismgenerators:turbine_valve"),
                ],
            )
            formed_case.inspect_turbine_save(save, witness)

            # Wrong blade count (1 instead of Java's 2) must fail.
            _write_chunk(
                save,
                -2,
                -1,
                [
                    _be(
                        rotor,
                        "mekanismgenerators:turbine_rotor",
                        _nbt_int("blades", 1),
                        _nbt_int("position", 0),
                    ),
                    _be(valve, "mekanismgenerators:turbine_valve"),
                ],
            )
            with self.assertRaises(AssertionError):
                formed_case.inspect_turbine_save(save, witness)

    def test_inspect_fission_save_enforces_logic_control_and_redstone_tags(self):
        adapter = (-18, 65, -6)
        port = (-20, 65, -6)
        witness = {"adapter": adapter, "port": port}
        with TemporaryDirectory() as tmp:
            save = Path(tmp)
            _write_chunk(
                save,
                -2,
                -1,
                [
                    _be(
                        adapter,
                        "mekanismgenerators:fission_reactor_logic_adapter",
                        _nbt_string("logic_type", "activation"),
                        _nbt_string("control_type", "high"),
                        _nbt_byte("redstone", 1),
                    ),
                    _be(port, "mekanismgenerators:fission_reactor_port"),
                ],
            )
            formed_case.inspect_fission_save(save, witness)

            # Unsupported control_type "disabled" must be rejected (`supportsMode`).
            _write_chunk(
                save,
                -2,
                -1,
                [
                    _be(
                        adapter,
                        "mekanismgenerators:fission_reactor_logic_adapter",
                        _nbt_string("logic_type", "activation"),
                        _nbt_string("control_type", "disabled"),
                        _nbt_byte("redstone", 1),
                    ),
                    _be(port, "mekanismgenerators:fission_reactor_port"),
                ],
            )
            with self.assertRaises(AssertionError):
                formed_case.inspect_fission_save(save, witness)

            # Wrong NBT type for redstone (int instead of byte) must fail.
            _write_chunk(
                save,
                -2,
                -1,
                [
                    _be(
                        adapter,
                        "mekanismgenerators:fission_reactor_logic_adapter",
                        _nbt_string("logic_type", "activation"),
                        _nbt_string("control_type", "high"),
                        _nbt_int("redstone", 1),
                    ),
                    _be(port, "mekanismgenerators:fission_reactor_port"),
                ],
            )
            with self.assertRaises(AssertionError):
                formed_case.inspect_fission_save(save, witness)

    def test_inspect_fusion_save_enforces_controller_uuid_and_endpoints(self):
        controller = (-20, 68, -8)
        port = (-20, 68, -9)
        laser = (-20, 66, -10)
        adapter = (-18, 66, -8)
        witness = {
            "controller": controller,
            "port": port,
            "laser": laser,
            "adapter": adapter,
        }
        with TemporaryDirectory() as tmp:
            save = Path(tmp)
            _write_chunk(
                save,
                -2,
                -1,
                [
                    _be(
                        controller,
                        "mekanismgenerators:fusion_reactor_controller",
                        _nbt_int_array("inventory_id", [1, 2, 3, 4]),
                    ),
                    _be(port, "mekanismgenerators:fusion_reactor_port"),
                    _be(laser, "mekanismgenerators:laser_focus_matrix"),
                    _be(adapter, "mekanismgenerators:fusion_reactor_logic_adapter"),
                ],
            )
            formed_case.inspect_fusion_save(save, witness)

            # Malformed inventory_id (3 ints instead of 4-int UUID) must fail.
            _write_chunk(
                save,
                -2,
                -1,
                [
                    _be(
                        controller,
                        "mekanismgenerators:fusion_reactor_controller",
                        _nbt_int_array("inventory_id", [1, 2, 3]),
                    ),
                    _be(port, "mekanismgenerators:fusion_reactor_port"),
                    _be(laser, "mekanismgenerators:laser_focus_matrix"),
                    _be(adapter, "mekanismgenerators:fusion_reactor_logic_adapter"),
                ],
            )
            with self.assertRaises(AssertionError):
                formed_case.inspect_fusion_save(save, witness)


if __name__ == "__main__":
    unittest.main()
