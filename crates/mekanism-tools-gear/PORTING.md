# Mekanism Package E14 — tools and armour: porting ledger

Upstream: `mekanism-src/src/main/java/mekanism/common/item/gear/` and
`.../content/gear/mekatool/` (Mekanism 10.8.0, branch `26.3`).
Sunrise reference: `sunrise` (`crates/sunrise-mod-api`, `crates/sunrise-mod-vocab`).

Package E14 is `common/item/gear` minus the MekaSuit and Meka-Tool classes (E15 ported those with the
module system) plus `content/gear/mekatool` (nine module types). Scoped from
`docs/mekanism-map.md` §4's E14 row. `ItemConfigurator` and `ItemNetworkReader` live in
`common/item` (E13's package) and stay there; nothing here duplicates them.

## How the port is shaped

A Mekanism item class is `Item.Properties` (components, stack size, rarity, attack attributes) plus
`@Override`s. In Sunrise an item is a **declaration** (`mod_api::Item`) plus an
**`ItemPart`** registered for it, so each file below is:

- a declaration builder (`ItemX::declaration(&self, [id])`) naming the component patch Mekanism sets;
- behaviour that needs no host, ported as functions with unit tests whose expected values come from
  Mekanism's own code or from `GearConfig`/`MekanismStartupConfig` defaults;
- the parts the mod API covers: the container bar (`item_bar`), the enchantment gate
  (`supports_enchantment`) and the block-break comparison (`should_cause_block_break_reset`), plus
  `HudProvider` (E13's overlay contract) and `ModeChange`/`ModeItem` (E13's mode contract) on the
  item types;
- **one attribute listener** for the whole package (`gear/attributes.rs`): Sunrise's
  `item_attribute_modifier` is a `Hooks` method, not an `ItemPart` one
  (`crates/sunrise-mod-vocab/src/hooks/item_attribute_modifier.rs:22`), so `GearAttributes` requests
  the four item keys in `register` and the mod's `Hooks` impl forwards the hook to
  `GearAttributes::adjust`;
- `// LATER(<package>)` for the moment another package owns, and a row in `docs/gaps/port-e14.md`
  for anything the mod API cannot express.

Item ids, component ids, config keys and lang keys are Mekanism's, so its data files load unchanged.
The vanilla components a declaration sets (`minecraft:equippable`, `minecraft:enchantable`,
`minecraft:glider`, `minecraft:consumable`, `minecraft:tool`, `minecraft:weapon`,
`minecraft:repairable`, `minecraft:durability`) are written as the NBT their codecs decode
(`src/declar.rs`, checked against `crates/sunrise-world/src/component_value/source.rs`).

## File-by-file: items

| Java file | Lines | Decision & target | Note |
|---|---:|---|---|
| `gear/package-info.java` | 3 | **Dropped** | `@NullMarked`. |
| `gear/ItemSpecialArmor.java` | 18 | **Ported** → `gear/special_armor.rs` | `supportsEnchantment` = the stack's own `minecraft:enchantable`, the gate every Mekanism piece uses. |
| `gear/ItemChemicalArmor.java` | 25 | **Ported** → `gear/special_armor.rs` | The chemical bar (`isBarVisible`/`getBarWidth`/`getBarColor`) as `item_bar`; the colour needs the chemical's datapack entry (gap E14-2). |
| `gear/ItemHazmatSuitArmor.java` | 47 | **Ported** → `gear/hazmat.rs` | `getShieldingByArmor` (0.25/0.4/0.2/0.15, summing to 1), the four ids and `HazmatSuit::register_all` for the `mekanism:radiation_shielding` item capability. |
| `gear/ItemScubaMask.java` | 24 | **Ported** → `gear/scuba_mask.rs` | `enchantable(9)` plus aqua affinity in `supports_enchantment`. |
| `gear/ItemScubaTank.java` | 81 | **Ported** → `gear/scuba_tank.rs` | Oxygen tank, boolean mode, HUD lines, `ModeChange`; bar through `item_bar`. |
| `gear/ItemJetpack.java` | 110 | **Ported** → `gear/jetpack.rs` | `useJetpackFuel` (`0.15 * extracted(1)`) through E13's `JetpackItem`, four modes, HUD with the `%.0f` percentage, armored material via `item_attribute_modifier`. The flight tick is the player-tick handler's (`CommonPlayerTickHandler`), and E13 owns the maths. |
| `gear/ItemFreeRunners.java` | 128 | **Ported** → `gear/free_runners.rs` | Mode, charge, `MOVEMENT_EFFICIENCY +1` in `normal` mode, armored material, HUD line. Step-up and fall reduction are the player-tick handler's. `canWalkOnPowderedSnow` has no hook (gap E14-3). |
| `gear/ItemAtomicDisassembler.java` | 350 | **Ported** → `gear/atomic_disassembler.rs` | `DisassemblerMode`'s five modes (efficiency, config energy, enabled flag, colour, icon), `getDestroyEnergy`, `getDestroySpeed`'s shortfall, the slow-mode chance, `adjustAttributes` (replace damage and speed), the `minecraft:weapon`/`tool` components and the HUD lines. The vein walk is `mekatool/vein.rs`. |
| `gear/ItemElectricBow.java` | 162 | **Ported** → `gear/electric_bow.rs` | Arrow cost 1/5 by flame mode, `fires`, Flame granted by the mode and refused by the anvil, `shouldCauseBlockBreakReset` ignoring energized components, HUD line. Vanilla's bow does the shooting. |
| `gear/ItemFlamethrower.java` | 256 | **Ported** → `gear/flamethrower.rs` | `FlamethrowerMode`'s three modes, the fuel gate (`hasChemical`, a unit a tick), the bar and HUD lines. `EntityFlame` spawn is the entity package's (gap E14-4). |
| `gear/ItemCanteen.java` | 119 | **Ported (arithmetic)** → `gear/canteen.rs` | The drink gate and the fill arithmetic (`missingFood`, `extracted / pastePerFood`, `foodToFill * pastePerFood`), the 32-tick drink. The eat itself needs player food data (gap E14-1, same as `docs/gaps/port-e15.md`). |
| `MekanismItems.HDPE_REINFORCED_ELYTRA` | 15 | **Ported** → `gear/hdpe_elytra.rs` | 648 durability, epic, glider, chest equip with the elytra sound and no damage on hurt, repaired by an HDPE sheet. |
| `ItemMekaSuitArmor.java`, `ItemMekaTool.java` | 939 | **Not this package** | E15 (`mekanism-gear`): `mekanism_gear::item::MekaTool` carries the tool's formulas, which this crate calls (`destroy_energy`). |

## File-by-file: Meka-Tool modules

| Java file | Lines | Decision & target | Note |
|---|---:|---|---|
| `mekatool/ModuleExcavationEscalationUnit.java` | 211 | **Ported** → `mekatool/excavation.rs` | Six modes with Mekanism's efficiencies (0/4/16/32/64/128) and config costs, `installed + 2` reach, mode change writing `mekanism:efficiency`, HUD and scroll lines. Radial menu is E12's. |
| `mekatool/ModuleAttackAmplificationUnit.java` | 82 | **Ported** → `mekatool/attack.rs` | Six damage values, `installed + 2` selectable, HUD line; the tool's `getDamage` is E15's `MekaTool::attack_damage`. |
| `mekatool/ModuleFarmingUnit.java` | 343 | **Ported (shapes + energy)** → `mekatool/farming.rs` | Five diameters, the axe/flat position shapes, `energyUsage * itemDamagePerUse`, the `shovel_douse` ability. The transform (state provider, loot, sound) is the game's `block_tool_modification` data, applied per position by the caller. |
| `mekatool/ModuleShearingUnit.java` | 176 | **Ported (decisions)** → `mekatool/shearing.rs` | The three shears abilities, `disarm_cost` (destroy energy + silk), `can_dig`'s epsilon rule, trim and entity costs. The shear itself is the game's `on_sheared`/`block_tool_modification`. |
| `mekatool/ModuleBlastingUnit.java` | 168 | **Ported** → `mekatool/blasting.rs` | Five radii, `2r + 1` labels, `installed + 1` reach, mode change, HUD line. |
| `mekatool/ModuleVeinMiningUnit.java` | 296 | **Ported** → `mekatool/vein.rs` | Extended-mode boolean (gated by `gear.mekaToolExtendedMining`), five ranges, and `findPositions` as a breadth-first walk over a `VeinWorld` (same order, same `maxCount`, `TraversalDistance`). Lightning packets are E12's. |
| `mekatool/ModuleTeleportationUnit.java` | 14 | **Ported** → `mekatool/teleportation.rs` | `requires_block_target`. The teleport cost is E15's `MekaTool::teleport_energy`, the move the game's `entity_teleport`. |
| `mekatool/package-info.java` | 3 | **Dropped** | `@NullMarked`. |
| `registries/MekanismModules.java` (Meka-Tool rows) | 50 | **Ported** → `registry.rs` | Nine declarations in Mekanism's order with their rarity, stack size, exclusivity, mode and HUD flags and config lists. |

## Reuse, not duplication

- **E15 (`mekanism-gear`)**: `Module`, `InstalledModules`, the `mekanism:module_container` codec, the
  module declarations helper surface (`ModuleDataBuilder`, `ExclusiveFlag`),
  `shared::SimpleEnchantmentAwareUnit` (silk touch, fortune) and `item::MekaTool`'s formulas.
- **E13 (`mekanism-items`)**: `ModeChange`/`ModeItem`/`DisplayChange`, `HudProvider`, `ChemicalItem`,
  `JetpackItem`/`JetpackMode`, `FreeRunnerItem`/`FreeRunnerMode`, `ItemEnergized::bar`, and the
  configurator and network reader themselves.
- **A9 (`mekanism-components`)**: `mekanism:energy`/`chemicals`/`fluids` containers and their bar
  maths; every mode component descriptor (`SCUBA_TANK_MODE`, `JETPACK_MODE`, …).
- **A1/A3/A8**: capabilities (`CHEMICAL_CAP`, `RADIATION_SHIELDING`), the gear traits and
  `ModuleEntry`/`ModuleRegister`.

## Tests

60 unit tests, all inline next to the code that owns each number, with expected values from
Mekanism's source or its config defaults: mode tables and ordinals, `getDestroyEnergy`/
`getDestroySpeed`, the attack-damage interpolation (`divideToLevel(2, 5) == 0.4`, so 10.4), the
slow-mode chance, the electric bow's costs and flame rules, the hazard ratios, the jetpack's `0.15`
fuel and armored material, the free runners' movement-efficiency rule, the canteen's paste
arithmetic (`mbPerFood` 50), the blasting (`installed + 1`, so one unit selects two), farming,
excavation (`installed + 2`, so one unit selects three) and vein config tables, the vein walk's
breadth-first order and its `initial + maxCount * tracker` budget, the shearing costs and the module
registry order. `cargo test -p mekanism-tools-gear` runs them; `cargo clippy -p
mekanism-tools-gear --all-targets -- -D warnings` is clean.

## Two places where the port moved, not the test

- `ModuleVeinMiningUnit.findPositions` (`:141-182`): Java sizes the walk from an
  `oreTracker` map of *every* block being followed (the mined block's kind, with its ore flag),
  not from a list of ores, so the limit is `initial + maxCount * tracker.size()`. `find_positions`
  takes `&[(kind, is_ore)]` for that reason (`mekatool/vein.rs`).
- `ItemChemicalArmor`'s bar colour is the chemical's own tint; `item_bar`'s host has no level to
  read the `mekanism:chemical` registry entry from, so the bar takes vanilla's colour (gap row).
- Sunrise's `AttackDamage`/`BlastRadius`/`ExcavationMode` bounds are the `createBounded(...,
  installed + N)` ones from `MekanismModules.java:71-120`, which is why one unit selects three
  excavation modes and two blasting radii.

## Registration the core mod still has to do

`Modules::declare_all(registrar)` (this crate's rows), `HazmatSuit::register_all(registrar)`, and
each item's `declaration()` passed to `Content::declare`. The core mod (`crates/mekanism`) is not
this package's file, so the coordinator wires them, as with E15's `Modules::declare_all`.
