# Registry reload fixtures

Verbatim copies of Mekanism's generated datapack registry files, from the MIT checkout
`mekanism-src@ae01d09a2753` (Mekanism 10.8.0), so `crates/mekanism/tests/registry_reload.rs`
decodes the real built-in files without a Java checkout, network or prepared resources.

Each path below the repository root is the file's path inside a data pack
(`src/datagen/generated/<module>/data/...` in the Java tree).

| Fixture | Java source |
|---|---|
| `data/mekanism/mekanism/chemical/hydrogen.json` | `mekanism/data/mekanism/mekanism/chemical/hydrogen.json` |
| `data/mekanism/mekanism/chemical/ethene.json` | `mekanism/data/mekanism/mekanism/chemical/ethene.json` |
| `data/mekanism/mekanism/chemical/red.json` | `mekanism/data/mekanism/mekanism/chemical/red.json` |
| `data/mekanismgenerators/mekanism/chemical/deuterium.json` | `mekanismgenerators/data/mekanismgenerators/mekanism/chemical/deuterium.json` |
| `data/mekanism/mekanism/robit_skin/robit.json` | `mekanism/data/mekanism/mekanism/robit_skin/robit.json` |
| `data/mekanism/mekanism/robit_skin/allay.json` | `mekanism/data/mekanism/mekanism/robit_skin/allay.json` |
| `data/mekanism/mekanism/upgrade/energy.json` | `mekanism/data/mekanism/mekanism/upgrade/energy.json` |
| `data/mekanism/mekanism/upgrade/speed.json` | `mekanism/data/mekanism/mekanism/upgrade/speed.json` |
| `data/mekanism/mekanism/upgrade/muffling.json` | `mekanism/data/mekanism/mekanism/upgrade/muffling.json` |
| `data/mekanism/tags/mekanism/upgrade/upgrade_support/simple_machine.json` | `mekanism/data/mekanism/tags/mekanism/upgrade/upgrade_support/simple_machine.json` |
| `data/mekanism/tags/mekanism/upgrade/upgrade_support/default_machine.json` | `mekanism/data/mekanism/tags/mekanism/upgrade/upgrade_support/default_machine.json` |
| `data/mekanism/data_maps/mekanism/chemical/chemical_attribute_fuel.json` | `mekanism/data/mekanism/data_maps/mekanism/chemical/chemical_attribute_fuel.json` |
| `data/mekanism/data_maps/mekanism/chemical/chemical_attribute_radioactivity.json` | `mekanism/data/mekanism/data_maps/mekanism/chemical/chemical_attribute_radioactivity.json` |
| `data/mekanism/data_maps/item/supported_modules.json` | `mekanism/data/mekanism/data_maps/item/supported_modules.json` |