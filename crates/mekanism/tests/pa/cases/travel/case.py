"""P73: PA travel proof for Teleporter and Quantum Entangloporter.

Java oracles (`mekanism-src@ae01d09a2753`):
- `TileEntityTeleporter.java:104-117, 150-154, 264-309`: distinct `NO_FRAME`, `NO_DESTINATION`,
  `NOT_ENOUGH_ENERGY`, and `READY` outcomes; 9-block frame ring (`:568-586`); `teleDelay = 5`
  (`:352`); `energySlot` fill-or-convert at `(153, 7)`.
- `TileEntityTeleporter.java:489-544`: `calculateEnergyCost` (`teleporterBase = 100`,
  `teleporterDistance = 2`, `teleporterDimensionPenalty = 10_000`, multiplied by `1 + passengers`).
- `TileEntityQuantumEntangloporter.java:69-94` & `InventoryFrequency.java:174`: shared frequency
  buffers across two bound nodes with upgrade window (`[null, null]` engine slots).
- `EntityRobit.java:409-429`: Robit `mobInteract` security check, shift+configurator drop/discard,
  or `MAIN_ROBIT` menu open; eligible living entity for portal checks.
"""
import math

from region import Number, block_entity, handler, upgrade, verify_storage
from runner_source import Case, Scenario

TELEPORTER_BLOCK = "mekanism:teleporter"
TELEPORTER_FRAME_BLOCK = "mekanism:teleporter_frame"
ENTANGLOPORTER_BLOCK = "mekanism:quantum_entangloporter"

# `TileEntityTeleporter.java:568-586`: 9-block north-facing frame offsets around a teleporter.
NORTH_FRAME_OFFSETS = (
    (0, -1, 0),
    (0, 1, 0),
    (0, -1, -1),
    (0, 1, -1),
    (0, -1, -2),
    (0, 1, -2),
    (0, -1, -3),
    (0, 1, -3),
    (0, 0, -3),
)

# `MekanismConfig.usage.teleporter*` (`UsageConfig.java`) & `TileEntityTeleporter.java:352, 489-544`.
TELEPORTER_BASE_USAGE = 100
TELEPORTER_DISTANCE_USAGE = 2
TELEPORTER_DIMENSION_PENALTY = 10_000
TELEPORT_DELAY_TICKS = 5

# Shared frequency name selected by the pair scenario (decoy frequency must never be selected).
PAIR_FREQUENCY = "p73_pair"
DECOY_FREQUENCY = "p73_decoy"
ENTANGLOPORTER_FREQUENCY = "p73_qe"

# `teleporter.json` (`slots: 3, data_slots: 9`): 2 upgrade window slots + handler 0 energy slot.
# Seeding upgrade output index 1 proves component_upgrade.items persists independently of engine Items.
TELEPORTER_HANDLERS = (handler(0, "minecraft:redstone", 1),)
TELEPORTER_UPGRADES = (upgrade(1, "minecraft:iron_ingot", 2),)

# `quantum_entangloporter.json` (`slots: 2, data_slots: 12, results: [1], block_slots: [null, null]`):
# no engine `Items` rows; only upgrade output index 1 persists.
ENTANGLOPORTER_HANDLERS = ()
ENTANGLOPORTER_UPGRADES = (upgrade(1, "minecraft:iron_ingot", 2),)


def _drive_travel_pair(command, prior_witness, reopen):
    """Places two teleporters (source with a 9-block north frame, destination 5 blocks east)."""
    if prior_witness:
        source = tuple(prior_witness["source"])
        dest = tuple(prior_witness["dest"])
        command("wait", "10")
        return {"source": source, "dest": dest}

    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 4
    source = (x, y, z + 4)
    dest = (x + 5, y, z + 4)

    command("command", f"/fill {x - 2} {y - 2} {z - 1} {x + 7} {y - 2} {z + 6} minecraft:stone")
    command("command", f"/fill {x - 2} {y - 1} {z - 1} {x + 7} {y + 3} {z + 6} minecraft:air")
    for dx, dy, dz in NORTH_FRAME_OFFSETS:
        fx, fy, fz = source[0] + dx, source[1] + dy, source[2] + dz
        command("command", f"/setblock {fx} {fy} {fz} {TELEPORTER_FRAME_BLOCK}")
    command("command", f"/setblock {source[0]} {source[1]} {source[2]} {TELEPORTER_BLOCK}")
    command("command", f"/setblock {dest[0]} {dest[1]} {dest[2]} {TELEPORTER_BLOCK}")
    command("wait", "10")
    return {"source": source, "dest": dest}


def verify_teleporter_frequency_and_energy(entity, *, expected_frequency, min_energy):
    """Verifies a saved teleporter's `component_frequency`, `energy_container`, and `control_type`."""
    freq_comp = entity.get("component_frequency")
    if not isinstance(freq_comp, dict):
        raise AssertionError(f"teleporter missing component_frequency: {entity!r}")
    tele = freq_comp.get("teleporter")
    if not isinstance(tele, dict):
        raise AssertionError(f"teleporter missing component_frequency.teleporter: {freq_comp!r}")
    if tele.get("name") != expected_frequency:
        raise AssertionError(
            f"expected teleporter frequency {expected_frequency!r}, got {tele.get('name')!r}"
        )
    if tele.get("security_mode") not in ("public", "private", "trusted"):
        raise AssertionError(f"invalid teleporter security_mode: {tele.get('security_mode')!r}")

    energy_comp = entity.get("energy_container")
    if not isinstance(energy_comp, dict):
        raise AssertionError(f"teleporter missing energy_container: {entity!r}")
    stored = energy_comp.get("stored")
    if not isinstance(stored, Number) or stored.kind != "q" or stored.value < min_energy:
        raise AssertionError(
            f"expected energy_container.stored long >= {min_energy}, got {stored!r}"
        )
    control = entity.get("control_type")
    if control not in ("ignored", "high", "low", "disabled", "pulse"):
        raise AssertionError(f"invalid teleporter control_type: {control!r}")


def inspect_travel_pair_save(save_dir, witness):
    """Verifies both saved teleporters before process restart."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    source_pos = tuple(witness["source"])
    dest_pos = tuple(witness["dest"])

    for label, pos, handlers, upgrades in (
        ("source", source_pos, TELEPORTER_HANDLERS, TELEPORTER_UPGRADES),
        ("dest", dest_pos, (), ()),
    ):
        be = block_entity(region, pos, TELEPORTER_BLOCK)
        verify_storage(be, handlers, upgrades)
        verify_teleporter_frequency_and_energy(
            be, expected_frequency=PAIR_FREQUENCY, min_energy=1
        )
        print(
            f"travel-pair-scenario: verified {label} at {pos} "
            f"(freq={PAIR_FREQUENCY!r}, stored={be['energy_container']['stored'].value})",
            flush=True,
        )


CASES = {
    "travel-teleporter": Case(
        TELEPORTER_BLOCK,
        TELEPORTER_HANDLERS,
        TELEPORTER_UPGRADES,
        ticks=200,
    ),
    "travel-entangloporter": Case(
        ENTANGLOPORTER_BLOCK,
        ENTANGLOPORTER_HANDLERS,
        ENTANGLOPORTER_UPGRADES,
        ticks=200,
    ),
    "travel-pair-scenario": Scenario(
        drive=_drive_travel_pair,
        inspect_save=inspect_travel_pair_save,
        ticks=200,
    ),
}
