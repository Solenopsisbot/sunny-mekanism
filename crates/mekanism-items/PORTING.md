# Mekanism Package E13 — Items core: porting ledger

Upstream: `mekanism-src/src/main/java/mekanism/common/item/` (Mekanism 10.8.0, branch `26.3`,
commit `ae01d09a`), plus `common/item/interfaces`, `common/item/predicate` and `common/item/loot`.
Sunrise reference: `sunrise` (`crates/sunrise-mod-api`, `crates/sunrise-mod-vocab`).

Package E13 is the `common/item` **root** (19 files, 1,645 lines), `common/item/interfaces` (10 files, 626),
`common/item/predicate` (3, 80) and `common/item/loot` (2, 96): 2,447 lines over 34 files. Block items are
package C2's (`mekanism-blocks::item`) and tools/armour are E14's, modules/MekaSuit E15's, so this crate holds
*neither* and only reuses C2's contracts.

## How the port is shaped

A Mekanism item is a class with `@Override`s on `Item`. A Sunrise item is a **declaration** (`mod_api::Item`:
components, rarity, stack size, template) plus an **`ItemPart`** registered for it, so each class here becomes:

- a declaration builder (`ItemX::declaration(id)`), listing the component patch `Item.Properties` set, in
  `item/*.rs`; and
- behaviour that needs no host, ported as functions and types in the same module — the mode enums, the jetpack
  motion maths, the bar widths, the configuration-card payload, the tag and list renderers; and
- a **contract** (`interfaces/*.rs`, plus the traits next to the items) for what a later package owns: menus
  (B9), frequencies (B3), security (A3), transmitters (E5), QIO (E16), the Robit (E19), modules (E15), radiation
  (B6), personal storage (E17), tiles (C3).

Where an item could be implemented outright, it is: `ItemAlloy::use_on` talks to A1's `AlloyInteraction`
capability, `ItemCraftingFormula::use_item` writes A9's formula component, and the predicates and loot-function
rule are complete.

## File-by-file

| Java file | Lines | Decision & target | Note |
|---|---:|---|---|
| `package-info.java` | 3 | **Dropped** | Java `@NullMarked`. |
| `ItemAlloy.java` | 43 | **Ported** → `item/alloy.rs` | `use_on` through `mekanism_api::capabilities::ALLOY_INTERACTION`, gated on `general.transmitterAlloyUpgrade`; server-only callback answer. |
| `ItemConfigurationCard.java` | 149 | **Ported (payload) + contract** → `item/configuration_card.rs` | The `mekanism:configuration_data` payload (`data_name`, `data_type`, `config`) is complete and tested; the block side is A1's `ConfigCardAccess`, the copy/paste clicks are C3's. |
| `ItemConfigurator.java` | 324 | **Ported (modes + abilities)** → `item/configurator.rs` | `ConfiguratorMode`'s 8 constants, names, colours, transmission, icons, `answers_ability`, wrapping step; `use_on`'s configure/empty/rotate needs C3's `ISideConfiguration` and `TileEntityMekanism`. |
| `ItemCraftingFormula.java` | 42 | **Ported** → `item/formula.rs` | Name suffix from A9's `FormulaComponent`, sneak-use clears the component in the hand's slot inside a transaction. |
| `ItemDictionary.java` | 118 | **Ported (rendering) + contract** → `item/readers.rs` | `tag_lines`, `TagKind`, `tags_containing` (via `Tags::registry_tag_names` + `registry_tag`); the screen is B9's. |
| `ItemDosimeter.java` | 61 | **Ported (display)** → `item/radiation.rs` | Dose lines; the reading is B6's, the severity colour `RadiationScale.getSeverityColor`. |
| `ItemEnergized.java` | 43 | **Ported** → `item/energized.rs` | Bar visibility/width/colour from A9's energy container type and `client.energyColor`; the filled creative variant; `shouldCauseBlockBreakReset` is the gap C2 logged (no component metadata reader). |
| `ItemGaugeDropper.java` | 81 | **Ported** → `item/containers.rs` | Two-tank capacity/rate from `gear.gaugeDropperCapacity`/`gaugeDroppedTransferRate`; bar = the fuller tank; `MERGED_TANK_CREATOR`'s item side as the two `mekanism:fluids`/`mekanism:chemicals` capabilities (`fluid_handler`/`chemical_handler`, `register`); the dump is A9's `dumpContents`, driven by the core mod's `dump_tank` (`crates/mekanism/src/actions.rs`). |
| `ItemGeigerCounter.java` | 47 | **Ported (display)** → `item/radiation.rs` | Sv/h rate, decay line under `local.enableDecayTimers`. |
| `ItemNetworkReader.java` | 147 | **Ported (rendering) + contract** → `item/readers.rs` | `border_line`, `bracketed`, `compile_list`, `network_lines`; `NetworkInfo` is E5's. |
| `ItemNutritionalPasteBucket.java` | 51 | **Ported (gate + components)** → `item/containers.rs` | Drink gate over `general.nutritionalPasteMBPerFood`; `minecraft:consumable` default drink, `use_remainder` bucket, A9's paste-consumption component. |
| `ItemPortableQIODashboard.java` | 91 | **Ported (facts) + contract** → `item/frequency.rs` | Declaration, QIO frequency component, five-second colour tick, drops its contents; the QIO data and dashboard menu are E16/B9. |
| `ItemPortableTeleporter.java` | 44 | **Ported (facts) + contract** → `item/frequency.rs` | Declaration, teleporter frequency kind and menu id; the teleport is B3/E18. |
| `ItemRefinedGlowstoneIngot.java` | 15 | **Ported** → `item/energized.rs` | `isPiglinCurrency` is always true (the `is_piglin_currency` hook). |
| `ItemRobit.java` | 128 | **Ported (declaration + holiday rule) + contract** → `item/robit.rs` | The four starting components, the base skin, the holiday skin rule; spawning is E19's. |
| `ItemSeismicReader.java` | 41 | **Ported (declaration + refusal) + contract** → `item/readers.rs` | Description line and `no_vibrations`; the vibration data is E3's, the screen B9's. |
| `ItemTierInstaller.java` | 156 | **Ported (tier gate) + contract** → `item/tier_installer.rs` | The from/to pair and `upgrades(block_tier)`; the rebuild is C1's `AttributeUpgradeable` and C3's `ITierUpgradable`. |
| `ItemUpgrade.java` | 61 | **Ported (item side) + contract** → `item/upgrade.rs` | `mekanism:upgrade_type` read/write, creative-tab rule; `UpgradeHolder` is C3's `IUpgradeTile`. |

### Interfaces, predicates and loot

| Java file | Lines | Decision & target | Note |
|---|---:|---|---|
| `interfaces/package-info.java`, `predicate/package-info.java`, `loot/package-info.java` | 9 | **Dropped** | `@NullMarked`. |
| `interfaces/IChemicalItem.java` | 40 | **Ported (facts) + mapping** → `interfaces/chemical.rs` | `chemical_type()` plus `has_chemical_of_type` (`ChemicalUtils.hasChemicalOfType`); the creative filler is the creative-tab hook, the tanks A9's. |
| `interfaces/IColoredItem.java` | 29 | **Ported** → `interfaces/colored.rs` | `sync_color_with_frequency` writes/clears `mekanism:color`; the frequency is B3's. |
| `interfaces/IDroppableContents.java` | 37 | **Reused** → `mekanism_blocks::item::behaviour::DroppableContents` (C2) | Already ported for block items; E13's items implement it (`ItemRobit`, `ItemPortableQIODashboard`). The `IDroppableAttachmentContents` default is A9's container read. |
| `interfaces/IFluidItem.java` | 20 | **Ported (facts)** → `interfaces/fluid.rs` | `fluid_type()`; the filler is as above. |
| `interfaces/IFreeRunnerItem.java` | 140 | **Ported (mode + slot lookup)** → `interfaces/free_runner.rs` | `FreeRunnerMode`'s flags and names, feet-slot lookup with an energy check; the Curios fallback is F8's. |
| `interfaces/IGuiItem.java` | 13 | **Reused** → `mekanism_blocks::item::behaviour::GuiItem` (C2) | `container()`; `encodeContainerData` needs the container type's own sync codec (B9). |
| `interfaces/IHasConditionalAttributes.java` | 8 | **Ported** → `interfaces/attributes.rs` | Trait over `mod_api::ItemAttributeModifiers` (the `item_attribute_modifier` hook). |
| `interfaces/IItemHUDProvider.java` | 24 | **Ported** → `interfaces/hud.rs` | `add_hud_strings` + the curio variant; the equippable-slot read is a gap (below). |
| `interfaces/IJetpackItem.java` | 214 | **Ported** → `interfaces/jetpack.rs` | `JetpackMode`, `handle_jetpack_motion`, `get_player_jetpack_mode`, `vertical_coefficient`, chest-slot lookup; the Curios fallback is F8's, the cooldown the caller's. |
| `interfaces/IModeItem.java` | 98 | **Ported (contract)** → `interfaces/mode.rs` | `DisplayChange` semantics, `ModeChange` (transactional change), `supports_slot_type`; `IAttachmentBasedModeItem.getMode/setMode` are `mode_of`/`set_mode`. |
| `predicate/FullCanteenItemPredicate.java` | 26 | **Ported** → `predicate.rs` | Rule over `(fluid, amount)` pairs and over A9's tanks; `power.mekanism:full_canteen` is the registration id. |
| `predicate/MaxedModuleContainerItemPredicate.java` | 36 | **Ported (rule) + contract** → `predicate.rs` | `ModuleContainer`/`InstalledModule` are E15's. |
| `predicate/MekanismItemPredicates.java` | 15 | **Ported (ids)** → `predicate.rs` | `mekanism:full_canteen`, `mekanism:maxed_module_container`. |
| `loot/PersonalStorageContentsLootFunction.java` | 75 | **Ported (rule) + contract** → `loot.rs` | Slot-count rule and the empty check; the copy is E17's personal storage. |
| `loot/MekanismLootFunctions.java` | 18 | **Ported (id)** → `loot.rs` | `mekanism:personal_storage_contents`, `minecraft:block_entity` context parameter. |

## Tests

`src/tests.rs` covers the pure behaviour with expected values from Mekanism's code: `handleJetpackMotion` and
`getPlayerJetpackMode` (normal, vector with shift, elytra, all four hover branches, disabled),
`getVerticalCoefficient`, the free-runner flags, `ConfiguratorMode`'s names/ordinals/abilities/text,
`ContainerType.ENERGY`'s 13/7-pixel bar, the gauge dropper's fuller-tank bar, the paste bucket's drink gate,
the Dictionary's and Network Reader's rendered lines, the canteen predicate, the configuration-card payload
round trip, the tier installer's gate, and the Robit's holiday-skin rule.

## Notes for E14 (tools/armour) and E15 (modules, MekaSuit, MekaTool)

What these packages can take from here, and what they must add:

- **Base item**: `ItemEnergized` (`item/energized.rs`) is the class every charged Mekanism item extends, and
  `parts::EnergizedBar` is its `item_bar` part — register one per item with that item's capacity. A tool with a
  different bar treatment (MekaSuit modules) writes its own part.
- **Modes**: `interfaces::mode` has the shape — `ModeChange` (transactional `change_mode`, `supports_slot_type`,
  `scroll_text_key`), `DisplayChange`'s two behaviours, and `ModeComponent<M>` + `SerializedMode`, the typed
  component descriptor A9 did not ship for enum modes. `ConfiguratorMode`, `JetpackMode` and `FreeRunnerMode` are
  three worked examples; `mekanism:jetpack_mode` and `mekanism:free_runner_mode` constants are ready for the
  items that use them.
- **Flight maths**: `interfaces::jetpack::{handle_jetpack_motion, get_player_jetpack_mode,
  vertical_coefficient}` are complete and tested; the tick handler supplies `JetpackMotion` and applies the
  result. `worn_jetpack`/`active_jetpack` hand back the chest `ItemPlace`; the Curios fallback is F8's.
- **Curio HUD**: `interfaces::hud::HudProvider::add_curio_hud_strings` takes the armour slot from its caller
  because Sunrise has no `minecraft:equippable` reader (`docs/gaps/port-e13.md`), so module items must pass
  the slot they were asked about.
- **Free runner**: `FreeRunnerMode`'s two flags are the whole rule; the step boost and fall-damage handling are
  the wearer tick's.
- **MekaSuit/MekaTool**: their energy, module container and food/radiation interactions need E15's own
  components; `ItemEnergized`'s bar and `DroppableContents` (C2) cover the presentation and the drop.
- **Creative tabs**: the filled-variant helpers (`ItemEnergized::filled_variant`,
  `ChemicalItem`/`FluidItem`'s type facts) need the `build_creative_mode_tab_contents` hook; the tab filler
  itself belongs to the core mod's registration.
