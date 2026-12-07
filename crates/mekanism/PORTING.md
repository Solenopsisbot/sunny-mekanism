# Mekanism Core Package A7 — Porting Ledger

Upstream: `mekanism-src/src/main/java/mekanism/common/` (`Mekanism.java`, `MekanismLang.java`, `tier/`, `upgrade/`, `base/`, `base/holiday/` — 48 Java files, 3,747 lines; Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`).
Sunrise reference: `sunrise` (`crates/sunrise-mod-vocab/src/hooks/`, `crates/sunrise-mod-vocab/src/host/`, `crates/sunrise-mod-vocab/src/parts/`).

| Java file | Decision & target | Note |
|---|---|---|
| `Mekanism.java` | **Mapped** → `mekanism::Mekanism` (`src/lib.rs`) | Single `#[mod_api::sunrise_mod] impl Hooks` covering config registration (`MekanismConfig::register_global`), `HolidayManager::init`, `server_started`/`server_stopped`, `level_load`/`level_unload`, `client_level_load`/`client_level_unload`, `tags_updated`, `data_maps_updated`, `datapack_sync`, `add_server_reload_listeners`, `register_commands`, `register_cauldron_interaction`, `item_attribute_modifier`, `client_setup`, `player_logged_in`/`player_logged_out`, `client_player_logging_in`/`client_player_logging_out`. Unported subsystems marked with `// LATER(<pkg>)`. |
| `MekanismLang.java` | **Ported** → `mekanism::lang::MekanismLang` (`src/lang.rs`) | All 808 enum variants with exact translation keys (798 verified against carried `mods/mekanism/assets/mekanism/lang/en_us.json`, plus 1 vanilla key, 4 JEI keys, 4 optional pack descriptions, and 1 legacy upstream key), `HasTranslationKey`, `LangEntry`, `From<MekanismLang> for TextArg`. |
| `tier/BinTier.java` | **Mapped** → `mekanism::tier::BinTier` (`src/tier.rs`) | 5 tiers (`Basic`..`Creative`); reads live config from `MekanismConfig::tiers().bin(base_tier)` instead of Java's mutable `setConfigReference`. Implements `StorageTier` + `TierTooltip`. |
| `tier/CableTier.java` | **Mapped** → `mekanism::tier::CableTier` (`src/tier.rs`) | 4 tiers; reads `MekanismConfig::tiers().cable(base_tier)`. Implements `Tier` + `TierTooltip`. |
| `tier/ChemicalTankTier.java` | **Mapped** → `mekanism::tier::ChemicalTankTier` (`src/tier.rs`) | 5 tiers; reads `MekanismConfig::tiers().chemical_tank(base_tier)`. Implements `StorageTier` + `TierTooltip`. |
| `tier/ConductorTier.java` | **Mapped** → `mekanism::tier::ConductorTier` (`src/tier.rs`) | 4 tiers; reads `MekanismConfig::tiers().conductor(base_tier)`; preserves `Color::rgbad(0.2, 0.2, 0.2, 1.0)` base color. Implements `Tier` + `TierTooltip`. |
| `tier/EnergyCubeTier.java` | **Mapped** → `mekanism::tier::EnergyCubeTier` (`src/tier.rs`) | 5 tiers (Ultimate transfer rate defaults to `i32::MAX`); reads `MekanismConfig::tiers().energy_cube(base_tier)`. Implements `StorageTier` + `TierTooltip`. |
| `tier/FactoryTier.java` | **Ported** → `mekanism::tier::FactoryTier` (`src/tier.rs`) | 4 tiers with `processes = 3, 5, 7, 9`. Implements `Tier`. |
| `tier/FluidTankTier.java` | **Mapped** → `mekanism::tier::FluidTankTier` (`src/tier.rs`) | 5 tiers; reads `MekanismConfig::tiers().fluid_tank(base_tier)`. Implements `StorageTier` + `TierTooltip`. |
| `tier/InductionCellTier.java` | **Mapped** → `mekanism::tier::InductionCellTier` (`src/tier.rs`) | 4 tiers (`8e9`..`4e12`); reads `MekanismConfig::tiers().induction_cell(base_tier)`. Implements `Tier` + `TierTooltip`. |
| `tier/InductionProviderTier.java` | **Mapped** → `mekanism::tier::InductionProviderTier` (`src/tier.rs`) | 4 tiers (`256k`..`131_072k`); reads `MekanismConfig::tiers().induction_provider(base_tier)`. Implements `Tier` + `TierTooltip`. |
| `tier/IStorageTier.java` | **Ported** → `mekanism::tier::StorageTier` (`src/tier.rs`) | Trait extending `mekanism_api::tier::Tier` with `capacity`, `transfer_rate`, `is_creative`, `text_color`, `add_capacity_tooltip`. |
| `tier/PipeTier.java` | **Mapped** → `mekanism::tier::PipeTier` (`src/tier.rs`) | 4 tiers; reads `MekanismConfig::tiers().pipe(base_tier)`. Implements `StorageTier` + `TierTooltip`. |
| `tier/TransporterTier.java` | **Mapped** → `mekanism::tier::TransporterTier` (`src/tier.rs`) | 4 tiers; reads `MekanismConfig::tiers().transporter(base_tier)`. Exact tick-rate tooltip math. Implements `Tier` + `TierTooltip`. |
| `tier/TubeTier.java` | **Mapped** → `mekanism::tier::TubeTier` (`src/tier.rs`) | 4 tiers; reads `MekanismConfig::tiers().tube(base_tier)`. Implements `StorageTier` + `TierTooltip`. |
| `tier/package-info.java` | **Dropped** | Java `@NullMarked` annotation stub. |
| `upgrade/IUpgradeData.java` | **Ported** → `mekanism::upgrade::{UpgradeData, UpgradeComponentWriter, read_components}` (`src/upgrade/mod.rs`) | Marker trait + `Compound` component serialization helper matching `IUpgradeData.readComponents`. |
| `upgrade/BinUpgradeData.java` | **Ported** → `mekanism::upgrade::BinUpgradeData` (`src/upgrade/mod.rs`) | Generic over downstream `BinInventorySlot` (`// LATER(B8)`). |
| `upgrade/ChemicalTankUpgradeData.java` | **Ported** → `mekanism::upgrade::ChemicalTankUpgradeData` (`src/upgrade/mod.rs`) | Preserves all fields and component `Compound` snapshot (`// LATER(B8, C3, C4, E17)`). |
| `upgrade/EnergyCubeUpgradeData.java` | **Ported** → `mekanism::upgrade::EnergyCubeUpgradeData` (`src/upgrade/mod.rs`) | Preserves all fields and component `Compound` snapshot (`// LATER(B8, C3, C4)`). |
| `upgrade/FluidTankUpgradeData.java` | **Ported** → `mekanism::upgrade::FluidTankUpgradeData` (`src/upgrade/mod.rs`) | Preserves all fields and component `Compound` snapshot (`// LATER(B8, C3, C4)`). |
| `upgrade/MachineUpgradeData.java` | **Ported** → `mekanism::upgrade::MachineUpgradeData` (`src/upgrade/mod.rs`) | Both single-machine (`new_machine`) and factory (`new_factory`) constructors (`// LATER(B7, B8, C3, C4)`). |
| `upgrade/AdvancedMachineUpgradeData.java` | **Ported** → `mekanism::upgrade::AdvancedMachineUpgradeData` (`src/upgrade/mod.rs`) | Wraps `MachineUpgradeData` + `stored`, `chemical_slot`, `used_so_far`. |
| `upgrade/CombinerUpgradeData.java` | **Ported** → `mekanism::upgrade::CombinerUpgradeData` (`src/upgrade/mod.rs`) | Wraps `MachineUpgradeData` + `extra_slot`. |
| `upgrade/SawmillUpgradeData.java` | **Ported** → `mekanism::upgrade::SawmillUpgradeData` (`src/upgrade/mod.rs`) | Wraps `MachineUpgradeData`; single-sawmill constructor pairs primary + secondary output slots. |
| `upgrade/package-info.java` | **Dropped** | Java `@NullMarked` annotation stub. |
| `upgrade/transmitter/TransmitterUpgradeData.java` | **Ported** → `mekanism::upgrade::transmitter::TransmitterUpgradeData` (`src/upgrade/transmitter.rs`) | `redstone_reactive` + 6-face `connection_types` (`// LATER(E5)`). |
| `upgrade/transmitter/LogisticalTransporterUpgradeData.java` | **Ported** → `mekanism::upgrade::transmitter::LogisticalTransporterUpgradeData` (`src/upgrade/transmitter.rs`) | Preserves `color`, `transit`, `needs_sync`, `next_id`, `delay`, `delay_count` (`// LATER(E5, E7)`). |
| `upgrade/transmitter/ResourceTransmitterUpgradeData.java` | **Ported** → `mekanism::upgrade::transmitter::ResourceTransmitterUpgradeData` (`src/upgrade/transmitter.rs`) | Wraps `TransmitterUpgradeData` + generic `buffer` (`// LATER(E5, E6)`). |
| `upgrade/transmitter/ThermodynamicConductorUpgradeData.java` | **Ported** → `mekanism::upgrade::transmitter::ThermodynamicConductorUpgradeData` (`src/upgrade/transmitter.rs`) | Wraps `TransmitterUpgradeData` + `heat: f64`. |
| `upgrade/transmitter/UniversalCableUpgradeData.java` | **Ported** → `mekanism::upgrade::transmitter::UniversalCableUpgradeData` (`src/upgrade/transmitter.rs`) | Wraps `TransmitterUpgradeData` + `buffer` (`// LATER(E5, E6)`). |
| `upgrade/transmitter/package-info.java` | **Dropped** | Java `@NullMarked` annotation stub. |
| `base/IChemicalConstant.java` | **Ported** → `mekanism::base::ChemicalConstant` (`src/base/mod.rs`) | Trait returning `Identifier`, `color`, `temperature`, `density`, `viscosity`, `light_level`. |
| `base/IModModule.java` | **Ported** → `mekanism::base::ModModule` (`src/base/mod.rs`) | Trait for Mekanism addon modules (`version`, `name`, `reset_client`, `reset_client_dimension_changed`, `launch_client`). |
| `base/KeySync.java` | **Ported** → `mekanism::base::{KeySync, KeySet}` (`src/base/mod.rs`) | Thread-safe per-player active key tracking (`ASCEND = 0`, `BOOST = 1`). |
| `base/MekanismPermissions.java` | **Mapped** → `mekanism::base::permissions::{MekanismPermissions, PermissionNode, CommandPermissionNode}` (`src/base/permissions.rs`) | All 26 exact `mekanism.*` permission node names and vanilla fallback `PermissionLevel` checks mapped onto `mod_api::PermissionLevel` and `Players::profile_permission_level`. Custom permission-node gap recorded in `docs/gaps/port-a7.md`. |
| `base/MekFakePlayer.java` | **Mapped** → `mekanism::base::fake_player::{MekFakePlayer, EmulatedOwner, ActiveFakePlayer}` (`src/base/fake_player.rs`) | Backed by Sunrise `ServerHost::fake_player` + `PlayerRef::remove_fake` with exact default UUID `46e82cd0-d480-3d48-800a-77431ede078e` (`"[Mekanism]"`) and owner emulation (`"[Mekanism] <owner>"`). |
| `base/PlayerState.java` | **Mapped** → `mekanism::base::player_state::PlayerState` (`src/base/player_state.rs`) | Tracks active jetpacks, scuba masks, gravitational modulators, and `minecraft:step_height` transient modifier via `LivingRef` attribute APIs. Elytra disengage maps to `LivingRef::stop_gliding` (`NeoForgeMod.GLIDING_FLIGHT` gap recorded in `docs/gaps/port-a7.md`). |
| `base/ProfilerConstants.java` | **Ported** → `mekanism::base::profiler_constants` (`src/base/mod.rs`) | All 28 public profiler section string constants matching upstream verbatim. |
| `base/TagCache.java` | **Mapped** → `mekanism::base::tag_cache::{TagCache, MatchingStacks}` (`src/base/tag_cache.rs`) | Wildcard item/block tag and mod-ID caches + `#mekanism:miner_blacklist` checks backed by `Host::tags()`, `KeysHost`, `BlockStatesHost::block_item`, and `mekanism_helpers::WildcardMatcher`. Cleared in `Hooks::tags_updated`. |
| `base/package-info.java` | **Dropped** | Java `@NullMarked` annotation stub. |
| `base/holiday/Holiday.java` | **Ported** → `mekanism::base::holiday::Holiday` (`src/base/holiday.rs`) | All 5 holidays (`AprilFools`, `Christmas`, `May4`, `NewYear`, `Pride`), exact serialized names, themed borders, Christmas sound swaps, Pride icon and 11 Pride Robit skin IDs. |
| `base/holiday/HolidayManager.java` | **Ported** → `mekanism::base::holiday::HolidayManager` (`src/base/holiday.rs`) | Reads `MekanismConfig::local().holidays`, refreshes lazily on date rollover (no daemon thread), filters sounds, selects Robit skins, and tracks per-day notification state. |
| `base/holiday/HolidayMessage.java` | **Ported** → `mekanism::base::holiday::HolidayMessage` (`src/base/holiday.rs`) | Stores themed border + body lines and builds the full chat notification list. |
| `base/holiday/KnownDate.java` | **Ported** → `mekanism::base::holiday::KnownDate` (`src/base/holiday.rs`) | Date predicate trait. |
| `base/holiday/MonthlyDate.java` | **Ported** → `mekanism::base::holiday::MonthlyDate` (`src/base/holiday.rs`) | Whole-month matcher (Pride = June). |
| `base/holiday/YearlyDate.java` | **Ported** → `mekanism::base::holiday::YearlyDate` (`src/base/holiday.rs`) | Month/day matcher + zero-dep UTC calendar date conversion. |
| `base/holiday/package-info.java` | **Dropped** | Java `@NullMarked` annotation stub. |

## Summary counts (48 Java files)

- **Ported**: **27** Java files
- **Mapped** (ported onto Sunrise mod API / `mekanism-config`): **16** Java files
- **Dropped**: **5** Java files (`package-info.java` `@NullMarked` stubs)

## The machine part's seam (`src/content/`, `src/actions.rs`)

The block entity part, the family table and the server actions are not Java files of this package;
they are the core mod's wiring over the packages below it, and A7's ledger keeps them here so a later
package finds the seam rather than a `// LATER` note.

- **`MachineTile`** (`src/content/mod.rs`) is the machine value a block entity's attachment holds: the
  facts, state, attributes, `run` (the recipe loop), `save`/`load`, the GUI arms, the menu values
  (`track_container`, `menu_value`, `menu_payload`), the recipe containers, and — since round 10 —
  `upgrades()`, the machine's `TileComponentUpgrade` (`IUpgradeTile.getComponent`). `machine_tile!`
  implements it and C3's `TileTick` for a family's machine type; a family whose tick cannot use the
  macro (E3c's and E3d's enums, E4's mutex) hand-writes the same two impls.
- **A family builds its machine with `Upgrades::for_block(block_type)`**
  (`crates/mekanism-machines/src/base.rs`), so a machine whose block declares
  `AttributeUpgradeSupport` owns a component from construction and the energy container's clone of
  `Upgrades` reads the same query. `Machine::tick_upgrades` installs (C3's step 3) and the family's
  `TileTick::tick_upgrades` recalculates the machine's own numbers in that tick.
- **`src/actions.rs`** is the mod's one `ServerActions` implementation (`install_actions`,
  `docs/gaps/port-w27.md` for the rows without an owner). A row is installed by giving its method a
  body that resolves the tile or the opening and calls the owner crate; the `upgrades` row resolves
  `machine_of(host, tile)` and answers `MachineTile::upgrades` (`PacketRemoveUpgrade.java:36-44`).
  Its tests build a family's value and lock it directly, because the block-entity read needs a
  `FakeBlockEntity` (`docs/gaps/port-w50.md`).
- **A family's menu declares its container in one of three shapes**
  (`docs/gaps/triage-port-13.md` §1-3): `MenuContainer::Handler` is the default — the menu's slots
  are the block entity's container, index for index, every side reaching every slot — and any other
  shape is a family override of `MachineFamily::menu_container`. `MenuContainer::Closed` keeps that
  correspondence but closes every face (Java spells the automation rule on the slot: the QIO drive
  array's `notExternal`, the crafting windows' manual slots). `MenuContainer::Inert { slots }` is a
  menu that is **not** the block's handler — a component's window over a handler with none — so the
  block declares `slots` container slots, no side reaches them, and it opens no menu until a block
  menu's slot can come from other storage (Sunrise #7868, `docs/gaps/port-w57.md`). E16 is the first
  family to use all three.
- **`src/content/e16.rs`** is the QIO family: `MACHINE_IDS`' five QIO rows (`MekanismBlocks.java
  :911-943`), `QioTile` behind `MachineTileOf`, its `TileTick` (step 7 runs the tile, which needs the
  level and the state), `GuiArms` over `PacketGuiInteract`'s five QIO arms and the adapter's item arm,
  and `QioSlotRules`, the drive array's `menu_slot_rules` part (`QIODriveSlot.java:25`, `:34-40`).
  The frequency window's opener is `src/actions.rs`'s `QioFrequencySelect` arm.
- **`MachineInteraction` forwards `consume_item` beside `consume`**: the machine's own class first,
  then the base tile's, which is Java's subclass order for `PacketTileGuiInteractItem`.

## W59. The frequency component reaches the GUI handler, and the server tick hooks

- **`MachineTile::frequency_component`** (the trait's default `None`) is `IFrequencyHandler`'s
  frequency handler: `e16.rs` forwards `Some(self.0.frequency())`, and `block_entity_on_load` gives
  the base `TileInteraction` `.with_frequency(component)` when the machine answers one. That is what
  makes `PacketSetTileFrequency` reach a QIO tile's component
  (`crates/mekanism-network/src/to_server/frequency.rs:295-340`), and the tile's next tick adds its
  drives.
- **`src/server.rs`** gains `server_tick` (the manager's tick at `ServerTickEvent.Post`, Java's
  `CommonWorldTickHandler.java:70-74`), `world_save_start` (the manager's dirty lookups, Java's
  `SavedData` save) and `register_frequencies` in `server_started`
  (`mekanism_qio::frequency::register_frequencies`, the teleporter's registration's counterpart).
  `lib.rs`'s `Hooks` forwards the two hooks; the generated signature takes
  `host: &mut dyn ServerHost` and `event.phase` is `ServerTickPhase::ServerTickEnd` for `.Post`.
- **E16's menu values** are `MachineTile::track_container`/`menu_value`/`menu_payload` over
  `QioTile`, and `E16::tracked_slots` answers `QioTile::menu_width` — the four QIO menu files'
  `data_slots` are that count (drive array 2, dashboard 3, importer 6, exporter 7, redstone adapter
  8; the adapter's two tracked `long`s are two `i32` slots each, so the planning brief's 6 counted
  them as one — `docs/gaps/port-w59.md`).
