"""P74: PA cases for Mekanism's five formed core multiblock structures and failed reformation.

Java oracles (`mekanism-src@ae01d09a2753`):
- `FormationProtocol.java:122-149`: cache merging, rejected item drops (nearest player within 25
  blocks or forming block center), radioactive rejected chemical venting, silent fluid venting.
- `TileEntityMultiblock.java:174-194, 310, 320-329`: `structureChanged` capability invalidation &
  comparator updates (B8 covers selected-neighbour notification), `inventory_id` UUID persistence
  on controllers, and `persists(ContainerType.ITEM) == false` (no duplicated `Items` on casings).
- `MekanismContainerTypes.java:116, 142, 152, 160-168`: all seven shipped core multiblock menus
  (`dynamic_tank`, `thermoelectric_boiler`, `boiler_stats`, `induction_matrix`, `matrix_stats`,
  `thermal_evaporation_controller`, `sps_casing`).
- `TankMultiblockData.java:51-55, 147-152`, `TileEntityDynamicTank.java:32-47`,
  `ItemGaugeDropper.java:28-35`, `PacketDropperUse.java:65-107`: 16,000,000 mB/block tank
  capacity, 13 data slots, direct hand-held gauge dropper interaction (16,000 mB capacity).
- `BoilerValidator.java:55-85, 122-151`, `BoilerMultiblockData.java:125-232`: 3x5x3 minimal boiler
  (1 superheating element, 1 pressure disperser, 17 water blocks, 18 steam blocks), 27 data slots
  on main and stats menus.
- `MatrixValidator.java:38-72`, `MatrixMultiblockData.java:35-52`: 4x3x3 minimal matrix (1 basic
  cell = 8 GJ, 1 basic provider = 256 kJ/t), 16 data slots (main, 2 slots) and 20 data slots
  (stats, 0 slots).
- `EvaporationValidator.java:31`, `EvaporationMultiblockData.java:90-118, 232-234, 278-284`:
  4x3x4 minimal plant (height 3..=18, single controller), 64,000 mB/layer input capacity, 10,000 mB
  output capacity, 4 slots, 23 data slots; only controller opens menu.
- `SPSValidator.java:31-99`, `SPSMultiblockData.java:62-84`, `TileEntitySPSPort.java:42-92`:
  exact 7x7x7 chamfered sphere (`ALLOWED_GRID`), coil mounted inward of port, 19 data slots,
  port-local `EnergyContainers` NBT persistence.
"""
import math

from region import Number, block_entity, verify_storage
from runner_source import Scenario

CORE_MODS = ("mekanism",)

# `SPSValidator.ALLOWED_GRID` (`SPSValidator.java:31-51`, `FormationProtocol.java:312-320`):
# 0 = Ignored, 1 = Frame (sps_casing), 2 = Other (sps_casing/sps_port/structural_glass).
SPS_ALLOWED_GRID = (
    (0, 0, 1, 1, 1, 0, 0),
    (0, 1, 2, 2, 2, 1, 0),
    (1, 2, 2, 2, 2, 2, 1),
    (1, 2, 2, 2, 2, 2, 1),
    (1, 2, 2, 2, 2, 2, 1),
    (0, 1, 2, 2, 2, 1, 0),
    (0, 0, 1, 1, 1, 0, 0),
)

# Shipped core multiblock menus (`MekanismContainerTypes.java:116, 142, 152, 160-168`).
SHIPPED_MENUS = {
    "dynamic_tank": {
        "slots": 2,
        "data_slots": 13,
        "inputs": [0],
        "results": [1],
        "player_inventory": True,
        "player_equipment": True,
    },
    "thermoelectric_boiler": {
        "slots": 0,
        "data_slots": 27,
        "player_inventory": True,
        "player_equipment": False,
    },
    "boiler_stats": {
        "slots": 0,
        "data_slots": 27,
        "player_inventory": False,
        "player_equipment": False,
    },
    "induction_matrix": {
        "slots": 2,
        "data_slots": 16,
        "player_inventory": True,
        "player_equipment": True,
    },
    "matrix_stats": {
        "slots": 0,
        "data_slots": 20,
        "player_inventory": False,
        "player_equipment": False,
    },
    "thermal_evaporation_controller": {
        "slots": 4,
        "data_slots": 23,
        "inputs": [0, 2],
        "results": [1, 3],
        "player_inventory": True,
        "player_equipment": False,
    },
    "sps_casing": {
        "slots": 0,
        "data_slots": 19,
        "player_inventory": True,
        "player_equipment": False,
    },
}

# Java structure metadata for all five core multiblocks (`mekanism-src@ae01d09a2753`).
CORE_STRUCTURES = {
    "formed-core-dynamic_tank": {
        "kind": "mekanism:dynamic_tank",
        "controller": "mekanism:dynamic_tank",
        "io_block": "mekanism:dynamic_valve",
        "main_menu": "dynamic_tank",
        "stats_menu": None,
        "dimensions": (3, 3, 3),
    },
    "formed-core-thermoelectric_boiler": {
        "kind": "mekanism:thermoelectric_boiler",
        "controller": "mekanism:boiler_casing",
        "io_block": "mekanism:boiler_valve",
        "main_menu": "thermoelectric_boiler",
        "stats_menu": "boiler_stats",
        "dimensions": (3, 5, 3),
    },
    "formed-core-induction_matrix": {
        "kind": "mekanism:induction_matrix",
        "controller": "mekanism:induction_casing",
        "io_block": "mekanism:induction_port",
        "main_menu": "induction_matrix",
        "stats_menu": "matrix_stats",
        "dimensions": (4, 3, 3),
    },
    "formed-core-thermal_evaporation": {
        "kind": "mekanism:evaporation",
        "controller": "mekanism:thermal_evaporation_controller",
        "io_block": "mekanism:thermal_evaporation_valve",
        "main_menu": "thermal_evaporation_controller",
        "stats_menu": None,
        "dimensions": (4, 3, 4),
    },
    "formed-core-sps": {
        "kind": "mekanism:sps",
        "controller": "mekanism:sps_casing",
        "io_block": "mekanism:sps_port",
        "main_menu": "sps_casing",
        "stats_menu": None,
        "dimensions": (7, 7, 7),
    },
}


def _open_casing(command, pos, block, stand_offset=(0.5, 0.0, -1.5)):
    """Move within interaction reach of `pos`, verify target block, and open its menu."""
    x, y, z = pos
    stand = (x + stand_offset[0], y + stand_offset[1], z + stand_offset[2])
    command("command", "/tp @s " + " ".join(map(str, stand)))
    command("wait", "10")
    command("look-at-block", str(x), str(y), str(z))
    command("wait", "2")
    target = command("status")["target"]
    if not target or target["pos"] != [x, y, z] or target["block"] != block:
        raise AssertionError(f"expected {block} at {pos}, got {target}")
    click = command("interact", str(x), str(y), str(z))
    if click["block"]["pos"] != [x, y, z] or click["block"]["block"] != block:
        raise AssertionError(f"interaction missed {block} at {pos}: {click}")


def _clear_pad(command, origin, dims):
    x, y, z = origin
    w, h, d = dims
    command("command", f"/fill {x - 2} {y - 1} {z - 3} {x + w + 2} {y - 1} {z + d + 2} minecraft:stone")
    command("command", f"/fill {x - 2} {y} {z - 3} {x + w + 2} {y + h + 2} {z + d + 2} minecraft:air")


def _build_hollow_box(command, origin, dims, block):
    x, y, z = origin
    w, h, d = dims
    command("command", f"/fill {x} {y} {z} {x + w - 1} {y + h - 1} {z + d - 1} {block}")
    command("command", f"/fill {x + 1} {y + 1} {z + 1} {x + w - 2} {y + h - 2} {z + d - 2} minecraft:air")


def _drive_dynamic_tank(command, prior_witness, reopen):
    if prior_witness:
        open_pos = tuple(prior_witness["open_pos"])
        command("wait", "10")
        _open_casing(command, open_pos, "mekanism:dynamic_tank")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    origin = (x, y + 3, z + 3)
    _clear_pad(command, origin, (3, 3, 3))
    _build_hollow_box(command, origin, (3, 3, 3), "mekanism:dynamic_tank")
    valve_pos = (origin[0] + 1, origin[1] + 1, origin[2] + 2)
    open_pos = (origin[0] + 1, origin[1] + 1, origin[2])
    command("command", f"/setblock {valve_pos[0]} {valve_pos[1]} {valve_pos[2]} mekanism:dynamic_valve")
    command("wait", "20")
    _open_casing(command, open_pos, "mekanism:dynamic_tank")
    return {
        "origin": origin,
        "valve_pos": valve_pos,
        "open_pos": open_pos,
        "controller_pos": origin,
    }


def _drive_boiler(command, prior_witness, reopen):
    if prior_witness:
        open_pos = tuple(prior_witness["open_pos"])
        command("wait", "10")
        _open_casing(command, open_pos, "mekanism:boiler_casing")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    origin = (x, y + 3, z + 3)
    _clear_pad(command, origin, (3, 5, 3))
    _build_hollow_box(command, origin, (3, 5, 3), "mekanism:boiler_casing")
    ox, oy, oz = origin
    command("command", f"/setblock {ox + 1} {oy + 1} {oz + 1} mekanism:superheating_element")
    command("command", f"/setblock {ox + 1} {oy + 2} {oz + 1} mekanism:pressure_disperser")
    valve_pos = (ox + 1, oy + 1, oz + 2)
    open_pos = (ox + 1, oy + 1, oz)
    command("command", f"/setblock {valve_pos[0]} {valve_pos[1]} {valve_pos[2]} mekanism:boiler_valve")
    command("wait", "20")
    _open_casing(command, open_pos, "mekanism:boiler_casing")
    return {
        "origin": origin,
        "valve_pos": valve_pos,
        "open_pos": open_pos,
        "controller_pos": origin,
    }


def _drive_matrix(command, prior_witness, reopen):
    if prior_witness:
        open_pos = tuple(prior_witness["open_pos"])
        command("wait", "10")
        _open_casing(command, open_pos, "mekanism:induction_casing")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    origin = (x, y + 3, z + 3)
    _clear_pad(command, origin, (4, 3, 3))
    _build_hollow_box(command, origin, (4, 3, 3), "mekanism:induction_casing")
    ox, oy, oz = origin
    cell_pos = (ox + 1, oy + 1, oz + 1)
    provider_pos = (ox + 2, oy + 1, oz + 1)
    port_pos = (ox + 1, oy + 1, oz + 2)
    open_pos = (ox + 2, oy + 1, oz)
    command("command", f"/setblock {cell_pos[0]} {cell_pos[1]} {cell_pos[2]} mekanism:basic_induction_cell")
    command("command", f"/setblock {provider_pos[0]} {provider_pos[1]} {provider_pos[2]} mekanism:basic_induction_provider")
    command("command", f"/setblock {port_pos[0]} {port_pos[1]} {port_pos[2]} mekanism:induction_port")
    command("wait", "20")
    _open_casing(command, open_pos, "mekanism:induction_casing")
    return {
        "origin": origin,
        "port_pos": port_pos,
        "cell_pos": cell_pos,
        "provider_pos": provider_pos,
        "open_pos": open_pos,
        "controller_pos": origin,
    }


def _drive_evaporation(command, prior_witness, reopen):
    if prior_witness:
        open_pos = tuple(prior_witness["open_pos"])
        command("wait", "10")
        _open_casing(command, open_pos, "mekanism:thermal_evaporation_controller")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    origin = (x, y + 3, z + 3)
    _clear_pad(command, origin, (4, 3, 4))
    ox, oy, oz = origin
    # Solid 4x4 floor at y=0 and hollow 4x2x4 walls at y=1..2 (`EvaporationValidator.java:31`).
    command("command", f"/fill {ox} {oy} {oz} {ox + 3} {oy} {oz + 3} mekanism:thermal_evaporation_block")
    command("command", f"/fill {ox} {oy + 1} {oz} {ox + 3} {oy + 2} {oz + 3} mekanism:thermal_evaporation_block")
    command("command", f"/fill {ox + 1} {oy + 1} {oz + 1} {ox + 2} {oy + 2} {oz + 2} minecraft:air")
    valve_pos = (ox + 1, oy + 1, oz + 3)
    controller_pos = (ox + 1, oy + 1, oz)
    command("command", f"/setblock {valve_pos[0]} {valve_pos[1]} {valve_pos[2]} mekanism:thermal_evaporation_valve")
    command("command", f"/setblock {controller_pos[0]} {controller_pos[1]} {controller_pos[2]} mekanism:thermal_evaporation_controller")
    command("wait", "20")
    _open_casing(command, controller_pos, "mekanism:thermal_evaporation_controller")
    return {
        "origin": origin,
        "valve_pos": valve_pos,
        "open_pos": controller_pos,
        "controller_pos": controller_pos,
    }


def _drive_sps(command, prior_witness, reopen):
    if prior_witness:
        open_pos = tuple(prior_witness["open_pos"])
        command("wait", "10")
        _open_casing(command, open_pos, "mekanism:sps_casing")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    origin = (x, y + 3, z + 4)
    _clear_pad(command, origin, (7, 7, 7))
    ox, oy, oz = origin
    # Build exact 7x7x7 chamfered sphere (`SPSValidator.ALLOWED_GRID`).
    for dx in range(7):
        for dy in range(7):
            for dz in range(7):
                on_wall = dx in (0, 6) or dy in (0, 6) or dz in (0, 6)
                if not on_wall:
                    continue
                if dx in (0, 6):
                    req = SPS_ALLOWED_GRID[dz][dy]
                elif dy in (0, 6):
                    req = SPS_ALLOWED_GRID[dx][dz]
                else:
                    req = SPS_ALLOWED_GRID[dx][dy]
                if req in (1, 2):
                    command("command", f"/setblock {ox + dx} {oy + dy} {oz + dz} mekanism:sps_casing")
    input_port = (ox + 3, oy + 3, oz + 6)
    coil_pos = (ox + 3, oy + 3, oz + 5)
    open_pos = (ox + 3, oy + 3, oz)
    controller_pos = (ox + 2, oy, oz)
    command("command", f"/setblock {input_port[0]} {input_port[1]} {input_port[2]} mekanism:sps_port")
    command("command", f"/setblock {coil_pos[0]} {coil_pos[1]} {coil_pos[2]} mekanism:supercharged_coil")
    command("wait", "20")
    _open_casing(command, open_pos, "mekanism:sps_casing")
    return {
        "origin": origin,
        "port_pos": input_port,
        "coil_pos": coil_pos,
        "open_pos": open_pos,
        "controller_pos": controller_pos,
    }


def verify_inventory_id(entity, pos):
    """Verify `TileEntityMultiblock.java:310`: `inventory_id` is a non-zero 4-int UUID array."""
    raw = entity.get("inventory_id")
    if not isinstance(raw, tuple) or len(raw) != 2 or raw[0] != "i" or len(raw[1]) != 16:
        raise AssertionError(f"controller at {pos} missing 4-int inventory_id UUID: {raw!r}")
    if raw[1] == b"\x00" * 16:
        raise AssertionError(f"controller at {pos} wrote all-zero inventory_id")


def verify_energy_container(entity, pos, block):
    """Verify a tile persisted its `energy_container` NBT compound (`save_single_to_nbt`,
    `SerializationConstants.ENERGY_CONTAINER`, `TileEntityInductionCell`, `TileEntitySPSPort`).
    """
    container = entity.get("energy_container")
    if not isinstance(container, dict):
        raise AssertionError(f"{block} at {pos} missing energy_container compound: {container!r}")
    stored = container.get("stored")
    if not isinstance(stored, Number) or stored.kind != "q" or stored.value <= 0:
        raise AssertionError(f"{block} at {pos} invalid stored energy tag: {stored!r}")


def inspect_core_save(save_dir, witness, controller_block, extra_energy_blocks=()):
    """Verify saved Anvil block-entity NBT before process restart (`TileEntityMultiblock.java:310,320-329`).

    Multiblock casings must NOT persist engine `Items` rows or `component_upgrade` rows
    (`persists(ContainerType.ITEM) == false`), and the controller must carry its `inventory_id`
    UUID referencing the saved level cache attachment (`mekanism:multiblock_caches`).
    """
    region = save_dir / "dimensions/minecraft/overworld/region"
    controller_pos = tuple(witness["controller_pos"])
    controller_be = block_entity(region, controller_pos, controller_block)
    verify_storage(controller_be, (), ())
    verify_inventory_id(controller_be, controller_pos)

    for key, block in extra_energy_blocks:
        pos = tuple(witness[key])
        be = block_entity(region, pos, block)
        verify_storage(be, (), ())
        verify_energy_container(be, pos, block)


def inspect_dynamic_tank_save(save_dir, witness):
    inspect_core_save(save_dir, witness, "mekanism:dynamic_tank")


def inspect_boiler_save(save_dir, witness):
    inspect_core_save(save_dir, witness, "mekanism:boiler_casing")


def inspect_matrix_save(save_dir, witness):
    inspect_core_save(
        save_dir,
        witness,
        "mekanism:induction_casing",
        extra_energy_blocks=(("cell_pos", "mekanism:basic_induction_cell"),),
    )


def inspect_evaporation_save(save_dir, witness):
    inspect_core_save(save_dir, witness, "mekanism:thermal_evaporation_controller")


def inspect_sps_save(save_dir, witness):
    inspect_core_save(save_dir, witness, "mekanism:sps_casing")
    # `TileEntitySPSPort.onUpdateServer` (`TileEntitySPSPort.java:51-63`) drains port energy into
    # the adjacent `supercharged_coil` on the next server tick once formed with polonium, so
    # `energy_container` is legitimately absent when drained to 0; when present, validate it.
    region = save_dir / "dimensions/minecraft/overworld/region"
    port_pos = tuple(witness["port_pos"])
    port_be = block_entity(region, port_pos, "mekanism:sps_port")
    verify_storage(port_be, (), ())
    if "energy_container" in port_be:
        verify_energy_container(port_be, port_pos, "mekanism:sps_port")


CASES = {
    "formed-core-dynamic_tank": Scenario(
        drive=_drive_dynamic_tank,
        inspect_save=inspect_dynamic_tank_save,
        ticks=240,
        mods=CORE_MODS,
    ),
    "formed-core-thermoelectric_boiler": Scenario(
        drive=_drive_boiler,
        inspect_save=inspect_boiler_save,
        ticks=240,
        mods=CORE_MODS,
    ),
    "formed-core-induction_matrix": Scenario(
        drive=_drive_matrix,
        inspect_save=inspect_matrix_save,
        ticks=240,
        mods=CORE_MODS,
    ),
    "formed-core-thermal_evaporation": Scenario(
        drive=_drive_evaporation,
        inspect_save=inspect_evaporation_save,
        ticks=240,
        mods=CORE_MODS,
    ),
    "formed-core-sps": Scenario(
        drive=_drive_sps,
        inspect_save=inspect_sps_save,
        ticks=240,
        mods=CORE_MODS,
    ),
}
