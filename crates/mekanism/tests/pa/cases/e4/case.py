"""E4 on the PA runner: sparse factory canaries and all 36 tier-major factory layouts.

Java's registration order is tier-major (`MekanismBlocks.java:209-213`, `mekanism-src@ae01d09a2753`):
four `FactoryTier`s (`basic`=3, `advanced`=5, `elite`=7, `ultimate`=9 processes,
`FactoryTier.java:17-20`) × nine `FactoryType`s (`smelting`, `enriching`, `crushing`, `compressing`,
`combining`, `purifying`, `injecting`, `infusing`, `sawing`, `FactoryType.java:31-39`).

Java registers one variable-width `mekanism:factory` menu (`MekanismContainerTypes.java:156`,
`FactoryContainer.java:11-28`); Sunrise ships 36 concrete menus (`M/<tier>_<kind>_factory.json`),
each carrying `MekanismTileContainer`'s two leading upgrade slots (menu slots 0 and 1,
`MekanismTileContainer.java:71-90`, `Factory.java:43`) followed by the factory's handler slots
(`TileEntityFactory.java:142-155, 203-215`):

| family | per-process handlers (for `p` in `0..P`) | shared tail |
|---|---|---|
| `smelting`, `enriching`, `crushing` (`TileEntityItemToItemFactory.java:46-69`) | `2p` input `(x,13)`, `2p+1` output `(x,57)` | `2P` energy `(7,13)` |
| `combining` (`TileEntityCombiningFactory.java:78-87`) | `2p` input `(x,13)`, `2p+1` output `(x,57)` | `2P` extra item `(7,57)`, `2P+1` energy `(7,13)` |
| `compressing`, `purifying`, `injecting`, `infusing` (`TileEntityItemStackChemicalToItemStackFactory.java:144-157`) | `2p` input `(x,13)`, `2p+1` output `(x,57)` | `2P` chemical extra `(7,57)`, `2P+1` energy `(7,13)` |
| `sawing` (`TileEntitySawingFactory.java:92-119, 171`) | `3p` input `(x,13)`, `3p+1` output `(x,57)`, `3p+2` secondary output `(x,77)` | `3P` energy `(7,13)` |

`test_e4.py` checks all 36 shipped menu JSONs, Java coordinates, handler widths, results, extra /
chemical slots, upgrade indices, and negative-chunk synthetic Anvil regions offline.
"""
from region import handler, upgrade
from runner_source import Case

# `MekanismBlocks.java:209-213` tier-major order: 4 tiers × 9 kinds = 36 factories.
TIERS = (
    ("basic", 3),
    ("advanced", 5),
    ("elite", 7),
    ("ultimate", 9),
)
KINDS = (
    "smelting",
    "enriching",
    "crushing",
    "compressing",
    "combining",
    "purifying",
    "injecting",
    "infusing",
    "sawing",
)
CHEMICAL_KINDS = ("compressing", "purifying", "injecting", "infusing")
EXTRA_KINDS = ("combining", *CHEMICAL_KINDS)

# `TileComponentUpgrade.java:257-262`: input at component index 0, output at component index 1.
UPGRADES = (upgrade(0, "minecraft:iron_ingot", 2), upgrade(1, "minecraft:iron_ingot", 4))


def reload_recipes(command, pos, reopen):
    """Republish the recipe table between the open and the tick (`MekanismRecipeManager`)."""
    if not reopen:
        command("command", "/reload")
        command("wait", "5")


def sparse_variant_handlers(processes, kind):
    """Sparse sentinel rows across first lane (0), empty middle lane(s) (1..P-2), last lane (P-1),
    and optional shared extra/chemical slot (`stride * P`). Never seeds the trailing energy slot.
    """
    stride = 3 if kind == "sawing" else 2
    last = (processes - 1) * stride
    rows = [
        handler(0, "minecraft:stone", 1),
        handler(1, "minecraft:iron_ingot", 2),
    ]
    if kind == "sawing":
        rows.append(handler(2, "minecraft:stick", 3))
    rows.extend([
        handler(last, "minecraft:cobblestone", 1),
        handler(last + 1, "minecraft:gold_ingot", 2),
    ])
    if kind == "sawing":
        rows.append(handler(last + 2, "minecraft:redstone", 3))
    if kind == "combining":
        rows.append(handler(processes * stride, "minecraft:dirt", 4))
    elif kind in CHEMICAL_KINDS:
        rows.append(handler(processes * stride, "minecraft:brick", 4))
    return tuple(rows)


# Live canary 1: sparse `mekanism:basic_sawing_factory` (`TileEntitySawingFactory.java:92-119,171`).
# Lanes: process 0 = (0, 1, 2), process 1 = (3, 4, 5) LEFT EMPTY, process 2 = (6, 7, 8), energy = 9.
# First open seeds process 0 input with non-sawable `minecraft:stone` × 1, process 2 input with
# `minecraft:oak_fence_gate` × 1 (`sawing/fence_gate/oak.json`, 200 ticks -> `oak_planks` × 2 +
# 100% secondary `stick` × 4), enables `sorting = true`, and seeds upgrades (0: 2 iron, 1: 4 iron).
# Aborts tick 199 (rollback verified), commits tick 200, extracts 1 secondary stick via rotated
# hopper (`Right` face -> handler 8: 4 -> 3), verifies two simultaneous co-viewers see unchanged
# count on aborted menu slot 9 take and updated count (`oak_planks` 2 -> 1) on committed take,
# empties upgrade input (menu 0) and takes 1 from upgrade output (menu 1), leaving empty process 1,
# `sorting: 1b`, secondary output at handler 8, and upgrade output solely at component index 1.
SAWING = Case(
    "mekanism:basic_sawing_factory",
    (
        handler(0, "minecraft:stone", 1),
        handler(7, "minecraft:oak_planks", 2 - 1),
        handler(8, "minecraft:stick", 4 - 1),
    ),
    (upgrade(1, "minecraft:iron_ingot", 3),),
    after_open=reload_recipes,
    ticks=400,
)

# Live canary 2: sparse `mekanism:basic_enriching_factory` (`TileEntityItemToItemFactory.java:46-69`).
# Lanes: process 0 = (0, 1) and process 1 = (2, 3) LEFT EMPTY, process 2 = (4, 5), energy = 6.
# First open seeds process 2 input with `minecraft:clay` × 1 (`enriching/clay_ball.json`, 200 ticks
# -> `clay_ball` × 4 at handler 5 / menu slot 7), enables `sorting = true`, aborts tick 199,
# commits tick 200, extracts 1 via rotated hopper (`4 -> 3`), verifies co-viewer aborted take
# rollback and committed take (`3 -> 2` through menu slot 7), and leaves upgrade output solely at
# independent component index 1.
ENRICHING = Case(
    "mekanism:basic_enriching_factory",
    (handler(5, "minecraft:clay_ball", 2),),
    (upgrade(1, "minecraft:iron_ingot", 3),),
    after_open=reload_recipes,
    ticks=400,
)

CASES = {
    "e4-sawing": SAWING,
    "e4-enriching": ENRICHING,
}

# Enumerate all 36 tier-major factory layout variants (`MekanismBlocks.java:209-213`).
for _tier, _processes in TIERS:
    for _kind in KINDS:
        _name = f"{_tier}_{_kind}_factory"
        CASES[f"e4-{_name}"] = Case(
            f"mekanism:{_name}",
            sparse_variant_handlers(_processes, _kind),
            UPGRADES,
        )
