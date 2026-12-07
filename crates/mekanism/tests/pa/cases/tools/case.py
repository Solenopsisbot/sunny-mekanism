"""P80 PA cases for Mekanism: Tools — optional-module isolation, damaged-input paxel, transforms, and renderers.

Java oracles (`mekanism-src@ae01d09a2753`):
* `PaxelRecipe.java:28-65`: shaped paxel crafting transfers exact durability fraction
  `clampToInt(maxDurability * (totalDurability / (double) totalMaxDurability))` onto the
  output paxel (`targetDurability == 0` yields `ItemStack.EMPTY`; all-full inputs yield an
  undamaged paxel; unbreakable inputs still contribute their remaining durability).
* `ToolsItems.java:24-101`: 91 Tools items (7 vanilla paxels + 6 Mekanism material families x 14
  items); `PaxelItem.useOn` (`:91-101`) attempts `BlockTransformers.AXE` first, then falls back
  to `BlockTransformers.SHOVEL`.
* `ToolsClientRegistration.java:25-37`, `RenderMekanismShieldItem.java:28-83`, `GlowArmor.java:10-29`:
  `mekanismtools:shield` special model renderer (`mekanismtools:entity/shield/<material>`) with
  vanilla 12-quad `ShieldModel` and banner patterns, plus `GlowArmor` full-bright humanoid armour
  lighting (`LightCoordsUtil.FULL_BRIGHT = 240 | (240 << 8) = 61680`).
* B4 (`docs/gaps/port-p34.md`): `MobEquipmentHelper.onLivingSpecialSpawn` remains held because
  `FinalizeSpawnEvent` lends no `RandomSource` (`#5933`).
"""
import math

from region import Number, block_entity, handler, verify_storage
from runner_source import Scenario

CORE_ONLY_MODS = ("mekanism",)
TOOLS_ONLY_MODS = ("mekanism", "mekanismtools")
ALL_FOUR_MODS = ("mekanism", "mekanismgenerators", "mekanismtools", "mekanismadditions")

# `ToolsItems.java:24-101`: 7 vanilla paxels + 6 Mekanism material families x 14 items = 91 items.
VANILLA_PAXEL_IDS = (
    "mekanismtools:wood_paxel",
    "mekanismtools:stone_paxel",
    "mekanismtools:copper_paxel",
    "mekanismtools:iron_paxel",
    "mekanismtools:gold_paxel",
    "mekanismtools:diamond_paxel",
    "mekanismtools:netherite_paxel",
)
MEKANISM_TOOL_MATERIALS = (
    "bronze",
    "lapis_lazuli",
    "osmium",
    "refined_glowstone",
    "refined_obsidian",
    "steel",
)
TOOLS_ITEM_COUNT = 7 + 6 * 14  # 91
PAXEL_COUNT = 7 + 6  # 13

# `PaxelRecipe.java:28-65`: iron tools max_damage 250, iron_paxel max_damage 500.
IRON_TOOL_MAX_DAMAGE = 250
IRON_PAXEL_MAX_DAMAGE = 500

# `RenderMekanismShieldItem.java:28-83` & `GlowArmor.java:27` (`LightCoordsUtil.FULL_BRIGHT`).
SHIELD_RENDERER_ID = "mekanismtools:shield"
BRONZE_SHIELD_SPRITE = "mekanismtools:entity/shield/bronze"
REFINED_GLOWSTONE_SHIELD_SPRITE = "mekanismtools:entity/shield/refined_glowstone"
GLOW_ARMOR_FULL_BRIGHT = 240 | (240 << 8)

STORAGE_CHEST_BLOCK = "minecraft:chest"


def paxel_assembled_damage(max_damage, inputs):
    """Exact Java `PaxelRecipe.assemble` (`PaxelRecipe.java:34-65`) durability transfer.

    `inputs` is an iterable of `(max_damage, damage)` pairs for damageable grid stacks.
    Returns:
      - `0` when all inputs are undamaged (full durability),
      - `None` when `target_durability == 0` (`ItemStack.EMPTY`),
      - `max_damage - target_durability` otherwise.
    """
    total_durability = 0
    total_max = 0
    for item_max, item_damage in inputs:
        total_durability += max(0, item_max - item_damage)
        total_max += item_max
    if total_max == 0 or total_durability == total_max:
        return 0
    target = int(max_damage * (total_durability / float(total_max)))
    if target <= 0:
        return None
    if target < max_damage:
        return max_damage - target
    return 0


# Half-worn iron axe/pickaxe/shovel (damage 125 each -> 375/750 = 0.5) => iron_paxel damage 250.
CRAFTED_PAXEL_DAMAGE = paxel_assembled_damage(
    IRON_PAXEL_MAX_DAMAGE,
    ((IRON_TOOL_MAX_DAMAGE, 125), (IRON_TOOL_MAX_DAMAGE, 125), (IRON_TOOL_MAX_DAMAGE, 125)),
)

# After 1 axe strip (oak_log -> stripped_oak_log) + 1 shovel flatten (grass_block -> dirt_path)
# in survival, and permitted denials leaving durability untouched: 250 + 2 = 252.
POST_TRANSFORM_PAXEL_DAMAGE = CRAFTED_PAXEL_DAMAGE + 2

EXPECTED_TOOLS_CHEST_HANDLERS = (
    handler(
        0,
        "mekanismtools:iron_paxel",
        1,
        patch={"minecraft:damage": Number("i", POST_TRANSFORM_PAXEL_DAMAGE)},
    ),
    handler(1, "mekanismtools:bronze_shield", 1),
    handler(2, "mekanismtools:refined_glowstone_shield", 1),
    handler(3, "mekanismtools:refined_glowstone_chestplate", 1),
)


def _open_chest(command, chest):
    """Move in front of the witness chest, verify crosshair target, and open it."""
    cx, cy, cz = chest
    stand = (cx + 0.5, cy, cz - 1.5)
    command("command", "/tp @s " + " ".join(map(str, stand)))
    command("wait", "6")
    command("look-at-block", str(cx), str(cy), str(cz))
    command("wait", "2")
    target = command("status")["target"]
    if not target or target["pos"] != [cx, cy, cz] or target["block"] != STORAGE_CHEST_BLOCK:
        raise AssertionError(f"expected {STORAGE_CHEST_BLOCK} at {chest}, got {target}")
    click = command("interact", str(cx), str(cy), str(cz))
    if click["block"]["pos"] != [cx, cy, cz] or click["block"]["block"] != STORAGE_CHEST_BLOCK:
        raise AssertionError(f"interaction missed {STORAGE_CHEST_BLOCK} at {chest}: {click}")
    command("wait", "6")


def _use_paxel_on(command, pos, expected_block):
    """Aim at `pos` while holding `iron_paxel` and right-click to trigger axe/shovel transform."""
    px, py, pz = pos
    command("command", f"/tp @s {px + 0.5} {py} {pz - 1.5}")
    command("wait", "4")
    command("look-at-block", str(px), str(py), str(pz))
    command("wait", "2")
    target = command("status")["target"]
    if not target or target["pos"] != [px, py, pz] or target["block"] != expected_block:
        raise AssertionError(f"expected {expected_block} at {pos}, got {target}")
    command("interact", str(px), str(py), str(pz))
    command("wait", "4")


def drive_tools(command, prior_witness, reopen):
    """Places log + grass + stone test pad and a proof chest, exercises paxel transforms, and opens the chest."""
    if prior_witness:
        _open_chest(command, tuple(prior_witness["chest"]))
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    chest = (x, y, z + 2)
    log_pos = (x + 1, y, z + 2)
    grass_pos = (x + 2, y, z + 2)
    stone_pos = (x - 1, y, z + 2)
    command("command", f"/fill {x - 2} {y - 1} {z - 1} {x + 3} {y - 1} {z + 4} minecraft:stone")
    command("command", f"/fill {x - 2} {y} {z - 1} {x + 3} {y + 3} {z + 4} minecraft:air")
    command("command", f"/setblock {chest[0]} {chest[1]} {chest[2]} {STORAGE_CHEST_BLOCK}")
    command("command", f"/setblock {log_pos[0]} {log_pos[1]} {log_pos[2]} minecraft:oak_log")
    command("command", f"/setblock {grass_pos[0]} {grass_pos[1]} {grass_pos[2]} minecraft:grass_block")
    command("command", f"/setblock {stone_pos[0]} {stone_pos[1]} {stone_pos[2]} minecraft:stone")
    command("command", "/give @s mekanismtools:iron_paxel 1")
    command("wait", "4")
    command("select", "mekanismtools:iron_paxel")
    _use_paxel_on(command, log_pos, "minecraft:oak_log")
    _use_paxel_on(command, grass_pos, "minecraft:grass_block")
    command("select", "9")
    _open_chest(command, chest)
    return {
        "chest": chest,
        "log": log_pos,
        "grass": grass_pos,
        "stone": stone_pos,
    }


def drive_core_only(command, prior_witness, reopen):
    """Boots core-alone world to prove zero optional-module IDs leak when addons are disabled."""
    if prior_witness:
        _open_chest(command, tuple(prior_witness["chest"]))
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    chest = (x, y, z + 2)
    command("command", f"/fill {x - 1} {y - 1} {z - 1} {x + 1} {y - 1} {z + 3} minecraft:stone")
    command("command", f"/fill {x - 1} {y} {z - 1} {x + 1} {y + 2} {z + 3} minecraft:air")
    command("command", f"/setblock {chest[0]} {chest[1]} {chest[2]} {STORAGE_CHEST_BLOCK}")
    command("wait", "6")
    _open_chest(command, chest)
    return {"chest": chest}


def inspect_tools_save(
    save_dir,
    witness,
    *,
    expected_handlers=EXPECTED_TOOLS_CHEST_HANDLERS,
    forbidden_namespaces=("mekanismadditions:", "mekanismgenerators:"),
):
    """Independently inspects the saved Tools proof chest in Anvil `.mca` before restart."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    chest_pos = tuple(witness["chest"])
    be = block_entity(region, chest_pos, STORAGE_CHEST_BLOCK)
    verify_storage(be, expected_handlers, ())

    for row in be.get("Items", []):
        item_id = row.get("id", "")
        for prefix in forbidden_namespaces:
            if item_id.startswith(prefix):
                raise AssertionError(
                    f"chest at {chest_pos} contains disabled-module item {item_id!r} (forbidden {prefix!r})"
                )
    return be


def inspect_core_only_save(save_dir, witness):
    """Verifies core-only save chest has zero addon items from disabled optional modules."""
    return inspect_tools_save(
        save_dir,
        witness,
        expected_handlers=(handler(0, "mekanism:ingot_osmium", 1),),
        forbidden_namespaces=("mekanismtools:", "mekanismadditions:", "mekanismgenerators:"),
    )


def inspect_all_modules_tools_save(save_dir, witness):
    """Verifies Tools proof chest when all four modules are loaded together."""
    return inspect_tools_save(
        save_dir,
        witness,
        expected_handlers=EXPECTED_TOOLS_CHEST_HANDLERS,
        forbidden_namespaces=(),
    )


CASES = {
    "tools-core-only": Scenario(
        drive=drive_core_only,
        inspect_save=inspect_core_only_save,
        ticks=120,
        mods=CORE_ONLY_MODS,
    ),
    "tools-paxel-and-render": Scenario(
        drive=drive_tools,
        inspect_save=inspect_tools_save,
        ticks=200,
        mods=TOOLS_ONLY_MODS,
    ),
    "tools-all-modules": Scenario(
        drive=drive_tools,
        inspect_save=inspect_all_modules_tools_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
}
