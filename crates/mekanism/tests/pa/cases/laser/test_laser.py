"""P79 sandbox vectors for PA/cases/laser: discovery, shipped menus, region persistence, and Java constants.

Runs offline with Python's standard library only (no game binary, Java checkout, or `.local/`).
Expected values come from `mekanism-src@ae01d09a2753`:
- `TileEntityBasicLaser.java:130-131`: beam start `0.501`, end shortfall `0.002`.
- `TileEntityLaserAmplifier.java:49-62, 190-205`: `slots = 0`, saved keys `min`, `max`, `time`,
  `output_mode` (`off` / `entity_detection` / `energy_contents`).
- `TileEntityLaserTractorBeam.java:68-78, 150-155, 184-193`: 9x3 = 27 `OutputInventorySlot`s
  behind the 2 upgrade window slots (`slots = 29`, `results = [2..=28]`), saved `experience`.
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

from cases.laser.case import (  # noqa: E402
    AMPLIFIER_BLOCK,
    TRACTOR_BEAM_BLOCK,
    TRACTOR_HANDLERS,
    TRACTOR_SLOTS,
    TRACTOR_UPGRADES,
    inspect_beam_save,
)
from region import Number, block_entity, handler, verify_storage  # noqa: E402
from runner_source import Case, Scenario, discover  # noqa: E402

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


def _nbt_compounds(key, rows):
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def _write_synthetic_laser_region(save_dir, amp_pos, tractor_pos, duplicate_drop=False):
    region = save_dir / "dimensions/minecraft/overworld/region"
    region.mkdir(parents=True)

    items = [
        _nbt_compound(
            _nbt_field(1, "Slot", bytes([0])),
            _nbt_int("count", 64),
            _nbt_field(8, "id", _nbt_string("minecraft:stone")),
        ),
        _nbt_compound(
            _nbt_field(1, "Slot", bytes([1])),
            _nbt_int("count", 6),
            _nbt_field(8, "id", _nbt_string("minecraft:iron_ingot")),
        ),
    ]
    if duplicate_drop:
        items.append(
            _nbt_compound(
                _nbt_field(1, "Slot", bytes([2])),
                _nbt_int("count", 64),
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
                _nbt_compound(iron_type, _nbt_field(4, "amount", struct.pack(">q", 1))),
            ),
        )
    ]

    ax, ay, az = amp_pos
    tx, ty, tz = tractor_pos
    amp_be = _nbt_compound(
        _nbt_int("x", ax),
        _nbt_int("y", ay),
        _nbt_int("z", az),
        _nbt_field(8, "id", _nbt_string(AMPLIFIER_BLOCK)),
        _nbt_int("min", 1000),
        _nbt_int("max", 50000),
        _nbt_int("time", 5),
        _nbt_field(8, "output_mode", _nbt_string("entity_detection")),
    )
    tractor_be = _nbt_compound(
        _nbt_int("x", tx),
        _nbt_int("y", ty),
        _nbt_int("z", tz),
        _nbt_field(8, "id", _nbt_string(TRACTOR_BEAM_BLOCK)),
        _nbt_int("experience", 7),
        _nbt_compounds("Items", items),
        _nbt_field(10, "component_upgrade", _nbt_compound(_nbt_compounds("items", upgrade_rows))),
    )

    cx, cz = ax // 16, az // 16
    root = _nbt_compound(
        _nbt_int("xPos", cx),
        _nbt_int("zPos", cz),
        _nbt_compounds("block_entities", [amp_be, tractor_be]),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    sectors = bytearray(3 * 4096)
    loc_offset = 4 * ((cx % 32) + 32 * (cz % 32))
    sectors[loc_offset : loc_offset + 4] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197 : 8197 + len(payload)] = payload
    (region / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(sectors)


class LaserPACases(unittest.TestCase):
    def test_runner_discovers_all_three_laser_cases(self):
        cases = discover()
        for name in ("laser-tractor-beam", "laser-amplifier", "laser-beam-scenario"):
            self.assertIn(name, cases, f"{name} must be discovered by PA runner")
            case, observer = cases[name]
            self.assertTrue(observer.is_file(), f"missing observer for {name}")
            self.assertEqual(observer.parent.name, "laser")
        self.assertIsInstance(cases["laser-tractor-beam"][0], Case)
        self.assertIsInstance(cases["laser-amplifier"][0], Case)
        self.assertIsInstance(cases["laser-beam-scenario"][0], Scenario)

    def test_reopen_interacts_with_saved_tractor_without_rebuilding_chain(self):
        scenario, _ = discover()["laser-beam-scenario"]
        witness = {"origin": (-6, 64, 2), "amplifier": (-3, 64, 2), "tractor": (0, 64, 2)}
        opened = []

        def command(verb, *args):
            if verb == "command":
                self.assertTrue(args[0].startswith("/tp @s "), args)
            elif verb == "interact":
                pos = tuple(map(int, args))
                opened.append(pos)
                return {"block": {"pos": list(pos), "block": TRACTOR_BEAM_BLOCK}}
            else:
                self.assertIn(verb, ("wait", "look-at-block"))

        self.assertEqual(scenario.drive(command, witness, True), witness)
        self.assertEqual(opened, [witness["tractor"]])

    def test_shipped_laser_menus_match_java_slot_layouts(self):
        amp_menu = json.loads((MENUS / "laser_amplifier.json").read_text())
        self.assertEqual(amp_menu["slots"], 0)
        self.assertEqual(amp_menu["data_slots"], 10)

        tractor_menu = json.loads((MENUS / "laser_tractor_beam.json").read_text())
        # 2 upgrade slots + 27 collector output slots (`TileEntityLaserTractorBeam.java:70-76`).
        self.assertEqual(tractor_menu["slots"], TRACTOR_SLOTS + 2)
        self.assertEqual(tractor_menu["data_slots"], 9)
        self.assertEqual(tractor_menu["results"], list(range(2, TRACTOR_SLOTS + 2)))

    def test_synthetic_region_accepts_clean_save_and_rejects_duplicated_drops(self):
        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            amp_pos = (3, 64, 2)
            tractor_pos = (6, 64, 2)
            witness = {"origin": (0, 64, 2), "amplifier": amp_pos, "tractor": tractor_pos}
            _write_synthetic_laser_region(save_dir, amp_pos, tractor_pos, duplicate_drop=False)
            inspect_beam_save(save_dir, witness)

            # Verify direct block_entity check rejects an extra duplicated drop row.
            entity = block_entity(
                save_dir / "dimensions/minecraft/overworld/region",
                tractor_pos,
                TRACTOR_BEAM_BLOCK,
            )
            verify_storage(entity, TRACTOR_HANDLERS, TRACTOR_UPGRADES)
            duplicated = deepcopy(entity)
            duplicated["Items"].append(handler(2, "minecraft:stone", 64))
            with self.assertRaises(AssertionError):
                verify_storage(duplicated, TRACTOR_HANDLERS, TRACTOR_UPGRADES)

        with TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            amp_pos = (3, 64, 2)
            tractor_pos = (6, 64, 2)
            witness = {"origin": (0, 64, 2), "amplifier": amp_pos, "tractor": tractor_pos}
            _write_synthetic_laser_region(save_dir, amp_pos, tractor_pos, duplicate_drop=True)
            with self.assertRaises(AssertionError):
                inspect_beam_save(save_dir, witness)


if __name__ == "__main__":
    unittest.main()
