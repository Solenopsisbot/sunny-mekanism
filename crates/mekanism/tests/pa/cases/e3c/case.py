"""E3c on the PA runner: Electric Pump, reversible Rotary Condensentrator, and all eight layouts.

Java's handler order is `MekanismTileContainer.addSlots` (the upgrade window at the menu's first
two positions, `MekanismTileContainer.java:77-89`) followed by each machine's own
`getInitialInventory` (`mekanism-src@ae01d09a2753`):

| block | handlers |
|---|---|
| `TileEntityElectricPump.java:136-141` | 0 fluid drain (28,20), 1 output (28,51), 2 charging (143,35) |
| `TileEntityRotaryCondensentrator.java:192-201` | 0 gas rotary (5,25), 1 gas output (5,56), 2 fluid rotary (155,25), 3 fluid output (155,56), 4 charging (155,5) |
| `TileEntityElectrolyticSeparator.java:209-218` | 0 fluid fill (26,35), 1 left gas drain (59,52), 2 right gas drain (101,52), 3 charging (143,35) |
| `TileEntityPressurizedReactionChamber.java:172-181` | 0 item input (54,40), 1 item output (116,40), 2 charging (141,22) |
| `TileEntityFluidicPlenisher.java:115-120` | 0 fluid fill (28,20), 1 output (28,51), 2 charging (143,35) |
| `TileEntitySolarNeutronActivator.java:127-135` | 0 gas fill (5,56), 1 gas drain (155,56) |
| `TileEntityAntiprotonicNucleosynthesizer.java:151-161` | 0 gas container (6,69), 1 item input (26,40), 2 item output (152,40), 3 charging (173,69) |
| `TileEntityDimensionalStabilizer.java:85-88` | 0 charging (143,35) |

`test_e3c.py` checks these rows against that Java table, against all eight shipped menu JSON
files, and against the independent Anvil region verifier (`region.verify_storage`), so any
handler-index, component-index, or component-patch drift fails without a game.
"""
from region import Number, handler, upgrade
from runner_source import Case

# `TileComponentUpgrade.java:257-262`: input at component index 0, output at component index 1.
UPGRADES = (upgrade(0, "minecraft:iron_ingot", 2), upgrade(1, "minecraft:iron_ingot", 4))

# Distinct component patches carried by the Rotary Condensentrator canary across mode switches and
# save/reopen (`minecraft:custom_data` preserves exact NBT integer widths).
ROTARY_GAS_OUT_PATCH = {"minecraft:custom_data": {"rotary": "gas_out", "rev": Number("i", 1)}}
ROTARY_FLUID_OUT_PATCH = {"minecraft:custom_data": {"rotary": "fluid_out", "rev": Number("i", 3)}}
ROTARY_UPGRADE_OUT_PATCH = {
    "minecraft:custom_data": {"window": "upgrade_out", "slot": Number("b", 1)}
}


def setup_pump_source(command, pos, reopen):
    """Places a water source block directly underneath the pump on first open.

    `TileEntityElectricPump.java:205` sucks `worldPosition.relative(Direction.DOWN)` every
    `BASE_TICKS_REQUIRED = 19` ticks; placing water at `(x, y - 1, z)` lets real pump ticks fill
    `fluidTank` before the observer supplies a bucket through the `Top` `ITEMS` capability between
    pump ticks.
    """
    if not reopen:
        x, y, z = pos
        command("command", f"/setblock {x} {y - 1} {z} minecraft:water")
        command("wait", "2")


# Live canary 1: `mekanism:electric_pump` (`TileEntityElectricPump.java:83,136-141,427-433`).
# Real pump ticks pump water from below (`BASE_TICKS_REQUIRED = 19`); between real pump ticks, a
# hopper supplies `minecraft:bucket` to the `Top` sided `ITEMS` projection (handler 0,
# `FluidInventorySlot.drain`). After an aborted transaction rollback and committed bucket supply +
# aborted tick rollback and committed bucket-fill tick, handler 1 (`outputSlot`, menu slot 3) holds
# `minecraft:water_bucket` × 1 while upgrade output stays independently at component index 1
# (`minecraft:iron_ingot` × 3).
PUMP = Case(
    "mekanism:electric_pump",
    (handler(1, "minecraft:water_bucket", 1),),
    (upgrade(1, "minecraft:iron_ingot", 3),),
    after_open=setup_pump_source,
    ticks=200,
)

# Live canary 2: `mekanism:rotary_condensentrator`
# (`TileEntityRotaryCondensentrator.java:132,192-201,223-245`).
# Starts in default mode (`false`, condensentrating: chemical -> fluid) with occupied output
# indices 1 (`gasOutputSlot`, menu slot 3) and 3 (`fluidOutputSlot`, menu slot 5) carrying distinct
# `minecraft:custom_data` patches, plus independent upgrade output at component index 1 with its
# own component patch. Switches mode (`false -> true -> false -> true`) and exercises sided `ITEMS`
# projection + aborted extraction rollback; both patched outputs, the patched upgrade output, and
# `mode = true` persist across save/reopen.
ROTARY = Case(
    "mekanism:rotary_condensentrator",
    (
        handler(1, "minecraft:iron_ingot", 2, ROTARY_GAS_OUT_PATCH),
        handler(3, "minecraft:bucket", 2, ROTARY_FLUID_OUT_PATCH),
    ),
    (upgrade(1, "minecraft:iron_ingot", 3, ROTARY_UPGRADE_OUT_PATCH),),
    ticks=200,
)

CASES = {
    "e3c-pump": PUMP,
    "e3c-rotary": ROTARY,
    # All eight shipped E3c layout variants from `crates/mekanism/src/content/e3c.rs::MACHINE_TILES`.
    # Energy stays uncharged so nothing processes; each seeds distinct sentinels across every
    # non-charging handler in Java's `getInitialInventory` order.
    # `TileEntityElectricPump.java:136-141`: fluid drain 0, output 1 (energy 2 unseeded).
    "e3c-electric_pump": Case(
        "mekanism:electric_pump",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 2),
        ),
        UPGRADES,
    ),
    # `TileEntityRotaryCondensentrator.java:192-201`: gas input 0, gas output 1, fluid input 2,
    # fluid output 3 (energy 4 unseeded).
    "e3c-rotary_condensentrator": Case(
        "mekanism:rotary_condensentrator",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 2),
            handler(2, "minecraft:dirt", 3),
            handler(3, "minecraft:bucket", 4),
        ),
        UPGRADES,
    ),
    # `TileEntityElectrolyticSeparator.java:209-218`: fluid fill 0, left gas drain 1, right gas
    # drain 2 (energy 3 unseeded).
    "e3c-electrolytic_separator": Case(
        "mekanism:electrolytic_separator",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:coal", 2),
            handler(2, "minecraft:iron_ingot", 3),
        ),
        UPGRADES,
    ),
    # `TileEntityPressurizedReactionChamber.java:172-181`: item input 0, item output 1 (energy 2
    # unseeded).
    "e3c-pressurized_reaction_chamber": Case(
        "mekanism:pressurized_reaction_chamber",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 2),
        ),
        UPGRADES,
    ),
    # `TileEntityFluidicPlenisher.java:115-120`: fluid fill 0, output 1 (energy 2 unseeded).
    "e3c-fluidic_plenisher": Case(
        "mekanism:fluidic_plenisher",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:bucket", 2),
        ),
        UPGRADES,
    ),
    # `TileEntitySolarNeutronActivator.java:127-135`: gas fill 0, gas drain 1 (no energy slot).
    "e3c-solar_neutron_activator": Case(
        "mekanism:solar_neutron_activator",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 2),
        ),
        UPGRADES,
    ),
    # `TileEntityAntiprotonicNucleosynthesizer.java:151-161`: gas container 0 BEFORE item input 1,
    # followed by item output 2 (energy 3 unseeded); distinct items/counts catch any 0<->1 swap.
    "e3c-antiprotonic_nucleosynthesizer": Case(
        "mekanism:antiprotonic_nucleosynthesizer",
        (
            handler(0, "minecraft:coal", 1),
            handler(1, "minecraft:iron_ore", 2),
            handler(2, "minecraft:iron_ingot", 3),
        ),
        UPGRADES,
    ),
    # `TileEntityDimensionalStabilizer.java:85-88`: sole handler 0 is the energy charging slot,
    # left unseeded so nothing discharges while the 3-slot menu and upgrade window persist.
    "e3c-dimensional_stabilizer": Case(
        "mekanism:dimensional_stabilizer",
        (),
        UPGRADES,
    ),
}
