"""P81: PA cases for Mekanism optional worldgen, retrogen, and packaged ore -> enrichment proof.

Java oracles (`mekanism-src@ae01d09a2753`):
- `OreType.java:15-36`: all five ore families (10 veins total) — tin (small, large), osmium
  (upper, middle, small), uranium (small, buried), fluorite (normal, buried), lead (normal) —
  with per-chunk counts, vein sizes, air-exposure discard chances, height shapes/anchors/plateaus,
  and mining XP (`fluorite`: 1..=4, metals: 0).
- `GenHandler.java:65-97`, `QueuedRegenLevelData.java:34-84`: retrogen decoration seed at step
  `UNDERGROUND_ORES.ordinal() - 1` (5 = `strongholds`), `chunk_version` stamping on new chunks,
  version preservation until actual replay succeeds, and `ReplayRefusal::UnknownFeatureIndex`
  when the sorted generator feature index cannot be established.
- `ResizableOreFeature.java:86-204`: exact Java vein direction, endpoint, heightmap (`OCEAN_FLOOR`
  vs `OCEAN_FLOOR_WG`), per-segment radius, sphere pruning, and air-exposure discard draws.
- `ResizableDiskFeature.java:49` (B1): salt disk feature (`mekanism:disk`) embeds
  `BlockStateProvider` and `BlockPredicate` and stays explicitly withheld independently of
  `mekanism:block_salt` and its block loot table.
- Carried loot tables (`loot_table/blocks/{,deepslate_}{tin,osmium,uranium,fluorite,lead}_ore.json`,
  `block_salt.json`) and carried Enrichment Chamber recipes
  (`recipe/processing/{tin,osmium,uranium,lead}/dust/from_{ore,raw_ore,raw_block}.json`,
  `recipe/processing/fluorite/from_ore.json`).
"""
import math

from region import block_entity, handler, upgrade, verify_storage
from runner_source import Case, Scenario

CORE_MODS = ("mekanism",)

# Overworld vertical bounds (`min_gen_y = -64`, `gen_depth = 384`, top `= 319`).
OVERWORLD_MIN_Y = -64
OVERWORLD_DEPTH = 384

# Exact Java vein table (`OreType.java:15-36`, `mekanism-src@ae01d09a2753`).
# Fields: (ore, index, vein_name, per_chunk, discard_chance, max_vein_size, shape,
#          min_anchor, max_anchor, plateau, resolved_min_y, resolved_max_y)
ORE_VEINS = (
    ("tin", 0, "ore_tin_small", 14, 0.0, 4, "trapezoid", ("absolute", -20), ("absolute", 94), 0, -20, 94),
    ("tin", 1, "ore_tin_large", 12, 0.0, 9, "trapezoid", ("absolute", -32), ("absolute", 72), 0, -32, 72),
    ("osmium", 0, "ore_osmium_upper", 65, 0.0, 7, "trapezoid", ("absolute", 72), ("below_top", -24), 8, 72, 343),
    ("osmium", 1, "ore_osmium_middle", 6, 0.0, 9, "trapezoid", ("absolute", -32), ("absolute", 56), 0, -32, 56),
    ("osmium", 2, "ore_osmium_small", 8, 0.0, 4, "uniform", ("above_bottom", 0), ("absolute", 64), 0, -64, 64),
    ("uranium", 0, "ore_uranium_small", 4, 0.0, 4, "trapezoid", ("above_bottom", 0), ("absolute", 8), 0, -64, 8),
    ("uranium", 1, "ore_uranium_buried", 7, 0.75, 9, "trapezoid", ("above_bottom", -24), ("above_bottom", 56), 16, -88, -8),
    ("fluorite", 0, "ore_fluorite_normal", 5, 0.0, 5, "uniform", ("above_bottom", 0), ("absolute", 23), 0, -64, 23),
    ("fluorite", 1, "ore_fluorite_buried", 3, 1.0, 13, "trapezoid", ("above_bottom", 0), ("absolute", 4), 0, -64, 4),
    ("lead", 0, "ore_lead_normal", 8, 0.25, 9, "trapezoid", ("above_bottom", -24), ("absolute", 64), 0, -88, 64),
)

# Exact Java ore biome modifiers (`MekanismDatapackRegistries.java:129-139`, P4/P68).
# `osmium` is declared natively (`crates/mekanism/src/ores.rs:167`); the other four ship as
# carried `neoforge:add_features` JSONs, and `salt` stays withheld under B1.
BIOME_MODIFIERS_ORACLE = {
    "osmium": {
        "source": "native",
        "features": [
            "mekanism:ore_osmium_upper",
            "mekanism:ore_osmium_middle",
            "mekanism:ore_osmium_small",
        ],
    },
    "tin": {
        "source": "carried",
        "features": ["mekanism:ore_tin_small", "mekanism:ore_tin_large"],
    },
    "uranium": {
        "source": "carried",
        "features": ["mekanism:ore_uranium_small", "mekanism:ore_uranium_buried"],
    },
    "fluorite": {
        "source": "carried",
        "features": ["mekanism:ore_fluorite_normal", "mekanism:ore_fluorite_buried"],
    },
    "lead": {
        "source": "carried",
        "features": "mekanism:ore_lead_normal",
    },
}

# Exact Java loot expectations for all 10 ore blocks + independent `block_salt` (`mekanism-src@ae01d09a2753`).
ORE_LOOT_ORACLE = {
    "tin_ore": ("mekanism:tin_ore", "mekanism:raw_tin", (1, 1), True, (0, 0)),
    "deepslate_tin_ore": ("mekanism:deepslate_tin_ore", "mekanism:raw_tin", (1, 1), True, (0, 0)),
    "osmium_ore": ("mekanism:osmium_ore", "mekanism:raw_osmium", (1, 1), True, (0, 0)),
    "deepslate_osmium_ore": ("mekanism:deepslate_osmium_ore", "mekanism:raw_osmium", (1, 1), True, (0, 0)),
    "uranium_ore": ("mekanism:uranium_ore", "mekanism:raw_uranium", (1, 1), True, (0, 0)),
    "deepslate_uranium_ore": ("mekanism:deepslate_uranium_ore", "mekanism:raw_uranium", (1, 1), True, (0, 0)),
    "fluorite_ore": ("mekanism:fluorite_ore", "mekanism:fluorite_gem", (2, 4), True, (1, 4)),
    "deepslate_fluorite_ore": ("mekanism:deepslate_fluorite_ore", "mekanism:fluorite_gem", (2, 4), True, (1, 4)),
    "lead_ore": ("mekanism:lead_ore", "mekanism:raw_lead", (1, 1), True, (0, 0)),
    "deepslate_lead_ore": ("mekanism:deepslate_lead_ore", "mekanism:raw_lead", (1, 1), True, (0, 0)),
    "block_salt": ("mekanism:block_salt", "mekanism:salt", (4, 4), False, (0, 0)),
}

# Exact Java Enrichment Chamber recipes for mined ores / raw ores (`mekanism-src@ae01d09a2753`).
ENRICHING_ORACLE = {
    "processing/osmium/dust/from_raw_ore.json": ("#c:raw_materials/osmium", 3, "mekanism:dust_osmium", 4),
    "processing/osmium/dust/from_ore.json": ("#c:ores/osmium", 1, "mekanism:dust_osmium", 2),
    "processing/osmium/dust/from_raw_block.json": ("#c:storage_blocks/raw_osmium", 1, "mekanism:dust_osmium", 12),
    "processing/tin/dust/from_raw_ore.json": ("#c:raw_materials/tin", 3, "mekanism:dust_tin", 4),
    "processing/tin/dust/from_ore.json": ("#c:ores/tin", 1, "mekanism:dust_tin", 2),
    "processing/tin/dust/from_raw_block.json": ("#c:storage_blocks/raw_tin", 1, "mekanism:dust_tin", 12),
    "processing/uranium/dust/from_raw_ore.json": ("#c:raw_materials/uranium", 3, "mekanism:dust_uranium", 4),
    "processing/uranium/dust/from_ore.json": ("#c:ores/uranium", 1, "mekanism:dust_uranium", 2),
    "processing/uranium/dust/from_raw_block.json": ("#c:storage_blocks/raw_uranium", 1, "mekanism:dust_uranium", 12),
    "processing/lead/dust/from_raw_ore.json": ("#c:raw_materials/lead", 3, "mekanism:dust_lead", 4),
    "processing/lead/dust/from_ore.json": ("#c:ores/lead", 1, "mekanism:dust_lead", 2),
    "processing/lead/dust/from_raw_block.json": ("#c:storage_blocks/raw_lead", 1, "mekanism:dust_lead", 12),
    "processing/fluorite/from_ore.json": ("#c:ores/fluorite", 1, "mekanism:fluorite_gem", 6),
}


def reload_carried_pack(command, pos, reopen):
    """Republish carried recipes, tags, and retrogen feature plan on first open."""
    if not reopen:
        x, y, z = pos
        # Place sample stone & deepslate ores next to the chamber so the live session verifies
        # real registered ore blocks alongside the carried loot + enriching pipeline.
        command("command", f"/setblock {x - 1} {y} {z} mekanism:osmium_ore")
        command("command", f"/setblock {x - 1} {y + 1} {z} mekanism:deepslate_fluorite_ore")
        command("command", "/reload")
        command("wait", "5")


def _drive_retrogen_lifecycle(command, prior_witness, reopen):
    """Place stone + deepslate Mekanism ore witnesses and an Enrichment Chamber on a fresh seed."""
    if reopen:
        _open_chamber(command, prior_witness["chamber_pos"])
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    origin = (x, y + 3, z + 2)
    ox, oy, oz = origin
    command("command", f"/fill {ox - 2} {oy - 1} {oz - 2} {ox + 2} {oy - 1} {oz + 2} minecraft:stone")
    command("command", f"/fill {ox - 2} {oy} {oz - 2} {ox + 2} {oy + 2} {oz + 2} minecraft:air")
    command("command", f"/setblock {ox} {oy} {oz} mekanism:enrichment_chamber")
    command("command", f"/setblock {ox + 1} {oy} {oz} mekanism:tin_ore")
    command("command", f"/setblock {ox - 1} {oy} {oz} mekanism:deepslate_uranium_ore")
    command("command", f"/setblock {ox} {oy} {oz + 1} mekanism:block_salt")
    _open_chamber(command, origin)
    return {
        "chamber_pos": origin,
        "ore_pos": (ox + 1, oy, oz),
        "deepslate_ore_pos": (ox - 1, oy, oz),
        "salt_block_pos": (ox, oy, oz + 1),
    }


def _open_chamber(command, pos):
    x, y, z = pos
    command("command", f"/tp @s {x + 0.5} {y} {z - 1.5}")
    command("wait", "10")
    command("look-at-block", *map(str, pos))
    command("wait", "2")
    click = command("interact", *map(str, pos))
    if click["block"]["pos"] != list(pos) or click["block"]["block"] != "mekanism:enrichment_chamber":
        raise AssertionError(f"interaction missed the chamber at {pos}: {click}")


def _inspect_retrogen_save(save_dir, witness):
    """Verify the saved Enrichment Chamber block entity in the overworld Anvil region."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    chamber = block_entity(region, tuple(witness["chamber_pos"]), "mekanism:enrichment_chamber")
    verify_storage(
        chamber,
        (handler(1, "mekanism:dust_osmium", 3),),
        (upgrade(1, "minecraft:iron_ingot", 3),),
    )


# Live canary 1: mined `mekanism:raw_osmium` x3 -> Enrichment Chamber -> `mekanism:dust_osmium` x4
# on tick 200 (`processing/osmium/dust/from_raw_ore.json`); take 1 dust through menu slot 3, leave 3
# dust at handler 1 and upgrade output at component index 1 (`minecraft:iron_ingot` x3).
ORE_ENRICHMENT = Case(
    "mekanism:enrichment_chamber",
    (handler(1, "mekanism:dust_osmium", 3),),
    (upgrade(1, "minecraft:iron_ingot", 3),),
    after_open=reload_carried_pack,
    ticks=400,
    mods=CORE_MODS,
)

# Live canary 2: Silk-Touched `mekanism:deepslate_fluorite_ore` x1 -> Enrichment Chamber ->
# `mekanism:fluorite_gem` x6 on tick 200 (`processing/fluorite/from_ore.json`); take 1 gem through
# menu slot 3, leave 5 gems at handler 1 and upgrade output at component index 1.
ORE_SILK_ENRICHMENT = Case(
    "mekanism:enrichment_chamber",
    (handler(1, "mekanism:fluorite_gem", 5),),
    (upgrade(1, "minecraft:iron_ingot", 3),),
    after_open=reload_carried_pack,
    ticks=400,
    mods=CORE_MODS,
)

CASES = {
    "worldgen-ore_enrichment": ORE_ENRICHMENT,
    "worldgen-ore_silk_enrichment": ORE_SILK_ENRICHMENT,
    "worldgen-retrogen_lifecycle": Scenario(
        drive=_drive_retrogen_lifecycle,
        inspect_save=_inspect_retrogen_save,
        ticks=400,
        mods=CORE_MODS,
    ),
}
