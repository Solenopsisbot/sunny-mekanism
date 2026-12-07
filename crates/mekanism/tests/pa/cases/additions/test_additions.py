"""P80 offline PA unit tests for Mekanism: Additions — discovery, mod-set staging, authored data, and Anvil entity NBT.

Runs with Python's standard library only (no game binary, Java checkout, or `.local/` resources).
Expected values come from `mekanism-src@ae01d09a2753`:
* `AdditionsEntityTypes.java:58-73`: 7 baby mob IDs and exact scaled attributes after
  `setupBabyModifiers`.
* `EntityBalloon.java:259-276,377-380`: 18 balloon colours including `dark_red` and `aqua`,
  `sunrise:attachments.mekanismadditions.balloon.value` NBT layout (`color`, `latched`, `latched_entity`).
* `AdditionsBlocks.java` / `AdditionsItems.java`: 271 blocks, 26 standalone items.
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

import case as additions_case  # noqa: E402
from runner_source import (  # noqa: E402
    MODS,
    ROOT,
    Scenario,
    discover,
    installed,
    stage_packages,
    stage_runner,
)

EXPECTED_CASES = {
    "additions-balloon-and-babies": ("mekanism", "mekanismadditions"),
    "additions-all-modules": ("mekanism", "mekanismgenerators", "mekanismtools", "mekanismadditions"),
}


def _nbt_str(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def _nbt_field(kind, name, data):
    return bytes([kind]) + _nbt_str(name) + data


def _nbt_compound(*fields):
    return b"".join(fields) + b"\0"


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


def _write_entity_chunk(save_dir, cx, cz, entities):
    entities_dir = save_dir / "dimensions/minecraft/overworld/entities"
    entities_dir.mkdir(parents=True, exist_ok=True)
    root = _nbt_compound(
        _nbt_int_array("Position", [cx, cz]),
        _nbt_compounds("Entities", entities),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    rx, rz = cx // 32, cz // 32
    lx, lz = cx % 32, cz % 32
    sectors = bytearray(3 * 4096)
    offset = 4 * (lx + 32 * lz)
    sectors[offset : offset + 4] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197 : 8197 + len(payload)] = payload
    (entities_dir / f"r.{rx}.{rz}.mca").write_bytes(sectors)


def _balloon_entity(color, *, latched_pos=None, coord_tag="i", latched_entity=None):
    fields = [_nbt_string("color", color)]
    if latched_pos is not None:
        make_num = _nbt_int if coord_tag == "i" else _nbt_long
        fields.append(
            _nbt_field(
                10,
                "latched",
                _nbt_compound(
                    make_num("x", latched_pos[0]),
                    make_num("y", latched_pos[1]),
                    make_num("z", latched_pos[2]),
                ),
            )
        )
    if latched_entity is not None:
        fields.append(_nbt_int_array("latched_entity", latched_entity))
    return _nbt_compound(
        _nbt_string("id", additions_case.BALLOON_ENTITY_ID),
        _nbt_field(
            10,
            additions_case.ATTACHMENTS_KEY,
            _nbt_compound(
                _nbt_field(
                    10,
                    "mekanismadditions",
                    _nbt_compound(
                        _nbt_field(
                            10,
                            "balloon",
                            _nbt_compound(_nbt_field(10, "value", _nbt_compound(*fields))),
                        )
                    ),
                )
            ),
        ),
    )


def _mob_entity(entity_id):
    return _nbt_compound(_nbt_string("id", entity_id))


class AdditionsPACases(unittest.TestCase):
    def test_auto_discovers_additions_cases_and_stages_isolated_and_full_mod_sets(self):
        discovered = discover()
        for name, expected_mods in EXPECTED_CASES.items():
            self.assertIn(name, discovered)
            entry, observer = discovered[name]
            self.assertIsInstance(entry, Scenario)
            self.assertEqual(observer, CASE_DIR / "observer.rs")
            self.assertTrue(observer.is_file())
            self.assertEqual(tuple(installed(entry, name)), expected_mods)

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            carried = root / "carried"
            for _, folder in MODS.values():
                for subdir in ("assets", "data"):
                    (carried / folder / subdir).mkdir(parents=True, exist_ok=True)

            for name, expected_mods in EXPECTED_CASES.items():
                entry, _ = discovered[name]
                pkg_dest = root / f"pkgs-{name}"
                stage_packages(pkg_dest, carried, name, entry)
                staged_dirs = sorted(p.name for p in pkg_dest.iterdir())
                self.assertEqual(staged_dirs, sorted([*expected_mods, "pa_observer"]))

                runner_dest = root / f"runner-{name}"
                stage_runner(runner_dest, name)
                main_rs = (runner_dest / "src/main.rs").read_text()
                self.assertIn(f'Ok("{name}")', main_rs)
                self.assertIn("observer::hooks()", main_rs)
                for mod_id, (crate, _) in MODS.items():
                    mod_fn = f'{crate.replace("-", "_")}::hooks()'
                    if mod_id in expected_mods:
                        self.assertTrue((pkg_dest / mod_id / "sunrise-mod.toml").is_file())
                        self.assertIn(mod_fn, main_rs)
                    else:
                        self.assertFalse((pkg_dest / mod_id).exists())
                        self.assertNotIn(mod_fn, main_rs)

    def test_authored_additions_data_and_java_oracles(self):
        data_root = ROOT / "crates/mekanism-additions-mod/data/mekanismadditions"
        skeleton_json = data_root / "sunrise/entity_type/baby_skeleton.json"
        self.assertTrue(skeleton_json.is_file(), skeleton_json)
        skeleton_data = json.loads(skeleton_json.read_text())
        self.assertEqual(skeleton_data.get("template"), "minecraft:skeleton")

        self.assertEqual(len(additions_case.BABY_ENTITY_IDS), 7)
        self.assertEqual(len(additions_case.BALLOON_COLOURS), 18)
        self.assertIn("dark_red", additions_case.BALLOON_COLOURS)
        self.assertIn("aqua", additions_case.BALLOON_COLOURS)
        self.assertEqual(additions_case.ADDITIONS_BLOCK_COUNT, 271)
        self.assertEqual(additions_case.ADDITIONS_STANDALONE_ITEM_COUNT, 26)
        self.assertEqual(
            additions_case.BABY_SCALED_ATTRIBUTES["mekanismadditions:baby_enderman"],
            (20.0, 0.15, 1.75),
        )
        for baby_id in additions_case.BABY_ENTITY_IDS:
            stem = baby_id.split(":", 1)[1]
            self.assertTrue(
                (data_root / f"tags/worldgen/biome/blacklist/{stem}.json").is_file(),
                stem,
            )
            self.assertTrue(
                (data_root / f"neoforge/biome_modifier/{stem}.json").is_file(),
                stem,
            )

    def test_negative_chunk_entity_anvil_persistence_and_strict_rejections(self):
        # Negative chunk (-2, -2): x in [-32, -17], z in [-32, -17].
        anchor = (-24, 64, -20)
        witness = {"anchor": anchor}
        all_babies = [_mob_entity(bid) for bid in additions_case.BABY_ENTITY_IDS]

        with TemporaryDirectory() as tmp:
            save = Path(tmp)
            _write_entity_chunk(
                save,
                -2,
                -2,
                [
                    _balloon_entity("dark_red", latched_pos=anchor),
                    _balloon_entity("aqua"),
                    *all_babies,
                ],
            )
            summary = additions_case.inspect_additions_save(save, witness)
            self.assertEqual(sorted(summary["balloons"]), ["aqua", "dark_red"])
            self.assertEqual(len(summary["babies"]), 7)

            # Duplicate balloon colour (two dark_red balloons) must fail.
            _write_entity_chunk(
                save,
                -2,
                -2,
                [
                    _balloon_entity("dark_red", latched_pos=anchor),
                    _balloon_entity("dark_red"),
                    *all_babies,
                ],
            )
            with self.assertRaises(AssertionError):
                additions_case.inspect_additions_save(save, witness)

            # Wrong NBT integer width on latched coordinates (Long instead of Int) must fail.
            _write_entity_chunk(
                save,
                -2,
                -2,
                [
                    _balloon_entity("dark_red", latched_pos=anchor, coord_tag="q"),
                    _balloon_entity("aqua"),
                    *all_babies,
                ],
            )
            with self.assertRaises(AssertionError):
                additions_case.inspect_additions_save(save, witness)

            # Missing one of the 7 baby mob IDs must fail.
            _write_entity_chunk(
                save,
                -2,
                -2,
                [
                    _balloon_entity("dark_red", latched_pos=anchor),
                    _balloon_entity("aqua"),
                    *all_babies[:-1],
                ],
            )
            with self.assertRaises(AssertionError):
                additions_case.inspect_additions_save(save, witness)

            # Entity carrying a disabled optional-module namespace must fail on core + additions.
            _write_entity_chunk(
                save,
                -2,
                -2,
                [
                    _balloon_entity("dark_red", latched_pos=anchor),
                    _balloon_entity("aqua"),
                    *all_babies,
                    _mob_entity("mekanismgenerators:unexpected"),
                ],
            )
            with self.assertRaises(AssertionError):
                additions_case.inspect_additions_save(save, witness)


if __name__ == "__main__":
    unittest.main()
