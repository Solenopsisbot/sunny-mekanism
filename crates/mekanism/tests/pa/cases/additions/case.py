"""P80 PA cases for Mekanism: Additions — optional-module isolation, balloons, 7 baby mobs, and renderers.

Java oracles (`mekanism-src@ae01d09a2753`):
* `AdditionsEntityTypes.java:58-73,88-137`: 7 baby mob IDs (`baby_bogged`, `baby_creeper`,
  `baby_enderman`, `baby_parched`, `baby_skeleton`, `baby_stray`, `baby_wither_skeleton`),
  permanent baby nerfs (`speed -50%`, `max_health -50%`, `attack_damage -75%`), 2.5x monster XP
  (`5 -> 12`), species-specific arrow damage scaling (`babyArrowDamageMultiplier`, excluding
  `baby_wither_skeleton`), parent pathfinding maluses (`baby_enderman` Water = -1.0,
  `baby_wither_skeleton` Lava = 8.0), and `baby_skeleton -> baby_stray` freeze conversion.
* `EntityBalloon.java:229-241,259-276,377-380`: 18 `EnumColor` balloons (including alternate
  colours `dark_red` and `aqua`), `color` + `latched` (BlockPos) + `latched_entity` (UUID 4-int
  array) persistence, latched vs free standalone models, and contrasting ARGB tints.
* `AdditionsClientRegistration.java:48-63`: 9 entity renderers (7 babies + balloon + obsidian_tnt),
  8 model layer definitions (7 `#main` + `baby_creeper#armor`), 3 entity layers (`BabyCreeperPowerLayer`,
  `BabyEndermanEyesLayer`, `BabyEndermanCarriedBlockLayer`), and 2 standalone balloon models.
* B4/B12 (`docs/gaps/port-p33.md`, `port-p62.md`, `port-p71.md`):
  - B4: six bare `PathfinderMob` babies lack parent AI/state machines and `isBaby()`/`is(parentType)`
    overrides; `EntityBalloon` lacks per-instance `getPickResult` (`pick_item = None`) and per-entity
    RNG pop dust motes; `AdditionsStructureModifierSerializers` remains held (`#1207`).
  - B12: Walkie-Talkie TCP voice server / client audio threads are held; walkie data and tooltip
    honestly report voice service disabled.
"""
import gzip
import math
from pathlib import Path
import struct
import zlib

from region import Number, Reader
from runner_source import Scenario

ADDITIONS_ONLY_MODS = ("mekanism", "mekanismadditions")
ALL_FOUR_MODS = ("mekanism", "mekanismgenerators", "mekanismtools", "mekanismadditions")

BALLOON_ENTITY_ID = "mekanismadditions:balloon"
OBSIDIAN_TNT_ENTITY_ID = "mekanismadditions:obsidian_tnt"
ATTACHMENTS_KEY = "sunrise:attachments"

# `AdditionsEntityTypes.java:65-73`: all 7 registered baby mob IDs.
BABY_ENTITY_IDS = (
    "mekanismadditions:baby_bogged",
    "mekanismadditions:baby_creeper",
    "mekanismadditions:baby_enderman",
    "mekanismadditions:baby_parched",
    "mekanismadditions:baby_skeleton",
    "mekanismadditions:baby_stray",
    "mekanismadditions:baby_wither_skeleton",
)

# `AdditionsEntityTypes.java:58-73,112-127`: exact scaled `(max_health, movement_speed, attack_damage)`
# after `setupBabyModifiers` (base values from vanilla 26.3 parents).
BABY_SCALED_ATTRIBUTES = {
    "mekanismadditions:baby_bogged": (8.0, 0.125, 0.5),
    "mekanismadditions:baby_creeper": (10.0, 0.125, 0.5),
    "mekanismadditions:baby_enderman": (20.0, 0.15, 1.75),
    "mekanismadditions:baby_parched": (8.0, 0.125, 0.5),
    "mekanismadditions:baby_skeleton": (10.0, 0.125, 0.5),
    "mekanismadditions:baby_stray": (10.0, 0.125, 0.5),
    "mekanismadditions:baby_wither_skeleton": (10.0, 0.125, 0.5),
}

# `EnumColorCollection.java` + `AdditionsItems.java:26-36`: all 18 balloon colour prefixes
# (including alternate `dark_red` and `aqua`).
BALLOON_COLOURS = (
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
    "dark_red",
    "aqua",
)

# Two contrasting alternate balloon colours exercised by P80 (`EnumColor.DARK_RED` / `EnumColor.AQUA`).
BALLOON_DARK_RED = "dark_red"
BALLOON_AQUA = "aqua"

# `AdditionsBlocks.java`: 15 plastic/glow-panel families x 18 colours + obsidian_tnt = 271 blocks.
ADDITIONS_BLOCK_COUNT = 15 * 18 + 1
# `AdditionsItems.java`: 7 spawn eggs + 1 walkie-talkie + 18 balloons = 26 standalone items.
ADDITIONS_STANDALONE_ITEM_COUNT = 7 + 1 + 18


def drive_additions(command, prior_witness, reopen):
    """Places two contrasting balloons via real `ItemBalloon` interactions and spawns all 7 baby mobs."""
    if prior_witness:
        command("wait", "10")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    # Keep anchor, both balloons, and all 7 baby mobs strictly inside one chunk `(cx, cz)`.
    cx, cz = x // 16, z // 16
    ax = cx * 16 + min(max(x - cx * 16, 2), 7)
    az = cz * 16 + min(max(z - cz * 16, 3), 9)
    anchor = (ax, y, az)

    # Set night time so undead babies do not burn in sunlight, and clear a platform + baby pen.
    command("command", "/time set 18000")
    command("command", f"/fill {ax - 2} {y - 1} {az - 2} {ax + 8} {y - 1} {az + 5} minecraft:stone")
    command("command", f"/fill {ax - 2} {y} {az - 2} {ax + 8} {y + 6} {az + 5} minecraft:air")
    # 2-high enclosed stone pen around the 7 baby mobs at `z = az + 3` so none wander out of `(cx, cz)`.
    command("command", f"/fill {ax - 1} {y} {az + 2} {ax + 7} {y + 1} {az + 4} minecraft:stone")
    command("command", f"/fill {ax} {y} {az + 3} {ax + 6} {y + 1} {az + 3} minecraft:air")
    command("command", f"/setblock {ax} {y} {az} minecraft:oak_fence")
    command("wait", "4")

    # Latched dark_red balloon on the oak_fence via real `BalloonItemPart::use_on` (sneak + interact).
    command("command", "/give @s mekanismadditions:dark_red_balloon 1")
    command("wait", "2")
    command("select", "mekanismadditions:dark_red_balloon")
    command("command", f"/tp @s {ax + 0.5} {y} {az - 1.5}")
    command("wait", "4")
    command("look-at-block", str(ax), str(y), str(az))
    command("wait", "2")
    command("interact", str(ax), str(y), str(az), "--sneak")
    command("wait", "4")

    # Free aqua balloon in air via real `BalloonItemPart::use_item` inside the same chunk `(cx, cz)`.
    command("command", "/give @s mekanismadditions:aqua_balloon 1")
    command("wait", "2")
    command("select", "mekanismadditions:aqua_balloon")
    command("command", f"/tp @s {ax + 3.5} {y} {az + 0.5}")
    command("wait", "4")
    command("look", "0", "-60")
    command("wait", "2")
    command("use-item")
    command("wait", "4")

    for idx, baby_id in enumerate(BABY_ENTITY_IDS):
        command(
            "command",
            f"/summon {baby_id} {ax + idx + 0.5} {y} {az + 3.5}",
        )
    command("wait", "10")
    return {
        "anchor": anchor,
        "chunk": (cx, cz),
        "balloons": (BALLOON_DARK_RED, BALLOON_AQUA),
        "babies": BABY_ENTITY_IDS,
    }


def entity_chunk_root(entities_dir, cx, cz):
    """Read an Anvil entity-chunk root directly from `entities/r.<rx>.<rz>.mca`."""
    path = Path(entities_dir) / f"r.{cx // 32}.{cz // 32}.mca"
    with path.open("rb") as fp:
        fp.seek(4 * (cx % 32 + 32 * (cz % 32)))
        location = int.from_bytes(fp.read(4), "big")
        sector, sectors = location >> 8, location & 255
        if sector < 2 or sectors == 0:
            raise ValueError(f"missing entity chunk {(cx, cz)} in {path}")
        fp.seek(4096 * sector)
        length, codec = struct.unpack(">IB", fp.read(5))
        if not 1 <= length <= sectors * 4096 - 4:
            raise ValueError(f"invalid entity chunk length {length} in {path}")
        data = fp.read(length - 1)
        if len(data) != length - 1:
            raise ValueError(f"truncated entity chunk in {path}")
    if codec & 128:
        data = (Path(entities_dir) / f"c.{cx}.{cz}.mcc").read_bytes()
        codec &= 127
    if codec == 1:
        data = gzip.decompress(data)
    elif codec == 2:
        data = zlib.decompress(data)
    elif codec != 3:
        raise ValueError(f"unsupported Anvil compression {codec} in {path}")
    return Reader(data).root()


def _extract_balloon_state(entity):
    """Extracts the saved `mekanismadditions:balloon` attachment compound from Sunrise's envelope."""
    attachments = entity.get(ATTACHMENTS_KEY)
    if not isinstance(attachments, dict):
        raise AssertionError(f"balloon entity missing {ATTACHMENTS_KEY!r} compound")
    ns = attachments.get("mekanismadditions")
    if not isinstance(ns, dict):
        raise AssertionError("balloon entity missing sunrise:attachments.mekanismadditions compound")
    envelope = ns.get("balloon")
    if not isinstance(envelope, dict):
        raise AssertionError("balloon entity missing sunrise:attachments.mekanismadditions.balloon")
    value = envelope.get("value")
    if not isinstance(value, dict):
        raise AssertionError("balloon attachment envelope missing 'value' compound")
    return value


def inspect_additions_save(
    save_dir,
    witness,
    *,
    expected_balloons=None,
    expected_babies=BABY_ENTITY_IDS,
    forbidden_namespaces=("mekanismtools:", "mekanismgenerators:"),
):
    """Independently inspects saved balloons and all 7 baby mobs in Anvil `entities/*.mca`."""
    entities_dir = save_dir / "dimensions/minecraft/overworld/entities"
    anchor = tuple(witness["anchor"])
    cx, cz = anchor[0] // 16, anchor[2] // 16
    chunk = entity_chunk_root(entities_dir, cx, cz)
    entities = chunk.get("Entities", [])
    if not isinstance(entities, list):
        raise AssertionError(f"entity chunk {(cx, cz)}: Entities must be a list")

    # Reject any disabled optional-module entity IDs.
    for entity in entities:
        eid = entity.get("id", "")
        for prefix in forbidden_namespaces:
            if eid.startswith(prefix):
                raise AssertionError(
                    f"entity chunk {(cx, cz)} contains disabled-module entity {eid!r} (forbidden {prefix!r})"
                )

    # Verify the two distinct saved balloon colours & latch schemas.
    balloons = [e for e in entities if e.get("id") == BALLOON_ENTITY_ID]
    if expected_balloons is None:
        expected_balloons = {
            BALLOON_DARK_RED: {"latched": anchor},
            BALLOON_AQUA: {"latched": None},
        }
    if len(balloons) != len(expected_balloons):
        raise AssertionError(
            f"expected {len(expected_balloons)} balloons in chunk {(cx, cz)}, found {len(balloons)}"
        )

    seen_colours = {}
    for balloon in balloons:
        state = _extract_balloon_state(balloon)
        color = state.get("color")
        if not isinstance(color, str) or color not in BALLOON_COLOURS:
            raise AssertionError(f"invalid balloon colour {color!r}")
        if color in seen_colours:
            raise AssertionError(f"duplicate balloon colour {color!r}; expected distinct colours")
        seen_colours[color] = state

    if set(seen_colours) != set(expected_balloons):
        raise AssertionError(
            f"balloon colours: expected {sorted(expected_balloons)}, got {sorted(seen_colours)}"
        )

    for color, spec in expected_balloons.items():
        state = seen_colours[color]
        expected_pos = spec.get("latched")
        actual_pos = state.get("latched")
        if expected_pos is None:
            if actual_pos is not None:
                raise AssertionError(f"free {color} balloon should have no latched pos, got {actual_pos!r}")
        else:
            expected_compound = {
                "x": Number("i", expected_pos[0]),
                "y": Number("i", expected_pos[1]),
                "z": Number("i", expected_pos[2]),
            }
            if actual_pos != expected_compound:
                raise AssertionError(
                    f"latched {color} balloon: expected {expected_compound!r}, got {actual_pos!r}"
                )
        if spec.get("latched_entity") is not None:
            actual_uuid = state.get("latched_entity")
            if not isinstance(actual_uuid, tuple) or actual_uuid[0] != "i" or len(actual_uuid[1]) != 16:
                raise AssertionError(
                    f"{color} balloon latched_entity must be 4-int UUID array, got {actual_uuid!r}"
                )

    # Verify all 7 registered baby mob IDs are present.
    saved_baby_ids = {e.get("id") for e in entities if e.get("id") in BABY_ENTITY_IDS}
    missing_babies = [bid for bid in expected_babies if bid not in saved_baby_ids]
    if missing_babies:
        raise AssertionError(
            f"entity chunk {(cx, cz)} missing saved baby mobs: {missing_babies}"
        )

    return {"balloons": seen_colours, "babies": sorted(saved_baby_ids)}


def inspect_all_modules_additions_save(save_dir, witness):
    """Verifies Additions entities when all four modules are loaded together."""
    return inspect_additions_save(save_dir, witness, forbidden_namespaces=())


CASES = {
    "additions-balloon-and-babies": Scenario(
        drive=drive_additions,
        inspect_save=inspect_additions_save,
        ticks=200,
        mods=ADDITIONS_ONLY_MODS,
    ),
    "additions-all-modules": Scenario(
        drive=drive_additions,
        inspect_save=inspect_all_modules_additions_save,
        ticks=200,
        mods=ALL_FOUR_MODS,
    ),
}
