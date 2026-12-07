"""P80 offline PA unit tests for Mekanism: Tools — discovery, mod-set staging, Java oracles, and Anvil NBT.

Runs with Python's standard library only (no game binary, Java checkout, or `.local/` resources).
Expected values come from `mekanism-src@ae01d09a2753`:
* `PaxelRecipe.java:28-65`: exact durability fraction transfer (`clampToInt(max * rem / total_max)`),
  zero-target refusal (`ItemStack.EMPTY`), and full-durability passthrough.
* `ToolsItems.java:24-101`: 91 Tools items (7 vanilla paxels + 6 materials x 14 pieces), 13 paxels.
* `RenderMekanismShieldItem.java:28-83`, `GlowArmor.java:27`: `mekanismtools:shield` sprites and
  `LightCoordsUtil.FULL_BRIGHT = 240 | (240 << 8) = 61680`.
"""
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

import case as tools_case  # noqa: E402
from region import Number  # noqa: E402
from runner_source import (  # noqa: E402
    MODS,
    Scenario,
    discover,
    installed,
    stage_packages,
    stage_runner,
)

EXPECTED_CASES = {
    "tools-core-only": ("mekanism",),
    "tools-paxel-and-render": ("mekanism", "mekanismtools"),
    "tools-all-modules": ("mekanism", "mekanismgenerators", "mekanismtools", "mekanismadditions"),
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


def _chest_be(pos, items):
    x, y, z = pos
    return _nbt_compound(
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_string("id", tools_case.STORAGE_CHEST_BLOCK),
        _nbt_compounds("Items", items),
    )


def _tools_chest_items(*, damage=tools_case.POST_TRANSFORM_PAXEL_DAMAGE, damage_tag="i", extra_item=None):
    dmg_field = _nbt_int("minecraft:damage", damage) if damage_tag == "i" else _nbt_long("minecraft:damage", damage)
    rows = [
        _nbt_compound(
            _nbt_byte("Slot", 0),
            _nbt_string("id", "mekanismtools:iron_paxel"),
            _nbt_int("count", 1),
            _nbt_field(10, "components", _nbt_compound(dmg_field)),
        ),
        _nbt_compound(
            _nbt_byte("Slot", 1),
            _nbt_string("id", "mekanismtools:bronze_shield"),
            _nbt_int("count", 1),
        ),
        _nbt_compound(
            _nbt_byte("Slot", 2),
            _nbt_string("id", "mekanismtools:refined_glowstone_shield"),
            _nbt_int("count", 1),
        ),
        _nbt_compound(
            _nbt_byte("Slot", 3),
            _nbt_string("id", "mekanismtools:refined_glowstone_chestplate"),
            _nbt_int("count", 1),
        ),
    ]
    if extra_item is not None:
        slot, item_id = extra_item
        rows.append(
            _nbt_compound(
                _nbt_byte("Slot", slot),
                _nbt_string("id", item_id),
                _nbt_int("count", 1),
            )
        )
    return rows


class ToolsPACases(unittest.TestCase):
    def test_auto_discovers_all_tools_cases_and_stages_isolated_and_full_mod_sets(self):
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

                # Verify disabled optional modules are completely absent from staged packages & runner.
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

    def test_java_paxel_durability_and_renderer_oracles(self):
        # `ToolsItems.java:24-101` counts.
        self.assertEqual(len(tools_case.VANILLA_PAXEL_IDS), 7)
        self.assertEqual(len(tools_case.MEKANISM_TOOL_MATERIALS), 6)
        self.assertEqual(tools_case.TOOLS_ITEM_COUNT, 91)
        self.assertEqual(tools_case.PAXEL_COUNT, 13)
        self.assertEqual(tools_case.GLOW_ARMOR_FULL_BRIGHT, 61680)

        # `PaxelRecipe.java:28-65`: exact durability arithmetic.
        self.assertEqual(
            tools_case.paxel_assembled_damage(500, ((250, 0), (250, 0), (250, 0))),
            0,
        )
        self.assertEqual(tools_case.CRAFTED_PAXEL_DAMAGE, 250)
        self.assertEqual(tools_case.POST_TRANSFORM_PAXEL_DAMAGE, 252)
        self.assertEqual(
            tools_case.paxel_assembled_damage(500, ((250, 150), (250, 50), (250, 100))),
            200,
        )
        self.assertIsNone(
            tools_case.paxel_assembled_damage(500, ((250, 249), (250, 250), (250, 250)))
        )

    def test_negative_chunk_anvil_persistence_and_strict_rejections(self):
        # Negative chunk (-2, -3): x in [-32, -17], z in [-48, -33].
        pos = (-24, 64, -40)
        witness = {"chest": pos}
        with TemporaryDirectory() as tmp:
            save = Path(tmp)
            _write_chunk(save, -2, -3, [_chest_be(pos, _tools_chest_items())])
            be = tools_case.inspect_tools_save(save, witness)
            self.assertEqual(be["Items"][0]["components"]["minecraft:damage"], Number("i", 252))

            # Wrong durability damage (250 instead of post-transform 252) must fail.
            _write_chunk(save, -2, -3, [_chest_be(pos, _tools_chest_items(damage=250))])
            with self.assertRaises(AssertionError):
                tools_case.inspect_tools_save(save, witness)

            # Wrong NBT integer width on minecraft:damage (Long instead of Int) must fail.
            _write_chunk(save, -2, -3, [_chest_be(pos, _tools_chest_items(damage_tag="q"))])
            with self.assertRaises(AssertionError):
                tools_case.inspect_tools_save(save, witness)

            # Extra occupied slot carrying a disabled-module item must fail.
            _write_chunk(
                save,
                -2,
                -3,
                [_chest_be(pos, _tools_chest_items(extra_item=(4, "mekanismadditions:aqua_balloon")))],
            )
            with self.assertRaises(AssertionError):
                tools_case.inspect_tools_save(save, witness)

            # Core-only chest rejects any mekanismtools:* item.
            _write_chunk(
                save,
                -2,
                -3,
                [
                    _chest_be(
                        pos,
                        [
                            _nbt_compound(
                                _nbt_byte("Slot", 0),
                                _nbt_string("id", "mekanism:ingot_osmium"),
                                _nbt_int("count", 1),
                            )
                        ],
                    )
                ],
            )
            tools_case.inspect_core_only_save(save, witness)
            _write_chunk(
                save,
                -2,
                -3,
                [
                    _chest_be(
                        pos,
                        [
                            _nbt_compound(
                                _nbt_byte("Slot", 0),
                                _nbt_string("id", "mekanismtools:iron_paxel"),
                                _nbt_int("count", 1),
                            )
                        ],
                    )
                ],
            )
            with self.assertRaises(AssertionError):
                tools_case.inspect_core_only_save(save, witness)


if __name__ == "__main__":
    unittest.main()
