"""P79: PA cases for Mekanism's laser, laser amplifier, and laser tractor beam.

Java oracles (`mekanism-src@ae01d09a2753`):
- `TileEntityBasicLaser.java:127-331, 379-415`: beam clip, nearest-first entity sort, shield
  blocking, armor dissipation/refraction, receptor transfer, block digging.
- `TileEntityLaser.java:12-33`: fires `energyPerTick` (default 20 J/tick), `BACK_ONLY` energy.
- `TileEntityLaserAmplifier.java:68-124, 190-205`: `LASER_RECEPTOR`, delay counter, clamped
  `[minThreshold, maxThreshold]`, `RedstoneOutput` (`off`/`entity_detection`/`energy_contents`).
- `TileEntityLaserTractorBeam.java:62-78, 115-175`: `LASER_RECEPTOR`, 27 `OutputInventorySlot`s
  (9x3), item entity collection, block drop collection with overflow at `pos + facing * 2`,
  XP containment upgrade (`mekanism:xp_containment`) saved under `experience`.
"""
import math

from region import Number, block_entity, handler, upgrade, verify_storage
from runner_source import Case, Scenario

LASER_BLOCK = "mekanism:laser"
AMPLIFIER_BLOCK = "mekanism:laser_amplifier"
TRACTOR_BEAM_BLOCK = "mekanism:laser_tractor_beam"

# `TileEntityLaserTractorBeam.java:70-76`: 9 columns x 3 rows = 27 output collector slots.
TRACTOR_SLOTS = 27

# Expected saved rows after first-open collection in `laser-tractor-beam`:
# slot 0 holds 64 stone, slot 1 holds 6 iron ingots,
# and upgrade window output slot 1 holds 1 iron ingot; no extra/duplicated rows appear across reopen.
TRACTOR_HANDLERS = (
    handler(0, "minecraft:stone", 64),
    handler(1, "minecraft:iron_ingot", 6),
)
TRACTOR_UPGRADES = (upgrade(1, "minecraft:iron_ingot", 1),)

# Amplifier has 0 inventory slots (`laser_amplifier.json`: `slots: 0, data_slots: 10`).
AMPLIFIER_HANDLERS = ()
AMPLIFIER_UPGRADES = ()


def _open_tractor(command, tractor):
    x, y, z = tractor
    command("command", f"/tp @s {x + 0.5} {y} {z - 1.5}")
    command("wait", "10")
    command("look-at-block", *map(str, tractor))
    command("wait", "2")
    click = command("interact", *map(str, tractor))["block"]
    if click["pos"] != list(tractor) or click["block"] != TRACTOR_BEAM_BLOCK:
        raise AssertionError(f"missed tractor at {tractor}: {click}")


def _drive_beam_scenario(command, prior_witness, reopen):
    """Places a Laser -> Amplifier -> Tractor Beam chain facing East on first open and reopens."""
    if prior_witness:
        origin = tuple(prior_witness["origin"])
        amp = tuple(prior_witness["amplifier"])
        tractor = tuple(prior_witness["tractor"])
        _open_tractor(command, tractor)
        return {"origin": origin, "amplifier": amp, "tractor": tractor}

    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    origin = (x, y, z + 2)
    amp = (x + 3, y, z + 2)
    tractor = (x + 6, y, z + 2)

    command("command", f"/fill {x - 1} {y - 1} {z} {x + 9} {y - 1} {z + 4} minecraft:stone")
    command("command", f"/fill {x - 1} {y} {z} {x + 9} {y + 3} {z + 4} minecraft:air")
    command("command", f"/setblock {origin[0]} {origin[1]} {origin[2]} {LASER_BLOCK}[facing=east]")
    command("command", f"/setblock {amp[0]} {amp[1]} {amp[2]} {AMPLIFIER_BLOCK}[facing=east]")
    command(
        "command",
        f"/setblock {tractor[0]} {tractor[1]} {tractor[2]} {TRACTOR_BEAM_BLOCK}[facing=east]",
    )
    # Stop the beam just beyond both pickups, inside the cleared area.
    command("command", f"/setblock {x + 9} {y} {z + 2} minecraft:bedrock")
    _open_tractor(command, tractor)
    return {"origin": origin, "amplifier": amp, "tractor": tractor}


def inspect_beam_save(save_dir, witness):
    """Verifies saved region data for the amplifier and tractor beam before process restart."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    amp_pos = tuple(witness["amplifier"])
    tractor_pos = tuple(witness["tractor"])

    amp_be = block_entity(region, amp_pos, AMPLIFIER_BLOCK)
    if amp_be.get("output_mode") not in ("off", "entity_detection", "energy_contents"):
        raise AssertionError(
            f"amplifier at {amp_pos} missing valid output_mode: {amp_be.get('output_mode')!r}"
        )
    for key in ("min", "max", "time"):
        value = amp_be.get(key)
        if not isinstance(value, Number) or value.kind != "i":
            raise AssertionError(f"amplifier at {amp_pos} missing int {key!r}: {value!r}")

    tractor_be = block_entity(region, tractor_pos, TRACTOR_BEAM_BLOCK)
    verify_storage(tractor_be, TRACTOR_HANDLERS, TRACTOR_UPGRADES)
    xp = tractor_be.get("experience")
    if not isinstance(xp, Number) or xp.kind != "i" or xp.value < 0:
        raise AssertionError(f"tractor beam at {tractor_pos} invalid experience tag: {xp!r}")


CASES = {
    "laser-tractor-beam": Case(
        TRACTOR_BEAM_BLOCK,
        TRACTOR_HANDLERS,
        TRACTOR_UPGRADES,
        ticks=200,
    ),
    "laser-amplifier": Case(
        AMPLIFIER_BLOCK,
        AMPLIFIER_HANDLERS,
        AMPLIFIER_UPGRADES,
        ticks=200,
    ),
    "laser-beam-scenario": Scenario(
        drive=_drive_beam_scenario,
        inspect_save=inspect_beam_save,
        ticks=200,
    ),
}
