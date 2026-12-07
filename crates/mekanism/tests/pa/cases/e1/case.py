"""E1 on the PA runner: the clay canary and the seven layout variants.

Java's handler order is `MekanismTileContainer.addSlots` (the upgrade window at the menu's first
two positions) followed by each machine's own `getInitialInventory`:

| block | handlers |
|---|---|
| `TileEntityElectricMachine.java:100-108` | 0 input (64,17), 1 output (116,35), 2 charging (64,53) |
| `TileEntityAdvancedElectricMachine.java:160-181` | 0 input (64,17), 1 chemical slot (64,53), 2 output (116,35), 3 charging (39,35) |
| `TileEntityPrecisionSawmill.java:112-122` | 0 input (56,17), 1 output (116,35), 2 secondary output (132,35), 3 charging (56,53) |
| `TileEntityCombiner.java:112-133` | 0 main input (64,17), 1 extra input (64,53), 2 output (116,35), 3 charging (39,35) |
| `TileEntityMetallurgicInfuser.java:148-157` | 0 infusion slot (17,35), 1 input (51,43), 2 output (109,43), 3 charging (143,35) |

`test_e1.py` checks these rows against that table and against the shipped menu files, so a case
whose sentinel sits at the wrong handler index fails without a game.
"""
from region import handler, upgrade
from runner_source import Case

# The upgrade window's two rows, in `TileComponentUpgrade.java:257-262`'s save order: the input
# the component installs from (index 0) and the output a removed upgrade lands in (index 1).
UPGRADES = (upgrade(0, "minecraft:iron_ingot", 2), upgrade(1, "minecraft:iron_ingot", 4))


def reload_recipes(command, pos, reopen):
    """Republish the recipe table between the open and the operation (`MekanismRecipeManager`).

    The case proves the machine reads the table the reload published, not one captured before it.
    """
    if not reopen:
        command("command", "/reload")
        command("wait", "5")


# The canary: one clay block into the shipped enrichment chamber, four clay balls out on the
# operation's 200th tick (`BASE_TICKS_REQUIRED`, `TileEntityElectricMachine.java:100-108`; the
# recipe is `data/mekanism/recipe/enriching/clay_ball.json`). One result is taken through the
# shipped menu's output slot, and the upgrade window's input row is emptied, so the saved component
# keeps exactly one row, at index 1.
CLAY = Case(
    "mekanism:enrichment_chamber",
    (handler(1, "minecraft:clay_ball", 3),),
    (upgrade(1, "minecraft:iron_ingot", 3),),
    after_open=reload_recipes,
    ticks=400,
)

CASES = {
    "e1-clay": CLAY,
    # The seven layout variants. No energy reaches these, so nothing processes: the seeded rows are
    # the rows the saved chunk and the reopened menu must show, one sentinel per handler index.
    "e1-enrichment_chamber": Case(
        "mekanism:enrichment_chamber",
        (handler(0, "minecraft:stone", 1), handler(1, "minecraft:iron_ingot", 2)),
        UPGRADES,
    ),
    "e1-crusher": Case(
        "mekanism:crusher",
        (handler(0, "minecraft:clay", 1), handler(1, "minecraft:iron_ingot", 2)),
        UPGRADES,
    ),
    "e1-energized_smelter": Case(
        "mekanism:energized_smelter",
        (handler(0, "minecraft:stick", 1), handler(1, "minecraft:iron_ingot", 2)),
        UPGRADES,
    ),
    # Handler 1 is the chemical slot (`secondarySlot`), so the second input is a gas, not an item.
    "e1-osmium_compressor": Case(
        "mekanism:osmium_compressor",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 1),
            handler(2, "minecraft:iron_ingot", 2),
        ),
        UPGRADES,
    ),
    # Handler 2 is the secondary output slot: both results are separate rows.
    "e1-precision_sawmill": Case(
        "mekanism:precision_sawmill",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:iron_ingot", 2),
            handler(2, "minecraft:redstone", 1),
        ),
        UPGRADES,
    ),
    # Handler 1 is the extra item input (`extraInputSlot`).
    "e1-combiner": Case(
        "mekanism:combiner",
        (
            handler(0, "minecraft:stone", 1),
            handler(1, "minecraft:dirt", 1),
            handler(2, "minecraft:iron_ingot", 2),
        ),
        UPGRADES,
    ),
    # Handler 0 is the infusion slot and handler 1 the item input: the infusion comes first.
    "e1-metallurgic_infuser": Case(
        "mekanism:metallurgic_infuser",
        (
            handler(0, "minecraft:iron_ingot", 1),
            handler(1, "minecraft:stone", 1),
            handler(2, "minecraft:iron_ingot", 2),
        ),
        UPGRADES,
    ),
}