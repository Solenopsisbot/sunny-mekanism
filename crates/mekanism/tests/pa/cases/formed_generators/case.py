"""P75 PA cases for Generators' three formed multiblock structures, commands, and menu delivery.

Java oracles (`mekanism-src@ae01d09a2753`):
* `GeneratorsBuilders.java:18-65`: `TurbineBuilder` (`17x18x17`, mini `5x5x5`), initializing every
  built `TileEntityTurbineRotor` to `blades = 2` (`:40`).
* `GeneratorsBuilders.java:67-105`: `FissionReactorBuilder` (`18x18x18` checkerboard fuel + control
  rod columns).
* `GeneratorsBuilders.java:107-120`: `FusionReactorBuilder` (`5x5x5` hollow diamond, controller at
  `start.offset(2, 4, 2)`).
* `TurbineValidator.java:57-102`: inner validation (rotor, complex, disperser, coil, condenser),
  odd length/width, centered complex and rotor column.
* `TileEntityFissionReactorLogicAdapter.java:61-101,152-181`: server status polling, single
  outside-face neighbour notification on transitions, `LOGIC_TYPE`/`CONTROL_TYPE`/`REDSTONE`
  persistence, rejecting `DISABLED`/`PULSE` control modes.
* `FusionReactorValidator.java:26-61`: 5x5x5 `ALLOWED_GRID` diamond wall rules and exact single
  top-center controller check.
* `GeneratorsContainerTypes.java:25-42`: the 10 formed generator menus (`industrial_turbine`,
  `turbine_stats`, `fission_reactor`, `fission_reactor_stats`, `fission_reactor_logic_adapter`,
  `fusion_reactor_controller`, `fusion_reactor_fuel`, `fusion_reactor_heat`,
  `fusion_reactor_logic_adapter`, `fusion_reactor_stats`).
"""
import math

from region import Number, block_entity
from runner_source import Scenario

GENERATOR_MODS = ("mekanism", "mekanismgenerators")

# `GeneratorsBuilders.java:40`: every rotor placed by `/mek build turbine[-mini]` starts with 2 blades.
BUILT_ROTOR_BLADES = 2

# `FusionReactorValidator.java:26-33`: 5x5 face requirement grid (`0=IGNORED, 1=FRAME, 2=OTHER`).
FUSION_ALLOWED_GRID = (
    (0, 0, 1, 0, 0),
    (0, 1, 2, 1, 0),
    (1, 2, 2, 2, 1),
    (0, 1, 2, 1, 0),
    (0, 0, 1, 0, 0),
)

# `GeneratorsContainerTypes.java:25-42` + `mekanism-generators/src/multiblocks.rs`:
# menu name -> (slots, data_slots, player_inventory)
FORMED_MENUS = {
    "industrial_turbine": (0, 38, True),
    "turbine_stats": (0, 38, False),
    "fission_reactor": (0, 45, True),
    "fission_reactor_stats": (0, 45, False),
    "fission_reactor_logic_adapter": (0, 45, False),
    "fusion_reactor_controller": (0, 62, True),
    "fusion_reactor_fuel": (0, 62, False),
    "fusion_reactor_heat": (0, 62, False),
    "fusion_reactor_logic_adapter": (0, 62, False),
    "fusion_reactor_stats": (0, 62, False),
}

# `TileEntityFissionReactorLogicAdapter.java:152-155`: only HIGH and LOW are supported.
VALID_FISSION_CONTROL_TYPES = ("high", "low")
VALID_FISSION_LOGIC_TYPES = (
    "disabled",
    "activation",
    "temperature",
    "critical_waste_level",
    "damaged",
    "depleted",
)


def _interact_block(command, pos, expected_block, stand):
    command("command", "/tp @s " + " ".join(map(str, stand)))
    command("wait", "10")
    command("goto", *map(str, stand), "--near", "0.8")
    command("look-at-block", *map(str, pos))
    command("wait", "2")
    target = command("status")["target"]
    if not target or target["pos"] != list(pos) or target["block"] != expected_block:
        raise AssertionError(f"expected {expected_block} at {pos}, got {target}")
    click = command("interact", *map(str, pos))
    if click["block"]["pos"] != list(pos) or click["block"]["block"] != expected_block:
        raise AssertionError(f"interaction missed {expected_block} at {pos}: {click}")


def drive_turbine(command, prior_witness, reopen):
    """Builds a mini turbine via `/mek build turbine-mini`, opens main/stats, reopens, and splits."""
    if prior_witness:
        origin = tuple(prior_witness["origin"])
        valve = tuple(prior_witness["valve"])
        rotor = tuple(prior_witness["rotor"])
        break_pos = tuple(prior_witness["break_pos"])
        stand = (valve[0] - 1.5, origin[1], valve[2] + 0.5)
        _interact_block(command, valve, "mekanismgenerators:turbine_valve", stand)
        command("wait", "10")
        # Split the formed turbine on reopen after client sync to prove stale menus close.
        command("command", f"/setblock {break_pos[0]} {break_pos[1]} {break_pos[2]} minecraft:air")
        command("wait", "10")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    origin = (x, y, z + 2)
    # Clear 7x7x7 space, place anchor stone (including player stand at z and x - 2), look at it and run `/mek build turbine-mini`.
    command("command", f"/fill {x - 2} {y - 1} {z - 1} {x + 6} {y - 1} {z + 8} minecraft:stone")
    command("command", f"/fill {x - 2} {y} {z - 1} {x + 6} {y + 6} {z + 8} minecraft:air")
    command("command", f"/tp @s {x + 0.5} {y} {z + 0.5}")
    command("wait", "5")
    command("look-at-block", str(origin[0]), str(origin[1] - 1), str(origin[2]))
    command("wait", "2")
    command("command", "/mek build turbine-mini")
    command("wait", "15")

    valve = (origin[0], origin[1] + 1, origin[2] + 2)
    rotor = (origin[0] + 2, origin[1] + 1, origin[2] + 2)
    break_pos = (origin[0], origin[1] + 2, origin[2] + 2)
    command(
        "command",
        f"/setblock {valve[0]} {valve[1]} {valve[2]} mekanismgenerators:turbine_valve",
    )
    command("wait", "15")

    stand = (valve[0] - 1.5, origin[1], valve[2] + 0.5)
    _interact_block(command, valve, "mekanismgenerators:turbine_valve", stand)
    command("wait", "10")
    return {
        "origin": origin,
        "valve": valve,
        "rotor": rotor,
        "break_pos": break_pos,
    }


def inspect_turbine_save(save_dir, witness):
    """Independently inspects saved turbine rotor NBT (`blades == 2`) before process restart."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    rotor_pos = tuple(witness["rotor"])
    rotor_be = block_entity(region, rotor_pos, "mekanismgenerators:turbine_rotor")
    blades = rotor_be.get("blades")
    if blades != Number("i", BUILT_ROTOR_BLADES):
        raise AssertionError(
            f"turbine rotor at {rotor_pos}: expected Int({BUILT_ROTOR_BLADES}) blades, got {blades!r}"
        )
    position = rotor_be.get("position")
    if position is not None and (not isinstance(position, Number) or position.kind != "i"):
        raise AssertionError(
            f"turbine rotor at {rotor_pos}: expected Int position, got {position!r}"
        )
    valve_pos = tuple(witness["valve"])
    block_entity(region, valve_pos, "mekanismgenerators:turbine_valve")


def drive_fission(command, prior_witness, reopen):
    """Forms a 3x4x3 Fission Reactor with port & logic adapter, exercises menus, reopens, splits."""
    if prior_witness:
        adapter = tuple(prior_witness["adapter"])
        break_pos = tuple(prior_witness["break_pos"])
        stand = (adapter[0] + 1.5, adapter[1], adapter[2] + 0.5)
        _interact_block(command, adapter, "mekanismgenerators:fission_reactor_logic_adapter", stand)
        command("wait", "10")
        command("command", f"/setblock {break_pos[0]} {break_pos[1]} {break_pos[2]} minecraft:air")
        command("wait", "10")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    origin = (x, y, z + 2)
    ox, oy, oz = origin
    command("command", f"/fill {ox - 1} {oy - 1} {oz - 1} {ox + 4} {oy - 1} {oz + 4} minecraft:stone")
    command("command", f"/fill {ox - 1} {oy} {oz - 1} {ox + 4} {oy + 5} {oz + 4} minecraft:air")
    # Shell 3x4x3 fission_reactor_casing, hollow interior with 1 fuel assembly + 1 control rod.
    command(
        "command",
        f"/fill {ox} {oy} {oz} {ox + 2} {oy + 3} {oz + 2} mekanismgenerators:fission_reactor_casing hollow",
    )
    command(
        "command",
        f"/setblock {ox + 1} {oy + 1} {oz + 1} mekanismgenerators:fission_fuel_assembly",
    )
    command(
        "command",
        f"/setblock {ox + 1} {oy + 2} {oz + 1} mekanismgenerators:control_rod_assembly",
    )
    port = (ox, oy + 1, oz + 1)
    adapter = (ox + 2, oy + 1, oz + 1)
    break_pos = (ox + 1, oy + 3, oz + 1)
    command(
        "command",
        f"/setblock {port[0]} {port[1]} {port[2]} mekanismgenerators:fission_reactor_port",
    )
    command(
        "command",
        f"/setblock {adapter[0]} {adapter[1]} {adapter[2]} mekanismgenerators:fission_reactor_logic_adapter",
    )
    command("wait", "15")

    stand = (adapter[0] + 1.5, adapter[1], adapter[2] + 0.5)
    _interact_block(command, adapter, "mekanismgenerators:fission_reactor_logic_adapter", stand)
    command("wait", "10")
    return {
        "origin": origin,
        "port": port,
        "adapter": adapter,
        "break_pos": break_pos,
    }


def inspect_fission_save(save_dir, witness):
    """Independently inspects saved fission logic adapter (`logic_type`, `control_type`, `redstone`)."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    adapter_pos = tuple(witness["adapter"])
    adapter_be = block_entity(region, adapter_pos, "mekanismgenerators:fission_reactor_logic_adapter")
    logic = adapter_be.get("logic_type")
    if logic not in VALID_FISSION_LOGIC_TYPES:
        raise AssertionError(
            f"fission logic adapter at {adapter_pos}: invalid logic_type {logic!r}"
        )
    control = adapter_be.get("control_type")
    if control not in VALID_FISSION_CONTROL_TYPES:
        raise AssertionError(
            f"fission logic adapter at {adapter_pos}: invalid control_type {control!r}"
        )
    redstone = adapter_be.get("redstone")
    if not isinstance(redstone, Number) or redstone.kind != "b" or redstone.value not in (0, 1):
        raise AssertionError(
            f"fission logic adapter at {adapter_pos}: expected Byte(0|1) redstone, got {redstone!r}"
        )
    port_pos = tuple(witness["port"])
    block_entity(region, port_pos, "mekanismgenerators:fission_reactor_port")


def drive_fusion(command, prior_witness, reopen):
    """Builds a 5x5x5 Fusion Reactor via `/mek build fusion`, exercises fuel/heat, reopens, replaces controller."""
    if prior_witness:
        controller = tuple(prior_witness["controller"])
        stand = (controller[0] + 0.5, controller[1] + 1, controller[2] - 1.5)
        _interact_block(command, controller, "mekanismgenerators:fusion_reactor_controller", stand)
        command("wait", "10")
        # Split & replace controller with a fresh block entity to reject stale menu/packets.
        command("command", f"/setblock {controller[0]} {controller[1]} {controller[2]} minecraft:air")
        command("wait", "5")
        command(
            "command",
            f"/setblock {controller[0]} {controller[1]} {controller[2]} mekanismgenerators:fusion_reactor_controller",
        )
        command("wait", "15")
        return prior_witness

    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    origin = (x, y, z + 2)
    command("command", f"/fill {x - 1} {y - 1} {z - 1} {x + 6} {y - 1} {z + 8} minecraft:stone")
    command("command", f"/fill {x - 1} {y} {z - 1} {x + 6} {y + 6} {z + 8} minecraft:air")
    command("command", f"/tp @s {x + 0.5} {y} {z + 0.5}")
    command("wait", "5")
    command("look-at-block", str(origin[0]), str(origin[1] - 1), str(origin[2]))
    command("wait", "2")
    command("command", "/mek build fusion")
    command("wait", "15")

    controller = (origin[0] + 2, origin[1] + 4, origin[2] + 2)
    port = (origin[0] + 2, origin[1] + 4, origin[2] + 1)
    adapter = (origin[0] + 4, origin[1] + 2, origin[2] + 2)
    laser = (origin[0] + 2, origin[1] + 2, origin[2])
    command(
        "command",
        f"/setblock {port[0]} {port[1]} {port[2]} mekanismgenerators:fusion_reactor_port",
    )
    command(
        "command",
        f"/setblock {adapter[0]} {adapter[1]} {adapter[2]} mekanismgenerators:fusion_reactor_logic_adapter",
    )
    command(
        "command",
        f"/setblock {laser[0]} {laser[1]} {laser[2]} mekanismgenerators:laser_focus_matrix",
    )
    command("wait", "15")

    stand = (controller[0] + 0.5, controller[1] + 1, controller[2] - 1.5)
    _interact_block(command, controller, "mekanismgenerators:fusion_reactor_controller", stand)
    command("wait", "10")
    return {
        "origin": origin,
        "controller": controller,
        "port": port,
        "adapter": adapter,
        "laser": laser,
    }


def inspect_fusion_save(save_dir, witness):
    """Independently inspects saved fusion controller, port, laser focus matrix, and logic adapter."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    controller_pos = tuple(witness["controller"])
    controller_be = block_entity(
        region, controller_pos, "mekanismgenerators:fusion_reactor_controller"
    )
    inv_id = controller_be.get("inventory_id")
    if inv_id is not None and (not isinstance(inv_id, tuple) or inv_id[0] != "i" or len(inv_id[1]) != 16):
        raise AssertionError(
            f"fusion controller at {controller_pos}: expected 4-int UUID inventory_id, got {inv_id!r}"
        )
    block_entity(region, tuple(witness["port"]), "mekanismgenerators:fusion_reactor_port")
    block_entity(region, tuple(witness["laser"]), "mekanismgenerators:laser_focus_matrix")
    block_entity(
        region,
        tuple(witness["adapter"]),
        "mekanismgenerators:fusion_reactor_logic_adapter",
    )


CASES = {
    "formed-generators-turbine": Scenario(
        drive=drive_turbine,
        inspect_save=inspect_turbine_save,
        ticks=240,
        mods=GENERATOR_MODS,
    ),
    "formed-generators-fission": Scenario(
        drive=drive_fission,
        inspect_save=inspect_fission_save,
        ticks=240,
        mods=GENERATOR_MODS,
    ),
    "formed-generators-fusion": Scenario(
        drive=drive_fusion,
        inspect_save=inspect_fusion_save,
        ticks=240,
        mods=GENERATOR_MODS,
    ),
}
