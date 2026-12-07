"""P81 offline sandbox tests for worldgen, retrogen, carried loot/recipes, and PA staging.

Runs without a game, Cargo, prepared resources, or a Java checkout. Every expected value comes
from Mekanism Java (`mekanism-src@ae01d09a2753`):
- `OreType.java:15-36` (all 10 veins across tin, osmium, uranium, fluorite, lead)
- `GenHandler.java:65-97` & `ResizableOreFeature.java:86-204`
- `ResizableDiskFeature.java:49` (B1 salt disk feature withholding, independent of `block_salt`)
- Carried loot tables for all 10 ore blocks + `block_salt`, and carried Enrichment Chamber recipes.
"""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import zlib

PA = Path(__file__).resolve().parents[2]
ROOT = PA.parents[3]
sys.path.insert(0, str(PA))
sys.path.insert(0, str(Path(__file__).resolve().parent))

import case as wg_case  # noqa: E402
from region import Number, block_entity, handler, upgrade, verify_storage  # noqa: E402
from runner_source import discover, stage_packages, stage_runner  # noqa: E402


def _load_carry_over():
    spec = importlib.util.spec_from_file_location("carry_over", ROOT / "tools" / "carry_over.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


class JavaRandom:
    """Independent 48-bit `java.util.Random` / `LegacyRandomSource` implementation."""

    MULT = 0x5DEECE66D
    ADD = 0xB
    MASK = (1 << 48) - 1

    def __init__(self, seed: int):
        self.seed = (seed ^ self.MULT) & self.MASK

    def _next(self, bits: int) -> int:
        self.seed = (self.seed * self.MULT + self.ADD) & self.MASK
        return self.seed >> (48 - bits)

    def next_int_bound(self, bound: int) -> int:
        if bound <= 0:
            raise ValueError("bound must be positive")
        if (bound & -bound) == bound:
            return (bound * self._next(31)) >> 31
        while True:
            bits = self._next(31)
            val = bits % bound
            if bits - val + (bound - 1) >= 0:
                return val

    def next_int_between_inclusive(self, low: int, high: int) -> int:
        return self.next_int_bound(high - low + 1) + low


def _resolve_anchor(anchor: tuple[str, int], min_y: int, depth: int) -> int:
    kind, value = anchor
    if kind == "absolute":
        return value
    if kind == "above_bottom":
        return min_y + value
    if kind == "below_top":
        return depth - 1 + min_y - value
    raise ValueError(f"unknown anchor {kind!r}")


def _sample_height(rng: JavaRandom, shape: str, lo: int, hi: int, plateau: int) -> int:
    if shape == "uniform":
        return rng.next_int_between_inclusive(lo, hi)
    span = hi - lo
    if plateau >= span:
        return rng.next_int_between_inclusive(lo, hi)
    middle = (span - plateau) // 2
    return (
        lo
        + rng.next_int_between_inclusive(0, span - middle)
        + rng.next_int_between_inclusive(0, middle)
    )


def _nbt_string(text: str) -> bytes:
    raw = text.encode("utf-8")
    return struct.pack(">H", len(raw)) + raw


def _nbt_payload(value) -> tuple[int, bytes]:
    if isinstance(value, Number):
        kinds = {"b": 1, "h": 2, "i": 3, "q": 4, "f": 5, "d": 6}
        return kinds[value.kind], struct.pack(">" + value.kind, value.value)
    if isinstance(value, str):
        return 8, _nbt_string(value)
    if isinstance(value, dict):
        out = bytearray()
        for k, v in value.items():
            kind, body = _nbt_payload(v)
            out.append(kind)
            out.extend(_nbt_string(k))
            out.extend(body)
        out.append(0)
        return 10, bytes(out)
    if isinstance(value, list):
        if not value:
            return 9, struct.pack(">Bi", 0, 0)
        child_kind, first_body = _nbt_payload(value[0])
        out = bytearray(struct.pack(">Bi", child_kind, len(value)))
        out.extend(first_body)
        for item in value[1:]:
            k, body = _nbt_payload(item)
            assert k == child_kind
            out.extend(body)
        return 9, bytes(out)
    raise TypeError(type(value))


def _write_mca(region_dir: Path, pos: tuple[int, int, int], block: str, handlers, upgrades):
    x, y, z = pos
    cx, cz = x // 16, z // 16
    chunk_nbt = {
        "xPos": Number("i", cx),
        "zPos": Number("i", cz),
        "block_entities": [
            {
                "id": block,
                "x": Number("i", x),
                "y": Number("i", y),
                "z": Number("i", z),
                "Items": list(handlers),
                "component_upgrade": {"items": list(upgrades)},
            }
        ],
    }
    _, body = _nbt_payload(chunk_nbt)
    root = b"\x0a" + _nbt_string("") + body
    compressed = zlib.compress(root)
    payload = struct.pack(">IB", len(compressed) + 1, 2) + compressed
    sectors = (len(payload) + 4095) // 4096
    padded = payload.ljust(sectors * 4096, b"\x00")
    header = bytearray(8192)
    slot = (cx % 32) + 32 * (cz % 32)
    header[4 * slot : 4 * slot + 4] = ((2 << 8) | sectors).to_bytes(4, "big")
    region_dir.mkdir(parents=True, exist_ok=True)
    (region_dir / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(bytes(header) + padded)


def _write_json(path: Path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2) + "\n")


def _build_synthetic_upstream(src: Path):
    """Build a minimal synthetic Mekanism upstream tree matching P68's worldgen/loot/recipe data."""
    gen = src / "src" / "datagen" / "generated" / "mekanism" / "data" / "mekanism"
    res = src / "src" / "main" / "resources"
    (res / "assets" / "mekanism").mkdir(parents=True, exist_ok=True)

    # All 10 veins × {base, _retrogen} × {feature, placed_feature} = 40 files.
    for ore, index, vein_name, *_ in wg_case.ORE_VEINS:
        for retro in (False, True):
            suffix = "_retrogen" if retro else ""
            fname = f"{vein_name}{suffix}"
            feature_json = {
                "type": "mekanism:ore",
                "ore_type": {"type": ore, "index": index},
                "targets": [
                    {
                        "state": f"mekanism:{ore}_ore",
                        "target": {
                            "predicate_type": "minecraft:tag_match",
                            "tag": "minecraft:stone_ore_replaceables",
                        },
                    },
                    {
                        "state": f"mekanism:deepslate_{ore}_ore",
                        "target": {
                            "predicate_type": "minecraft:tag_match",
                            "tag": "minecraft:deepslate_ore_replaceables",
                        },
                    },
                ],
            }
            if retro:
                feature_json["retro_gen"] = True
            _write_json(gen / "worldgen" / "feature" / f"{fname}.json", feature_json)
            _write_json(
                gen / "worldgen" / "placed_feature" / f"{fname}.json",
                {
                    "feature": f"mekanism:{fname}",
                    "placement": [
                        {
                            "type": "mekanism:disableable",
                            "ore_type": {"type": ore, "index": index},
                            "retro_gen": retro,
                        },
                        {
                            "type": "minecraft:count",
                            "count": {
                                "type": "mekanism:configurable_constant",
                                "ore_type": {"type": ore, "index": index},
                            },
                        },
                        {"type": "minecraft:in_square"},
                        {
                            "type": "minecraft:height_range",
                            "height": {
                                "type": "mekanism:configurable",
                                "ore_type": {"type": ore, "index": index},
                            },
                        },
                        {"type": "minecraft:biome"},
                    ],
                },
            )

    # Salt worldgen files (must be withheld under B1).
    _write_json(
        gen / "worldgen" / "feature" / "salt.json",
        {
            "type": "mekanism:disk",
            "radius": {"type": "mekanism:configurable_uniform"},
            "state_provider": {"id": "mekanism:block_salt"},
            "target": {
                "type": "minecraft:matching_blocks",
                "blocks": ["minecraft:dirt", "minecraft:clay"],
            },
        },
    )
    for retro, name in ((False, "salt"), (True, "salt_retrogen")):
        _write_json(
            gen / "worldgen" / "placed_feature" / f"{name}.json",
            {
                "feature": "mekanism:salt",
                "placement": [
                    {"type": "mekanism:disableable", "retro_gen": retro},
                    {"type": "minecraft:count", "count": {"type": "mekanism:configurable_constant"}},
                    {"type": "minecraft:in_square"},
                    {"type": "minecraft:heightmap", "heightmap": "OCEAN_FLOOR_WG"},
                    {"type": "minecraft:biome"},
                ],
            },
        )
    _write_json(
        gen / "neoforge" / "biome_modifier" / "salt.json",
        {
            "type": "neoforge:add_features",
            "biomes": "#mekanism:spawn_ores",
            "features": "mekanism:salt",
            "step": "underground_ores",
        },
    )

    # All 5 ore biome modifiers (`osmium` skipped natively; 4 others carried).
    for mod_name, info in wg_case.BIOME_MODIFIERS_ORACLE.items():
        _write_json(
            gen / "neoforge" / "biome_modifier" / f"{mod_name}.json",
            {
                "type": "neoforge:add_features",
                "biomes": "#mekanism:spawn_ores",
                "features": info["features"],
                "step": "underground_ores",
            },
        )

    # All 10 ore loot tables + independent `block_salt.json`.
    for block_name, (silk_id, normal_id, (lo, hi), fortune, _xp) in wg_case.ORE_LOOT_ORACLE.items():
        mods = []
        if lo == hi and lo > 1:
            mods.append({"type": "minecraft:set_count", "count": lo})
        elif lo != hi:
            mods.append(
                {
                    "type": "minecraft:set_count",
                    "count": {"type": "minecraft:uniform", "min": lo, "max": hi},
                }
            )
        if fortune:
            mods.append(
                {
                    "type": "minecraft:apply_bonus",
                    "enchantment": "minecraft:fortune",
                    "formula": "minecraft:ore_drops",
                }
            )
        mods.append({"type": "minecraft:explosion_decay"})
        _write_json(
            gen / "loot_table" / "blocks" / f"{block_name}.json",
            {
                "type": "minecraft:block",
                "pools": [
                    {
                        "name": "main",
                        "rolls": 1,
                        "entries": [
                            {
                                "type": "minecraft:alternatives",
                                "children": [
                                    {
                                        "type": "minecraft:item",
                                        "condition": "minecraft:tool/can_silk_touch",
                                        "name": silk_id,
                                    },
                                    {
                                        "type": "minecraft:item",
                                        "modifier": mods,
                                        "name": normal_id,
                                    },
                                ],
                            }
                        ],
                    }
                ],
                "random_sequence": f"mekanism:blocks/{block_name}",
            },
        )

    # Item tags referenced by carried enriching recipes (`#c:ores/*`, `#c:raw_materials/*`,
    # `#c:storage_blocks/raw_*`) so `carry_over.py`'s real tag resolver admits all 13 recipes.
    c_tags = src / "src" / "datagen" / "generated" / "mekanism" / "data" / "c" / "tags" / "item"
    for ore in ("tin", "osmium", "uranium", "lead"):
        _write_json(
            c_tags / "ores" / f"{ore}.json",
            {"values": [f"mekanism:{ore}_ore", f"mekanism:deepslate_{ore}_ore"]},
        )
        _write_json(
            c_tags / "raw_materials" / f"{ore}.json",
            {"values": [f"mekanism:raw_{ore}"]},
        )
        _write_json(
            c_tags / "storage_blocks" / f"raw_{ore}.json",
            {"values": [f"mekanism:block_raw_{ore}"]},
        )
    _write_json(
        c_tags / "ores" / "fluorite.json",
        {"values": ["mekanism:fluorite_ore", "mekanism:deepslate_fluorite_ore"]},
    )

    # All 13 ore / raw-ore / raw-block enriching recipes.
    for rel, (ingredient, in_count, out_id, out_count) in wg_case.ENRICHING_ORACLE.items():
        _write_json(
            gen / "recipe" / rel,
            {
                "type": "mekanism:enriching",
                "category": "efficiency",
                "experience": 0.35,
                "input": {"count": in_count, "ingredient": ingredient},
                "output": {"count": out_count, "id": out_id},
            },
        )


def _run_carry(carry_over, src: Path, out: Path, tmp_root: Path):
    fixture_path = ROOT / "crates" / "mekanism" / "tests" / "fixtures" / "registry_inventory.json"
    fixture = json.loads(fixture_path.read_text())
    report = {}
    for mod, regs in fixture["registries"].items():
        ids = sorted({f"{mod}:{name}" for name in regs.get("item", [])})
        report[mod] = {
            "item": {
                "java_registry": "present",
                "rows": [{"id": item_id, "declared": "ItemsEvent"} for item_id in ids],
            }
        }
    inventory_path = tmp_root / "registry-inventory.json"
    inventory_path.write_text(json.dumps(report))
    with patch.multiple(
        carry_over,
        REPO=tmp_root,
        SRC=src,
        OUT=out,
        PREPARED=tmp_root / "prepared",
        CONVENTION_DATA=tmp_root / "conventions",
        REGISTRY_INVENTORY=inventory_path,
    ), contextlib.redirect_stdout(io.StringIO()):
        carry_over.Carry(False).run()
    # Ensure `assets/` directory exists for `stage_packages` when synthetic source has data only.
    (out / "mekanism" / "assets").mkdir(parents=True, exist_ok=True)


def _assert_staged_worldgen_pack(test: unittest.TestCase, staged_mek: Path, needs_code: Path):
    data = staged_mek / "data" / "mekanism"

    # 1. All 40 ore worldgen JSONs (10 veins × {base, _retrogen} × {feature, placed_feature}).
    for ore, index, vein_name, *_ in wg_case.ORE_VEINS:
        for retro in (False, True):
            suffix = "_retrogen" if retro else ""
            fname = f"{vein_name}{suffix}.json"
            feat_path = data / "worldgen" / "feature" / fname
            placed_path = data / "worldgen" / "placed_feature" / fname
            test.assertTrue(feat_path.is_file(), f"missing carried feature {fname}")
            test.assertTrue(placed_path.is_file(), f"missing carried placed_feature {fname}")
            feat = json.loads(feat_path.read_text())
            test.assertEqual(feat["type"], "mekanism:ore")
            test.assertEqual(feat["ore_type"], {"type": ore, "index": index})
            test.assertEqual(bool(feat.get("retro_gen", False)), retro)
            target_states = [t["state"] for t in feat["targets"]]
            test.assertEqual(
                target_states,
                [f"mekanism:{ore}_ore", f"mekanism:deepslate_{ore}_ore"],
            )
            placed = json.loads(placed_path.read_text())
            test.assertEqual(placed["feature"], f"mekanism:{vein_name}{suffix}")
            test.assertEqual(placed["placement"][0]["type"], "mekanism:disableable")
            test.assertEqual(placed["placement"][0]["retro_gen"], retro)

    # 2. Biome modifiers: 4 carried (`tin`, `uranium`, `fluorite`, `lead`), `osmium` native skip.
    bm_dir = data / "neoforge" / "biome_modifier"
    carried_bm = sorted(p.stem for p in bm_dir.glob("*.json"))
    test.assertEqual(carried_bm, ["fluorite", "lead", "tin", "uranium"])
    test.assertFalse((bm_dir / "osmium.json").exists(), "osmium is declared natively")
    for mod_name in carried_bm:
        bm = json.loads((bm_dir / f"{mod_name}.json").read_text())
        test.assertEqual(bm["type"], "neoforge:add_features")
        test.assertEqual(bm["biomes"], "#mekanism:spawn_ores")
        test.assertEqual(bm["step"], "underground_ores")
        test.assertEqual(bm["features"], wg_case.BIOME_MODIFIERS_ORACLE[mod_name]["features"])

    # 3. B1 salt withholding: all 4 salt worldgen files absent from `data/`, present in `needs_code/`.
    salt_relpaths = [
        "data/mekanism/worldgen/feature/salt.json",
        "data/mekanism/worldgen/placed_feature/salt.json",
        "data/mekanism/worldgen/placed_feature/salt_retrogen.json",
        "data/mekanism/neoforge/biome_modifier/salt.json",
    ]
    for rel in salt_relpaths:
        test.assertFalse((staged_mek / rel).exists(), f"B1 salt file must stay withheld: {rel}")
        test.assertTrue((needs_code / rel).is_file(), f"B1 salt file expected in needs_code: {rel}")

    # 4. All 10 ore loot tables + independent `block_salt.json` shipped with exact Java drops.
    for block_name, (silk_id, normal_id, (lo, hi), fortune, _xp) in wg_case.ORE_LOOT_ORACLE.items():
        loot_path = data / "loot_table" / "blocks" / f"{block_name}.json"
        test.assertTrue(loot_path.is_file(), f"missing loot table {block_name}")
        loot = json.loads(loot_path.read_text())
        children = loot["pools"][0]["entries"][0]["children"]
        test.assertEqual(children[0]["condition"], "minecraft:tool/can_silk_touch")
        test.assertEqual(children[0]["name"], silk_id)
        test.assertEqual(children[1]["name"], normal_id)
        mods = children[1].get("modifier", [])
        has_fortune = any(
            m.get("type") == "minecraft:apply_bonus"
            and m.get("enchantment") == "minecraft:fortune"
            and m.get("formula") == "minecraft:ore_drops"
            for m in mods
        )
        test.assertEqual(has_fortune, fortune, f"fortune rule mismatch on {block_name}")
        if lo != hi:
            set_count = next(m for m in mods if m.get("type") == "minecraft:set_count")
            test.assertEqual(set_count["count"], {"type": "minecraft:uniform", "min": lo, "max": hi})
        elif lo > 1:
            set_count = next(m for m in mods if m.get("type") == "minecraft:set_count")
            test.assertEqual(set_count["count"], lo)

    # 5. All 13 ore/raw-ore/raw-block enriching recipes shipped with exact Java ratios.
    for rel, (ingredient, in_count, out_id, out_count) in wg_case.ENRICHING_ORACLE.items():
        rpath = data / "recipe" / rel
        test.assertTrue(rpath.is_file(), f"missing enriching recipe {rel}")
        rec = json.loads(rpath.read_text())
        test.assertEqual(rec["type"], "mekanism:enriching")
        test.assertEqual(rec["input"], {"count": in_count, "ingredient": ingredient})
        test.assertEqual(rec["output"], {"count": out_count, "id": out_id})


class WorldgenPATests(unittest.TestCase):
    def test_auto_discovery_run_py_list_and_stage_runner(self):
        cases = discover()
        expected = {
            "worldgen-ore_enrichment",
            "worldgen-ore_silk_enrichment",
            "worldgen-retrogen_lifecycle",
        }
        self.assertTrue(expected.issubset(cases.keys()))
        for name in expected:
            self.assertEqual(cases[name][1], Path(__file__).resolve().with_name("observer.rs"))

        listed = subprocess.run(
            [sys.executable, "-B", str(PA / "run.py"), "--list"],
            check=True,
            capture_output=True,
            text=True,
        ).stdout.splitlines()
        for name in expected:
            self.assertIn(name, listed)

        with TemporaryDirectory() as tmp:
            for name in sorted(expected):
                dest = Path(tmp) / name
                stage_runner(dest, name)
                main_rs = (dest / "src" / "main.rs").read_text()
                self.assertIn(f'Ok("{name}")', main_rs)
                self.assertIn("observer::hooks()", main_rs)

    def test_java_ore_vein_table_bounds_and_shapes(self):
        # Verify all 10 veins across all 5 ore families (`OreType.java:15-36`).
        self.assertEqual(len(wg_case.ORE_VEINS), 10)
        by_ore = {}
        for row in wg_case.ORE_VEINS:
            (
                ore,
                index,
                vein_name,
                per_chunk,
                discard,
                max_size,
                shape,
                min_anchor,
                max_anchor,
                plateau,
                expected_min_y,
                expected_max_y,
            ) = row
            by_ore.setdefault(ore, []).append(index)
            self.assertTrue(vein_name.startswith(f"ore_{ore}_"))
            self.assertGreater(per_chunk, 0)
            self.assertGreater(max_size, 0)
            self.assertGreaterEqual(discard, 0.0)
            self.assertLessEqual(discard, 1.0)
            self.assertIn(shape, ("trapezoid", "uniform"))
            self.assertEqual(
                _resolve_anchor(min_anchor, wg_case.OVERWORLD_MIN_Y, wg_case.OVERWORLD_DEPTH),
                expected_min_y,
                vein_name,
            )
            self.assertEqual(
                _resolve_anchor(max_anchor, wg_case.OVERWORLD_MIN_Y, wg_case.OVERWORLD_DEPTH),
                expected_max_y,
                vein_name,
            )
            self.assertLessEqual(expected_min_y, expected_max_y, vein_name)
            self.assertGreaterEqual(plateau, 0, vein_name)
        self.assertEqual(
            by_ore,
            {
                "tin": [0, 1],
                "osmium": [0, 1, 2],
                "uranium": [0, 1],
                "fluorite": [0, 1],
                "lead": [0],
            },
        )

    def test_independent_java_lcg_height_draws_match_rust_oracle(self):
        # Cross-checks Java `ConfigurableHeightProvider` draws for trapezoid, uniform, and plateau.
        cases = [
            # (seed, shape, lo, hi, plateau, expected 10 draws)
            (12345, "trapezoid", 72, 343, 8, [233, 288, 185, 103, 97, 200, 200, 120, 171, 266]),
            (12345, "uniform", -64, 64, 0, [-39, -33, 38, -31, -54, 57, -15, 8, -21, -22]),
            (999, "trapezoid", -88, -8, 16, [-21, -31, -51, -31, -30, -42, -45, -67, -34, -73]),
        ]
        for seed, shape, lo, hi, plateau, expected in cases:
            rng = JavaRandom(seed)
            draws = [_sample_height(rng, shape, lo, hi, plateau) for _ in range(len(expected))]
            self.assertEqual(draws, expected)
            self.assertTrue(all(lo <= y <= hi for y in draws))

        # Fluorite uniform 2..=4 loot drop count & 1..=4 XP draws stay within exact Java bounds.
        rng = JavaRandom(4242)
        gems = [rng.next_int_between_inclusive(2, 4) for _ in range(50)]
        self.assertEqual(set(gems), {2, 3, 4})
        xp = [rng.next_int_between_inclusive(1, 4) for _ in range(50)]
        self.assertEqual(set(xp), {1, 2, 3, 4})

    def test_carry_over_and_stage_packages_offline_synthetic_worldgen(self):
        carry_over = _load_carry_over()
        with TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            src = tmp_path / "upstream"
            carried = tmp_path / "mods"
            staged = tmp_path / "staged"
            _build_synthetic_upstream(src)
            _run_carry(carry_over, src, carried, tmp_path)

            case_obj, _ = discover()["worldgen-ore_enrichment"]
            stage_packages(staged, carried, "worldgen-ore_enrichment", case_obj)

            _assert_staged_worldgen_pack(
                self,
                staged / "mekanism",
                carried / "mekanism" / "needs_code",
            )
            # Shipped menu JSON matches byte for byte.
            shipped_menu = ROOT / "crates/mekanism/data/mekanism/sunrise/menu/enrichment_chamber.json"
            staged_menu = staged / "mekanism/data/mekanism/sunrise/menu/enrichment_chamber.json"
            self.assertEqual(shipped_menu.read_bytes(), staged_menu.read_bytes())

    def test_salt_block_and_loot_independent_of_withheld_salt_worldgen(self):
        carry_over = _load_carry_over()
        err = carry_over.validate_worldgen_entry(
            "feature/salt.json",
            {
                "type": "mekanism:disk",
                "radius": {"type": "mekanism:configurable_uniform"},
                "state_provider": {"id": "mekanism:block_salt"},
                "target": {"type": "minecraft:matching_blocks", "blocks": ["minecraft:clay"]},
            },
        )
        self.assertIsNotNone(err)
        self.assertIn("mekanism:disk", err)
        self.assertIn("B1", err)

    def test_synthetic_negative_chunk_anvil_region_verification(self):
        cases = discover()
        with TemporaryDirectory() as tmp:
            region_dir = Path(tmp) / "region"
            for name, pos in (
                ("worldgen-ore_enrichment", (-35, 64, -19)),
                ("worldgen-ore_silk_enrichment", (-67, 12, 41)),
            ):
                case_obj = cases[name][0]
                _write_mca(region_dir, pos, case_obj.block, case_obj.handlers, case_obj.upgrades)
                be = block_entity(region_dir, pos, case_obj.block)
                verify_storage(be, case_obj.handlers, case_obj.upgrades)

                # Mutating item ID, count, or upgrade index must fail verification.
                bad_id = (handler(1, "minecraft:stone", 3),)
                with self.assertRaises(AssertionError):
                    verify_storage(be, bad_id, case_obj.upgrades)
                bad_upgrade = (upgrade(0, "minecraft:iron_ingot", 3),)
                with self.assertRaises(AssertionError):
                    verify_storage(be, case_obj.handlers, bad_upgrade)

    def test_upstream_carried_pack_when_mekanism_src_present(self):
        env_src = os.environ.get("MEKANISM_SRC")
        upstream = Path(env_src) if env_src else ROOT / "mekanism-src"
        if not (upstream / "src" / "datagen" / "generated" / "mekanism").is_dir():
            self.skipTest("MEKANISM_SRC checkout not present in offline environment")

        carry_over = _load_carry_over()
        with TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            carried = tmp_path / "mods"
            staged = tmp_path / "staged"
            _run_carry(carry_over, upstream, carried, tmp_path)

            case_obj, _ = discover()["worldgen-ore_enrichment"]
            stage_packages(staged, carried, "worldgen-ore_enrichment", case_obj)
            _assert_staged_worldgen_pack(
                self,
                staged / "mekanism",
                carried / "mekanism" / "needs_code",
            )


if __name__ == "__main__":
    unittest.main()
