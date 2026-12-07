"""P47 simple generators on the PA runner: all six simple generator menus and sparse saves.

Java's handler order is each tile's `getInitialInventory` (`GeneratorsContainerTypes.java`):

| block | Java oracle | handlers | data slots |
|---|---|---|---|
| `mekanismgenerators:bio_generator` | `TileEntityBioGenerator.java:73-80` | 0 fuel (17,35), 1 energy (143,35) | 10 |
| `mekanismgenerators:gas_burning_generator` | `TileEntityGasGenerator.java:67-74` | 0 fuel (17,35), 1 energy (143,35) | 11 |
| `mekanismgenerators:heat_generator` | `TileEntityHeatGenerator.java:107-117` | 0 fuel (17,35), 1 energy (143,35) | 16 |
| `mekanismgenerators:solar_generator` | `TileEntitySolarGenerator.java:52-56` | 0 energy (143,35) | 7 |
| `mekanismgenerators:advanced_solar_generator` | `TileEntityAdvancedSolarGenerator.java` / `TileEntitySolarGenerator.java:52-56` | 0 energy (143,35) | 7 |
| `mekanismgenerators:wind_generator` | `TileEntityWindGenerator.java:48-52` | 0 energy (143,35) | 7 |

Simple generators do not own a `component_upgrade` window (`upgrades=()`). The three two-slot
cases cover sparse slot 0 only (`bio_generator`), sparse slot 1 only (`gas_burning_generator`) and
both slots occupied (`heat_generator`); the three one-slot cases cover the single energy slot.
`test_generators.py` checks these rows against Java and the shipped menus without requiring a live
game build.
"""
from region import handler
from runner_source import Case

GENERATOR_MODS = ("mekanism", "mekanismgenerators")

CASES = {
    "generators-bio_generator": Case(
        "mekanismgenerators:bio_generator",
        (handler(0, "minecraft:stone", 1),),
        (),
        mods=GENERATOR_MODS,
    ),
    "generators-gas_burning_generator": Case(
        "mekanismgenerators:gas_burning_generator",
        (handler(1, "minecraft:iron_ingot", 2),),
        (),
        mods=GENERATOR_MODS,
    ),
    "generators-heat_generator": Case(
        "mekanismgenerators:heat_generator",
        (handler(0, "minecraft:stone", 1), handler(1, "minecraft:iron_ingot", 2)),
        (),
        mods=GENERATOR_MODS,
    ),
    "generators-solar_generator": Case(
        "mekanismgenerators:solar_generator",
        (handler(0, "minecraft:iron_ingot", 1),),
        (),
        mods=GENERATOR_MODS,
    ),
    "generators-advanced_solar_generator": Case(
        "mekanismgenerators:advanced_solar_generator",
        (handler(0, "minecraft:iron_ingot", 1),),
        (),
        mods=GENERATOR_MODS,
    ),
    "generators-wind_generator": Case(
        "mekanismgenerators:wind_generator",
        (handler(0, "minecraft:iron_ingot", 1),),
        (),
        mods=GENERATOR_MODS,
    ),
}
