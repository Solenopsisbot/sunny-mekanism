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


def _place_pair(command):
    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 4
    source = (x, y, z + 4)
    dest = (x + 5, y, z + 4)
    command("command", f"/fill {x - 2} {y - 1} {z - 1} {x + 7} {y - 1} {z + 7} minecraft:stone")
    command("command", f"/fill {x - 2} {y} {z - 1} {x + 7} {y + 3} {z + 7} minecraft:air")
    # A public frequency still needs an owner to create its manager entry on load.
    frequency = ('component_frequency:{teleporter:{name:"' + PAIR_FREQUENCY
                 + '",security_mode:"public",owner:[I;0,0,0,73]}}')
    # The upgrade output is read-only to menu users. Load it through the component codec.
    upgrade_output = ('component_upgrade:{items:[{container:1b,stored:{'
                      'type:{id:"minecraft:iron_ingot",count:1},amount:2L}}]}')
    for pos in (source, dest):
        a, b, c = pos
        for dx, dy, dz in NORTH_FRAME_OFFSETS:
            command("command", f"/setblock {a+dx} {b+dy} {c+dz} {TELEPORTER_FRAME_BLOCK}")
        payload = frequency + ("," + upgrade_output if pos == source else "")
        command("command", f"/setblock {a} {b} {c} {TELEPORTER_BLOCK}{{{payload}}}")
    command("wait", "10")
    return {"source": source, "dest": dest}


def _drive_travel_pair(command, prior_witness, reopen):
    witness = prior_witness if reopen else _place_pair(command)
    _open_source(command, witness["source"])
    if reopen:
        # Give both menu observers the restored, fully charged pair before entry.
        command("wait", "20")
        command("close")
        _cross_pair(command, witness)
        # A second read-only open checks both live capabilities and tracker words.
        _open_source(command, witness["source"])
    return witness


def _open_source(command, source):
    x, y, z = source
    # Approach from the south, outside the opening and clear of the top frame.
    command("command", f"/tp @s {x + 0.5} {y} {z + 2.5}")
    command("wait", "10")
    command("look-at-block", x, y, z)
    command("wait", "2")
    click = command("interact", x, y, z)["block"]
    if click["pos"] != [x, y, z] or click["block"] != TELEPORTER_BLOCK:
        raise AssertionError(f"missed source teleporter: {click}")


def _cross_pair(command, witness):
    # TileEntityTeleporter.hasFrame(NORTH, true) uses X instead of Y for the
    # paired supports. Keep the floor and clear the two headroom blocks.
    for a, b, c in (witness["source"], witness["dest"]):
        for side in (-1, 1):
            command("command", f"/fill {a+side} {b} {c-3} {a+side} {b} {c} {TELEPORTER_FRAME_BLOCK}")
        command("command", f"/fill {a} {b+1} {c-2} {a} {b+1} {c-1} minecraft:air")
    command("wait", "10")
    x, y, z = witness["source"]
    dx, dy, dz = witness["dest"]
    entry = (x + 0.5, y, z - 1.5)
    # MekanismTeleportEvent.Teleporter targets the bottom center of the first cell.
    exit_pos = (dx + 0.5, dy, dz - 0.5)
    command("command", f"/tp @s {entry[0]} {entry[1]} {entry[2]}")
    for ticks in (10, TELEPORT_DELAY_TICKS + 1):
        command("wait", str(ticks))
        actual = tuple(command("state")["player"]["position"])
        if actual != exit_pos:
            raise AssertionError(f"travel from {entry}: expected {exit_pos}, got {actual}")
    print(f"travel-pair-scenario: crossed {entry} -> {exit_pos}, stayed past cooldown", flush=True)


def verify_teleporter_frequency_and_energy(entity, *, expected_frequency, expected_energy):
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
    if tele.get("security_mode") != "public":
        raise AssertionError(f"invalid teleporter security_mode: {tele.get('security_mode')!r}")

    energy_comp = entity.get("energy_container")
    if not isinstance(energy_comp, dict):
        raise AssertionError(f"teleporter missing energy_container: {entity!r}")
    stored = energy_comp.get("stored")
    if not isinstance(stored, Number) or stored.kind != "q" or stored.value != expected_energy:
        raise AssertionError(
            f"expected energy_container.stored long == {expected_energy}, got {stored!r}"
        )
    control = entity.get("control_type")
    if control != "disabled":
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
            be, expected_frequency=PAIR_FREQUENCY, expected_energy=1_000
        )
        if be["component_frequency"]["teleporter"].get("owner") != ("i", (73).to_bytes(16, "big")):
            raise AssertionError(f"{label}: wrong frequency owner")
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
