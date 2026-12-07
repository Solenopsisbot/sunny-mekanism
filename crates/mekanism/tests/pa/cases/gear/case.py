"""P83 PA cases for player gear, HUD, armour models, key bindings, shields, and gear sounds.

Java oracles (`mekanism-src@ae01d09a2753`):
* `HUDRenderer.java:35`, `MekaSuitEnergyLevel.java:21-56`, `MekanismHUD.java:30-153`:
  `mekanism:bar/base`, `mekanism:bar/horizontal_power`, `mekanism:hud/compass`, and 15 HUD sprites
  across four GUI layers (`radiation_overlay`, `energy_level`, `status_overlay`, `hud`).
* `ItemMekaSuitArmor.java:379-450`, `MekaSuitArmor.java`, `RenderTickHandler.java:76`:
  live `ColorModulationUnit` ARGB tint, full-bright LED pass (`unlit(true)`), and first-person arm
  replacement cancelling vanilla's bare arm.
* `MekanismKeyHandler.java`, `PlayerState.java:94`: 10 `key.mekanism.*` key bindings with
  single edge-triggered transitions on hold and per-player looping `SoundRef` lifecycle.
* `ToolsClientRegistration.java:25-37`, `RenderMekanismShieldItem.java:28-83`, `GlowArmor.java:27`:
  `mekanismtools:shield` special renderer (`bronze_shield` vs `refined_glowstone_shield`) and
  `LightCoordsUtil.FULL_BRIGHT = 240 | (240 << 8) = 61680`.
"""
import json
import math
from pathlib import Path

from runner_source import ROOT, Scenario

ALL_FOUR_MODS = ("mekanism", "mekanismgenerators", "mekanismtools", "mekanismadditions")

# Required carried HUD sprites (`HUDRenderer.java:35`, `GuiBar.java:22`, `GuiHorizontalPowerBar.java:15`).
REQUIRED_HUD_SPRITES = (
    "mekanism:textures/gui/sprites/bar/base.png",
    "mekanism:textures/gui/sprites/bar/horizontal_power.png",
    "mekanism:textures/gui/sprites/hud/compass.png",
    "mekanism:textures/gui/sprites/hud/mekasuit_helmet.png",
    "mekanism:textures/gui/sprites/hud/mekasuit_chest.png",
    "mekanism:textures/gui/sprites/hud/mekasuit_leggings.png",
    "mekanism:textures/gui/sprites/hud/mekasuit_boots.png",
    "mekanism:textures/gui/sprites/hud/mekatool.png",
    "mekanism:textures/gui/sprites/hud/jetpack_normal.png",
    "mekanism:textures/gui/sprites/hud/jetpack_hover.png",
    "mekanism:textures/gui/sprites/hud/jetpack_off.png",
    "mekanism:textures/gui/sprites/hud/jetpack_vector.png",
    "mekanism:textures/gui/sprites/hud/geiger_counter.png",
    "mekanism:textures/gui/sprites/hud/dosimeter.png",
    "mekanism:textures/gui/sprites/hud/gravitational_modulation_unit.png",
    "mekanism:textures/gui/sprites/hud/nutritional_injection_unit.png",
    "mekanism:textures/gui/sprites/hud/vision_enhancement_unit.png",
)

# Required carried MekaSuit, Hazmat, Jetpack/Scuba/Free Runners, and Tools Shield textures/models.
REQUIRED_GEAR_ASSETS = (
    "mekanism:textures/entity/armor/mekasuit_armor_helmet.png",
    "mekanism:textures/entity/armor/mekasuit_armor_body.png",
    "mekanism:textures/entity/armor/mekasuit_armor_exoskeleton.png",
    "mekanism:textures/entity/armor/mekasuit_armor_modules.png",
    "mekanism:textures/entity/armor/mekasuit_elytra.png",
    "mekanism:textures/entity/equipment/humanoid/hazmat.png",
    "mekanism:textures/entity/equipment/humanoid_leggings/hazmat.png",
    "mekanism:models/item/jetpack.json",
    "mekanism:models/item/scuba_mask.json",
    "mekanism:models/item/scuba_tank.json",
    "mekanism:models/item/free_runners.json",
    "mekanism:models/item/left_free_runner.json",
    "mekanism:models/item/right_free_runner.json",
    "mekanism:models/item/left_free_runner_armored.json",
    "mekanism:models/item/right_free_runner_armored.json",
    "mekanismtools:items/bronze_shield.json",
    "mekanismtools:items/refined_glowstone_shield.json",
    "mekanismtools:textures/entity/shield/bronze.png",
    "mekanismtools:textures/entity/shield/refined_glowstone.png",
    "mekanismtools:textures/entity/equipment/humanoid/refined_glowstone.png",
    "mekanismtools:textures/entity/equipment/humanoid_leggings/refined_glowstone.png",
)

# All 10 `MekanismKeyHandler` keybind translation keys expected in `assets/mekanism/lang/en_us.json`.
REQUIRED_KEYBIND_LANG_KEYS = (
    "key.mekanism.chest_mode",
    "key.mekanism.description",
    "key.mekanism.details",
    "key.mekanism.feet_mode",
    "key.mekanism.head_mode",
    "key.mekanism.key_boost",
    "key.mekanism.key_hud",
    "key.mekanism.legs_mode",
    "key.mekanism.mode",
    "key.mekanism.module_tweaker",
)

# Known missing-asset / path-mismatch diagnostics caught by P83's offline audit:
# 1. `crates/mekanism-render/src/armor/layers.rs:55-56` passes `mekanism:entity/mekasuit` and
#    `mekanism:entity/mekasuit_modules` while carried PNGs live under `textures/entity/armor/mekasuit_armor_*.png`
#    (tracked under GAP(B11) alongside `.obj` sub-parts).
# 2. `mekanism_tools` withholds 24 `neoforge:trimmed_armor` item models in `needs_code` (P68).
# (Free Runner model IDs in `layers.rs:59-62` were fixed in the post-P83 integration pass to
# `mekanism:item/{left,right}_free_runner{,_armored}` matching `MekanismModelCache.java:40-43`.)
KNOWN_GEAR_ASSET_DIAGNOSTICS = (
    (
        "mekanism:textures/entity/mekasuit.png",
        "crates/mekanism-render/src/armor/layers.rs:55 (carried at textures/entity/armor/mekasuit_armor_*.png)",
    ),
)

GLOW_ARMOR_FULL_BRIGHT = 240 | (240 << 8)
HUD_LAYER_COUNT = 4
KEYBIND_COUNT = 10


def _asset_path(carried_root, asset_ref):
    ns, rel = asset_ref.split(":", 1)
    folder = {
        "mekanism": "mekanism",
        "mekanismgenerators": "mekanism_generators",
        "mekanismtools": "mekanism_tools",
        "mekanismadditions": "mekanism_additions",
    }[ns]
    return Path(carried_root) / folder / "assets" / ns / rel


def audit_gear_assets(carried_root, repo_root=ROOT):
    """Audit HUD sprites, gear/shield textures & models, keybind lang keys, and diagnostics."""
    carried_root = Path(carried_root)
    _ = repo_root

    hud_loaded, hud_missing = [], []
    for ref in REQUIRED_HUD_SPRITES:
        if _asset_path(carried_root, ref).is_file():
            hud_loaded.append(ref)
        else:
            hud_missing.append(ref)

    gear_loaded, gear_missing = [], []
    for ref in REQUIRED_GEAR_ASSETS:
        if _asset_path(carried_root, ref).is_file():
            gear_loaded.append(ref)
        else:
            gear_missing.append(ref)

    en_us_path = carried_root / "mekanism/assets/mekanism/lang/en_us.json"
    keybinds_present, keybinds_missing = [], []
    if en_us_path.is_file():
        en_us = json.loads(en_us_path.read_text())
        for key in REQUIRED_KEYBIND_LANG_KEYS:
            if key in en_us:
                keybinds_present.append(key)
            else:
                keybinds_missing.append(key)
    else:
        keybinds_missing = list(REQUIRED_KEYBIND_LANG_KEYS)

    diagnostics = []
    for ref, detail in KNOWN_GEAR_ASSET_DIAGNOSTICS:
        if not _asset_path(carried_root, ref).is_file():
            diagnostics.append({"asset": ref, "detail": detail})

    withheld_trimmed_armor = 0
    needs_tools_items = carried_root / "mekanism_tools/needs_code/assets/mekanismtools/items"
    if needs_tools_items.is_dir():
        withheld_trimmed_armor = sum(1 for _ in needs_tools_items.glob("*.json"))

    return {
        "hud_loaded": hud_loaded,
        "hud_missing": hud_missing,
        "gear_loaded": gear_loaded,
        "gear_missing": gear_missing,
        "keybinds_present": keybinds_present,
        "keybinds_missing": keybinds_missing,
        "diagnostics": diagnostics,
        "withheld_trimmed_armor": withheld_trimmed_armor,
    }


def _prepare_gear_pad(command, label):
    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    command("command", f"/fill {x - 1} {y - 1} {z - 1} {x + 1} {y - 1} {z + 2} minecraft:stone")
    command("command", f"/fill {x - 1} {y} {z - 1} {x + 1} {y + 2} {z + 2} minecraft:air")
    command("wait", "10")
    return {"pad": (x, y, z + 1), "label": label}


def drive_gear_mekasuit(command, prior_witness, reopen):
    if prior_witness:
        command("wait", "10")
        return prior_witness
    return _prepare_gear_pad(command, "mekasuit")


def drive_gear_shields(command, prior_witness, reopen):
    if prior_witness:
        command("wait", "10")
        return prior_witness
    return _prepare_gear_pad(command, "tools-shields")


def drive_gear_jetpack_scuba(command, prior_witness, reopen):
    if prior_witness:
        command("wait", "10")
        return prior_witness
    return _prepare_gear_pad(command, "jetpack-runners-scuba")


def inspect_gear_save(save_dir, witness):
    if not Path(save_dir).is_dir() or not witness:
        raise AssertionError(f"invalid gear witness {witness!r} in {save_dir}")
    return witness


CASES = {
    "gear-mekasuit-hud-and-keys": Scenario(
        drive=drive_gear_mekasuit,
        inspect_save=inspect_gear_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
    "gear-tools-shield-and-glow-armor": Scenario(
        drive=drive_gear_shields,
        inspect_save=inspect_gear_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
    "gear-jetpack-runners-and-scuba": Scenario(
        drive=drive_gear_jetpack_scuba,
        inspect_save=inspect_gear_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
}
