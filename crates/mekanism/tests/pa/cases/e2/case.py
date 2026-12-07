"""E2 on the PA runner: the chemical washer canary and the eight layout variants.

Java's handler order is `MekanismTileContainer.addSlots` (the upgrade window at the menu's first
two positions, `MekanismTileContainer.java:77-89`) followed by each machine's own
`getInitialInventory` (`mekanism-src@ae01d09a2753`):

| block | handlers |
|---|---|
| `TileEntityAdvancedElectricMachine.java:160-170` (`purification_chamber`, `chemical_injection_chamber`) | 0 input (64,17), 1 chemical (64,53), 2 output (116,35), 3 charging (39,35) |
| `TileEntityChemicalOxidizer.java:122-130` | 0 input (26,36), 1 chemical drain (152,55), 2 charging (152,14) |
| `TileEntityChemicalInfuser.java:157-170` | 0 left chemical (6,56), 1 right chemical (154,56), 2 output drain (80,65), 3 charging (154,14) |
| `TileEntityChemicalDissolutionChamber.java:162-172` | 0 gas container (8,65), 1 item input (28,36), 2 output drain (152,55), 3 charging (152,14) |
| `TileEntityChemicalWasher.java:156-166` | 0 fluid input (-21,71), 1 fluid empty-container output (-21,102), 2 slurry drain (152,56), 3 charging (152,14) |
| `TileEntityChemicalCrystallizer.java:120-129` | 0 chemical input (8,65), 1 item output (129,57), 2 charging (152,5) |
| `TileEntityIsotopicCentrifuge.java:135-145` | 0 chemical input (5,56), 1 chemical drain (155,56), 2 charging (155,14) |

`test_e2.py` checks these rows against that Java table, against the shipped menu JSON files, and
against the independent Anvil region verifier, so any handler-index or component-index drift fails
without a game.
"""
from region import handler, upgrade
from runner_source import Case

# `TileComponentUpgrade.java:257-262`: input at component index 0, output at component index 1.
UPGRADES = (upgrade(0, "minecraft:iron_ingot", 2), upgrade(1, "minecraft:iron_ingot", 4))


def reload_recipes(command, pos, reopen):
    """Republish the recipe table between the open and the tick (`MekanismRecipeManager`).

    Ensures the washer's fluid tank validator sees the carried washing recipes before the water
    bucket drains into `fluidTank` (`TileEntityChemicalWasher.java:145,172`).
    """
    if not reopen:
        command("command", "/reload")
        command("wait", "5")


# Live canary: `mekanism:chemical_washer` (`TileEntityChemicalWasher.java:158-162`).
# Menu slot 3 maps to engine handler 1 (`fluidOutputSlot`, the empty-container result at (-21,102)).
# First open seeds two empty buckets at handler 1, both upgrade rows (2 at index 0, 4 at index 1),
# and wide tank quantities; after an aborted tick and a committed water-bucket fill from handler 0
# into `fluidTank` (handler 1 -> 3 buckets), the observer takes one bucket via menu slot 3 (leaving
# 2 at handler 1), empties upgrade input (menu slot 0) and takes one from upgrade output (menu slot
# 1), leaving upgrade output solely at independent component index 1.
WASHER = Case(
    "mekanism:chemical_washer",
    (handler(1, "minecraft:bucket", 2),),
    (upgrade(1, "minecraft:iron_ingot", 3),),
    after_open=reload_recipes,
    ticks=200,
)

CASES = {
    "e2-washer": WASHER,
    # All eight shipped E2 layout variants. Energy stays uncharged so nothing processes; each seeds
    # distinct sentinels across every non-charging handler in Java's `getInitialInventory` order.
    # `TileEntityAdvancedElectricMachine.java:160-170`: item input 0, chemical slot 1, output 2.
    "e2-purification_chamber": Case(
        "mekanism:purification_chamber",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:flint", 2),
            handler(2, "minecraft:iron_ingot", 3),
        ),
        UPGRADES,
    ),
    # `TileEntityChemicalOxidizer.java:122-130`: item input 0, chemical drain 1.
    "e2-chemical_oxidizer": Case(
        "mekanism:chemical_oxidizer",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 2),
        ),
        UPGRADES,
    ),
    # `TileEntityChemicalInfuser.java:157-170`: left chemical 0, right chemical 1, output drain 2.
    "e2-chemical_infuser": Case(
        "mekanism:chemical_infuser",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:dirt", 2),
            handler(2, "minecraft:iron_ingot", 3),
        ),
        UPGRADES,
    ),
    # `TileEntityAdvancedElectricMachine.java:160-170`: item input 0, chemical slot 1, output 2.
    "e2-chemical_injection_chamber": Case(
        "mekanism:chemical_injection_chamber",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:sand", 2),
            handler(2, "minecraft:iron_ingot", 3),
        ),
        UPGRADES,
    ),
    # `TileEntityChemicalDissolutionChamber.java:164-168`: gas container 0 BEFORE recipe input 1,
    # followed by chemical output drain 2; distinct items/counts catch any 0<->1 swap.
    "e2-chemical_dissolution_chamber": Case(
        "mekanism:chemical_dissolution_chamber",
        (
            handler(0, "minecraft:coal", 1),
            handler(1, "minecraft:iron_ore", 2),
            handler(2, "minecraft:iron_ingot", 3),
        ),
        UPGRADES,
    ),
    # `TileEntityChemicalWasher.java:158-162`: fluid input 0, empty-container result 1, slurry
    # drain 2; handler 1 is menu slot 3, independent of component_upgrade output at index 1.
    "e2-chemical_washer": Case(
        "mekanism:chemical_washer",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:bucket", 2),
            handler(2, "minecraft:iron_ingot", 3),
        ),
        UPGRADES,
    ),
    # `TileEntityChemicalCrystallizer.java:120-129`: chemical input 0, item output 1.
    "e2-chemical_crystallizer": Case(
        "mekanism:chemical_crystallizer",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 2),
        ),
        UPGRADES,
    ),
    # `TileEntityIsotopicCentrifuge.java:135-145`: chemical input 0, chemical drain 1.
    "e2-isotopic_centrifuge": Case(
        "mekanism:isotopic_centrifuge",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 2),
        ),
        UPGRADES,
    ),
}
