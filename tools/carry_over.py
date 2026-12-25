#!/usr/bin/env python3
"""Carry Mekanism's resources into Sunrise content-mod folders.

Mekanism 10.8.0 targets Minecraft 26.3, so no data upgrade is needed: this
copies every resource file into `mods/<mod>/` and sorts it into

  assets/  data/     a content mod (API 0.2) reads it today
  needs_code/        valid 26.3 data the mod cannot read until Rust code exists
                     (custom recipe serializers, feature types, model types...)
  outside/           a namespace or file kind a content mod may not hold, or one
                     with no Sunrise counterpart

and writes `mods/carry-report.json` (every file and why) plus
`mods/carry-report.md` (the same, grouped). It is idempotent: the four managed
folders of each mod and the two reports are rewritten from scratch.

Licence: Mekanism is MIT, Copyright (c) 2017-2025 Aidan C. Brady. Assets come
with it; the artwork is credited in Mekanism's README (CyanideX, Ridanisaurus,
Cheapshot, Archadia).

Usage: python3 tools/carry_over.py [--dry-run] [--quiet]
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import sys
from collections import Counter
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SRC = Path(os.environ.get("MEKANISM_SRC", REPO / "mekanism-src"))
OUT = REPO / "mods"
# The registry inventory test's report (`crates/mekanism/tests/registry_inventory.rs`, written
# when `P10_INVENTORY` is set): which items the branch's four production modules declare.
REGISTRY_INVENTORY = Path(os.environ.get("MEKANISM_REGISTRY_INVENTORY",
                                         REPO / "target/registry-inventory.json"))


def declared_items():
    """Item ids the branch declares, read from the registry inventory report.

    The game refuses a recipe whose ingredient or result item is not registered, fatally. Which
    items exist is what the branch's code declares, so the carry reads that from the report
    instead of keeping a list of its own.
    """
    if not REGISTRY_INVENTORY.is_file():
        raise ValueError(f"no registry inventory at {REGISTRY_INVENTORY}: run the registry "
                         "inventory test with P10_INVENTORY set to this path before the carry")
    try:
        report = json.loads(REGISTRY_INVENTORY.read_bytes())
        return {row["id"] for module in report.values() for row in module["item"]["rows"]
                if row["declared"] != "absent"}
    except (KeyError, TypeError, AttributeError) as error:
        raise ValueError(
            f"unreadable registry inventory at {REGISTRY_INVENTORY}: {error}") from error
# Sunrise's prepared vanilla data (written by `sunrise-prepare`); used only to
# resolve vanilla ingredient tags and armor trim resources.
PREPARED = Path(
    os.environ.get("SUNRISE_PREPARED", REPO / "sunrise/.local/sunrise-client/26.3")
)
# Use the same game checkout as the native mod.
CONVENTION_DATA = REPO / "sunrise" / "crates/sunrise-world/data/convention_tags.json"

# Sunrise mod id -> the Java namespace(s) its manifest must list.
MODULES = {
    "mekanism": ["mekanism"],
    "mekanism_generators": ["mekanismgenerators"],
    "mekanism_tools": ["mekanismtools"],
    "mekanism_additions": ["mekanismadditions"],
}
# Java namespace -> Sunrise mod that owns it.
OWNER = {ns: mod for mod, names in MODULES.items() for ns in names}

# Hand-written sources, then datagen output. `prune` drops nested trees that are
# walked as their own roots.
SOURCES = [
    ("mekanism", "src/main/resources", ()),
    ("mekanism_generators", "src/generators/resources", ()),
    ("mekanism_tools", "src/tools/resources", ()),
    ("mekanism_additions", "src/additions/resources", ()),
    ("mekanism", "src/datagen/generated/mekanism", (".cache",)),
    ("mekanism_generators", "src/datagen/generated/mekanismgenerators", (".cache",)),
    ("mekanism_tools", "src/datagen/generated/mekanismtools", (".cache",)),
    ("mekanism_additions", "src/datagen/generated/mekanismadditions", (".cache",)),
]

# Installed raw serializers and readers (mekanism-recipes/types.rs and
# mekanism-recipe-lookup/table.rs).
MACHINE_RECIPES = {
    "mekanism:" + name for name in (
        "activating", "centrifuging", "chemical_conversion", "chemical_infusing",
        "combining", "compressing", "crushing", "crystallizing", "dissolution",
        "energy_conversion", "enriching", "evaporating", "injecting", "liquification",
        "metallurgic_infusing", "nucleosynthesizing", "oxidizing", "painting",
        "pigment_extracting", "pigment_mixing", "purifying", "reaction", "rotary",
        "sawing", "separating", "smelting", "washing",
    )
}
# Crafting serializers, all of vanilla's crafting recipe type. A value of None is a kind the
# game runs as installed: `mekanism-recipe-lookup::register` installs the three of Mekanism
# (crates/mekanism-recipes/src/crafting/mod.rs; MekanismRecipeSerializersInternal.java:125-128)
# and the Tools module the paxel (mekanism-tools-mod/src/registration.rs;
# ToolsRecipeSerializers.java:18). A string is the typed reason a file naming the kind is still
# withheld, although the kind is installed.
CRAFTING_KINDS = {
    "mekanism:mek_data": None,
    "mekanism:bin_extract": None,
    "mekanismtools:paxel": None,
    "mekanism:bin_insert": "recipe serializer `mekanism:bin_insert`: withheld, the kind is "
                           "installed but a player's take cannot apply BinInsertRecipe.onCrafting "
                           "(BinInsertRecipe.java:175-203), so the crafted bin would keep its "
                           "`mekanism:from_recipe` marker and offer the whole batch",
    "mekanism:clear_configuration": "recipe serializer `mekanism:clear_configuration`: withheld, "
                                    "the kind is installed but no side publishes the "
                                    "data-component-type tag it clears from "
                                    "(ClearConfigurationRecipe.java:24,57), so it could never match",
}
# The mod's own data maps the branch registers a reader for
# (`mekanism_api::datamaps::register_mekanism_data_maps`), by folder and file name.
REGISTERED_DATA_MAPS = {
    ("damage_type", "mekasuit_absorption"),
    ("item", "supported_modules"),
    ("mekanism/chemical", "chemical_attribute_fuel"),
    ("mekanism/chemical", "chemical_attribute_radioactivity"),
    ("mekanism/chemical", "chemical_attribute_cooled_coolant"),
    ("mekanism/chemical", "chemical_attribute_heated_coolant"),
}
# NeoForge's 12 built-in data maps implemented in Sunrise
# (`sunrise-mod-vocab/src/parts/data_maps.rs::BUILTIN_DATA_MAPS`).
BUILTIN_NEOFORGE_DATA_MAPS = {
    ("block", "flammable"),
    ("block", "oxidizables"),
    ("block", "waxables"),
    ("block", "transformables"),
    ("block_transformer", "block_transform_appenders"),
    ("entity_type", "acceptable_villager_distances"),
    ("entity_type", "monster_room_mobs"),
    ("entity_type", "parrot_imitations"),
    ("worldgen/biome", "villager_types"),
    ("villager_profession", "raid_hero_gifts"),
    ("game_event", "vibration_frequencies"),
    ("item", "villager_compostables"),
}
CHEMICAL_OUTPUT = {
    "activating", "centrifuging", "chemical_conversion", "chemical_infusing",
    "dissolution", "oxidizing", "pigment_extracting", "pigment_mixing", "washing",
}
CHEMICAL_FIELDS = {
    "mekanism:basic": ({"icon", "tint"}, {"color_representation", "light_level"}),
    "mekanism:enum_color_pigment": ({"color"}, {"icon", "light_level"}),
}
# `mekanism:robit_skin` synced datapack registry schemas
# (`crates/mekanism-api/src/robit.rs::robit_skin_datapack_fields`, P32).
ROBIT_SKIN_FIELDS = {
    "mekanism:basic": ({"textures"}, {"custom_model"}),
    "mekanism:advancement_based": ({"textures", "advancement"}, {"custom_model"}),
}
# `mekanism:upgrade` synced datapack registry fields
# (`crates/mekanism-api/src/upgrade.rs::declare_upgrade_datapack_registry`, P32).
UPGRADE_REQUIRED_FIELDS = frozenset({"display_name", "description", "color"})
UPGRADE_OPTIONAL_FIELDS = frozenset({"max"})
RECIPE_CONDITIONS = {
    "neoforge:" + name for name in (
        "always", "never", "mod_loaded", "feature_flags_enabled", "registered",
        "tag_empty", "and", "or", "not",
    )
} | {"mekanism:condition_exists", "mekanism:mod_version_loaded"}

# `data/<ns>/<dir>/` folders Sunrise's own data loaders read. Anything else is a
# mod's datapack registry: it needs a `declare_datapack_registry` (or the mod's
# own loader) before its files mean anything.
VANILLA_DATA_DIRS = {
    "advancement", "banner_pattern", "cat_variant", "chat_type", "chicken_sound_variant",
    "chicken_variant", "context_int_provider", "cow_sound_variant", "cow_variant", "damage_type",
    "decorated_pot_pattern", "dialog", "dimension", "dimension_type", "enchantment",
    "enchantment_provider", "frog_variant", "function", "instrument", "item_modifier",
    "jukebox_song", "loot_modifiers", "loot_table", "painting_variant", "pig_sound_variant",
    "pig_variant", "predicate", "recipe", "sulfur_cube_archetype", "test_environment",
    "test_instance", "timeline", "trade_set", "trim_material", "trim_pattern",
    "villager_trade", "wolf_sound_variant", "wolf_variant", "world_clock", "worldgen",
}
# Tag registries Sunrise reads: every vanilla registry, plus `data/c/` conventions.
VANILLA_TAG_REGISTRIES = {
    "block", "item", "entity_type", "fluid", "game_event", "damage_type", "mob_effect",
    "enchantment", "painting_variant", "banner_pattern", "cat_variant", "wolf_variant",
    "frog_variant", "pig_variant", "cow_variant", "chicken_variant", "dialog",
    "instrument", "jukebox_song", "trim_material", "trim_pattern", "worldgen",
    "data_component_type", "function", "test_environment", "test_instance",
}
# The biome-modifier types the game implements (`sunrise-sim/src/mod_content_biomes.rs`).
BUILTIN_BIOME_MODIFIERS = frozenset({
    *(f"{ns}:{kind}" for ns in ("neoforge", "forge") for kind in (
        "none", "add_features", "remove_features", "add_spawns", "remove_spawns",
        "add_spawn_costs", "remove_spawn_costs", "add_carvers", "remove_carvers",
    )),
    "sunrise:add_spawns_from",
    "sunrise:modify_biome",
})
# The structure-modifier types the game implements (`sunrise-sim/src/mod_content_structures.rs`).
BUILTIN_STRUCTURE_MODIFIERS = {
    "neoforge:none", "neoforge:add_spawns", "neoforge:remove_spawns", "neoforge:clear_spawns",
}
# Installed worldgen codecs (`crates/mekanism-worldgen/src/registration.rs`, P4): all five ore
# families (osmium, tin, lead, uranium, fluorite) plus their `_retrogen` twins use these codecs.
# Salt (`mekanism:disk` / `ResizableDiskFeature`) remains withheld under B1.
REGISTERED_WORLDGEN_FEATURES = frozenset({"mekanism:ore"})
REGISTERED_WORLDGEN_PLACEMENTS = frozenset({"mekanism:disableable"})
REGISTERED_WORLDGEN_PROVIDERS = frozenset({
    "mekanism:configurable_constant",
    "mekanism:configurable_uniform",
    "mekanism:configurable",
})
# Custom block-state definition / dynamic variant model types registered on this branch.
# None are registered yet (`docs/gaps/port-p54.md`: B11 / `ModelData` block-state models).
SUPPORTED_BLOCKSTATE_TYPES = frozenset()
# Block/item geometry model loaders with an installed baker: Sunrise's built-ins
# (`sunrise-client-render/src/mod_model_loaders.rs`) plus P54's `mekanism:energy_cube`
# (`crates/mekanism/src/client_models.rs::register_model_loaders`).
SUPPORTED_MODEL_LOADERS = frozenset({
    "neoforge:composite",
    "neoforge:obj",
    "neoforge:empty",
    "mekanism:energy_cube",
})
# Item-model node types (`assets/<ns>/items/*.json`) with an installed decoder:
# Sunrise's `neoforge:fluid_container` plus P54's `register_item_models`
# (`crates/mekanism/src/client_models.rs`). `neoforge:trimmed_armor` is expanded during flush.
SUPPORTED_ITEM_MODEL_TYPES = frozenset({
    "neoforge:fluid_container",
    "mekanism:qio_drive_item",
    "mekanism:component_item",
})
# Special item model renderers registered via `Hooks::register_special_model_renderer`:
# core P54 (`crates/mekanism/src/client_models.rs`), Generators
# (`crates/mekanism-generators-mod/src/client.rs`), and Tools P34
# (`crates/mekanism-tools-mod/src/client.rs`).
SUPPORTED_SPECIAL_MODEL_RENDERERS = frozenset({
    "mekanism:fluid_tank",
    "mekanism:energy_cube",
    "mekanism:robit",
    "mekanismgenerators:wind_generator_model",
    "mekanismtools:shield",
})
# Item tint sources registered via `Hooks::register_item_tint_sources`
# (`crates/mekanism/src/client_models.rs`, P54).
SUPPORTED_ITEM_TINT_SOURCES = frozenset({
    "mekanism:color_component",
    "mekanism:color_modulation_unit",
})
# Conditional item model properties handled by `Hooks::item_model_property`
# (`crates/mekanism/src/client_models.rs`, P54).
SUPPORTED_ITEM_CONDITIONAL_PROPERTIES = frozenset({
    "mekanism:config_card",
    "mekanism:box_has_contents",
})
# Select item model properties registered via `Hooks::register_select_item_model_property`
# (`crates/mekanism/src/client_models.rs`, P54).
SUPPORTED_ITEM_SELECT_PROPERTIES = frozenset({
    "mekanism:crafting_formula",
    "mekanism:configurator_mode",
    "mekanismadditions:walkie_data",
    "mekanism:client_radiation",
})
# Range-dispatch item model properties registered via `Hooks::register_range_select_item_model_property`.
SUPPORTED_ITEM_RANGE_PROPERTIES = frozenset()
# Custom advancement criteria triggers validated by P37 (`MekanismCriteriaTriggers.java:35-46`,
# `crates/mekanism/src/criteria.rs`, `crates/mekanism-commands/src/advancements/triggers.rs`).
PORTED_ADVANCEMENT_TRIGGERS = frozenset({
    "mekanism:" + name for name in (
        "alloy_upgrade", "block_laser", "change_robit_skin", "configuration_card",
        "damage", "logged_in", "sps_experiment", "teleport", "unbox_cardboard_box",
        "use_gauge_dropper", "use_tier_installer", "view_vibrations",
    )
})
# Custom `data_component_predicate_type` ids registered in Sunrise. None yet (B10 / #5952:
# `mekanism:full_canteen`, `mekanism:maxed_module_container`, `mekanism:upgrades`).
PORTED_DATA_COMPONENT_PREDICATES = frozenset()
# Mekanism's game-test namespaces leak into the datagen output; they are not content.
TEST_NAMESPACES = {"mekanismtests_test_missing_composter_recipes",
                   "mekanismtests_test_missing_blocks_motion_tags"}
# Asset folders nothing in Sunrise reads.
DEAD_ASSET_DIRS = {
    "female_gender_mod": "armour data for the third-party Gender Mod, which Sunrise does not have",
    "texts": "`texts/splashes.txt` is vanilla's single file; a mod namespace's copy is never read",
}
DEAD_DATA_DIRS = {
    "computer_help": "ComputerCraft documentation, not data the game reads",
    "scripts": "CraftTweaker (.zs) scripts: Sunrise does not run scripts",
}



# Fallback for the convention tags a recipe may name, used only when the game's own
# file (CONVENTION_DATA) is not on this machine. A recipe naming an undefined tag
# fails Sunrise's whole recipe load, so the check needs the list either way.
_COLOURS = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray",
            "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"]
CONVENTION_TAGS = {
    **{f"dyes/{c}": [f"minecraft:{c}_dye"] for c in _COLOURS},
    "rods/wooden": ["minecraft:stick"],
    "dusts/glowstone": ["minecraft:glowstone_dust"],
    "dusts/redstone": ["minecraft:redstone"],
    "glass_panes": ["minecraft:glass_pane"] + [f"minecraft:{c}_stained_glass_pane" for c in _COLOURS],
    "glass_blocks/cheap": ["minecraft:glass"] + [f"minecraft:{c}_stained_glass" for c in _COLOURS],
    "sands": ["minecraft:sand", "minecraft:red_sand"],
    "slime_balls": ["minecraft:slime_ball"],
    "leathers": ["minecraft:leather"],
    "strings": ["minecraft:string"],
    "gems/lapis": ["minecraft:lapis_lazuli"],
    "gems/diamond": ["minecraft:diamond"],
    "gems/emerald": ["minecraft:emerald"],
    "ingots/iron": ["minecraft:iron_ingot"],
    "ingots/gold": ["minecraft:gold_ingot"],
    "ingots/copper": ["minecraft:copper_ingot"],
    "ender_pearls": ["minecraft:ender_pearl"],
    "buckets/empty": ["minecraft:bucket"],
    "buckets/water": ["minecraft:water_bucket"],
    "buckets/lava": ["minecraft:lava_bucket"],
    "chests/wooden": ["minecraft:chest", "minecraft:trapped_chest"],
    "barrels/wooden": ["minecraft:barrel"],
    "bars": ["minecraft:iron_bars", "minecraft:copper_bars"],
    "bars/iron": ["minecraft:iron_bars"],
    "storage_blocks/diamond": ["minecraft:diamond_block"],
    "storage_blocks/redstone": ["minecraft:redstone_block"],
    "obsidians/normal": ["minecraft:obsidian"],
    "player_workstations/furnaces": ["minecraft:furnace", "minecraft:blast_furnace",
                                    "minecraft:smoker"],
    "tools/shear": ["minecraft:shears"],
    "nether_stars": ["minecraft:nether_star"],
    "clumps/resin": ["minecraft:resin_clump"],
}


def convention_tag_ids():
    """The game's built-in convention tag ids, or None when its data file is absent."""
    if not CONVENTION_DATA.is_file():
        return None
    try:
        spec = json.loads(CONVENTION_DATA.read_text())
    except Exception:
        return None
    ids = {"item": set(), "fluid": set()}
    for registry in spec.get("registries", []):
        name = registry.get("registry")
        if name not in ids:
            continue
        for tag in registry.get("tags", []):
            if isinstance(tag.get("id"), str):
                ids[name].add(tag["id"])
    return ids


def rel_kind(rel: str):
    """(top, namespace, kind, rest) of a resource path, or None when it is not one."""
    parts = rel.split("/")
    if len(parts) < 3 or parts[0] not in ("assets", "data"):
        return None
    return parts[0], parts[1], parts[2], "/".join(parts[3:])


def check_path(rel: str):
    """Sunrise's content path rule (sunrise-mod-package `content::check_path`).

    `assets/` or `data/`, then `/`-separated parts of `[a-z0-9_.-]`, none `.` or
    `..`. An upper-case part (Mekanism's `lang/ry_UA.json`) is refused by the
    game, so the carry keeps it in `outside/` instead of shipping it.
    """
    parts = rel.split("/")
    if not parts or parts[0] not in ("assets", "data") or len(parts) < 3:
        return "not a plain assets/ or data/ path"
    for part in parts[1:]:
        ok = all(
            ("a" <= c <= "z") or ("0" <= c <= "9") or c in "_.-" for c in part
        )
        if not part or part in (".", "..") or not ok:
            return "path vanilla does not read (not `[a-z0-9_.-]`)"
    return None


def valid_path_part(part: str) -> bool:
    return bool(part) and part not in (".", "..") and all(
        (c.isascii() and (c.islower() or c.isdigit())) or c in "_.-" for c in part
    )


def read_json(path: Path):
    raw = path.read_bytes()
    bom = raw.startswith(b"\xef\xbb\xbf")
    if bom:
        raw = raw[3:]
    return json.loads(raw), bom


# Loot function and condition ids the port registers in `Hooks::register`
# (`crates/mekanism/src/registration.rs`; `MekanismLootFunctions.java:18`). Another id in a
# table would make the game refuse the whole loot data load, and withholding that table would
# make its block drop nothing, so the carry fails on it instead.
PORTED_LOOT_TYPES = frozenset({"mekanism:personal_storage_contents"})


def custom_types(node, keys=("type", "function", "condition", "trigger", "loader", "predicate_type")):
    """Every `type`-ish value in a JSON tree that is not `minecraft:`."""
    found = set()
    stack = [node]
    while stack:
        cur = stack.pop()
        if isinstance(cur, dict):
            for k, v in cur.items():
                if k in keys and isinstance(v, str) and ":" in v and not v.startswith("minecraft:"):
                    found.add(v)
                stack.append(v)
        elif isinstance(cur, list):
            stack.extend(cur)
    return found


def normalize_id(raw: str) -> str:
    return raw if ":" in raw else "minecraft:" + raw


def is_custom_id(raw) -> bool:
    return isinstance(raw, str) and ":" in raw and not raw.startswith("minecraft:")


def blockstate_custom_types(data):
    """Unregistered custom block-state definition or variant model types."""
    if not isinstance(data, dict):
        return None, set()
    def_type = data.get("neoforge:definition_type")
    bad_def = def_type if isinstance(def_type, str) and def_type not in SUPPORTED_BLOCKSTATE_TYPES else None
    bad_variants = set()

    def scan_variant(entry):
        if isinstance(entry, list):
            for child in entry:
                scan_variant(child)
        elif isinstance(entry, dict):
            vtype = entry.get("type")
            if is_custom_id(vtype) and vtype not in SUPPORTED_BLOCKSTATE_TYPES:
                bad_variants.add(vtype)

    variants = data.get("variants")
    if isinstance(variants, dict):
        for entry in variants.values():
            scan_variant(entry)
    multipart = data.get("multipart")
    if isinstance(multipart, list):
        for selector in multipart:
            if isinstance(selector, dict) and "apply" in selector:
                scan_variant(selector["apply"])
    return bad_def, bad_variants


def expand_miner_holidays(groups, changed):
    """Lower HolidayBasedModelSelector to the registered client property before dependency checks."""
    rel = "assets/mekanism/blockstates/digital_miner.json"
    entries = groups.get(("mekanism", rel), ())
    if len(entries) != 1 or entries[0][2:4] != ("needs_code", "assets/blockstates"):
        return
    source, mod, _, kind, _, payload, _, warnings = entries[0]
    data = json.loads(payload)
    selector = "mekanism:holiday_selector"
    if blockstate_custom_types(data) != (None, {selector}) or set(data) != {"variants"}:
        return
    variants = data["variants"]
    for key, variant in variants.items():
        if not isinstance(variant, dict):
            return
        if variant.get("type") != selector:
            continue
        holidays = variant.pop("holidays", None)
        if (not isinstance(holidays, dict) or not holidays
                or not holidays.keys() <= {"AprilFools", "May4"}
                or not all(isinstance(model, str) and model for model in holidays.values())
                or not isinstance(variant.get("model"), str)):
            return
        del variant["type"]
        variants[key] = {"sunrise:select": {
            "property": selector,
            "cases": [{"when": name, "apply": {**variant, "model": model}}
                      for name, model in holidays.items()],
            "fallback": variant,
        }}
    entries[0] = (source, mod, "assets", kind, rel, json.dumps(data, indent=2).encode(), "", warnings)
    changed.append((rel, "bound Digital Miner variants to the local holiday property"))


def blockstate_model_references(data):
    """Yield every model id referenced by a vanilla blockstate file."""
    if not isinstance(data, dict):
        return

    def walk(entry):
        if isinstance(entry, list):
            for child in entry:
                walk(child)
        elif isinstance(entry, dict):
            select = entry.get("sunrise:select")
            if isinstance(select, dict):
                yield from walk(select.get("fallback"))
                for case in select.get("cases", []):
                    yield from walk(case.get("apply"))
            model = entry.get("model")
            if isinstance(model, str):
                yield normalize_id(model)

    variants = data.get("variants")
    if isinstance(variants, dict):
        for entry in variants.values():
            yield from walk(entry)
    multipart = data.get("multipart")
    if isinstance(multipart, list):
        for selector in multipart:
            if isinstance(selector, dict) and "apply" in selector:
                yield from walk(selector["apply"])


def model_custom_loaders(data):
    """Unregistered `loader` ids on a model or any nested `neoforge:composite` child."""
    bad = set()

    def walk(node):
        if not isinstance(node, dict):
            return
        loader = node.get("loader")
        if isinstance(loader, str) and loader not in SUPPORTED_MODEL_LOADERS:
            bad.add(loader)
        children = node.get("children")
        if isinstance(children, dict):
            for child in children.values():
                walk(child)

    walk(data)
    return bad


def model_references(data):
    """Yield `("model", id)` parent refs and `("obj", id)` obj-file refs for a model JSON."""
    def walk(node):
        if not isinstance(node, dict):
            return
        parent = node.get("parent")
        if isinstance(parent, str):
            yield "model", normalize_id(parent)
        if node.get("loader") == "neoforge:obj" and isinstance(node.get("model"), str):
            yield "obj", normalize_id(node["model"])
        children = node.get("children")
        if isinstance(children, dict):
            for child in children.values():
                yield from walk(child)

    yield from walk(data)


SELECT_COMPONENTS = {
    "assets/mekanism/items/configurator.json": "mekanism:configurator_mode",
    "assets/mekanismadditions/items/walkie_talkie.json": "mekanismadditions:walkie_data",
}


def bind_component_property(rel, payload):
    """Sunrise's vanilla property codecs only accept vanilla component IDs."""
    if rel != "assets/mekanism/items/cardboard_box.json" and rel not in SELECT_COMPONENTS:
        return payload
    data = json.loads(payload)
    node = data["model"]
    match node:
        case {"type": "minecraft:condition", "property": "minecraft:has_component",
              "component": "mekanism:block_data", "ignore_default": True} if rel.endswith("/cardboard_box.json"):
            node["property"] = "mekanism:box_has_contents"
            del node["ignore_default"]
        case {"type": "minecraft:select", "property": "minecraft:component",
              "component": str() as component} if component == SELECT_COMPONENTS.get(rel):
            node["property"] = node["component"]
        case _:
            return payload
    del node["component"]
    return json.dumps(data, indent=2, ensure_ascii=False).encode()


def item_model_issues(data):
    """Validate every custom type, special renderer, property, and tint in `assets/<ns>/items/`."""
    bad_models = set()
    bad_specials = set()
    bad_tints = set()
    bad_cond_props = set()
    bad_select_props = set()
    bad_range_props = set()

    def walk_node(node):
        if not isinstance(node, dict):
            return
        raw_type = node.get("type")
        node_type = normalize_id(raw_type) if isinstance(raw_type, str) else None
        if isinstance(raw_type, str) and is_custom_id(raw_type) and raw_type not in SUPPORTED_ITEM_MODEL_TYPES:
            bad_models.add(raw_type)

        if node_type == "minecraft:special":
            inner = node.get("model")
            if isinstance(inner, dict):
                st = inner.get("type")
                if is_custom_id(st) and st not in SUPPORTED_SPECIAL_MODEL_RENDERERS:
                    bad_specials.add(st)
        elif node_type == "minecraft:condition":
            prop = node.get("property")
            if is_custom_id(prop) and prop not in SUPPORTED_ITEM_CONDITIONAL_PROPERTIES:
                bad_cond_props.add(prop)
            walk_node(node.get("on_true"))
            walk_node(node.get("on_false"))
        elif node_type == "minecraft:select":
            prop = node.get("property")
            if is_custom_id(prop) and prop not in SUPPORTED_ITEM_SELECT_PROPERTIES:
                bad_select_props.add(prop)
            for case in node.get("cases", []) if isinstance(node.get("cases"), list) else []:
                if isinstance(case, dict):
                    walk_node(case.get("model"))
            walk_node(node.get("fallback"))
        elif node_type == "minecraft:range_dispatch":
            prop = node.get("property")
            if is_custom_id(prop) and prop not in SUPPORTED_ITEM_RANGE_PROPERTIES:
                bad_range_props.add(prop)
            for entry in node.get("entries", []) if isinstance(node.get("entries"), list) else []:
                if isinstance(entry, dict):
                    walk_node(entry.get("model"))
            walk_node(node.get("fallback"))
        elif node_type == "minecraft:composite":
            for child in node.get("models", []) if isinstance(node.get("models"), list) else []:
                walk_node(child)
        else:
            # Walk nested item-model nodes on any other wrapper (e.g. `base_model`).
            for key, value in node.items():
                if key == "tints":
                    continue
                if isinstance(value, dict) and "type" in value:
                    walk_node(value)
                elif isinstance(value, list):
                    for item in value:
                        if isinstance(item, dict) and "type" in item:
                            walk_node(item)

        tints = node.get("tints")
        if isinstance(tints, list):
            for tint in tints:
                if isinstance(tint, dict):
                    tt = tint.get("type")
                    if is_custom_id(tt) and tt not in SUPPORTED_ITEM_TINT_SOURCES:
                        bad_tints.add(tt)

    if isinstance(data, dict) and isinstance(data.get("model"), dict):
        walk_node(data["model"])
    elif isinstance(data, dict) and "type" in data:
        walk_node(data)

    reasons = []
    if bad_models:
        reasons.append("unregistered item-model type(s) " + ", ".join(sorted(bad_models)) +
                       " (`register_item_models`)")
    if bad_specials:
        reasons.append("unregistered special model renderer(s) " + ", ".join(sorted(bad_specials)) +
                       " (`register_special_model_renderer`)")
    if bad_tints:
        reasons.append("unregistered item tint source(s) " + ", ".join(sorted(bad_tints)) +
                       " (`register_item_tint_sources`)")
    if bad_cond_props:
        reasons.append("unregistered conditional item-model property(s) " +
                       ", ".join(sorted(bad_cond_props)) + " (`item_model_property`)")
    if bad_select_props:
        reasons.append("unregistered select item-model property(s) " +
                       ", ".join(sorted(bad_select_props)) + " (`register_select_item_model_property`)")
    if bad_range_props:
        reasons.append("unregistered range-dispatch item-model property(s) " +
                       ", ".join(sorted(bad_range_props)) +
                       " (`register_range_select_item_model_property`)")
    return reasons


def item_model_references(data):
    """Yield every `assets/<ns>/models/` id referenced by an `assets/<ns>/items/` file."""
    def walk_node(node):
        if not isinstance(node, dict):
            return
        raw_type = node.get("type")
        node_type = normalize_id(raw_type) if isinstance(raw_type, str) else None
        if node_type in ("minecraft:model", "mekanism:qio_drive_item", "mekanism:component_item"):
            if isinstance(node.get("model"), str):
                yield normalize_id(node["model"])
        elif node_type == "minecraft:special":
            if isinstance(node.get("base"), str):
                yield normalize_id(node["base"])
        elif node_type == "minecraft:condition":
            yield from walk_node(node.get("on_true"))
            yield from walk_node(node.get("on_false"))
        elif node_type == "minecraft:select":
            for case in node.get("cases", []) if isinstance(node.get("cases"), list) else []:
                if isinstance(case, dict):
                    yield from walk_node(case.get("model"))
            yield from walk_node(node.get("fallback"))
        elif node_type == "minecraft:range_dispatch":
            for entry in node.get("entries", []) if isinstance(node.get("entries"), list) else []:
                if isinstance(entry, dict):
                    yield from walk_node(entry.get("model"))
            yield from walk_node(node.get("fallback"))
        elif node_type == "minecraft:composite":
            for child in node.get("models", []) if isinstance(node.get("models"), list) else []:
                yield from walk_node(child)

    if isinstance(data, dict) and isinstance(data.get("model"), dict):
        yield from walk_node(data["model"])


def advancement_issues(data):
    """Validate custom triggers, component predicates (B10), and player loot conditions."""
    bad_triggers = set()
    bad_predicates = set()
    bad_loot_conditions = set()

    def walk_predicates(node):
        if isinstance(node, dict):
            preds = node.get("predicates")
            if isinstance(preds, dict):
                for key in preds:
                    if is_custom_id(key) and key not in PORTED_DATA_COMPONENT_PREDICATES:
                        bad_predicates.add(key)
            for value in node.values():
                walk_predicates(value)
        elif isinstance(node, list):
            for item in node:
                walk_predicates(item)

    def walk_loot_conditions(node):
        if isinstance(node, dict):
            cond = node.get("condition")
            if is_custom_id(cond) and cond not in PORTED_LOOT_TYPES:
                bad_loot_conditions.add(cond)
            for value in node.values():
                walk_loot_conditions(value)
        elif isinstance(node, list):
            for item in node:
                walk_loot_conditions(item)

    criteria = data.get("criteria") if isinstance(data, dict) else None
    if isinstance(criteria, dict):
        for criterion in criteria.values():
            if not isinstance(criterion, dict):
                continue
            trigger = criterion.get("trigger")
            if is_custom_id(trigger) and trigger not in PORTED_ADVANCEMENT_TRIGGERS:
                bad_triggers.add(trigger)
            conditions = criterion.get("conditions")
            if isinstance(conditions, dict):
                walk_predicates(conditions)
                if "player" in conditions:
                    walk_loot_conditions(conditions["player"])

    reasons = []
    if bad_triggers:
        reasons.append("unregistered advancement trigger(s) " + ", ".join(sorted(bad_triggers)))
    if bad_predicates:
        reasons.append("unregistered custom data_component_predicate_type(s) " +
                       ", ".join(sorted(bad_predicates)) + " (B10 / #5952)")
    if bad_loot_conditions:
        reasons.append("unregistered advancement loot condition(s) " +
                       ", ".join(sorted(bad_loot_conditions)))
    return reasons


def validate_robit_skin_entry(data):
    """Validate a `mekanism:robit_skin` datapack entry against the installed schema (P32/B7)."""
    if not isinstance(data, dict):
        return "robit skin entry must be a JSON object"
    codec = data.get("type")
    schema = ROBIT_SKIN_FIELDS.get(codec)
    if schema is None:
        return f"unsupported robit_skin serializer `{codec}` (B7)"
    required, optional = schema
    keys = set(data.keys()) - {"neoforge:conditions"}
    if not (required <= keys <= required | optional | {"type"}):
        extra = sorted(keys - (required | optional | {"type"}))
        missing = sorted(required - keys)
        detail = []
        if missing:
            detail.append("missing " + ", ".join(missing))
        if extra:
            detail.append("unknown root field(s) " + ", ".join(extra))
        return f"unsupported fields for robit_skin serializer `{codec}` ({'; '.join(detail)}; B7)"
    textures = data.get("textures")
    if not isinstance(textures, list) or not textures or not all(isinstance(t, str) for t in textures):
        return f"invalid `textures` list for robit_skin serializer `{codec}`"
    return None


def validate_upgrade_entry(data):
    """Validate a `mekanism:upgrade` datapack entry against the installed schema (P32/B7)."""
    if not isinstance(data, dict):
        return "upgrade entry must be a JSON object"
    keys = set(data.keys()) - {"neoforge:conditions"}
    allowed = UPGRADE_REQUIRED_FIELDS | UPGRADE_OPTIONAL_FIELDS
    if not (UPGRADE_REQUIRED_FIELDS <= keys <= allowed):
        extra = sorted(keys - allowed)
        missing = sorted(UPGRADE_REQUIRED_FIELDS - keys)
        detail = []
        if missing:
            detail.append("missing " + ", ".join(missing))
        if extra:
            detail.append("unknown root field(s) " + ", ".join(extra))
        return f"unsupported fields for upgrade datapack entry ({'; '.join(detail)}; B7)"
    if "max" in data:
        max_val = data["max"]
        if isinstance(max_val, bool) or not isinstance(max_val, int) or not (1 <= max_val <= 2_147_483_647):
            return f"invalid upgrade `max` value `{max_val}` (expected integer in 1..=2147483647)"
    return None


def validate_holder_set_spec(value):
    """Match `mekanism_api::datamaps::holderset::HolderSetSpec::from_tag` (P32/B7)."""
    if isinstance(value, str):
        raw = value[1:] if value.startswith("#") else value
        if ":" not in raw:
            return f"invalid holder-set identifier `{value}`"
        return None
    if isinstance(value, list):
        for item in value:
            if not isinstance(item, str) or item.startswith("#") or ":" not in item:
                return f"unsupported holder-set list member `{item}` (B7: tags not allowed inside lists)"
        return None
    if isinstance(value, dict):
        htype = value.get("type")
        if htype == "neoforge:or":
            parts = value.get("values")
            if not isinstance(parts, list):
                return "invalid `neoforge:or` holder-set: missing `values` list"
            for part in parts:
                err = validate_holder_set_spec(part)
                if err:
                    return err
            return None
        if htype == "neoforge:difference":
            for key in ("base", "subtracted"):
                if key not in value:
                    return f"invalid `neoforge:difference` holder-set: missing `{key}`"
                err = validate_holder_set_spec(value[key])
                if err:
                    return err
            return None
        return f"unsupported holder-set compound type `{htype}` (B7)"
    return f"invalid holder-set value `{type(value).__name__}`"


def validate_supported_modules_data_map(data):
    """Validate `mekanism:supported_modules` entries and B7 partial-removal limits."""
    if not isinstance(data, dict):
        return "supported_modules data map must be a JSON object"
    values = data.get("values")
    if values is not None:
        if not isinstance(values, dict):
            return "supported_modules `values` must be a JSON object"
        for key, raw in values.items():
            entry = raw
            if isinstance(raw, dict) and "value" in raw and set(raw.keys()) <= {"value", "replace", "neoforge:conditions"}:
                if "neoforge:conditions" in raw:
                    bad = unsupported_conditions(raw["neoforge:conditions"])
                    if bad:
                        return "unsupported load condition: " + ", ".join(sorted(bad))
                entry = raw["value"]
            err = validate_holder_set_spec(entry)
            if err:
                return f"supported_modules entry `{key}`: {err}"
    remove = data.get("remove")
    if isinstance(remove, dict):
        for key, remover in remove.items():
            if isinstance(remover, dict) or (isinstance(remover, str) and remover.startswith("#")):
                return (f"supported_modules partial removal on `{key}`: compound/tag holder-set "
                        "removal is refused under B7 (`DataMapContext` cannot iterate module tags)")
            err = validate_holder_set_spec(remover)
            if err:
                return f"supported_modules remover `{key}`: {err}"
    elif remove is not None and not isinstance(remove, list):
        return "supported_modules `remove` must be a list or object"
    return None


def validate_worldgen_entry(rest, data):
    """Validate custom worldgen feature/placement/provider types against installed Rust codecs."""
    if not isinstance(data, dict):
        return "worldgen file must be a JSON object"
    if rest.startswith("feature/"):
        root_type = data.get("type")
        if is_custom_id(root_type) and root_type not in REGISTERED_WORLDGEN_FEATURES:
            if root_type == "mekanism:disk":
                return ("custom worldgen feature type `mekanism:disk` (B1: ResizableDiskFeature "
                        "requires BlockStateProvider and BlockPredicate)")
            return f"custom worldgen feature type `{root_type}` (`register_feature_type`)"
        config = data.get("config", {})
        bad = custom_types(config, ("type", "predicate_type")) - REGISTERED_WORLDGEN_PROVIDERS
        if bad:
            return "custom worldgen config type(s) " + ", ".join(sorted(bad)) + " (`register_feature_type`)"
        return None
    if rest.startswith("placed_feature/"):
        allowed = REGISTERED_WORLDGEN_PLACEMENTS | REGISTERED_WORLDGEN_PROVIDERS
        bad = custom_types(data, ("type", "predicate_type")) - allowed
        if bad:
            return ("custom worldgen placement type(s) " + ", ".join(sorted(bad)) +
                    " (`register_placement_modifier_type` / provider)")
        return None
    bad = custom_types(data, ("type", "predicate_type"))
    if bad:
        return "custom worldgen type(s) " + ", ".join(sorted(bad))
    return None


def check_data_conditions(data):
    """Return an error reason if `neoforge:conditions` contains any unsupported condition."""
    if isinstance(data, dict) and "neoforge:conditions" in data:
        bad = unsupported_conditions(data["neoforge:conditions"])
        if bad:
            return "unsupported load condition: " + ", ".join(sorted(bad))
    return None


def unsupported_conditions(nodes):
    if not isinstance(nodes, list):
        return {"invalid condition list"}
    bad = set()
    for node in nodes:
        kind = node.get("type") if isinstance(node, dict) else None
        if not isinstance(kind, str) or kind not in RECIPE_CONDITIONS:
            bad.add(str(kind))
        elif kind in ("neoforge:and", "neoforge:or"):
            bad.update(unsupported_conditions(node.get("values")))
        elif kind == "neoforge:not":
            bad.update(unsupported_conditions([node.get("value")]))
        # condition_exists itself handles an unknown/missing child as false.
        # Keep its original JSON for the owning load's evaluator.
    return bad


def ingredient_refs(value):
    """Yield ids and #tags in an ingredient, excluding the shape's codec id."""
    if isinstance(value, str):
        yield value
    elif isinstance(value, list):
        for child in value:
            yield from ingredient_refs(child)
    elif isinstance(value, dict):
        for key, child in value.items():
            if key == "tag" and isinstance(child, str):
                yield "#" + child.lstrip("#")
            elif key not in ("type", "neoforge:ingredient_type", "display"):
                yield from ingredient_refs(child)


def machine_inputs(recipe):
    name = recipe["type"].split(":")[1]
    for field in ("input", "main_input", "extra_input", "item_input", "fluid_input",
                  "chemical_input", "left_input", "right_input"):
        if field not in recipe:
            continue
        registry = "item"
        if field == "fluid_input" or (field == "input" and name in ("evaporating", "separating")):
            registry = "fluid"
        elif field in ("chemical_input", "left_input", "right_input") or (
            field == "input" and name in ("activating", "centrifuging", "crystallizing")
        ):
            registry = "chemical"
        yield registry, recipe[field]


# Holder operands of the 26.3 provider types the engine evaluates
# (sunrise-level/src/providers/evaluation.rs, Op::parse).
_NUMBER_FIELDS = {
    "abs": ("input",), "negate": ("input",), "constant": ("value",),
    "sub": ("left", "right"), "div": ("left", "right"), "mod": ("left", "right"),
    "pow": ("base", "exponent"), "uniform": ("min", "max"),
}
_INT_FIELDS = {"floor_mod": ("left", "right"), "floor_div": ("left", "right")}
_FLOAT_UNARY = {"ceil", "floor", "round", "truncate", "sin", "cos", "sqrt"}


def provider_dependencies(node, registry="context_int_provider", *, root=True):
    """Yield typed holder references, preserving the int/float boundary inside expressions."""
    if type(node) in (int, float):
        return
    if isinstance(node, str) and not root:
        yield registry, node if ":" in node else "minecraft:" + node
        return
    if not isinstance(node, dict) or not isinstance(node.get("type"), str):
        raise ValueError(f"invalid {registry}: expected a number or typed object")
    name = node["type"].removeprefix("minecraft:")
    child_registry = registry
    if name in _NUMBER_FIELDS:
        children = [node[key] for key in _NUMBER_FIELDS[name]]
    elif registry == "context_int_provider" and name in _INT_FIELDS:
        children = [node[key] for key in _INT_FIELDS[name]]
    elif registry == "context_float_provider" and name in _FLOAT_UNARY:
        children = [node["input"]]
    elif name in ("add", "avg", "mul", "max", "min") or (
            registry == "context_float_provider" and name == "length"):
        inputs = node["inputs"]
        children = inputs if isinstance(inputs, list) else [inputs]
    elif name == "conditional":
        yield from provider_condition(node["condition"])
        children = [node["on_true"], node["on_false"]]
    elif name == "number_dispatcher":
        children = [node["default"]]
        for case in node["cases"]:
            yield from provider_condition(case["condition"])
            children.append(case["value"])
    elif name == "weighted_list":
        children = [entry["data"] for entry in node["distribution"]]
    elif registry == "context_int_provider" and name == "binomial":
        yield from provider_dependencies(node["p"], "context_float_provider", root=False)
        children = [node["n"]]
    elif (registry, name) in (("context_int_provider", "from_float"),
                              ("context_float_provider", "from_int")):
        child_registry = "context_float_provider" if name == "from_float" else "context_int_provider"
        children = [node["input"]]
    else:
        raise ValueError(f"unsupported {registry} type `{node['type']}`")
    for child in children:
        yield from provider_dependencies(child, child_registry, root=False)


def provider_condition(node):
    # A conditional's named loot predicate lives in a different registry from its branches.
    if isinstance(node, str):
        yield "predicate", node if ":" in node else "minecraft:" + node
        return
    if isinstance(node, list):
        for term in node:
            yield from provider_condition(term)
        return
    kind = node.get("type", node.get("condition")) if isinstance(node, dict) else None
    if kind == "minecraft:match_block":
        return  # Its block and state selectors contain no number providers.
    if kind in ("minecraft:all_of", "minecraft:any_of"):
        yield from provider_condition(node["terms"])
    elif kind == "minecraft:inverted":
        yield from provider_condition(node["term"])
    elif kind == "minecraft:random_chance":
        yield from provider_dependencies(node["chance"], "context_float_provider", root=False)
    else:
        raise ValueError(f"unsupported inline provider condition `{kind}`")


def withheld_int_providers(groups):
    """Resolve selected definitions together. Neither a cycle nor a rejected file supplies a holder."""
    # The three vanilla holders named by the generated Mekanism fuels. Keep these
    # verified 26.3 built-ins available when packaging without a prepared game.
    available = {
        ("context_int_provider", "minecraft:cooking/normal_burn_time_reduction_factor"),
        ("context_int_provider", "minecraft:cooking/fast_burn_time_reduction_factor"),
        ("predicate", "minecraft:block/fast_cooking"),
    }
    for registry in ("context_int_provider", "context_float_provider", "predicate"):
        base = PREPARED / "data/minecraft" / registry
        available.update((registry, "minecraft:" + p.relative_to(base).with_suffix("").as_posix())
                         for p in base.rglob("*.json"))
    pending, errors = {}, {}
    for (_, rel), entries in groups.items():
        if entries[0][2] != "data" or not rel.endswith(".json"):
            continue
        _, ns, registry, rest = rel_kind(rel)
        key = (registry, ns + ":" + rest[:-5])
        if registry in ("predicate", "context_float_provider"):
            available.add(key)
        elif registry == "context_int_provider":
            try:
                pending[key] = set(provider_dependencies(json.loads(entries[0][5])))
            except (ValueError, TypeError, KeyError) as error:
                errors[rel] = f"invalid context_int_provider {key[1]}: {error}"
    while ready := {key for key, refs in pending.items() if refs <= available}:
        available.update(ready)
        for key in ready:
            del pending[key]
    for (_, key), refs in pending.items():
        ns, path = key.split(":", 1)
        missing = ", ".join(f"{registry} `{name}`" for registry, name in sorted(refs - available))
        errors[f"data/{ns}/context_int_provider/{path}.json"] = f"unresolved provider dependencies: {missing}"
    return errors


# Machine types whose `output` is a chemical or fluid stack rather than an item stack.
CHEMICAL_OR_FLUID_OUTPUT = CHEMICAL_OUTPUT | {"evaporating", "separating"}


def item_outputs(recipe):
    """The item stacks a machine recipe's `output` holds (nested chance operations included)."""
    name = recipe["type"].split(":")[1]
    if name in CHEMICAL_OR_FLUID_OUTPUT:
        return
    output = recipe.get("output")
    if name == "reaction":
        output = output.get("item") if isinstance(output, dict) else None

    def walk(node):
        if isinstance(node, dict):
            if isinstance(node.get("id"), str):
                yield node
            for child in node.values():
                yield from walk(child)
        elif isinstance(node, list):
            for child in node:
                yield from walk(child)
    yield from walk(output)


def chemical_outputs(recipe):
    name = recipe["type"].split(":")[1]
    output = recipe.get("output", {})
    if name in CHEMICAL_OUTPUT:
        yield output
    elif name == "separating":
        yield output.get("left", {})
        yield output.get("right", {})
    elif name == "reaction" and "chemical" in output:
        yield output["chemical"]
    elif name == "rotary" and "chemical_output" in recipe:
        yield recipe["chemical_output"]


def expand_trimmed_armor(groups, changed):
    """Compile Tools' generated armor against the packaged trim registries."""
    mod = "mekanism_tools"
    atlas = "assets/minecraft/atlases/items.json"
    if (mod, atlas) in groups:
        return  # Never overwrite another atlas contribution.

    def staged(owner, path, bucket="assets"):
        entries = groups.get((owner, path), [])
        if len(entries) != 1 or entries[0][2] != bucket:
            raise ValueError(f"missing or ambiguous {path}")
        return entries[0][5]

    def generated(path, kind, data):
        return [(mod, mod, "assets", kind, path, json.dumps(data, indent=2).encode(),
                 "generated from neoforge:trimmed_armor", [])]

    def registry():
        root = PREPARED / "data/minecraft/trim_material"
        materials = {"minecraft:" + path.stem: json.loads(path.read_bytes())["palette_id"]
                     for path in sorted(root.glob("*.json"))}
        if not materials:
            raise ValueError("missing prepared trim materials")
        for owner, path in sorted(groups):
            if owner == "mekanism" and path.startswith("data/mekanism/trim_material/"):
                material = "mekanism:" + path.split("trim_material/")[1].removesuffix(".json")
                materials[material] = json.loads(staged(owner, path, "data"))["palette_id"]
        return materials

    def texture(name):
        ns, path = name.split(":")
        rel = f"assets/{ns}/textures/{path}.png"
        if ns == "minecraft":
            if not (PREPARED / rel).is_file():
                raise ValueError(f"missing prepared {rel}")
        else:
            staged(OWNER[ns], rel)

    def variants(node, name, materials):
        base = node["base_model"]
        trim = node["base_trim_texture"]
        swap = node.get("palette_replacement", {})
        if (node.keys() - {"type", "base_model", "base_trim_texture", "palette_replacement"}
                or base != {"type": "minecraft:model", "model": f"mekanismtools:item/{name}"}
                or trim != f"minecraft:trims/items/{name.split('_')[-1]}_trim"
                or ("palette_replacement" in node and
                    (set(swap) != {"target", "replacement"} or swap["target"] not in materials.values()))):
            raise ValueError("unsupported armor definition")
        model = json.loads(staged(mod, f"assets/mekanismtools/models/item/{name}.json"))
        layer = model["textures"]["layer0"]
        if model != {"parent": "minecraft:item/generated", "textures": {"layer0": layer}}:
            raise ValueError("unsupported armor base")
        texture(layer)
        texture(trim)
        texture("minecraft:palettes/trim_base")
        vanilla = {
            palette: suffix
            for source in json.loads((PREPARED / atlas).read_bytes())["sources"]
            if source["type"] == "minecraft:paletted_permutations"
            and source["palette_key"] == "minecraft:trim_base" and trim in source["textures"]
            and source.get("separator", "_") == "_"
            for suffix, palette in source["permutations"].items()
        }
        cases, models, permutations = [], {}, {}
        for material, palette in materials.items():
            if swap and palette == swap["target"]:
                palette = swap["replacement"]
            ns, path = palette.split(":")
            texture(f"{ns}:palettes/{path}")
            # Vanilla's items atlas already supplies its standard trim sprites.
            if ns == "minecraft":
                suffix = vanilla[palette]
            else:
                suffix = "mekanismtools_" + ns + "/" + path
                permutations[suffix] = palette
            variant = f"item/trimmed/{name}/" + material.replace(":", "/")
            rel = f"assets/mekanismtools/models/{variant}.json"
            if (mod, rel) in groups:
                raise ValueError(f"model conflict at {rel}")
            models[mod, rel] = generated(rel, "assets/models", {
                "parent": base["model"], "textures": {"layer1": f"{trim}_{suffix}"}})
            cases.append({"when": material, "model": {
                "type": "minecraft:model", "model": "mekanismtools:" + variant}})
        return {"type": "minecraft:select", "property": "minecraft:trim_material",
                "cases": cases, "fallback": base}, models, trim, permutations

    materials = None
    sources = {}
    for (owner, rel), entries in list(groups.items()):
        if owner != mod or len(entries) != 1 or entries[0][2:4] != ("needs_code", "assets/items"):
            continue
        source, _, _, kind, _, payload, reason, warnings = entries[0]
        if "neoforge:trimmed_armor" not in reason:
            continue
        try:
            data = json.loads(payload)
            node = data["model"]
            if node.get("type") != "neoforge:trimmed_armor":
                continue
            if materials is None:
                materials = registry()
            data["model"], models, trim, permutations = variants(node, Path(rel).stem, materials)
        except (ValueError, KeyError, TypeError, AttributeError, OSError) as error:
            entries[0] = (*entries[0][:6], f"{reason}: {error}", warnings)
            continue
        groups.update(models)
        if permutations:
            sources.setdefault(trim, {}).update(permutations)
        entries[0] = (source, mod, "assets", kind, rel, json.dumps(data, indent=2).encode(), "", warnings)
        changed.append((rel, "expanded neoforge:trimmed_armor into trim material cases"))
    if sources:
        groups[mod, atlas] = generated(atlas, "assets/atlases", {"sources": [
            {"type": "minecraft:paletted_permutations", "textures": [trim],
             "palette_key": "minecraft:trim_base", "permutations": palettes}
            for trim, palettes in sorted(sources.items())]})


class Carry:
    def __init__(self, dry_run: bool):
        self.dry_run = dry_run
        self.declared_items = declared_items()
        self.files = []          # report rows
        self.counts = Counter()
        self.changed = []        # (path, change)
        self.skipped_roots = []
        self.tags = {registry: set() for registry in ("item", "fluid", "chemical", "upgrade")}
        self.vanilla_tags_known = set()
        self.chemicals = set()
        self.upgrades = set()
        self.pending = []                # (source_mod, mod, bucket, kind, rel, payload, reason, warnings)

    # ---- output ---------------------------------------------------------
    def reset(self):
        if self.dry_run:
            return
        for mod in MODULES:
            for sub in ("assets", "data", "needs_code", "outside"):
                d = OUT / mod / sub
                if d.exists():
                    shutil.rmtree(d)

    def emit(self, mod: str, bucket: str, rel: str, payload: bytes):
        dest = OUT / mod / (rel if bucket in ("assets", "data") else f"{bucket}/{rel}")
        if self.dry_run:
            return
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(payload)

    # ---- classification -------------------------------------------------
    def classify(self, rel: str, source_mod: str, full: Path):
        """(mod, bucket, kind, reason, warnings). bucket None means skipped."""
        parts = rel_kind(rel)
        if parts is None:
            return source_mod, None, "not-a-resource", \
                "not under a namespaced `assets/<ns>/` or `data/<ns>/` folder", []
        top, ns, kind, rest = parts
        warnings = []
        path_problem = check_path(rel)
        if path_problem:
            return source_mod, "outside", f"{top}/{kind}", path_problem, warnings
        if ns in TEST_NAMESPACES:
            return source_mod, None, f"{top}/{kind}", "Mekanism's own game-test namespace", []
        if not valid_path_part(ns):
            return source_mod, None, f"{top}/{kind}", f"invalid resource namespace `{ns}`", []

        # Data maps are read by the map's namespace (`sunrise-mod-package::content::check_namespace`
        # explicitly permits any mod to contribute `data/<map_ns>/data_maps/<reg>/<map>.json`).
        # Keep each addon's data-map layer in its own package so core loads alone without missing
        # addon keys and Sunrise merges layers through `DataMap::merge` (P18/P22/P32).
        mod = source_mod if (top == "data" and kind == "data_maps") else OWNER.get(ns, source_mod)
        own = ns in MODULES[mod]
        # The content-mod fence (sunrise-mod-package `check_namespace`).
        if top == "assets":
            allowed = own or (ns == "minecraft" and kind == "atlases")
        else:
            allowed = own or (ns in ("minecraft", "c", "neoforge") and kind == "tags")
            allowed = allowed or (kind == "data_maps" and rest.endswith(".json")
                                  and "/" in rest)
            allowed = allowed or rel == "data/neoforge/recipe_priorities.json"
        if not allowed:
            return mod, "outside", f"{top}/{kind}", \
                f"`{ns}` is not a namespace this mod may own (own, vanilla/c tags, vanilla atlases)", []

        if top == "assets":
            return self.classify_asset(mod, ns, kind, rest, rel, warnings, full)
        return self.classify_data(mod, ns, kind, rest, rel, warnings, full)

    def classify_asset(self, mod, ns, kind, rest, rel, warnings, full):
        if kind in DEAD_ASSET_DIRS:
            return mod, None, f"assets/{kind}", DEAD_ASSET_DIRS[kind], warnings
        if kind == "atlases":
            return mod, "assets", "assets/atlases", "", warnings
        if kind == "blockstates":
            data, _ = read_json(full)
            bad_def, bad_variants = blockstate_custom_types(data)
            if bad_def:
                return mod, "needs_code", "assets/blockstates", \
                    f"custom block-state definition type `{bad_def}`: " \
                    "no `register_block_state_models` handler installed", warnings
            if bad_variants:
                return mod, "needs_code", "assets/blockstates", \
                    "custom block-state model type(s) " + ", ".join(sorted(bad_variants)) + \
                    ": no dynamic block-state model handler installed (B11/P54)", warnings
            return mod, "assets", "assets/blockstates", "", warnings
        if kind == "models":
            if rel.endswith((".obj", ".obj.mek", ".mtl")):
                return mod, "assets", "assets/models (obj/mtl)", "", warnings
            if rel.endswith((".bbmodel", ".blend")):
                return mod, None, "assets/models", \
                    "3D editor authoring file (.bbmodel/.blend), not read by the game", warnings
            if not rel.endswith(".json"):
                return mod, "outside", "assets/models", \
                    f"unsupported model file extension for `{rel}`", warnings
            data, _ = read_json(full)
            bad_loaders = model_custom_loaders(data)
            if bad_loaders:
                return mod, "needs_code", "assets/models", \
                    "unregistered model loader(s) " + ", ".join(sorted(bad_loaders)) + \
                    " (`register_model_loaders`)", warnings
            return mod, "assets", "assets/models", "", warnings
        if kind == "items":
            data, _ = read_json(full)
            issues = item_model_issues(data)
            if issues:
                return mod, "needs_code", "assets/items", "; ".join(issues), warnings
            return mod, "assets", "assets/items", "", warnings
        if kind in ("textures", "lang", "sounds", "sounds.json", "particles", "equipment", "render"):
            return mod, "assets", f"assets/{kind}", "", warnings
        if kind == "shaders":
            if rel.endswith(".json"):
                return mod, "assets", "assets/shaders", "", warnings
            return mod, "outside", "assets/shaders", \
                "GLSL core shader: Sunrise draws its own pipelines in WGSL " \
                "(sunrise-shader-api); no counterpart", warnings
        if "." in kind:
            return mod, None, f"assets/{kind}", \
                "a file at the namespace root: not a resource path the game reads", warnings
        return mod, "outside", f"assets/{kind}", f"asset folder `{kind}` has no Sunrise reader", warnings

    def classify_data(self, mod, ns, kind, rest, rel, warnings, full):
        if kind in DEAD_DATA_DIRS:
            return mod, None, f"data/{kind}", DEAD_DATA_DIRS[kind], warnings
        if kind == "tags":
            return self.classify_tag(mod, ns, rest, rel, warnings, full)
        if rel == "data/neoforge/recipe_priorities.json":
            return mod, "data", "data/recipe_priorities.json", "", warnings
        if kind == "recipe":
            data, _ = read_json(full)
            rtype = data.get("type", "") if isinstance(data, dict) else ""
            if rtype not in MACHINE_RECIPES and not rtype.startswith("minecraft:") \
                    and rtype not in CRAFTING_KINDS:
                return mod, "needs_code", "data/recipe", \
                    f"recipe serializer `{rtype}`: no admitted reader for this type", warnings
            if CRAFTING_KINDS.get(rtype):
                return mod, "needs_code", "data/recipe", CRAFTING_KINDS[rtype], warnings
            cond_err = check_data_conditions(data)
            if cond_err:
                return mod, "needs_code", "data/recipe", cond_err, warnings
            return mod, "data", "data/recipe", "", warnings
        if kind == "mekanism" and rest.startswith("chemical/") and rest.endswith(".json"):
            data, _ = read_json(full)
            cond_err = check_data_conditions(data)
            if cond_err:
                return mod, "needs_code", "data/mekanism/chemical", cond_err, warnings
            codec = data.get("type") if isinstance(data, dict) else None
            schema = CHEMICAL_FIELDS.get(codec)
            if schema is None:
                reason = f"unsupported chemical serializer `{codec}` (B7)"
            else:
                required, optional = schema
                keys = set(data.keys()) - {"neoforge:conditions"}
                if required <= keys <= required | optional | {"type"}:
                    return mod, "data", "data/mekanism/chemical", "", warnings
                reason = f"unsupported fields for chemical serializer `{codec}` (B7)"
            return mod, "needs_code", "data/mekanism/chemical", reason, warnings
        if kind == "mekanism" and rest.startswith("robit_skin/") and rest.endswith(".json"):
            data, _ = read_json(full)
            cond_err = check_data_conditions(data)
            if cond_err:
                return mod, "needs_code", "data/mekanism/robit_skin", cond_err, warnings
            err = validate_robit_skin_entry(data)
            if err:
                return mod, "needs_code", "data/mekanism/robit_skin", err, warnings
            return mod, "data", "data/mekanism/robit_skin", "", warnings
        if kind == "mekanism" and rest.startswith("upgrade/") and rest.endswith(".json"):
            data, _ = read_json(full)
            cond_err = check_data_conditions(data)
            if cond_err:
                return mod, "needs_code", "data/mekanism/upgrade", cond_err, warnings
            err = validate_upgrade_entry(data)
            if err:
                return mod, "needs_code", "data/mekanism/upgrade", err, warnings
            return mod, "data", "data/mekanism/upgrade", "", warnings
        if kind == "loot_table":
            data, _ = read_json(full)
            cond_err = check_data_conditions(data)
            if cond_err:
                return mod, "needs_code", "data/loot_table", cond_err, warnings
            # 26.3 writes a modifier or condition's id under `type`; the pool, entry and number
            # provider types there are all vanilla's.
            bad = custom_types(data, ("function", "condition", "type")) - PORTED_LOOT_TYPES
            if bad:
                raise ValueError(f"unsupported loot type in {rel}: " + ", ".join(sorted(bad)) +
                                 " (register it with `register_loot_function_type` / "
                                 "`register_loot_condition_type`; withholding the table would "
                                 "make its block drop nothing)")
            return mod, "data", "data/loot_table", "", warnings
        if kind == "advancement":
            data, _ = read_json(full)
            cond_err = check_data_conditions(data)
            if cond_err:
                return mod, "needs_code", "data/advancement", cond_err, warnings
            issues = advancement_issues(data)
            if issues:
                return mod, "needs_code", "data/advancement", "; ".join(issues), warnings
            return mod, "data", "data/advancement", "", warnings
        if kind == "worldgen":
            data, _ = read_json(full)
            cond_err = check_data_conditions(data)
            if cond_err:
                return mod, "needs_code", "data/worldgen", cond_err, warnings
            err = validate_worldgen_entry(rest, data)
            if err:
                return mod, "needs_code", "data/worldgen", err, warnings
            return mod, "data", "data/worldgen", "", warnings
        if kind == "data_maps":
            data, _ = read_json(full)
            cond_err = check_data_conditions(data)
            if cond_err:
                return mod, "needs_code", "data/data_maps", cond_err, warnings
            folder, _, name = rest.rpartition("/")
            map_key = (folder, name.removesuffix(".json"))
            if ns == "neoforge":
                if map_key in BUILTIN_NEOFORGE_DATA_MAPS:
                    return mod, "data", "data/data_maps", "", warnings
                return mod, "needs_code", "data/data_maps", \
                    f"built-in NeoForge data map `data/neoforge/data_maps/{rest}`: " \
                    "not in Sunrise's `BUILTIN_DATA_MAPS`", warnings
            if map_key in REGISTERED_DATA_MAPS:
                if map_key == ("item", "supported_modules"):
                    err = validate_supported_modules_data_map(data)
                    if err:
                        return mod, "needs_code", "data/data_maps", err, warnings
                return mod, "data", "data/data_maps", "", warnings
            return mod, "needs_code", "data/data_maps", \
                f"the mod's own data map `data/{ns}/data_maps/{rest}`: no `DataMap` the branch " \
                "registers reads it (`mekanism_api::datamaps::register_mekanism_data_maps`)", warnings
        if kind == "neoforge":
            sub = rest.split("/", 1)[0]
            if ns == "mekanism" and rest == "biome_modifier/osmium.json":
                return mod, None, "data/neoforge/biome_modifier", \
                    "declared by the native osmium biome modifier", warnings
            if sub == "biome_modifier":
                data, _ = read_json(full)
                cond_err = check_data_conditions(data)
                if cond_err:
                    return mod, "needs_code", "data/neoforge/biome_modifier", cond_err, warnings
                kind_id = data.get("type", "") if isinstance(data, dict) else ""
                if kind_id in BUILTIN_BIOME_MODIFIERS:
                    return mod, "data", "data/neoforge/biome_modifier", "", warnings
                return mod, "needs_code", "data/neoforge/biome_modifier", \
                    f"custom biome-modifier type `{kind_id}`: Sunrise reads only " \
                    + ", ".join(sorted(BUILTIN_BIOME_MODIFIERS)), warnings
            if sub == "structure_modifier":
                data, _ = read_json(full)
                cond_err = check_data_conditions(data)
                if cond_err:
                    return mod, "needs_code", "data/neoforge/structure_modifier", cond_err, warnings
                kind_id = data.get("type", "") if isinstance(data, dict) else ""
                if kind_id in BUILTIN_STRUCTURE_MODIFIERS:
                    return mod, "data", "data/neoforge/structure_modifier", "", warnings
                return mod, "needs_code", "data/neoforge/structure_modifier", \
                    f"custom structure-modifier type `{kind_id}`: Sunrise reads only " \
                    + ", ".join(sorted(BUILTIN_STRUCTURE_MODIFIERS)), warnings
            return mod, "needs_code", f"data/neoforge/{sub}", \
                f"NeoForge-only `{sub}`: no Sunrise counterpart", warnings
        if kind in VANILLA_DATA_DIRS:
            if rel.endswith(".json"):
                data, _ = read_json(full)
                cond_err = check_data_conditions(data)
                if cond_err:
                    return mod, "needs_code", f"data/{kind}", cond_err, warnings
            return mod, "data", f"data/{kind}", "", warnings
        # Anything else is a mod datapack registry (or a dead folder).
        registry = f"{ns}:{kind}" + (f"/{rest.split('/', 1)[0]}" if rest else "")
        return mod, "needs_code", f"data/{kind}", \
            f"mod datapack registry `{registry}`: needs `declare_datapack_registry` " \
            "with a `Dispatch`/`Record` schema and the mod's reader", warnings

    def classify_tag(self, mod, ns, rest, rel, warnings, full):
        parts = rest.split("/")
        registry = parts[0]
        if rest.startswith("mekanism/chemical/") and rest.endswith(".json"):
            definition, _ = read_json(full)
            if not isinstance(definition, dict) or not isinstance(definition.get("values"), list):
                return mod, "needs_code", "data/tags/mekanism/chemical", "invalid tag values", warnings
            return mod, "data", "data/tags/mekanism/chemical", "", warnings
        if rest.startswith("mekanism/upgrade/") and rest.endswith(".json"):
            definition, _ = read_json(full)
            if not isinstance(definition, dict) or not isinstance(definition.get("values"), list):
                return mod, "needs_code", "data/tags/mekanism/upgrade", "invalid tag values", warnings
            return mod, "data", "data/tags/mekanism/upgrade", "", warnings
        if registry in OWNER or registry in ("neoforge", "forge", "fabric", "create",
                                             "framedblocks", "projecte", "per-viam-invenire"):
            return mod, "needs_code", "data/tags", \
                f"tag for the mod registry `{registry}:{parts[1] if len(parts) > 1 else ''}`: " \
                "no such registry exists until the mod declares it", warnings
        if registry not in VANILLA_TAG_REGISTRIES:
            return mod, "needs_code", "data/tags", \
                f"tag for registry `{registry}`: not a registry Sunrise reads", warnings
        if registry == "worldgen" and len(parts) > 1:
            return mod, "data", "data/tags/worldgen/" + parts[1], "", warnings
        return mod, "data", f"data/tags/{registry}", "", warnings

    # ---- walk -----------------------------------------------------------
    def _resolve_custom_tags(self, pending, tag_registry, known_entries):
        """Resolve nested tags in `pending` against `known_entries` until fixed point."""
        while pending:
            resolved = set()
            for name, definition in pending.items():
                values = definition["values"]
                required = [entry.get("id") if isinstance(entry, dict) else entry
                            for entry in values
                            if not isinstance(entry, dict) or entry.get("required", True)]
                if all(isinstance(ref, str) and
                       (ref[1:] in self.tags[tag_registry] if ref.startswith("#")
                        else ref in known_entries)
                       for ref in required):
                    resolved.add(name)
            if not resolved:
                break
            self.tags[tag_registry].update(resolved)
            for name in resolved:
                del pending[name]
        return pending

    def index_dependencies(self, groups):
        """Index only definitions actually selected for the package."""
        builtin = convention_tag_ids()
        if builtin is None:
            self.tags["item"].update("c:" + path for path in CONVENTION_TAGS)
        else:
            for registry, ids in builtin.items():
                self.tags[registry].update(ids)
        for registry in ("fluid", "item"):
            base = PREPARED / "data/minecraft/tags" / registry
            if not base.is_dir() and registry == "fluid":
                # Built-in 26.3 fluid tags used by generated machine recipes.
                self.tags["fluid"].add("minecraft:water")
            if base.is_dir():
                self.vanilla_tags_known.add(registry)
                self.tags[registry].update("minecraft:" + p.relative_to(base).with_suffix("").as_posix()
                                           for p in base.rglob("*.json"))
        chemical_tags = {}
        upgrade_tags = {}
        for (_, rel), entries in groups.items():
            if entries[0][2] != "data":
                continue
            _, ns, kind, rest = rel_kind(rel)
            if not rest.endswith(".json"):
                continue
            path = rest[:-5]
            if kind == "mekanism" and path.startswith("chemical/"):
                self.chemicals.add(ns + ":" + path.removeprefix("chemical/"))
            elif kind == "mekanism" and path.startswith("upgrade/"):
                self.upgrades.add(ns + ":" + path.removeprefix("upgrade/"))
            if kind == "tags":
                if path.startswith("mekanism/chemical/"):
                    name = ns + ":" + path.removeprefix("mekanism/chemical/")
                    payload = entries[0][5]
                    if len(entries) > 1:
                        merged, _ = self.merge(rel, "data", entries)
                        if merged is not None:
                            payload = merged
                    chemical_tags[name] = json.loads(payload)
                elif path.startswith("mekanism/upgrade/"):
                    name = ns + ":" + path.removeprefix("mekanism/upgrade/")
                    payload = entries[0][5]
                    if len(entries) > 1:
                        merged, _ = self.merge(rel, "data", entries)
                        if merged is not None:
                            payload = merged
                    upgrade_tags[name] = json.loads(payload)
                else:
                    registry, _, name = path.partition("/")
                    if registry in ("item", "fluid"):
                        self.tags[registry].add(ns + ":" + name)

        unresolved_chemicals = self._resolve_custom_tags(chemical_tags, "chemical", self.chemicals)
        unresolved_upgrades = self._resolve_custom_tags(upgrade_tags, "upgrade", self.upgrades)
        return unresolved_chemicals, unresolved_upgrades

    def resolve_worldgen_dependencies(self, groups):
        """Withhold placed features and biome modifiers whose target feature is withheld or absent."""
        admitted_features = set()
        for (_, rel), entries in groups.items():
            if entries[0][2] != "data" or not rel.endswith(".json"):
                continue
            _, ns, kind, rest = rel_kind(rel)
            if kind == "worldgen" and rest.startswith("feature/"):
                admitted_features.add(ns + ":" + rest.removeprefix("feature/")[:-5])

        errors = {}
        admitted_placed = set()
        for key, entries in groups.items():
            _, rel = key
            if entries[0][2] != "data" or not rel.endswith(".json"):
                continue
            _, ns, kind, rest = rel_kind(rel)
            if kind == "worldgen" and rest.startswith("placed_feature/"):
                data = json.loads(entries[0][5])
                feat = data.get("feature") if isinstance(data, dict) else None
                if isinstance(feat, str):
                    feat = normalize_id(feat)
                    if feat.split(":", 1)[0] in OWNER and feat not in admitted_features:
                        suffix = " (B1: salt disk feature withheld)" if feat == "mekanism:salt" else ""
                        errors[key] = f"unresolved configured feature `{feat}`{suffix}"
                        continue
                admitted_placed.add(ns + ":" + rest.removeprefix("placed_feature/")[:-5])

        for key, entries in groups.items():
            _, rel = key
            if entries[0][2] != "data" or not rel.endswith(".json"):
                continue
            _, ns, kind, rest = rel_kind(rel)
            if kind == "neoforge" and rest.startswith("biome_modifier/"):
                data = json.loads(entries[0][5])
                if not isinstance(data, dict):
                    continue
                btype = data.get("type", "")
                if btype not in BUILTIN_BIOME_MODIFIERS:
                    errors[key] = (f"custom biome-modifier type `{btype}`: Sunrise reads only "
                                   + ", ".join(sorted(BUILTIN_BIOME_MODIFIERS)))
                    continue
                if btype in ("neoforge:add_features", "forge:add_features"):
                    raw_features = data.get("features")
                    refs = [raw_features] if isinstance(raw_features, str) else (
                        raw_features if isinstance(raw_features, list) else []
                    )
                    missing = sorted({
                        normalize_id(ref) for ref in refs
                        if isinstance(ref, str)
                        and normalize_id(ref).split(":", 1)[0] in OWNER
                        and normalize_id(ref) not in admitted_placed
                    })
                    if missing:
                        suffix = " (B1: salt worldgen withheld)" if missing == ["mekanism:salt"] else ""
                        errors[key] = "unresolved placed feature(s) " + ", ".join(missing) + suffix
        return errors

    def resolve_asset_model_dependencies(self, groups):
        """Withhold models, item models, and blockstates whose owned-namespace model refs are absent."""
        admitted_objs = set()
        pending_models = {}
        for key, entries in groups.items():
            _, rel = key
            if entries[0][2] != "assets":
                continue
            _, ns, kind, rest = rel_kind(rel)
            if kind != "models":
                continue
            if rest.endswith((".obj", ".obj.mek")):
                admitted_objs.add(f"{ns}:models/{rest}")
            elif rest.endswith(".json"):
                model_id = f"{ns}:{rest[:-5]}"
                data = json.loads(entries[0][5])
                owned_refs = {
                    (ref_kind, ref_id)
                    for ref_kind, ref_id in model_references(data)
                    if ref_id.split(":", 1)[0] in OWNER
                }
                pending_models[model_id] = (key, owned_refs)

        admitted_models = set()
        while True:
            ready = {
                mid for mid, (_, refs) in pending_models.items()
                if all(
                    (rid in admitted_models if rkind == "model" else rid in admitted_objs)
                    for rkind, rid in refs
                )
            }
            if not ready:
                break
            admitted_models.update(ready)
            for mid in ready:
                del pending_models[mid]

        errors = {}
        for _mid, (key, refs) in pending_models.items():
            missing = sorted(
                f"{rkind} `{rid}`" for rkind, rid in refs
                if not (rid in admitted_models if rkind == "model" else rid in admitted_objs)
            )
            errors[key] = "unresolved model reference(s): " + ", ".join(missing)

        for key, entries in groups.items():
            _, rel = key
            if entries[0][2] != "assets" or not rel.endswith(".json"):
                continue
            _, _ns, kind, _rest = rel_kind(rel)
            if kind == "items":
                refs = set(item_model_references(json.loads(entries[0][5])))
            elif kind == "blockstates":
                refs = set(blockstate_model_references(json.loads(entries[0][5])))
            else:
                continue
            missing = sorted(
                rid for rid in refs
                if rid.split(":", 1)[0] in OWNER and rid not in admitted_models
            )
            if missing:
                errors[key] = "unresolved model reference(s): " + ", ".join(missing)
        return errors

    def recipe_dependencies(self, recipe):
        missing = set()

        def check(registry, ref):
            tag = ref.startswith("#")
            name = ref.removeprefix("#")
            if ":" not in name:
                name = "minecraft:" + name
            if tag and name not in self.tags[registry]:
                # Preserve the pre-existing vanilla crafting fallback. Machine
                # inputs need a definition in their own registry.
                if (recipe["type"] in MACHINE_RECIPES or not name.startswith("minecraft:")
                        or registry in self.vanilla_tags_known):
                    missing.add(f"undefined {registry} tag #{name}")
            elif not tag and registry == "chemical" and name not in self.chemicals:
                missing.add(f"undefined chemical {name}")
            elif not tag and registry == "item" and not name.startswith("minecraft:") \
                    and name not in self.declared_items:
                missing.add(f"undeclared item {name}")

        if recipe["type"] in MACHINE_RECIPES:
            for registry, stack in machine_inputs(recipe):
                if not isinstance(stack, dict) or "ingredient" not in stack:
                    missing.add(f"unsupported {registry} input without ingredient")
                    continue
                for ref in ingredient_refs(stack["ingredient"]):
                    check(registry, ref)
            for output in chemical_outputs(recipe):
                if isinstance(output, dict) and isinstance(output.get("id"), str):
                    check("chemical", output["id"])
                else:
                    missing.add("invalid chemical output id")
            for output in item_outputs(recipe):
                check("item", output["id"])
        else:
            for field in ("key", "ingredients", "ingredient", "input", "template", "base", "addition"):
                # Shaped keys are arbitrary pattern symbols, including "type" or "tag".
                value = recipe.get(field)
                ingredients = value.values() if field == "key" and isinstance(value, dict) else [value]
                for ingredient in ingredients:
                    for ref in ingredient_refs(ingredient):
                        check("item", ref)
            # A crafting result is an item stack, or a list of them.
            for result in (recipe.get("result"), recipe.get("results")):
                for stack in result if isinstance(result, list) else [result]:
                    if isinstance(stack, dict) and isinstance(stack.get("id"), str):
                        check("item", stack["id"])
        return ", ".join(sorted(missing))

    def run(self):
        self.reset()
        for source_mod, root, prune in SOURCES:
            base = SRC / root
            if not base.is_dir():
                self.skipped_roots.append(str(base))
                continue
            pack = base / "pack.mcmeta"
            overlays = {}
            if pack.is_file():
                meta, _ = read_json(pack)
                overlays = {entry["directory"]: entry for entry in
                            meta.get("overlays", {}).get("entries", [])}
            for dirpath, dirnames, filenames in os.walk(base):
                dirnames[:] = sorted(d for d in dirnames if d not in prune)
                for name in sorted(filenames):
                    full = Path(dirpath) / name
                    rel = full.relative_to(base).as_posix()
                    directory, _, resource = rel.partition("/")
                    if directory in overlays:
                        # A native package has no pack.mcmeta overlay selector. Keep the
                        # complete conditional layer out of its base resource namespace.
                        parts = rel_kind(resource)
                        kind = "/".join((parts[0], parts[2])) if parts else "overlay"
                        self.emit(source_mod, "needs_code", rel, full.read_bytes())
                        self.record(source_mod, source_mod, "needs_code", rel, kind,
                                    f"optional pack overlay `{directory}` in pack.mcmeta", [])
                        continue
                    try:
                        self.handle(source_mod, rel, full)
                    except Exception as exc:  # a bad file never stops the carry
                        self.record(source_mod, source_mod, "outside", rel, "unknown",
                                    f"carry failed: {exc}", [])
        self.stage_authored()
        self.flush()
        self.write_reports()

    def stage_authored(self):
        """The native crate owns the highest-priority data for its package."""
        for mod in MODULES:
            crate = mod if mod == "mekanism" else mod.replace("_", "-") + "-mod"
            authored = REPO / "crates" / crate / "data"
            for full in sorted(authored.rglob("*")):
                if full.is_file():
                    rel = "data/" + full.relative_to(authored).as_posix()
                    self.pending.append((mod, mod, "data", "authored data", rel, full.read_bytes(),
                                         f"from `crates/{crate}/data/`", []))

    def handle(self, source_mod: str, rel: str, full: Path):
        mod, bucket, kind, reason, warnings = self.classify(rel, source_mod, full)
        payload = full.read_bytes()
        # One mechanical change: drop a byte-order mark (the JSON reader skips it,
        # nothing else reads it, and a BOM is not part of the resource).
        if payload.startswith(b"\xef\xbb\xbf"):
            payload = payload[3:]
            self.changed.append((rel, "dropped a byte-order mark"))
        if bucket in ("assets", "data", "needs_code", "outside"):
            self.pending.append((source_mod, mod, bucket, kind, rel, payload, reason, warnings))
        else:
            self.record(source_mod, mod, bucket, rel, kind, reason, warnings)

    def split_addon_tags(self, groups):
        """Keep additive native tag contributions in the packages that provide them.

        Addons cannot write data/mekanism directly. TagLayers binds empty tags and
        appends shared c: layers, so a required reference at the original position
        expands to nothing without the addon and fails if a loaded member is missing.
        Custom chemical/upgrade tags have a separate resolver.
        """
        for (owner, rel), entries in list(groups.items()):
            if owner != "mekanism" or not rel.startswith("data/mekanism/tags/"):
                continue
            for index, entry in enumerate(entries):
                source, _, bucket, kind, _, payload, _, warnings = entry
                if source == owner or bucket != "data" or kind not in (
                        "data/tags/block", "data/tags/item", "data/tags/data_component_type"):
                    continue
                tag = json.loads(payload)
                if (not isinstance(tag, dict) or set(tag) != {"values"}
                        or not isinstance(tag["values"], list)
                        or any(isinstance(v, dict) and v.get("remove") for v in tag["values"])):
                    raise ValueError(f"{source}: expected an additive tag layer for {rel}")
                registry, path = rel.removeprefix("data/mekanism/tags/").split("/", 1)
                name = f"mekanism/{source}/{path}"
                shared = f"data/c/tags/{registry}/{name}"
                if any((mod, shared) in groups for mod in MODULES):
                    raise ValueError(f"conflicting addon tag layer: {shared}")
                ref = "#c:" + name.removesuffix(".json")
                note = f"layered {source}'s contribution to {rel} through {ref}"
                groups[owner, shared] = [(owner, owner, bucket, kind, shared,
                                          b'{"values":[]}\n', note, [])]
                groups[source, shared] = [(source, source, bucket, kind, shared,
                                           payload, note, warnings)]
                entries[index] = (owner, owner, bucket, kind, rel,
                                  json.dumps({"values": [ref]}).encode(), note, [])
                self.changed.append((rel, note))

    def flush(self):
        """Emit the buffered files, merging paths several source modules wrote.

        Mekanism's four modules share namespaces (`mekanism`, `c`), so a tag can
        arrive from two of them; a content mod holds each path once, so tag
        values are merged and anything else is reported as a conflict.
        """
        groups = {}
        for entry in self.pending:
            groups.setdefault((entry[1], entry[4]), []).append(entry)
        for key, entries in groups.items():
            if len(entries) > 1 and entries[-1][3] == "authored data":
                for entry in entries[:-1]:
                    self.record(entry[0], entry[1], None, entry[4], entry[3],
                                "overridden by the native crate's authored file", [])
                groups[key] = entries[-1:]
        self.split_addon_tags(groups)
        expand_trimmed_armor(groups, self.changed)
        expand_miner_holidays(groups, self.changed)
        withheld_providers = withheld_int_providers(groups)
        unresolved_chemicals, unresolved_upgrades = self.index_dependencies(groups)
        withheld_worldgen = self.resolve_worldgen_dependencies(groups)
        withheld_assets = self.resolve_asset_model_dependencies(groups)
        for key, entries in groups.items():
            _mod, rel = key
            first = entries[0]
            source_mod, mod, bucket, kind, rel, payload, reason, warnings = first
            if bucket == "data" and rel in withheld_providers:
                bucket, reason = "needs_code", withheld_providers[rel]
            if bucket == "data" and key in withheld_worldgen:
                bucket, reason = "needs_code", withheld_worldgen[key]
            if bucket == "assets" and key in withheld_assets:
                bucket, reason = "needs_code", withheld_assets[key]
            if bucket == "assets" and kind == "assets/items":
                bound = bind_component_property(rel, payload)
                if bound != payload:
                    self.changed.append((rel, "bound item model to a native Mekanism property"))
                    payload = bound
            if bucket == "data" and kind == "data/tags/mekanism/chemical":
                _, ns, _, path = rel_kind(rel)
                name = ns + ":" + path.removeprefix("mekanism/chemical/").removesuffix(".json")
                if name in unresolved_chemicals:
                    bucket, reason = "needs_code", f"unresolved members in chemical tag #{name}"
            if bucket == "data" and kind == "data/tags/mekanism/upgrade":
                _, ns, _, path = rel_kind(rel)
                name = ns + ":" + path.removeprefix("mekanism/upgrade/").removesuffix(".json")
                if name in unresolved_upgrades:
                    bucket, reason = "needs_code", f"unresolved members in upgrade tag #{name}"
            if bucket == "data" and kind == "data/recipe":
                try:
                    reason = self.recipe_dependencies(json.loads(payload))
                except (KeyError, TypeError, AttributeError) as error:
                    reason = f"invalid recipe dependency: {error}"
                if reason:
                    bucket = "needs_code"
            if len(entries) == 1:
                self.emit(mod, bucket, rel, payload)
                self.record(source_mod, mod, bucket, rel, kind, reason, warnings)
                continue
            merged, notes = self.merge(rel, bucket, entries)
            if merged is None:
                # Not a tag: the first file wins and the rest are reported.
                self.emit(mod, bucket, rel, payload)
                for extra in entries[1:]:
                    self.record(extra[0], mod, None, rel, kind,
                                f"duplicate path: `{extra[0]}` wrote it too; "
                                f"`{first[0]}`'s copy is shipped", [])
                self.record(source_mod, mod, bucket, rel, kind, reason + notes, warnings)
            else:
                self.emit(mod, bucket, rel, merged)
                self.changed.append((rel, notes))
                self.record(source_mod, mod, bucket, rel, kind, reason, warnings)

    @staticmethod
    def _merge_holder_sets(existing, incoming):
        """Union two `HolderSetSpec` JSON values without clobbering overlapping keys."""
        def direct_list(val):
            if isinstance(val, str) and not val.startswith("#"):
                return [val]
            if isinstance(val, list) and all(isinstance(x, str) and not x.startswith("#") for x in val):
                return list(val)
            return None

        left, right = direct_list(existing), direct_list(incoming)
        if left is not None and right is not None:
            merged = list(left)
            for item in right:
                if item not in merged:
                    merged.append(item)
            return merged[0] if len(merged) == 1 else merged
        parts = []
        for val in (existing, incoming):
            if isinstance(val, dict) and val.get("type") == "neoforge:or" and isinstance(val.get("values"), list):
                parts.extend(val["values"])
            else:
                parts.append(val)
        return {"type": "neoforge:or", "values": parts}

    def merge(self, rel, bucket, entries):
        """The merged bytes of one tag or data-map path several modules wrote, else None."""
        if "/data_maps/" in rel:
            is_supported_modules = rel.endswith("/data_maps/item/supported_modules.json")
            values, other = {}, {}
            for entry in entries:
                try:
                    d = json.loads(entry[5])
                except Exception:
                    return None, ""
                if not isinstance(d, dict) or not isinstance(d.get("values"), dict):
                    return None, ""
                for k, v in d["values"].items():
                    if is_supported_modules and k in values:
                        values[k] = self._merge_holder_sets(values[k], v)
                    else:
                        values[k] = v
                for k, v in d.items():
                    if k != "values":
                        other[k] = v
            out = dict(other)
            out["values"] = values
            return (json.dumps(out, indent=1) + "\n").encode(), \
                f"merged {len(entries)} source files (data-map values combined)"
        if "/tags/" not in rel:
            return None, ""
        values, replace, other = [], False, {}
        for _sm, _m, _b, _k, _r, payload, _reason, _w in entries:
            try:
                d = json.loads(payload)
            except Exception:
                return None, ""
            if not isinstance(d, dict) or not isinstance(d.get("values"), list):
                return None, ""
            if d.get("replace"):
                values.clear()
            for v in d["values"]:
                if v not in values:
                    values.append(v)
            replace = replace or bool(d.get("replace"))
            for k, v in d.items():
                if k not in ("values", "replace"):
                    other[k] = v
        out = {"replace": True} if replace else {}
        out["values"] = values
        out.update(other)
        return (json.dumps(out, indent=1) + "\n").encode(), \
            f"merged {len(entries)} source files (tag values combined)"

    def record(self, source_mod, mod, bucket, rel, kind, reason, warnings):
        status = bucket or "skipped"
        self.files.append({
            "path": rel, "source_module": source_mod, "mod": mod, "kind": kind,
            "status": status, "reason": reason, "warnings": warnings,
        })
        self.counts[status] += 1

    # ---- reports --------------------------------------------------------
    def write_reports(self):
        mods = {}
        for mod in MODULES:
            rows = [f for f in self.files if f["mod"] == mod]
            kinds = Counter(f["kind"] for f in rows)
            status = Counter(f["status"] for f in rows)
            mods[mod] = {
                "namespaces": MODULES[mod],
                "status": dict(sorted(status.items())),
                "kinds": dict(sorted(kinds.items())),
            }
        recipe_types = Counter()
        for f in self.files:
            if f["kind"] == "data/recipe" and f["status"] == "needs_code" and \
                    "recipe serializer" in f["reason"]:
                recipe_types[f["reason"].split("`")[1]] += 1
        report = {
            "source": str(SRC),
            "mods": mods,
            "totals": {
                "files": len(self.files),
                **dict(sorted(self.counts.items())),
            },
            "recipe_types_needing_code": dict(recipe_types.most_common()),
            "changed": [{"path": p, "change": c} for p, c in self.changed],
            "files": self.files,
        }
        if self.dry_run:
            self.print_summary(report)
            return
        OUT.mkdir(parents=True, exist_ok=True)
        (OUT / "carry-report.json").write_text(json.dumps(report, indent=1) + "\n")
        (OUT / "carry-report.md").write_text(render_markdown(report))
        self.print_summary(report)

    def print_summary(self, report):
        t = report["totals"]
        print(f"carried {t['files']} files: "
              f"{t.get('assets', 0)} assets, {t.get('data', 0)} data, "
              f"{t.get('needs_code', 0)} needs_code, {t.get('outside', 0)} outside, "
              f"{t.get('skipped', 0)} skipped")
        for mod, info in report["mods"].items():
            print(f"  {mod}: {info['status']}")
        if report["recipe_types_needing_code"]:
            print("recipe types needing code:")
            for kind, n in report["recipe_types_needing_code"].items():
                print(f"  {n:5d}  {kind}")


def render_markdown(report) -> str:
    lines = ["# Carry-over report", "",
             f"Source: `{report['source']}`. Generated by `tools/carry_over.py`.", ""]
    t = report["totals"]
    lines += [
        "## Totals", "",
        "| Status | Files |", "|---|---|",
        f"| copied to `assets/` | {t.get('assets', 0):,} |",
        f"| copied to `data/` | {t.get('data', 0):,} |",
        f"| withheld in `needs_code/` | {t.get('needs_code', 0):,} |",
        f"| kept in `outside/` | {t.get('outside', 0):,} |",
        f"| skipped | {t.get('skipped', 0):,} |",
        f"| **all** | **{t['files']:,}** |",
        "",
    ]
    for mod, info in report["mods"].items():
        lines += [f"## `{mod}`", "",
                  f"Namespaces: {', '.join('`' + n + '`' for n in info['namespaces'])}.",
                  "", "| Status | Files |", "|---|---|"]
        lines += [f"| {k} | {v:,} |" for k, v in info["status"].items()]
        lines += ["", "| Kind | Files |", "|---|---|"]
        lines += [f"| `{k}` | {v:,} |" for k, v in info["kinds"].items()]
        lines.append("")
    if report["recipe_types_needing_code"]:
        lines += ["## Recipe serializers needing code", "",
                  "| Serializer | Recipes |", "|---|---|"]
        lines += [f"| `{k}` | {v:,} |" for k, v in report["recipe_types_needing_code"].items()]
        lines.append("")
    lines += ["## Files", "", "| Path | Mod | Kind | Status | Reason |", "|---|---|---|---|---|"]
    for f in report["files"]:
        reason = f["reason"].replace("|", "\\|")
        warn = (" " + "; ".join(f["warnings"])) if f["warnings"] else ""
        lines.append(f"| `{f['path']}` | {f['mod']} | `{f['kind']}` | {f['status']} | "
                     f"{reason}{warn} |")
    lines.append("")
    return "\n".join(lines)


def main() -> int:
    global SRC, OUT, PREPARED
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--dry-run", action="store_true", help="classify without writing")
    ap.add_argument("--quiet", action="store_true")
    ap.add_argument("--src", type=Path, help="upstream Mekanism 26.3 checkout (default: $MEKANISM_SRC or ./mekanism-src)")
    ap.add_argument("--out", type=Path, help="output directory for carried mods (default: ./mods)")
    ap.add_argument("--prepared", type=Path, help="Sunrise prepared 26.3 data directory (default: $SUNRISE_PREPARED or ./sunrise/.local/sunrise-client/26.3)")
    args = ap.parse_args()
    if args.src is not None:
        SRC = args.src.resolve()
    if args.out is not None:
        OUT = args.out.resolve()
    if args.prepared is not None:
        PREPARED = args.prepared.resolve()
    if not SRC.is_dir():
        print(f"no Mekanism checkout at {SRC}", file=sys.stderr)
        return 1
    Carry(args.dry_run).run()
    return 0


if __name__ == "__main__":
    sys.exit(main())
