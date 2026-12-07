# Porting ledger: package C3 — the machine base hierarchy

Upstream: `mekanism-src/src/main/java/mekanism/common/` — `tile/base`,
`tile/prefab` and `tile/interfaces` (Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`). MIT,
© 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Package C3 of [../mekanism-map.md](../mekanism-map.md) §4: `TileEntityMekanism` (1,552 Java
lines), its two bases (`TileEntityUpdateable`, `CapabilityTileEntity`), the prefab machines, and
the tile interfaces. Java: 41 files, 4,148 lines. Rust: 3,561 lines in `crates/mekanism-tile`, 46 tests.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common
for d in tile/base tile/prefab tile/interfaces; do find $d -name '*.java' | xargs wc -l | tail -1; done
cd crates/mekanism-tile && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where the port went

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `tile/base/TileEntityMekanism.java` | 1,552 | **Ported as pieces** → `facts::TileFacts` (the `supports*`/`has*` fields), `state::TileState` + `redstone::RedstoneState` + `active::Active` + `comparator::ComparatorState` (the saved fields and their machines), `tick::run` (the `tickServer` order) | Rust has no base class a machine overrides, so the class's four jobs are four modules: what the block type says (facts), what is saved (state), the three small state machines (redstone, active, comparator), and the tick order (tick). Everything the class forwards — the frequency component, the upgrade component, the chunk loader, the energy update, the machine's own `onUpdateServer`, the radiation scale, the energy tracker — is a method of `tick::TileTick` that the machine package answers. |
| `tile/base/TileEntityUpdateable.java` | 196 | **Mapped** → the mod API's own block-entity callbacks | `setChanged`/`markForSave`/`saveAdditional`/`loadAdditional`/`getUpdateTag`/`handleUpdateTag`/`sendUpdatePacket`/`onAdded`/`preRemoveSideEffects` are `block_entity_tick`, `block_entity_save_additional`, `block_entity_load_additional`, `block_entity_update_tag`, `BlockEntityRef::set_changed`/`sync`, `block_entity_on_load` and `pre_remove_side_effects` (`docs/modding/src/concepts/parts/block-entity-types.md`). The 50 ms `markChunkDirty` cache is the engine's own. |
| `tile/base/CapabilityTileEntity.java` | 128 | **Mapped** → `Registrar::block_entity_capability` and `LevelRef::invalidate_capabilities` | The capability cache, the resolvers and the per-side managers are package B1's (`mekanism_capabilities::capabilities`); `invalidateCapabilitiesFull` is `level.invalidate_capabilities(host, pos)` plus the same call for each bounding cell. |
| `tile/base/WrenchResult.java` | 19 | **Dropped** | Four outcomes of `tryWrench`; C1's `TileBehaviour::try_wrench` answers an `InteractionResult` instead (`mekanism_blocks::tile`). |
| `tile/interfaces/ITileWrapper.java` | 23 | **Ported as a value** → `interfaces::TilePos` | `getTileGlobalPos`/`getDimension` are the pair's fields and `BlockEntityRef`'s level. |
| `tile/interfaces/ITileDirectional.java` | 26 | **Ported** → `interfaces::Directional` | Same defaults over `mekanism_util::mekanism::{get_left, get_right}`. |
| `tile/interfaces/ITileSound.java` | 26 | **Ported** → `interfaces::TileSound` | `getInitialVolume`/`getSoundCategory`/`getSoundPos` are the struct's fields and `TilePos`; `isFullyMuffled` and `getVolumeFactor` are its functions. Playing the loop is the client's (`block_entity_client_tick`, `docs/modding/src/how-to/world/machine-menu-data.md`). |
| `tile/interfaces/ITileRadioactive.java` | 34 | **Ported** → `interfaces::TileRadioactive` | `calculateRadiationScale` takes `(amount, capacity, radioactive)` per tank because the chemical tanks are package B2's; `getRadiationParticleCount` is `clampToInt(10 * scale)`. |
| `tile/interfaces/IComparatorSupport.java` | 11 | **Ported** → `comparator::ComparatorState` | |
| `tile/interfaces/IRedstoneControl.java` + `ITileRedstone.java` | 81 + 17 | **Ported** → `redstone::{RedstoneControl, RedstoneState}` | Serialized names, ordinals, `ByIdMap` fallback, translation keys, `supportedOrNextType`, and `supportsMode`'s "every mode but PULSE" default. |
| `tile/interfaces/ITileActive.java` | 22 | **Ported** → `active::Active` | The deactivation delay is data, not a supplier (`general.blockDeactivationDelay`, 60 by default). |
| `tile/interfaces/IFluidContainerManager.java` | 61 | **Ported** → `interfaces::ContainerEditMode` (+ `HasMode`) | |
| `tile/interfaces/IHasMode.java`, `IHasGasMode.java`, `IHasDumpButton.java` | 7 + 5 + 5 | **Ported** → `interfaces::{HasMode, HasGasMode, HasDumpButton}` | `ContainerEditMode` implements `HasMode`. |
| `tile/interfaces/IHasVisualization.java` | 11 | **Ported** → `interfaces::Visualization` | |
| `tile/interfaces/IBoundingBlock.java` | 40 | **Ported** → `interfaces::BoundingBlock` | The two capability defaults need B1's offset-capability types, so `is_offset_capability_disabled` takes the side only. |
| `tile/interfaces/IUpgradeTile.java` | 70 | **Ported, split** → `interfaces::TileSound::{volume_factor, is_fully_muffled}`; `mekanism_capabilities::energy::UpgradeAwareTile`; `mekanism_menus`' upgrade component | `getUpgrades`/`supportsUpgrade` are C4's `TileComponentUpgrade`; `getUpgradeWindowInfo` is text (A7) over `Math.pow(maxUpgradeMultiplier, installed / max)`. |
| `tile/interfaces/ITierUpgradable.java` | 15 | **Ported** → `interfaces::TierUpgradable` | `getUpgradeData` is C4's upgrade data. |
| `tile/interfaces/ISideConfiguration.java` | 56 | **Deferred to C4** | Its three getters are `TileComponentConfig`/`TileComponentEjector` and the facing; `getActiveDataType` needs `ConfigInfo`'s data types. |
| `tile/interfaces/ITileFilterHolder.java` | 8 | **Deferred** | `FilterManager` is `content/filter`, package E6's. |
| `tile/interfaces/IMultiTickProcessing.java` | 12 | **Ported by B1** → `mekanism_capabilities::energy::MultiTickProcessing`, re-exported | `MachineEnergyContainer` reads it for the buffer multiplier. |
| `package-info.java` (3 files) | 9 | **Dropped** | `@NullMarked`. |

## 2. The prefab machines

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `tile/prefab/TileEntityConfigurableMachine.java` | 63 | **Ported** → `prefab::configurable::ejector_ticks_after_base` | Its whole body is "tick the ejector after the base tick, and keep the base class's update-packet answer". The config and ejector components are C4's. |
| `tile/prefab/TileEntityRecipeMachine.java` | 281 | **Ported** → `prefab::recipe::{apply_common_settings, RecheckTick, operating_ticks}` + `prefab::Errors` | `setCommonSettings` is one function that chains `setErrorsChanged`, `setCanHolderFunction` and `setActive`; `shouldRecheckAllErrors` is `RecheckTick`; the `trackedErrors`/`getWarningCheck` pair is `Errors`; the XP-containment half is C4's component plus B9's `RecipesUsed`. Its five `getInitial*` overload wrappers exist only so a subclass passes three listeners; the port has no listeners, so they are not ported. |
| `tile/prefab/TileEntityProgressMachine.java` | 84 | **Ported** → `prefab::progress::{Progress, ProgressMonitor}` | `getTicksRequired`/`getOperationsPerTick` and `recalculateUpgrades` (speed only) are `Progress`; the saved `progress` and its sync are `ProgressMonitor`. |
| `tile/prefab/TileEntityElectricMachine.java` | 157 | **Ported as its layer** → `prefab::{Machines::ELECTRIC_ERRORS, Machines::BASE_TICKS_REQUIRED}` | The class's body is slot setup (`InputInventorySlot.at`, `OutputInventorySlot.at`, `EnergyInventorySlot.fillOrConvert`), the config/ejector wiring, `getRecipe` (`findFirstRecipe(inputHandler)`), the cached recipe (`OneInputCachedRecipe`) and `onUpdateServer`'s three calls. The slots are B8's, the recipe call B7's, and the wiring is the machine package's; what this layer owns is the error list, the base ticks and `setCommonSettings`. |
| `tile/prefab/TileEntityAdvancedElectricMachine.java` | 270 | **Ported as its layer** → `prefab::{Machines::ADVANCED_ELECTRIC_ERRORS, Machines::MAX_GAS}` | Same split. The chemical tank is B2's (`BasicChemicalTank.create(MAX_GAS, …)`), the per-tick usage multiplier is B6's `constant_use`, the statistical-mechanics mean is A6's `get_gas_per_tick_mean_multiplier`, and `used_so_far` is `TileState::used_so_far`'s key. |
| `tile/prefab/TileEntityExponentialMachine.java` | 101 | **Ported** → `prefab::Exponential` | `baselineMaxOperations = (int) Math.pow(2, installed)`, `upgradeInfoIsExponential(SPEED)`, `getEnergyUsed` and the `setConsumeEnergyPerOperation(!hasVariableEnergyUsage)` half of `setCommonSettings`. |
| `tile/prefab/TileEntityMultiblock.java` | 408 | **Deferred to E8** | The multiblock framework (`lib/multiblock`, `tile/multiblock`) owns formation, structure and the controller; this base is its `TileEntityMekanism` with a multiblock field. |
| `tile/prefab/TileEntityStructuralMultiblock.java` | 238 | **Deferred to E8** | Same. |
| `tile/prefab/TileEntityInternalMultiblock.java` | 112 | **Deferred to E8** | Same. |
| `tile/prefab/package-info.java` | 3 | **Dropped** | `@NullMarked`. |

## 3. Shape decisions, and why

- **The base class becomes data plus a tick function.** `TileEntityMekanism` has four jobs a
  subclass cannot see: derive support flags from the block type (`TileFacts`), keep the saved
  fields (`TileState` and its three state machines), run the tick in order (`tick::run`), and hand
  the machine's own moments to it (`tile::TileTick`). Splitting them means a machine implements one
  trait instead of overriding eight methods, and each piece is testable without a world.
- **`tickServer`'s order is code, not a list.** `tick::run` runs the thirteen steps in Mekanism's
  order, with `TICK_ORDER` naming them for a reader and a test. The steps a component owns
  (frequency, upgrades, chunk loader, energy update, radiation, energy-tracker boundary) are
  `TileTick` methods with empty defaults, so a machine without those components costs nothing.
- **The active state's write moves one call later, not one tick later.** Java's `setActive` writes
  `level.setBlockAndUpdate` from inside the call. A `'static` cached-recipe callback (B6's
  `setActive`) has no host, so `Active::request` records the flag and `tick::run` applies it with
  `Active::settle` right after `onUpdateServer`, in the same tick. The deactivation delay keeps its
  own step and its own 60-tick countdown.
- **`TileState` is shared behind a lock, and only the scalars are in it.** The currency (items,
  chemicals, fluids, energy, heat) is the containers' — B8's journaled slots, B2's tanks, B1's
  energy container — which roll back with a transaction on their own. The scalars are not
  transactional in Java either: `operatingTicks`, `currentActive`, `redstone` and the comparator
  level are plain fields, and B6's `CachedRecipeCore` documents the same for the cache it drives.
  `SharedState` (an `Arc<Mutex<TileState>>`) is what a `'static` callback closes over.
- **The saved keys are Mekanism's, and only where Mekanism writes them.** `TileState::write` writes
  `control_type` only for a redstone tile, `CustomName` only for a nameable one, `active_state` and
  `update_delay` only for an activatable one, and `current_redstone` only for a comparator tile;
  `progress` and `used_so_far` are the progress and advanced machine's own fields, written by their
  monitors. A field that is absent reads as Java's default, and a saved `control_type` the tile
  cannot run becomes the next mode it accepts (`readSustainedData`'s `supportedOrNextType`).
- **`CustomName` is plain text.** Java stores a chat `Component` under `CustomName`
  (`ComponentSerialization.CODEC`); the port stores the display string. A machine name with
  style or a translatable part needs a component codec, recorded in the gap file.
- **The comparator reads the level only when a change is pending.** `ComparatorState::tick` is
  `tickServer`'s `supportsComparator && updateComparators && !state.isAir()` guard plus the
  "tell the neighbours only when the level changed" rule; `signal_from_fills` is
  `ContainerType.ITEM.getRedstoneSignalFromContainers` over `(capacity, amount)` pairs, using
  `mekanism_components`' own `lerp_discrete`.
- **`control_type` is `DISABLED` when a save has none.** `readSustainedData` is
  `supportedOrNextType(input.read(CONTROL_TYPE, RedstoneControl.CODEC).orElse(RedstoneControl.DISABLED))`,
  so a missing or unreadable mode resets to `DISABLED` rather than keeping the tile's current one;
  `TileState::read` does the same, and then refuses a mode the tile cannot run.
- **`PULSE` is opt-in.** `ITileRedstone.supportsMode`'s default refuses `PULSE`
  (`tile/interfaces/ITileRedstone.java:12-14`), and only five tiles override it to `true` (the
  electric pump, the logistical sorter, the laser amplifier, the formulaic assemblicator and the
  oredictionificator). Setting `PULSE` on any other machine lands on `DISABLED` through
  `supportedOrNextType`, and the port's `supported_or_next` does exactly that.
- **A machine with a factory is `can_be_upgraded`.** `Machine.FactoryMachine` adds
  `AttributeUpgradeable` pointing at the basic factory of its kind
  (`content/blocktype/Machine.java:29-34`), which is why the enrichment chamber has it even though
  a tiered block is the other, unrelated user of the attribute.
- **The two monitors B7 owed C3 live in `prefab::progress`.** `ProgressMonitor` is
  `ProgressRecipeCacheLookupMonitor` (the saved `progress`, `inheritSavedOperatingTicks` and the
  `setOperatingTicksChanged` callback), and `NucleosynthesizerMonitor` is the nucleosynthesizer's
  energy-budget rule (`(int) Math.sqrt(stored / perTick)`, then `toProcess - 1` extra operations and
  the energy that actually moved).

## 4. Deviations from Java (each in `docs/gaps/port-c3.md`)

1. **No tile object.** Java's machine is one object holding its level; the port's is a value in the
   block entity's data plus a `SharedState`. A moment that needs both the state and a host is a
   method of `tick::TileTick` (the tick) or a function taking `(&mut dyn ServerHost, …)`.
2. **`setActive`'s block write is applied by the tick.** See §3; observable behaviour is the same
   tick, and the delay is unchanged.
3. **`CustomName` is a string.** See §3.
4. **The component tick is not on the component trait.** Java's `ITileComponent` has no tick either
   — `TileComponentEjector` and `TileComponentUpgrade` are called by name from the base tile — so
   the port keeps the same split and C4 decides which of its components tick.
5. **`ITileSound`'s client half is not ported.** `updateSound` (`SoundHandler.startTileSound`,
   `Minecraft.getInstance().getSoundManager()`) is client render/audio work; the client plays a
   machine's hum from `block_entity_client_tick` instead.
6. **`IComputerTile`'s method binding is not ported.** `getComputerMethods`, `BoundMethodHolder` and
   `FactoryRegistry` are the computer integration (`integration/computer`), which is its own
   package; `TileFacts::supports_computers` and `BlockType::computer_name` carry the facts.
7. **`TileEntityUpdateable`'s 50 ms save cache is the engine's.** `markChunkDirty` at most once per
   tick is the game's own behaviour for `setChanged`.

## 5. What C4 (machine components) receives

- **`component::{TileComponent, ComponentList}`** is the list `TileEntityMekanism.components` is:
  `add`, `read`/`write` under each component's own key (an empty child writes nothing, as
  `ITileComponent.write`'s `discard` does), `write_update_tag`/`read_update_tag`, `track`, and the
  two teardown walks (`invalidate` on removal *and* unload, `removed` on permanent removal only).
- **The tick steps already have their hooks.** `TileTick::tick_upgrades` and
  `TileTick::tick_energy_update` are `TileComponentUpgrade.tickServer` and
  `MachineEnergyContainer.updateEnergy`; `tick_frequency` is `TileComponentFrequency.tickServer`
  (B3/E5's frequency components); `tick_chunk_loader` is `TileComponentChunkLoader.tickServer`.
  `prefab::configurable::ejector_ticks_after_base` is where `TileComponentEjector.tickServer` goes:
  after the machine's own work, and it does not change the update-packet answer.
- **The state a component needs is in `state::TileState`.** The redstone mode
  (`set_control_type`), the active flag with its delay (`Active`) and the comparator level
  (`ComparatorState`) are already there, so `TileComponentEjector`, `TileComponentUpgrade` and
  `TileComponentSecurity` read the same values Java's tile exposes.

## 6. What C5 (packets) receives

- **`block_entity_update_tag` is the reduced tag.** `ComponentList::write_update_tag` is
  `TileEntityUpdateable.writeReducedUpdatedTag` plus `TileEntityMekanism.writeReducedUpdatedTag`'s
  component walk; the machine adds `radiation` (`TileState` does not hold it — see §7) and the
  client applies it in `block_entity_data_received`.
- **`BlockEntityRef::sync` is `sendUpdatePacket`.** `tick::TileTick::send_update_packet` is called
  once at the end of the tick when any step asked for it; the implementation is
  `entity.sync(host)`.
- **The menu's values are B9's `TrackedList`.** `TileComponent::track` is where a component adds
  its synced values; `ProgressMonitor::read` is the progress bar's `SyncableInt`.

## 7. Tests

46 tests, all passing (`cargo test -p mekanism-tile`), with expected values from Mekanism's own
rules. Clippy is clean with `-D warnings`.

- `facts` (4): a machine block supports upgrades, facing, redstone, a GUI, security, the active
  state, a comparator and computer integration (and not bounding cells or tier upgrading); computer
  support needs the integration mod; a plain tile supports nothing; bounding cells come from the
  attribute (the digital miner and solar neutron activator have them, the enrichment chamber not).
- `redstone` (4): serialized names, ordinals, the `ByIdMap` fallback, the translation keys;
  `isRedstoneActivated`'s whole nine-case truth table; `supportedOrNextType` (PULSE → DISABLED,
  and a `LOW`-only tile landing on LOW from every start); a power change reported once with the
  previous tick recorded.
- `active` (5): switching off waits the 60-tick delay and writes on the sixtieth; a switch-off with
  no pending delay writes at once; a matching state needs no write; `settle` writes the flag the
  block state lacks; an activatable tile without the state attribute changes nothing.
- `comparator` (3): vanilla's fill-to-signal table (empty 0, one item 1, full 15, half 8, overfull
  clamped, a zero-capacity container ignored, the mean over two containers, no capacity → none);
  comparators told only on a changed level; a tile without comparator support does nothing.
- `state` (7): a machine's whole state round-trips under Mekanism's eight keys; unsupported fields
  are not written; a missing field takes Mekanism's default; a saved mode the tile refuses becomes
  the next it accepts; a wrongly typed field reads as absent; setting the mode reports only a
  change; the shared handle is one value through every clone.
- `component` (3): an empty component writes nothing and a stateful one writes under its key; a
  component reads only its own child compound and only when it is one; teardown and tracking walk
  every component with `invalidate` per removal and `removed` once.
- `interfaces` (5): the fluid container modes' names, ordinals, keys and wrapping; muffling scales
  the volume; the radiation scale is the mean of the tanks and the particle count is
  `clampToInt(10 * scale)`; the sides follow the facing; a visualization toggles.
- `prefab` (4): the electric and advanced electric error lists in order, `BASE_TICKS_REQUIRED` 200
  and `MAX_GAS` 210; tracked errors light their own lamps and clearing empties them; the scaled
  progress is the fraction of the operation.
- `prefab::recipe` (3): the error recheck is offset and needs a viewer; the redstone gate follows
  the mode; the operating-tick counter is shared.
- `prefab::progress` (4): speed upgrades shorten the operation (200 → 63 at 4, → 20 at 8, and 2
  operations per tick at 5 base ticks); the progress fraction follows the upgraded time; the
  nucleosynthesizer's extra operations and used energy; the monitor saves and restores its counter.
- `prefab::exponential` (2): every speed upgrade doubles the baseline (and 40 saturates at
  `i32::MAX`); a fixed machine shows its per-tick cost while a variable one shows what it spent.
- `tests` (3, end to end): a progress machine over a real `OneInputCachedRecipe` and
  `RecipeCaches` runs one operation over three ticks and produces its output; a redstone-gated
  machine keeps its progress while unpowered and runs when powered; an empty input produces
  nothing.

## 8. What a machine package supplies (E1's machines, E4's factories)

The base hierarchy is the engine; a machine package plugs into it like this:

1. **A part and its state.** Declare the block entity type
   (`mekanism_registration::BlockEntityRegister`) and attach a part; declare an
   `AttachmentDescriptor::new("mekanism:<machine>_state", TileState::default)` for the saved value
   and give the part a `SharedState` through `BlockEntityPartState` (session-only: the value is
   saved by `block_entity_save_additional`, which has the block type's facts and so writes exactly
   Mekanism's keys — `TileState::write` — and read by `block_entity_load_additional`).
2. **The facts** (`TileFacts::of(block_type, computer_compat)`) once, at registration.
3. **The tick.** `impl TileTick` for the part's behaviour, then `tick::run(host, &mut behaviour,
   level, pos, state)` from `block_entity_tick`, with `event.subject.with_view(|view|
   view.handle())` first. `on_update_server` is where the recipe loop runs
   (`RecipeCaches::update_and_process`), and `send_update_packet` is `entity.sync(host)`.
4. **Redstone power.** `update_power` is the block's `TileBehaviour::neighbor_changed`
   (`mekanism_blocks::tile`): read `level.has_neighbor_signal(host, pos)`, feed
   `RedstoneState::update_power`, and run `on_power_change` when it reports a change.
5. **Components** (C4): append them to `ComponentList` in the part, so the save/load/update-tag/
   tracking/teardown walks find them, and call the ones that tick from `tick_upgrades` /
   `tick_frequency`.
6. **The menu** (B9): implement `TileMenuOwner` over the machine's slots and `TileFacts`, call
   `build_tile_menu`, and give the cached recipe's `on_finish` both `RecipesUsed::set_recipe_used`
   and `ProgressMonitor`'s counter — `apply_common_settings` already installs the error sink and
   the active flag.

## 9. Verification

`cargo test -p mekanism-tile && cargo clippy -p mekanism-tile --all-targets -- -D warnings`, run in
a clean Linux sandbox: 46 tests, clippy clean. No vanilla parity harness covers this crate
(it is Mekanism-only behaviour, not vanilla's), so `tools/parity.py` was not run.

# Package C4 — the machine components

Upstream: `mekanism-src/src/main/java/mekanism/common/tile/component`
(`config/` and `config/slot/`) plus `common/lib/frequency/TileComponentFrequency.java` and
`common/tile/interfaces/ITileFilterHolder.java` (Mekanism 10.8.0, branch `26.3`, commit
`ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Java: 18 files, 2,450 lines in `tile/component`,
495 in `TileComponentFrequency`, 8 in `ITileFilterHolder`.

## C4.1 Where the port went, and why it is inside this crate

The components live in `crates/mekanism-tile/src/component/`, beside C3's `TileComponent` seam,
**not** in a new `crates/mekanism-tile-components`: every one of them implements
`component::TileComponent`, reads `state::TileState`, `facts::TileFacts` and `tick::TileTick`'s
hooks, and is constructed by the machine package from the crate C3 already owns. A second crate
would either depend on this one for the trait and be depended on by it for the tick, or split one
trait's implementations from the trait with no boundary between them.

| Mekanism | Lines | Port |
|---|---:|---|
| `tile/component/ITileComponent.java` | 53 | C3's `component::TileComponent` (unchanged) + the C4 note in `component/mod.rs` on a component being a handle |
| `tile/component/TileComponentConfig.java` | 455 | `component::config::{TileComponentConfig, read_config, write_config}` |
| `tile/component/config/{ConfigInfo,DataType,IPersistentConfigInfo}.java` | 250 | `ConfigInfo` here; `DataType`, `TransmissionType` and `PersistentConfigInfo` are A9's (`mekanism_components::side_config`) and are reused |
| `tile/component/config/slot/*.java` | 235 | **Reused from B1**: `mekanism_capabilities::holder::container::{InventorySlotInfo, FluidSlotInfo, ChemicalSlotInfo}` and `holder::single::{EnergySlotInfo, HeatSlotInfo}` already implement B1's `SlotInfo`; only the downcasts and the setup helpers are C4's |
| `tile/component/TileComponentEjector.java` | 543 | `component::ejector::{TileComponentEjector, color_index, read_color}`; the split is E5's `mekanism_transmitters::distribution` |
| `tile/component/TileComponentUpgrade.java` | 302 | `component::upgrade::{TileComponentUpgrade, MachineUpgrades, UpgradeTable, BuiltinUpgrades, UPGRADE_TICKS_REQUIRED}` — `MachineUpgrades` is the owner a machine builds (the tile answers Java's component asks its `TileEntityMekanism` for, over a private `UpgradeHost`) |
| `tile/component/TileComponentSecurity.java` | 167 | `component::security::TileComponentSecurity` |
| `tile/component/TileComponentChunkLoader.java` | 391 | `component::chunk_loader::{TileComponentChunkLoader, validate_callback, LoaderAt, pack_chunk, unpack_chunk}` |
| `lib/frequency/TileComponentFrequency.java` | 495 | `component::frequency::{TileComponentFrequency, Track, FrequencyBinding}` — B3 left it to C4 |
| `tile/interfaces/ITileFilterHolder.java` | 8 | `component::filters::TileFilterHolder` (the manager is E21's) |
| `package-info.java` (4 files) | 12 | dropped (`@NullMarked`) |

## C4.2 A component is a handle

Java's components hold a `TileEntityMekanism tile` field; a machine reaches them through the tile.
Rust has no such back-pointer, so:

- each component's mutable state is behind an `Arc` and the component value is a cheap clone
  (`config::ConfigInfo` behind a `Mutex`, `TileComponentFrequency`'s maps, the upgrade and security
  state, the chunk loader's ticket set). A machine keeps a typed clone beside the list:
  `components.add(Box::new(config.clone()))` and `Arc<dyn SideConfigComponent> = Arc::new(config)`
  describe one value;
- what a component asks of its tile is `component::host::ComponentHost` — one method per Java call
  (`facing`, `markForSave`, `sendUpdatePacket`, `hasLevel`, `invalidateCapability`,
  `invalidateCapabilitiesFull`, `notifyNeighbours`, `recalculateUpgrades`, `onSecurityChanged`,
  `owner`, `setSecurityFrequency`, `isClientSide`, `lastKnownUsername`, `installedUpgrades`,
  `supportsUpgrade`, `chunkSet`). The machine implements it once; `DetachedHost` is the no-op tile a
  test or a standalone component uses.

## C4.3 Shape decisions

1. **The side config writes lazily through the ejector.** `TileComponentEjector::set_output_data`
   keeps the tile's own `Arc<ConfigInfo>`s, so the ejector sees a GUI's change in the same tick
   without a second copy, as Java's `setOutputData` keeps the tile's `ConfigInfo` objects.
2. **The ejector's item path is a port of `getEjectItemMap` + `addToInventoryUnchecked`.** Java builds
   a `HandlerTransitRequest` over the tile's per-side item handler and hands it to
   `TransitRequest#eject`; `TransitRequest#eject` is E6/E7's (its own crate note), and the port's
   `HandlerTransitRequest` takes an `Arc<dyn ResourceHandler>` the ejector cannot obtain from a
   `Capability`. So `build_item_request` simulates the `EXTERNAL` extraction with the same shuffle and
   `eject_one_request` does the insert-and-extract pair in one transaction — the same observable
   behaviour minus the logistical-transporter branch (`docs/gaps/port-c4.md`).
3. **The shuffle draws from the level's random.** Java's `Collections.shuffle` uses a process-wide
   `Random`; the port draws from `LevelRef::with_random`, so the draw is in the level's stream (and
   seeded) rather than hidden in a static.
4. **The split is E5's.** Java's ejector pushes chemicals, fluids and energy out through
   `ResourceUtils.emit` / `EnergyUtils.emit`, which are `EmitUtils.sendToAcceptors` over
   `lib/distribution`. E5 (`crates/mekanism-transmitters`, `distribution`) ported that, and the
   ejector calls it: `emit_to_target` builds E5's `ResourceHandlers`/`EnergyHandlers` over the
   handlers a side-config sweep found, then `send_to_acceptors` gives each target an even share,
   re-shares what a small target cannot take and hands out the remainder one unit at a time. The
   ejector's own 150-line copy of the split was deleted when E5 merged (its end-to-end split test
   moved to `energy_is_split_evenly_between_the_output_sides`, which E5's own arithmetic tests do not
   cover).
5. **The frequency component owns what is not typed.** Java's is generic over `FrequencyType<FREQ>`
   and holds concrete `Frequency` objects; the port's `FrequencyType` is B3's enum and a frequency's
   type is a Rust type parameter (`FrequencyLookup<F>`, `FrequencyManager::set_frequency_from_data::<F>`).
   So `TileComponentFrequency` keeps the track table, the selected *identities*, the flags and the
   save format, and asks a `FrequencyBinding` for the three typed operations (`select`, `refresh`,
   `deactivate`, `remove`). The machine implements it over its own `F` with `FrequencyManager`.
6. **`TileComponentSecurity` reaches its frequency through the frequency component.** `setOwnerUUID`
   selects the owner's security frequency (`set_frequency_from_data` with `FrequencyIdentity(owner,
   PUBLIC, owner)`), exactly Java's `tile.setFrequency(FrequencyTypes.SECURITY, …)`; the client only
   stores the UUID, as Java returns early there. The component holds the tile's **one** frequency
   component behind an `Arc` (W59), not a copy: `TileComponentFrequency::clone` clones its maps, so a
   copy would track the security frequency where nothing ticks it.
7. **Tickets go through the registered controller.** `TileComponentChunkLoader` holds
   `TicketController`, `LevelRef::chunk_ref` and `ChunkRef::set_mod_forced`; the machine registers
   `mekanism:chunk_loader` once with `Registrar::register_ticket_controller`. `validate_callback`
   implements `LoadingValidationCallback` behind a `LoaderAt` lookup, because the callback is handed a
   position and the port has no block-entity-by-position read that reaches a part.
8. **The upgrade component reads its support tag through B8's lookup.** `MachineUpgrades`' private
   `HostUpgrades` answers `upgrade_of` (the stack's `mekanism:upgrade_type`) and `upgrade_in_tag`
   (`mekanism_api::upgrade::tag_members`, the compiled-in tag table, because Sunrise has no
   registry-tag lookup: `docs/gaps/port-c4.md`). The datapack's `max` and the item an upgrade is
   carried as come from `UpgradeTable`. `BuiltinUpgrades` copies the eight
   `data/mekanism/mekanism/upgrade/*.json` maxima, each `"max"` cited at its row.

## C4.4 Deviations from Java (each in `docs/gaps/port-c4.md`)

1. **The item-facing half is not on the seam.** `applyImplicitComponents`, `collectImplicitComponents`
   and `addRemapEntries` (a machine's side config, upgrades and owner baked into the block item it
   drops, and applied when placed) are not ported: the component walk has no item or host. The
   machine package applies and bakes them through the components' own setters when it lands.
2. **The upgrade slots are saved by the machine, and only when a save has a host.**
   `ItemStack::to_nbt` needs a `&dyn Host`, which `ComponentList::write` does not have, so
   `TileComponentUpgrade::{save_slots, load_slots}` are called beside the walk by
   `MachineUpgrades::{save, load}`, which take the host as an `Option`. A machine's save is handed a
   `LevelHost` (`BlockEntityPart::block_entity_save_additional`), not a `Host`, so the counts are
   what a save writes today; the slots' half is `docs/gaps/port-w50.md`'s row.
3. **The upgrade map is not synced.** Java sends `SyncableStreamCodec.upgradeMap` to the client; the
   port sends the muffling count only (in the update tag) and tracks the install progress, because
   the map needs C5's payload.
4. **The security mode travels as an `i32`.** `SecurityMode` has no `SyncOrdinal` in
   `mekanism-menus`, so the mode's ordinal is tracked with a plain `Syncable<i32>` — the same value
   `SyncableEnum` would send.
5. **The frequency GUI cache is not ported.** `frequencyCache` and `SyncableFrequencyList` are D2/D5's
   and C5's; `Track::{needs_sync, needs_list_cache}` keep the flags. The typed refresh
   (`updateFrequency`'s validity/removed/trusted rules) lives in `FrequencyBinding::refresh`, because
   it needs the concrete `F`; the identity the component stores is still Java's.
6. **`TileComponentFrequency::invalidate` takes a host.** Java's reads `tile.getLevel()`; the port's
   takes `&mut dyn ServerHost` because releasing a frequency goes through the manager. The machine
   calls it from removal.
7. **`ConfigInfo` keeps no container→data-type map.** `getDataTypeForContainer` is the GUI's overlay
   lookup over container *identity*; Sunrise containers are handles without a stable identity, so D2
   reads the data type from the slot info it is drawing (`docs/gaps/port-c4.md`).
8. **`isCapabilityDisabled` matches a capability name, not an object.** Java compares the capability
   instance; the port maps the name B1's gate passes (`CapabilityKey::name`) to a transmission type,
   so the names are Sunrise's (`sunrise:items`, `sunrise:fluids`, `sunrise:energy`) and Mekanism's
   (`mekanism:chemicals`, `mekanism:heat`). A capability the config does not carry is not disabled;
   an unsided query is the internal read and is never disabled — both as Java's `null` side and
   absent type behave. The item/chemical/energy names are the ones the two Java-settled test findings
   below pinned.

## C4.5 What a machine package supplies (E1's machines, E4's factories)

1. Implement `ComponentHost` over the part (facing from the block state, `mark_for_save` =
   `entity.set_changed`, `invalidate_capability` → `level.invalidate_capabilities` for the type's
   capability key, `recalculate_upgrades` → the machine's own effect).
2. Build `TileComponentConfig::new(host.clone(), &[…])`, call the `setup_*` helpers and keep
   `Arc<dyn SideConfigComponent>` for B1's `SideConfiguration::config_component`.
3. Build the ejector with `TileComponentEjector::new(host).set_output_data(&config, &types)` and call
   `tick_server` where C3's `prefab::configurable` says (after the machine's own work).
4. Build the component with `Upgrades::for_block(block_type)` (the machine package's constructor),
   call `Machine::tick_upgrades` from `TileTick::tick_upgrades` and `Machine::recalculate_upgrades`
   when it answers `true`, and let `Machine::save`/`load` carry the child compound. `save_slots`/
   `load_slots` run only when the component's `save`/`load` is given a host.
5. Build `Arc::new(TileComponentFrequency::new(host, binding))`, then
   `TileComponentSecurity::new(host, Arc::clone(&frequency))`; call `frequency.tick_server(host,
   game_time)` from `TileTick::tick_frequency`.
6. Register the chunk-loader controller once, build `TileComponentChunkLoader` and call `tick_server`
   from `TileTick::tick_chunk_loader`; give `validate_callback` a lookup that resolves the part at a
   position.
7. Append every component to the tile's `ComponentList` in Java's order (config, ejector, upgrades,
   security, frequency, chunk loader), so the save and update-tag walks match.

## C4.6 What later packages take from here

- **E3b (digital miner, formulaic assemblicator):** the miner is the chunk loader's user — give the
  part a `TileComponentChunkLoader`, a `ChunkLoaderState`, and a `Selector`/filter list behind
  `TileFilterHolder`; the miner's filter manager is E21's `content/filter`. Its `getChunkSet` is the
  piece C4's `tick_server` reconciles every tick, and its `validate_callback` lookup is the part that
  must resolve a part at a saved position.
- **E8 (multiblocks):** `TileComponentConfig::add_disabled_sides` is how a formed multiblock hides the
  faces its structure occupies; a multiblock's controller owns one config with every transmission type
  its parts expose, and its `SideConfiguration::config_component` answers with the same `Arc`.
- **E17 (standalone tiles, lasers):** the teleporter and entangloporter are the frequency component's
  real users: implement `FrequencyBinding` over `FrequencyManager::set_frequency_from_data::<F>` /
  `validate_and_update` for `TeleporterFrequency`/`InventoryFrequency`, track `Teleporter`/`Inventory`
  with `Track::new(true, true, notify)`, and drive `TileComponentFrequency::tick_server` from
  `TileTick::tick_frequency` on the tile's game time. `TileComponentSecurity` goes beside it for the
  owner.
- **E19 (robit):** nothing of C4 directly; a robit's tile (if any) uses the same config and security
  components through its part.

## C4.7 Two findings the port's tests settled against Java

1. **One completed install takes the whole stack.** `TileComponentUpgrade.tickServer`
   (`TileComponentUpgrade.java:91-93`) calls `getUpgradesToAdd(upgrade, installed, upgradeSlot.amountAsInt())`
   (`:159-165`: `Math.min(max - installed, maxAvailable)`) and extracts that many in one transaction, so
   the twenty-first tick installs everything the slot holds up to the datapack maximum — not one per
   second. The "one per second" is the *delay* before that tick, and `canCheckUpgrades` re-arms from
   the slot's own change notification. The test was written for one-at-a-time and changed, not the port.
2. **A side's mode decides whether its capability is offered.** `TileComponentConfig.isCapabilityDisabled`
   (`:139-160`) looks up the slot info of the side's data type: `DataType.NONE` has none, so the
   capability is off there, and a transmission type the machine does not configure at all is not
   disabled at all. The port does exactly that; the test's capability names were the mistake (the
   item key is `sunrise:items`, not `mekanism:items`).

## C4.8 Tests

21 tests in `component/tests.rs` and 4 in `component/mod.rs` (the seam's own), beside C3's 46: 71 in
the crate. Expected values are Mekanism's own:

- **config** (8): a fresh config is all `none` with only `none` supported; `setupItemIOConfig`'s five
  data types in enum order, with the input/output capability rules; the mode stepper walks only
  supported types and wraps; the six ordinals and the `eject` flag save and load, a short array
  leaves the sides it does not name, a missing `eject` keeps the flag; the update tag has the modes
  and no `eject`; a face follows the facing (`front` is the facing, `left` is vanilla's clockwise);
  a capability is off where the side offers no enabled data type and never off unsided; a side
  change invalidates, saves, tells the listeners and sends the packet; the menu tracks one flag per
  type.
- **security** (1): public and ownerless saves nothing, a non-public mode saves its name, the client
  tag carries the mode, and reading `public` resets it.
- **frequency** (1): a tracked type saves its identity under the type's name, and reads it back.
- **upgrades** (4): twenty ticks of waiting, then the twenty-first installs everything the slot holds,
  up to the datapack maximum (`TileComponentUpgrade.java:91-93`, `:159-165`); a stack stops at the
  maximum (8 for speed) with the rest left; a removal puts one in the output slot and recalculates; the update tag carries the muffling
  count and zero clears it.
- **ejector** (5): items leave the output slot into the neighbour and then wait ten ticks; a vetoed
  type never ejects; colours save as indexes (`-1` for none, only when a side has one); 1000 J
  splits 500/500 between two output sides through E5's `sendToAcceptors`; the configured rates are
  `general.auto_eject`'s.
- **chunk loader** (3): `ChunkPos.pack`/`unpack` round-trip; the anchor upgrade is `mekanism:anchor`;
  the loading validator drops a position with no loader, drops a loader that cannot operate, and keeps
  only the chunks a working loader still wants.

## C4.9 Verification

`cargo check -p mekanism-tile && cargo test -p mekanism-tile && cargo clippy -p mekanism-tile
--all-targets -- -D warnings`, run in a clean Linux sandbox. No vanilla parity harness covers
this crate (Mekanism-only behaviour, not vanilla's), so `tools/parity.py` was not run.

## W32. A machine's menu values (`menu_data`)

`TileEntityMekanism.addContainerTrackers` tracks the tile's values in one fixed order, and every
subclass appends its own. `menu_data` is that order, once:

| Java | `MenuShape` | Slots (`SyncValue::WIDTH`) |
|---|---|---|
| `TileEntityMekanism.java:929-931` the components' security mode | — (not tracked: no machine builds a `TileComponentSecurity` yet, `docs/gaps/port-w32.md`) | — |
| `:932-936` redstone | `redstone` | 3: the mode (`SyncableEnum`'s ordinal), `isPowered`, `wasPowered` |
| `:937-941` chemicals | `chemical_tanks` | 2 per tank (`ResourceAmount`: the amount, not the type) |
| `:942-946` fluids | `fluid_tanks` | 2 per tank |
| `:947-953` heat | `heat` | 4: `getHeat`, `getHeatCapacity` (`DoubleBits` each) |
| `:954-967` energy | `energy: Option<bool>` | 2 + 1 + 2 for a machine that supports upgrades or has adjustable rates (capacity, per-tick rate, amount), else 2 |
| `TileEntityRecipeMachine.java:172-178` | `errors`, `xp_containment` | one lamp per tracked error, then the flag |
| `TileEntityProgressMachine.java:80-84` | `progress` | 2: the operating ticks, the ticks required |
| — (the port's, see `docs/gaps/port-w32.md`) | `active` | 1: `getActive`, last, because the client has no tile |
| a subclass' own | `extras` | whatever the value's `SyncValue::WIDTH` is |

`MenuPlan::of(shape)` turns the shape into each value's first slot, `track` lays a machine's
`TrackedList` out from it (`TrackedList::track`'s returned `Tracked` is the check), and `MenuValues`
reads the same plan back from `MenuData`. A machine's own value is appended with
`MenuPlan::track_extra` (a data slot) or `MenuPlan::track_payload_extra` (a payload), by the name its
crate gives it, so the client's plan names it too.

A machine's own value is read from the machine, not from a cell beside it: the list carries one
reader (`TrackedList::attach`, a weak handle) which answers a `MenuValue` — a `MenuScalar` for a data
slot or the value's `Wire` bytes for a payload. `MenuPlan::track_machine` (`menu_live`) lands a
scalar value through it and `MenuPlan::track_payload_machine` a payload one, decoding the bytes as
the type its call site names; a list with no reader (the client's `menu_plan()`) answers the initial
values, so the layout is the same on both sides (W41 and W45, `docs/briefs/wiring-9.md`).

The list is the block entity's, not the menu's: `crates/mekanism/src/content/mod.rs` registers
`mekanism:machine_menu` beside `mekanism:machine`, stores one list per block entity at load (having
sized the data vector to `next_slot()` with the values the machine holds) and writes the slots that
moved on every tick. A machine that tracks nothing writes no slots, and its menu file keeps Java's
number.

### Deviations (each in `docs/gaps/port-w32.md`)

1. **`getActive` is tracked**, which Java carries in the block entity's update tag: Sunrise's client
   holds no copy of a machine.
2. **The security mode and `lastEnergyReceived` are not tracked**: no machine builds the component
   that owns the first, and `MachineEnergyContainer` keeps no `LastEnergyTracker`.
3. **A tank's type does not travel** (rule 3 of `docs/briefs/wiring-7.md`): the amount does.
4. **The setters of every tracked value are no-ops**: the port has no client tile to write back
   into, and the client reads `MenuData` (`MenuValues`).

### Tests

`menu_data`'s own (8): Java's slots by width for a machine with no tank, one tank and a heat
capacitor, with `docs/gaps/port-w22.md`'s worked example as the arithmetic (18 − 1 − 2 + 1 = 16);
`track` → `take_all()` → `MenuValues` round trip with Java's reads (`getScaledProgress` =
`operatingTicks / ticksRequired`); a broadcast that carries only the moved slots; a lamp that lights
its own slot; an extra value appended after the base list; a plan and its shape being one layout; an
empty machine writing nothing; the redstone mode's ordinal round trip. `menu_live`'s one test covers
the seam's two shapes: one reader answering a scalar and a payload, the first send carrying both and
a payload that moves alone dirtying only its own property (W45). `prefab`'s one new test covers an
`Errors` set read through a source, and `prefab::scaled_progress` now divides as Java's
`(float)` division does, with no guard of the port's (`TileEntityProgressMachine.java:40-42`).
The block entity's own write path is not testable yet (`docs/gaps/port-w32.md`'s row).

## W58. The GUI arms' item payload (`GuiArms::consume_item`)

`PacketTileGuiInteractItem` (`GuiInteractionItem`: the miner's inverse replacement target, the QIO
redstone adapter's compared stack) carries a stack rather than an `int`, so a machine's own class
needs a second arm beside `consume`. `GuiArms::consume_item` is that method, with the same shape and
the same order as `GuiArms::consume`: the machine's own class first (`TileEntityQIORedstoneAdapter
.handleStackChange`, `TileEntityQIORedstoneAdapter.java:74-77`), then the base tile's
(`TileInteraction`'s, which is the trait's default `Ignored` because `TileEntityMekanism` owns no
item arm). The core mod's handler (`crates/mekanism/src/content/mod.rs`'s `MachineInteraction`)
forwards both halves before it asks the base, which is Java's subclass order.

`GuiInteraction::consume_item` already existed for the same payload's dispatch
(`crates/mekanism-tile/src/gui_interaction.rs`); the arms a machine answers were the missing half.

## W59. The frequency binding moves in, and the components' values lead the menu list

Java's `TileComponentFrequency` is generic over `FrequencyType<FREQ>`, so the typed half of it —
`ManagerBinding<F>`: `setFrequencyFromData`, `updateFrequency`, `deactivate`,
`removeFrequencyFromData` over `FrequencyManager` — is one value every typed frequency shares. W59
moved it here from `mekanism-teleport` (`component/frequency.rs`, beside the `FrequencyBinding`
trait it implements) and gave it the deferred place a QIO tile needs: `new(owner)` builds it with
none, `set_place(level, tile)` sets it at the tile's first tick, and until then `select`/`refresh`
answer `None` and `deactivate`/`remove` do nothing. The load hook has a position and a state, not a
`LevelRef` or a `BlockEntityRef` (`crates/mekanism/src/content/mod.rs`'s `block_entity_on_load`), so
the window is at most one tick.

Two supporting changes in `menu_data.rs`, needed because E16 is the first tile to track a
component's value:

- `MenuShape::leading`/`MenuPlan::leading` are the tile components' own values, laid out before the
  base tile's. Java's `addContainerTrackers` walks `components` first
  (`TileEntityMekanism.java:932-935`), so the security mode is data slot 0 on every secure machine;
- `MenuPlan::track_base` is public, so a family that has a leading value calls it after its
  component's `TileComponent::track` and before its own `track_machine` values. `track()` keeps its
  meaning for the families whose shape has no leading entry, and its final property assertion
  counts the leading entries too.
