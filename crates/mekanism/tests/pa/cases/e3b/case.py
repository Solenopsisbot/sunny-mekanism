"""P41 (PA N29/E3b): Digital Miner, Digital Miner Config, and Formulaic Assemblicator.

Java oracles (`mekanism-src@ae01d09a2753`):

| block / menu | Java oracle | handlers | data slots |
|---|---|---|---|
| `mekanism:digital_miner` | `TileEntityDigitalMiner.java:218-237, 830-841` | 0..26 main slots `(8+18*(i%9), 92+18*(i//9))`, 27 energy `(152, 20)` excluded from sided automation | 22 |
| `mekanism:digital_miner_config` | `DigitalMinerConfigContainer.java:24-32` | 0 tile slots (`addSlots` empty) | 14 (9 base + 5 config) |
| `mekanism:formulaic_assemblicator` | `TileEntityFormulaicAssemblicator.java:133-140, 152-201` | 0 formula `(6, 26)`, 1..18 stock `(8+18*(i%9), 98+18*(i//9))`, 19..27 grid `(26+18*(i%3), 17+18*(i//3))`, 28..33 results `(116+18*(i%2), 17+18*(i//2))`, 34 energy `(152, 76)` | 17 |

In `MekanismTileContainer.addSlots`, the two upgrade-window slots sit at menu positions 0 and 1
(`component_upgrade.items` indices 0 and 1, `TileComponentUpgrade.java:257-262`), followed by each
machine's `getInitialInventory` slots at `2..2+width`. `DigitalMinerConfigContainer` overrides
`addSlots` to add zero tile slots.

`test_e3b.py` verifies all three cases, all three shipped menu JSONs, `stage_packages`, and
synthetic Anvil `.mca` region persistence at negative chunk coordinates without requiring a game.
"""
from region import Number, handler, upgrade
from runner_source import Case

# Independent upgrade output at component index 1 (`TileComponentUpgrade.java:257-262`), with
# upgrade input at index 0 emptied before save.
UPGRADE_OUTPUT_ONLY = (upgrade(1, "minecraft:iron_ingot", 3),)

# Component-bearing Crafting Formula NBT patch (`FormulaComponentCodec`, `mekanism:formula`):
# 3x3 row-major grid encoding `minecraft:oak_log` at slot 0 (1 oak log -> 4 oak planks) and
# empty compounds in slots 1..8.
FORMULA_PATCH = {
    "mekanism:formula": {
        "items": [
            {"id": "minecraft:oak_log", "count": Number("i", 1)},
            {},
            {},
            {},
            {},
            {},
            {},
            {},
            {},
        ],
    },
}


def place_back_hopper(command, pos, reopen):
    """Place a hopper on the Digital Miner's back face (`South` for default `North` facing).

    `TileEntityDigitalMiner.java:224-235`: `TOP` (`Up`) accepts replacement stock while rotated
    `BACK` (`facing.getOpposite()`) extracts mined items and refuses replacement stock.
    """
    if not reopen:
        x, y, z = pos
        command("command", f"/setblock {x} {y} {z + 1} minecraft:hopper[facing=south]")
        command("wait", "5")


# Digital Miner (`mekanism:digital_miner`):
# Sparse replacement stock (`minecraft:cobblestone` inserted via `Up` top into slots 0 and 14),
# mined items (`minecraft:raw_iron` at slot 3 after 1 extracted from rotated `Back`, plus
# `minecraft:diamond` at slot 26), holes across all other main slots, energy slot 27 empty and
# excluded from sided automation, and independent upgrade output at component index 1.
DIGITAL_MINER = Case(
    "mekanism:digital_miner",
    (
        handler(0, "minecraft:cobblestone", 4),
        handler(3, "minecraft:raw_iron", 4),
        handler(14, "minecraft:cobblestone", 2),
        handler(26, "minecraft:diamond", 2),
    ),
    UPGRADE_OUTPUT_ONLY,
    after_open=place_back_hopper,
    ticks=200,
)

# Digital Miner Config (`mekanism:digital_miner_config`):
# Zero tile slots (`DigitalMinerConfigContainer.java:24-32`, `slots == 0`, `data_slots == 14`).
# Opens the miner's config window over the same resident Digital Miner while preserving sparse
# inventory rows and independent upgrade output at component index 1.
DIGITAL_MINER_CONFIG = Case(
    "mekanism:digital_miner",
    (
        handler(0, "minecraft:cobblestone", 3),
        handler(13, "minecraft:raw_iron", 2),
    ),
    UPGRADE_OUTPUT_ONLY,
    ticks=200,
    menu="mekanism:digital_miner_config",
)

# Formulaic Assemblicator (`mekanism:formulaic_assemblicator`):
# Exact Java slot map (`TileEntityFormulaicAssemblicator.java:133-140, 152-201`):
# - slot 0: component-bearing Crafting Formula (`mekanism:crafting_formula` with `mekanism:formula`)
# - slots 1..18: sparse stock with holes (1 = oak_log x2, 5 = oak_log x1)
# - slots 19..27: sparse crafting grid with holes (19 = oak_log x1)
# - slots 28..33: verified sparse result slots with holes (28 = oak_planks x4, 31 = oak_planks x2)
# - slot 34: energy slot (empty)
# - component_upgrade.items index 1: independent upgrade output (iron_ingot x3)
FORMULAIC_ASSEMBLICATOR = Case(
    "mekanism:formulaic_assemblicator",
    (
        handler(0, "mekanism:crafting_formula", 1, patch=FORMULA_PATCH),
        handler(1, "minecraft:oak_log", 2),
        handler(5, "minecraft:oak_log", 1),
        handler(19, "minecraft:oak_log", 1),
        handler(28, "minecraft:oak_planks", 4),
        handler(31, "minecraft:oak_planks", 2),
    ),
    UPGRADE_OUTPUT_ONLY,
    ticks=200,
)

CASES = {
    "e3b-digital_miner": DIGITAL_MINER,
    "e3b-digital_miner_config": DIGITAL_MINER_CONFIG,
    "e3b-formulaic_assemblicator": FORMULAIC_ASSEMBLICATOR,
}
