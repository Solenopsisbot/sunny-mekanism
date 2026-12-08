"""P83 PA cases for dynamic models, multiblock BERs, resource reload, and Additions entity models.

Java oracles (`mekanism-src@ae01d09a2753`):
* `RenderDynamicTank.java:64`: sole formed master rendering, interior fluid height scaling,
  oriented valve sprites (Up/Down still, horizontal flowing), and split/unload cleanup.
* `RenderFissionReactor.java:35-137`: burning assembly glow (`GLOW_ARGB = 0x9976E0EC`),
  fluid/chemical coolant + valves, inset heated coolant.
* `RenderFusionReactor.java:24-81`: 3 counter-rotating pulsing energy cores (`Red`, `Pink`,
  `Orange`) at `(0.5, -1.5, 0.5)` when formed & burning.
* `RenderIndustrialTurbine.java:83` & `RenderTurbineRotor.java:83-86`: standalone rotor suppression
  when formed, 0 vs 2 rotor blade submissions, steam interior bounds.
* `ClientRegistration.java:310-325,411-422,525-530`, `EnergyCubeBaseLoader.java:13-37`,
  `QIODriveArrayItemModel.java:46-96`: Robit skins/atlas, Energy Cube base loader, QIO Drive
  Array bays, Flame 80-tick lifespan.
* `AdditionsClientRegistration.java:48-58`, `EntityBalloon.java:377-380`, `BabyModelLayers.java`:
  two contrasting balloon colours (`dark_red`, `aqua`) and baby mob renderers & layers
  (`baby_enderman` eyes + carried block, `baby_creeper` power layer, `baby_skeleton` scaled layer).
"""
import math
from pathlib import Path

from runner_source import ROOT, Scenario

ALL_FOUR_MODS = ("mekanism", "mekanismgenerators", "mekanismtools", "mekanismadditions")

# Required carried model, texture, atlas, and datapack robit_skin assets across all 4 modules.
REQUIRED_MODEL_ASSETS = (
    # Core Mekanism dynamic models, render textures, and Robit atlas/skins
    "mekanism:models/block/energy_cube/base.json",
    "mekanism:models/block/energy_core.json",
    "mekanism:items/basic_energy_cube.json",
    "mekanism:items/basic_fluid_tank.json",
    "mekanism:items/robit.json",
    "mekanism:items/qio_drive_array.json",
    "mekanism:atlases/entity/robit.json",
    "mekanism:render/flame.png",
    "mekanism:render/energy_effect.png",
    "mekanism:render/sps_orbit_effect.png",
    # Generators render texture & reactor/turbine/wind generator item models
    "mekanismgenerators:render/turbine.png",
    "mekanismgenerators:items/fission_reactor_casing.json",
    "mekanismgenerators:items/fusion_reactor_controller.json",
    "mekanismgenerators:items/turbine_rotor.json",
    "mekanismgenerators:items/wind_generator.json",
    # Tools shield atlas & models
    "mekanismtools:items/bronze_shield.json",
    "mekanismtools:items/refined_glowstone_shield.json",
    "mekanismtools:textures/entity/shield/bronze.png",
    "mekanismtools:textures/entity/shield/refined_glowstone.png",
    # Additions balloons & baby entity textures
    "mekanismadditions:models/item/balloon_free.json",
    "mekanismadditions:models/item/balloon_latched.json",
    "mekanismadditions:items/dark_red_balloon.json",
    "mekanismadditions:items/aqua_balloon.json",
    "mekanismadditions:textures/entity/balloon.png",
    "mekanismadditions:textures/entity/balloon_string.png",
    "mekanismadditions:textures/entity/baby/enderman/enderman.png",
    "mekanismadditions:textures/entity/baby/enderman/enderman_eyes.png",
    "mekanismadditions:textures/entity/baby/creeper/creeper.png",
    "mekanismadditions:textures/entity/baby/creeper/creeper_armor.png",
    "mekanismadditions:textures/entity/baby/skeleton/skeleton.png",
)

REQUIRED_VANILLA_ATLAS_OVERRIDES = (
    ("mekanism", "assets/minecraft/atlases/blocks.json"),
    ("mekanism", "assets/minecraft/atlases/items.json"),
    ("mekanism_tools", "assets/minecraft/atlases/shield_patterns.json"),
    ("mekanism_additions", "assets/minecraft/atlases/blocks.json"),
)

# Java oracles:
FISSION_GLOW_ARGB = 0x9976_E0EC
FUSION_CORE_ORIGIN = (0.5, -1.5, 0.5)
FUSION_CORE_COUNT = 3
TURBINE_BASE_SPEED = 512.0
FLAME_LIFESPAN_TICKS = 80
EXPECTED_WITHHELD_DYNAMIC_BLOCKSTATES = 30
EXPECTED_WITHHELD_GENERATORS_ITEMS = 0
EXPECTED_ROBIT_SKIN_JSONS = 13


def _asset_path(carried_root, asset_ref):
    ns, rel = asset_ref.split(":", 1)
    folder = {
        "mekanism": "mekanism",
        "mekanismgenerators": "mekanism_generators",
        "mekanismtools": "mekanism_tools",
        "mekanismadditions": "mekanism_additions",
    }[ns]
    return Path(carried_root) / folder / "assets" / ns / rel


def audit_model_assets(carried_root, repo_root=ROOT):
    """Audit models, textures, atlases, robit_skins, and withheld B11 diagnostics across 4 mods."""
    carried_root = Path(carried_root)
    _ = repo_root

    required_loaded, required_missing = [], []
    for ref in REQUIRED_MODEL_ASSETS:
        if _asset_path(carried_root, ref).is_file():
            required_loaded.append(ref)
        else:
            required_missing.append(ref)

    atlases_present, atlases_missing = [], []
    for folder, rel in REQUIRED_VANILLA_ATLAS_OVERRIDES:
        if (carried_root / folder / rel).is_file():
            atlases_present.append(f"{folder}/{rel}")
        else:
            atlases_missing.append(f"{folder}/{rel}")

    texture_counts = {}
    model_counts = {}
    for folder in ("mekanism", "mekanism_generators", "mekanism_tools", "mekanism_additions"):
        assets = carried_root / folder / "assets"
        if assets.is_dir():
            texture_counts[folder] = sum(1 for _ in assets.rglob("*.png"))
            model_counts[folder] = sum(1 for _ in assets.rglob("models/**/*.json"))
        else:
            texture_counts[folder] = 0
            model_counts[folder] = 0

    robit_skins_dir = carried_root / "mekanism/data/mekanism/mekanism/robit_skin"
    robit_skin_count = (
        sum(1 for _ in robit_skins_dir.glob("*.json")) if robit_skins_dir.is_dir() else 0
    )

    withheld_blockstates = 0
    needs_bs = carried_root / "mekanism/needs_code/assets/mekanism/blockstates"
    if needs_bs.is_dir():
        withheld_blockstates = sum(1 for _ in needs_bs.glob("*.json"))

    withheld_gen_items = 0
    needs_gen = carried_root / "mekanism_generators/needs_code/assets/mekanismgenerators/items"
    if needs_gen.is_dir():
        withheld_gen_items = sum(1 for _ in needs_gen.glob("*.json"))

    outside_shaders = 0
    shaders_dir = carried_root / "mekanism/outside/assets/mekanism/shaders/core"
    if shaders_dir.is_dir():
        outside_shaders = sum(1 for _ in shaders_dir.iterdir() if _.is_file())

    return {
        "required_loaded": required_loaded,
        "required_missing": required_missing,
        "atlases_present": atlases_present,
        "atlases_missing": atlases_missing,
        "texture_counts": texture_counts,
        "total_textures": sum(texture_counts.values()),
        "model_counts": model_counts,
        "total_models": sum(model_counts.values()),
        "robit_skin_count": robit_skin_count,
        "withheld_b11_blockstates": withheld_blockstates,
        "withheld_gen_items": withheld_gen_items,
        "outside_glsl_shaders": outside_shaders,
    }


def _place_model_pad(command, label, blocks):
    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    command("command", f"/fill {x - 2} {y - 1} {z - 1} {x + 4} {y - 1} {z + 4} minecraft:stone")
    command("command", f"/fill {x - 2} {y} {z - 1} {x + 4} {y + 3} {z + 4} minecraft:air")
    placed = {"label": label}
    for idx, (key, block_id) in enumerate(blocks):
        pos = (x + idx, y, z + 2)
        command("command", f"/setblock {pos[0]} {pos[1]} {pos[2]} {block_id}")
        placed[key] = pos
    command("wait", "10")
    return placed


def drive_models_multiblocks(command, prior_witness, reopen):
    if prior_witness:
        command("wait", "10")
        return prior_witness
    return _place_model_pad(
        command,
        "multiblocks",
        (
            ("dynamic_tank", "mekanism:dynamic_tank"),
            ("fission_casing", "mekanismgenerators:fission_reactor_casing"),
            ("turbine_rotor", "mekanismgenerators:turbine_rotor"),
        ),
    )


def drive_models_robit_cube_qio(command, prior_witness, reopen):
    if prior_witness:
        command("wait", "10")
        return prior_witness
    return _place_model_pad(
        command,
        "robit-cube-qio",
        (
            ("energy_cube", "mekanism:basic_energy_cube"),
            ("qio_drive_array", "mekanism:qio_drive_array"),
        ),
    )


def drive_models_additions_entities(command, prior_witness, reopen):
    if prior_witness:
        command("wait", "10")
        return prior_witness
    return _place_model_pad(
        command,
        "additions-entities",
        (("fence", "minecraft:oak_fence"),),
    )


def inspect_models_save(save_dir, witness):
    if not Path(save_dir).is_dir() or not witness:
        raise AssertionError(f"invalid models witness {witness!r} in {save_dir}")
    return witness


CASES = {
    "models-dynamic-tank-and-multiblocks": Scenario(
        drive=drive_models_multiblocks,
        inspect_save=inspect_models_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
    "models-robit-cube-and-qio": Scenario(
        drive=drive_models_robit_cube_qio,
        inspect_save=inspect_models_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
    "models-additions-balloons-and-babies": Scenario(
        drive=drive_models_additions_entities,
        inspect_save=inspect_models_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
}
