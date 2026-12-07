# Mekanism Package E15 — module system, MekaSuit, Meka-Tool: porting ledger

Upstream: `mekanism-src/src/main/java/mekanism/common/` (Mekanism 10.8.0, branch
`26.3`), packages `content/gear` (root, 1,471 lines), `content/gear/mekasuit` (1,338),
`content/gear/shared` (78), and the two item classes `item/gear/ItemMekaSuitArmor` (483) and
`item/gear/ItemMekaTool` (456).
Sunrise reference: `sunrise` (`crates/sunrise-mod-api`, `crates/sunrise-mod-vocab`).

Package A3 already ports the *declaration* half of the module system (`mekanism-api::gear`):
`ModuleData` + builder, the config types and codecs, `CustomModule` (Java's `ICustomModule`),
`AnyModule` (Java's `IModule`), `ModuleContainer` (Java's `IModuleContainer`) and `ModuleHelper`
(Java's `IModuleHelper`). E15 is the *implementation*: the runtime module, the container that holds
them, how either is written to an item, the helper, the registered modules, every MekaSuit module's
behaviour, and the two items' decisions.

## How the port is shaped

A Java module is an object with a config map; a Sunrise module is the same object with an immutable
config list (`Module::with_replaced_config` returns a new one, as Java's does), and the *container*
is the value stored in the item's `mekanism:module_container` component. The A3 traits are the
interfaces; `module`, `container`, `component` and `helper` in this crate are the implementations:

| Java | Here |
|---|---|
| `Module<MODULE>` (`Module.java`) | [`crate::module::Module`] (implements A3's `AnyModule`) |
| `Module.InstalledData` (the `{type, amount}` codec) | [`crate::module::InstalledModuleData`] |
| `ModuleContainer` (the record + editing API) | [`crate::container::InstalledModules`] |
| `ModuleContainer.CODEC`/`STREAM_CODEC` | [`crate::component::ModuleContainerCodec`] (NBT, `mekanism:module_container`) |
| `ModuleHelper` + `AllModuleData` | [`crate::helper::Helper`] (data map `mekanism:supported_modules`) |
| `MekanismModules` | [`crate::registry::Modules`] |
| `ItemMekaSuitArmor.getDamageAbsorbed` | [`crate::damage::get_damage_absorbed`] |
| `ItemMekaSuitArmor` decisions | [`crate::item::MekaSuitPart`] |
| `ItemMekaTool` decisions | [`crate::item::MekaTool`] |
| `IBlastingItem` | [`crate::blasting`] |
| `IModuleContainerItem`/`IRadialModuleContainerItem` | [`crate::interfaces`] |
| `ModuleDispenseBehavior`/`MekaSuitDispenseBehavior` | [`crate::dispense`] |
| `HUDElement` | A3's `HudElement`/`BasicHudElement`/`HudColor` (already ported, not restated) |

An item's *declaration* (components, rarity, stack size) belongs to the item registration crate;
this crate carries the facts the declaration needs (`MekaSuitPart::base_energy_capacity`,
`MekaSuitPart::tank`, `MekaTool::soul_surfer`-style module ids, the laser values) so the two are not
duplicated.

## File by file

(filled in as the port lands — see the module docs for each decision)

| Java file | Lines | Decision & target | Note |
|---|---:|---|---|
| `content/gear/package-info.java`, `mekasuit/package-info.java` | 6 | **Dropped** | `@NullMarked`. |
| `content/gear/Module.java` | 391 | **Ported** → `module.rs` | `Module` implements A3's `AnyModule`: the config list is immutable and `with_replaced_config`/`with_replaced_install_count` return a new module, as Java's do. Energy helpers (`getEnergyHandler`, `hasEnoughEnergy`, `useAllEnergy`, `usePossibleEnergy`, `getEnergyRateLimit`) run on Sunrise's `ITEM_ENERGY` capability inside nested transactions; the "open a transaction and never commit" probe is `module::simulate`. `InstalledModuleData` is Java's `{type, amount}` codec pair. |
| `content/gear/ModuleContainer.java` | 360 | **Ported** → `container.rs` | `InstalledModules` answers A3's `ModuleContainer` and carries the editing API: `add_module`, `remove_module`, `replace_module_config`, `toggle_enabled`, `toggle_handles_mode_change`, `disable_other_exclusives`, `update_enchantment`, `can_install`. Every edit writes one whole component through `ItemPlace::exchange`, so an abort leaves the item untouched (Java's `ItemAccessUtils.exchange`). Enchantment-aware modules set their level through `ItemEnchantments`; `HolderLookup.Provider` is not needed because Sunrise's `EnchantmentAwareModule::enchantment()` is an id. |
| `content/gear/ModuleContainer.java`'s `CODEC`/`STREAM_CODEC` | — | **Ported** → `component.rs` | The `mekanism:module_container` component as NBT, matching Mekanism's tag shape exactly (`modules: [{type, amount, config: [...]}]`, `enchantments: {levels, show_in_tooltip}`). A module's config list is decoded positionally against its install count; a tag without one takes the count's defaults. |
| `content/gear/ModuleHelper.java` | 205 | **Ported** → `helper.rs` | `Helper::global()` builds `AllModuleData` from the `mekanism:supported_modules` data map (containers, supported modules, supported items, and the conflicts computed from `ExclusiveFlag`s), cached until `process_data_maps` runs again. `as_stack`/`as_resource` build the `mekanism:module` item with its `mekanism:module_type` component. Dropping a destroyed container's modules is computed but needs a spawn call (gap). |
| `content/gear/IModuleContainerItem.java` | 132 | **Ported (functions)** → `interfaces.rs` | `getModules`, `hasInstalledModules`, `hasModule`, `isModuleEnabled`, `getEnabledModule`, `supportsSlotType`, `changeMode`, `getScrollTextComponent`. |
| `content/gear/IRadialModuleContainerItem.java` | 93 | **Ported (functions)** → `interfaces.rs` | `radial_modes` (Java's `getRadialData` minus the single-mode unwrap, which is B3's radial data) and the per-module `getMode`/`setMode` hooks are already A3's `CustomModule` methods. |
| `content/gear/HUDElement.java` | 69 | **Reused** → A3's `HudElement`/`BasicHudElement`/`HudColor` | The colours' config resolution is `mekasuit::hud_color_argb`. |
| `content/gear/IBlastingItem.java` | 88 | **Ported (geometry)** → `blasting.rs` | `blast_offsets`, `blast_positions`, `can_blast_block`; the ray/shape clip and the block loop are the caller's (they need the level). `ModuleVeinMiningUnit.canVeinBlock` is E14's. |
| `content/gear/ModuleDispenseBehavior.java` | 60 | **Ported (rule)** → `dispense.rs` | `DispenseOutcome` + `dispense_modules`; the dispenser hook is C1's. |
| `content/gear/MekaSuitDispenseBehavior.java` | 16 | **Ported (rule)** → `dispense.rs` | The built-in "equip" step is the game's `block_dispense_armor` hook. |
| `content/gear/mekasuit/GyroscopicStabilizationUnit.java` | 19 | **Ported** → `mekasuit/movement.rs` | `+1` submerged mining speed in the legs slot. |
| `content/gear/mekasuit/MotorizedServoUnit.java` | 22 | **Ported** → `mekasuit/movement.rs` | `min(1, 0.15 × installed)` sneak speed. |
| `content/gear/mekasuit/SoulSurferUnit.java` | 29 | **Ported** → `mekasuit/movement.rs` | `min(1, 0.33333334 × installed)` movement efficiency, and `minecraft:soul_speed`. |
| `content/gear/mekasuit/ModuleJetpackUnit.java` | 133 | **Ported** → `mekasuit/movement.rs` | Mode change, thrust multiplier (`hover` vs normal), `0.15` thrust per hydrogen, the jetpack HUD. Venting hydrogen on removal needs the chemical tank read (A9) and is left to the part. |
| `content/gear/mekasuit/ModuleElytraUnit.java` | 51 | **Ported** → `mekasuit/movement.rs` | Toggle on a key while disabled, the energy gate (`can_fly`) and the glide cost. |
| `content/gear/mekasuit/ModuleGravitationalModulatingUnit.java` | 121 | **Ported** → `mekasuit/movement.rs` | `BOOST_ENERGY_MULTIPLIER = 4`, `should_process` from the player's abilities, the boost vector `(0,0,1)`, the HUD toggle. |
| `content/gear/mekasuit/ModuleHydraulicPropulsionUnit.java` | 106 | **Ported** → `mekasuit/movement.rs` | `JumpBoost` `[0, 0.5, 1, 3, 5]`, `StepAssist` `[0, 0.5, 1, 1.5, 2]`, the jump cost `ceil(base × 10 × boost)`. |
| `content/gear/mekasuit/ModuleHydrostaticRepulsorUnit.java` | 51 | **Ported** → `mekasuit/movement.rs` | `min(1, 0.33333334 × installed)`, `BOOST_STACKS = 4`, the swim-boost energy. The "in a swimmable fluid" test is a gap. |
| `content/gear/mekasuit/ModuleLocomotiveBoostingUnit.java` | 138 | **Ported** → `mekasuit/movement.rs` | `SprintBoost` `[0, 0.05, 0.1, 0.25, 0.5]`, the `/5` air and water throttle, `clampToInt(usage × 10 × boost)`, the `ordinal < installed + 1` selection rule. |
| `content/gear/mekasuit/ModuleMagneticAttractionUnit.java` | 121 | **Ported** → `mekasuit/movement.rs` | `Range` `[0, 1, 3, 5, 10]`, `4 + range` radius, `ceil(usage × range)` per pull, the pull motion and the lightning length. The entity loop and the packet are the caller's (C5/E12). |
| `content/gear/mekasuit/ModuleInhalationPurificationUnit.java` | 84 | **Ported** → `mekasuit/protection.rs` | The magic absorb info (`mekaSuitMagicDamageRatio`, `mekaSuitEnergyUsageMagicReduce`), the effect categories, nine speed-ups per tick, the tick cost. |
| `content/gear/mekasuit/ModuleDosimeterUnit.java` | 49 | **Ported (rules)** → `mekasuit/protection.rs` | The colour bands (`< 0.1` warning, else danger) and the reading's text. The per-player dose attachment read is the HUD pass's. |
| `content/gear/mekasuit/ModuleGeigerUnit.java` | 49 | **Ported (rules)** → `mekasuit/protection.rs` | The colour bands against the baseline. |
| `content/gear/mekasuit/ModuleVisionEnhancementUnit.java` | 48 | **Ported** → `mekasuit/support.rs` | The per-tick energy and the toggle; Java applies no night vision itself. |
| `content/gear/mekasuit/ModuleNutritionalInjectionUnit.java` | 90 | **Ported (rules)** → `mekasuit/support.rs` | `MAX_FOOD = 20`, paste per food, the food-to-fill maths, the HUD ratio. Eating and the tank read are gaps until the player handle carries food. |
| `content/gear/mekasuit/ModuleChargeDistributionUnit.java` | 111 | **Ported (rules)** → `mekasuit/support.rs` | The two configs and the inventory charge cap; the equipment/inventory walk has no handle (gap). |
| `content/gear/mekasuit/ModuleElectrolyticBreathingUnit.java` | 113 | **Ported (rules)** → `mekasuit/support.rs` | `2^installed` air per tick, half in rain, the `0.11` water height, `max(ceil(hydrogen/2), oxygen)`. Air and rainfall are gaps. |
| `content/gear/shared/ModuleEnergyUnit.java` | 38 | **Ported** → `shared.rs` | `clampToLong(base × 2^installed)`; the removal clamp needs the item's energy container (A9). |
| `content/gear/shared/ModuleColorModulationUnit.java` | 26 | **Ported** → `shared.rs` | The colour config value. |
| `item/gear/ItemMekaSuitArmor.java` | 483 | **Ported** → `item/mekasuit.rs` + `damage.rs` | The per-slot laser values (`0.15/0.2`, `0.3/0.4`, `0.1875/0.25`, `0.1125/0.15`), the base capacity and charge rate per piece, the two fill-only tanks, the armour bar, the jetpack and elytra decisions, the absorption table (`0.15/0.3/0.4/0.95`) and the full `getDamageAbsorbed` pipeline. |
| `item/gear/ItemMekaTool.java` | 456 | **Ported** → `item/mekatool.rs` | The block cost (half, at least one, for zero hardness), the shortfall speed, the silk surcharge, slow mode's chance, the weapon cost `usage × damage/4`, the reduced-power damage, the teleport cost `ceil(usage × √d)`, vein mining's `0.5 × d^(1.5|2)`, and the radial id. |

## Tests

`tests.rs` covers the data: the registry's stack sizes/flags/defaults, the component round trip
(encode → decode → encode is stable), the tag shape (`type`/`amount`/`config` and the six configs of
a four-unit jetpack), an unknown module type being reported and skipped, install-count changes
keeping and dropping values, a packet's out-of-range value being sanitised to the default, an
unknown config name being refused, container deduplication, and the registry's id uniqueness.

Per-module tests with Mekanism's numbers: `mekasuit/config.rs` (`JumpBoost`, `StepAssist`,
`SprintBoost`, `ThrustMultiplier`, `Range`, the Java float labels), `shared.rs` (energy-capacity
doubling), `damage.rs` (the absorption table and `absorbDamage`'s full/partial/empty cases),
`blasting.rs` (the per-face offset table and the two radii), `dispense.rs` (the outcome merge),
`item/mekasuit.rs` (laser values, capacity doubling, which piece flies), `item/mekatool.rs` (destroy
energy, shortfall speed, reduced damage, teleport cost, vein multipliers).

## What E14 and E11 take from here

- **E14 (the other tools and the Meka-Tool's own modules)**: `crate::registry::Modules` is the module
  table; add `content/gear/mekatool`'s modules there in the same shape (`entry(path, ...)`) and they
  decode, install and tick like the MekaSuit's. `content/gear/shared` is here because both need it
  (`EnergyUnit::capacity` is what gives a Meka-Tool its capacity). `crate::blasting` holds the
  geometry `ModuleVeinMiningUnit`/`ModuleBlastingUnit` use; `crate::dispense` the dispenser rule;
  `crate::interfaces::change_mode` the mode-key dispatch. `ModuleConfigListCodec` and the config
  helpers are A3's; the enum wrappers in `mekasuit::config` are the pattern for new ones.
- **E11 (armour/item renderers and the HUD)**: `InstalledModules::hud_elements`/`hud_strings` already
  collect what a HUD layer draws, and each module's `add_hud_elements` says what it wants (icon id,
  text, `HudColor`); `mekasuit::hud_color_argb` resolves a colour against the client config.
  `mekasuit::radiation_text` formats a reading. The MekaSuit model reads installed module ids from
  `Helper::module_container`, and the per-piece laser values are facts on `MekaSuitPart`.
- **The core mod's registration (currently `LATER(E15)` in `crates/mekanism/src/lib.rs`)**:
  `Modules::declare_all(registrar)` declares `mekanism:module` and its entries;
  `Helper::module_stack` resolves the `mekanism:module` item through the calling host;
  `Helper::global().process_data_maps(host)` on `data_maps_updated`; and the dispenser behaviours
  are `dispense::DispenseOutcome`.

## State

`cargo check`, `cargo test` (35 tests) and `cargo clippy --all-targets -- -D warnings` are green in
the package's sandbox (`e15-verify8`). The crate is `mekanism-gear` (5,844 lines over 18 files under
`src/`, every one carrying Mekanism's MIT notice).

What is **not** here, and who owns it:

- **The Meka-Tool's own modules** (`content/gear/mekatool`, E14): they add their `entry(path, …)`
  rows to [`crate::registry::Modules`] and implement `CustomModule` the way `mekasuit/*` does.
- **`content/gear/shared`'s removal clamp** (`ModuleEnergyUnit.onRemoved`) and the item energy
  container itself: the container is package A9's component, the clamp runs on the item's energy
  handler, which the item registration owns.
- **The player-tick half of the movement modules** (thrust application, `moveRelative`, the
  jump/swing/step hooks): `CommonPlayerTickHandler` is outside this package; the per-module energy
  and boost numbers it needs are here.
- **The HUD layer and every renderer** (E11/E12): this crate collects the elements and their
  colours/icons, and draws nothing.
- **Wiring into `crates/mekanism`** (the core mod's `LATER(E15)` notes): `Modules::declare_all`,
  `Helper::global().process_data_maps` and the two dispense behaviours.
