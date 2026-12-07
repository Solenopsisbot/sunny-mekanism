"""E3d on the PA runner: utility-family canaries and all eight shipped layout variants.

Java's handler order is `MekanismTileContainer.addSlots` (the upgrade window at the menu's first
two positions ONLY for tiles with `AttributeUpgradeSupport`, `MekanismTileContainer.java:71-89`)
followed by each machine's own `getInitialInventory` (`mekanism-src@ae01d09a2753`):

| block | upgrades | handlers |
|---|---|---|
| `TileEntitySeismicVibrator.java:56-59` | none | 0 charging (143,35) |
| `TileEntityNutritionalLiquifier.java:156-167` | yes (2) | 0 input (26,36), 1 output (110,36), 2 fluid fill (155,25), 3 container output (155,56), 4 charging (155,5) |
| `TileEntityOredictionificator.java:66-71` | none | 0 input (56,115), 1 output (164,115) |
| `TileEntityResistiveHeater.java:86-89` | yes (2) | 0 charging (15,35) |
| `TileEntityFuelwoodHeater.java:56-59` | none | 0 fuel (15,29) |
| `TileEntityPigmentExtractor.java:123-130` | yes (2) | 0 input (26,36), 1 chemical drain (152,55), 2 charging (152,14) |
| `TileEntityPigmentMixer.java:164-176` | yes (2) | 0 left chemical (6,56), 1 right chemical (154,56), 2 output drain (80,65), 3 charging (154,14) |
| `TileEntityPaintingMachine.java:142-152` | yes (2) | 0 pigment fill (6,56), 1 item input (45,35), 2 item output (116,35), 3 charging (144,35) |

`test_e3d.py` checks every row against that Java table, against the shipped menu JSON files, and
against the independent Anvil region verifier, so any handler-index, upgrade-prefix, or
component-patch drift fails without a game.
"""
from region import Number, handler, upgrade
from runner_source import Case

# `TileComponentUpgrade.java:257-262`: input at component index 0, output at component index 1.
UPGRADES = (upgrade(0, "minecraft:iron_ingot", 2), upgrade(1, "minecraft:iron_ingot", 4))

# Component-bearing remainder patch carried on the liquifier canary's `minecraft:use_remainder`
# output (`TileEntityNutritionalLiquifier.java:243-252`, P35).
LIQUIFIER_REMAINDER_PATCH = {"minecraft:custom_data": {"p40_keepsake": Number("i", 1)}}


def reload_recipes(command, pos, reopen):
    """Republish the recipe table between the open and the tick (`MekanismRecipeManager`)."""
    if not reopen:
        command("command", "/reload")
        command("wait", "5")


# Live canary 1: `mekanism:oredictionificator` (`TileEntityOredictionificator.java:69,150-165`).
# No upgrade support (`upgrades=()`): menu slot 0 = handler 0 (`inputSlot`), menu slot 1 =
# handler 1 (`outputSlot`, in `results: [1]`). First open verifies distinct insert eligibility vs
# valid resident stack, aborts one rewrite tick, commits the rewrite of 3 input items into handler
# 1, extracts 1 result through menu slot 1, and reopens with 2 results and persisted filter list.
OREDICT = Case(
    "mekanism:oredictionificator",
    (handler(1, "minecraft:iron_ingot", 2),),
    (),
    ticks=200,
)

# Live canary 2: `mekanism:nutritional_liquifier` (`TileEntityNutritionalLiquifier.java:156-167`).
# Menu slot 3 maps to handler 1 (`outputSlot`, food remainder) and menu slot 5 maps to handler 3
# (`containerOutputSlot`, filled container output); upgrade output stays at independent component
# index 1. First open seeds a food with a component-bearing container remainder (`minecraft:bowl`
# × 2 with `minecraft:custom_data`), seeds 3 containers at handler 3, runs an aborted final tick
# then commits processing (`BASE_TICKS_REQUIRED = 100`), takes 1 container through menu slot 5,
# empties upgrade input (menu 0) and takes 1 from upgrade output (menu 1), leaving handler 1 with
# the component-bearing remainder, handler 3 with 2 buckets, and component index 1 with 3 iron.
LIQUIFIER = Case(
    "mekanism:nutritional_liquifier",
    (
        handler(1, "minecraft:bowl", 2, LIQUIFIER_REMAINDER_PATCH),
        handler(3, "minecraft:bucket", 2),
    ),
    (upgrade(1, "minecraft:iron_ingot", 3),),
    after_open=reload_recipes,
    ticks=400,
)

# Live canary 3: `mekanism:fuelwood_heater` (`TileEntityFuelwoodHeater.java:56-59`,
# `FuelInventorySlot.java:22-25`). No upgrade support (`upgrades=()`). Verifies accepting valid
# prototype fuel (`minecraft:coal`), refusing external extraction from handler 0, aborted then
# committed burn tick (4 -> 3 coal with persisted `burn_time`/`max_burn_time`), and reopen.
FUELWOOD = Case(
    "mekanism:fuelwood_heater",
    (handler(0, "minecraft:coal", 3),),
    (),
    ticks=200,
)

CASES = {
    "e3d-oredict": OREDICT,
    "e3d-liquifier": LIQUIFIER,
    "e3d-fuelwood": FUELWOOD,
    # All eight shipped E3d layout variants in `MekanismBlocks` / `e3d.rs::MACHINE_TILES` order.
    # `TileEntitySeismicVibrator.java:56-59`: no upgrades, single energy slot 0 (non-energy
    # sentinel stone stays untouched).
    "e3d-seismic_vibrator": Case(
        "mekanism:seismic_vibrator",
        (handler(0, "minecraft:stone", 1),),
        (),
    ),
    # `TileEntityNutritionalLiquifier.java:156-167`: 2 upgrades + 5 handlers; seeds handlers 0..3
    # (never charging handler 4) with non-food/non-container sentinels so nothing processes.
    "e3d-nutritional_liquifier": Case(
        "mekanism:nutritional_liquifier",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:bowl", 2),
            handler(2, "minecraft:sand", 3),
            handler(3, "minecraft:iron_ingot", 4),
        ),
        UPGRADES,
    ),
    # `TileEntityOredictionificator.java:66-71`: no upgrades, input 0 and output 1.
    "e3d-oredictionificator": Case(
        "mekanism:oredictionificator",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 2),
        ),
        (),
    ),
    # `TileEntityResistiveHeater.java:86-89`: 2 upgrades (muffling_only) + single energy slot 0
    # (non-energy sentinel stone stays untouched).
    "e3d-resistive_heater": Case(
        "mekanism:resistive_heater",
        (handler(0, "minecraft:stone", 1),),
        UPGRADES,
    ),
    # `TileEntityFuelwoodHeater.java:56-59`: no upgrades, single fuel slot 0 (non-fuel resident
    # sentinel stone stays untouched; `FuelInventorySlot.java:25` validator is `alwaysTrue`).
    "e3d-fuelwood_heater": Case(
        "mekanism:fuelwood_heater",
        (handler(0, "minecraft:stone", 2),),
        (),
    ),
    # `TileEntityPigmentExtractor.java:123-130`: 2 upgrades + 3 handlers (input 0, chemical drain
    # 1, charging 2); never seeds charging handler 2.
    "e3d-pigment_extractor": Case(
        "mekanism:pigment_extractor",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 2),
        ),
        UPGRADES,
    ),
    # `TileEntityPigmentMixer.java:164-176`: 2 upgrades + 4 handlers (left 0, right 1, output
    # drain 2, charging 3); never seeds charging handler 3.
    "e3d-pigment_mixer": Case(
        "mekanism:pigment_mixer",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:dirt", 2),
            handler(2, "minecraft:iron_ingot", 3),
        ),
        UPGRADES,
    ),
    # `TileEntityPaintingMachine.java:142-152`: 2 upgrades + 4 handlers (pigment container 0 BEFORE
    # item input 1, item output 2, charging 3); distinct items/counts catch any 0<->1 swap.
    "e3d-painting_machine": Case(
        "mekanism:painting_machine",
        (
            handler(0, "minecraft:coal", 1),
            handler(1, "minecraft:white_wool", 2),
            handler(2, "minecraft:red_wool", 3),
        ),
        UPGRADES,
    ),
}
