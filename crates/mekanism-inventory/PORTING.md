# Mekanism Inventory Package B8 — Porting Ledger

Upstream: `mekanism-src/src/main/java/mekanism/common/` — the B8 slice
(`inventory/slot`, `lib/inventory`, `capabilities/item`, `inventory/warning`; Mekanism 10.8.0,
branch `26.3`, commit `ae01d09a`). The API side (`api/inventory/IInventorySlot`,
`api/resource/BasicResourceContainer`, `api/resource/IResourceContainer`) is package A2's and was
already ported into `crates/mekanism-api`.
Sunrise reference: `sunrise` — `crates/sunrise-mod-vocab/src/content/resource.rs`
(`ResourceHandler`, `ItemResource`), `block/item_place.rs` (`ItemPlace`, `ItemPlace::capability`,
scratch places), `item/transaction.rs` (`HostTransaction::scratch_stack`/`scratch_slots`,
`SnapshotJournal`), `docs/modding/src/concepts/{capabilities,transactions}.md`.

Crate: `crates/mekanism-inventory` (`mekanism_inventory`). Depends on `sunrise-mod-api`,
`mekanism-api` (A1/A2), `mekanism-capabilities` (B1: `MultiTypeCapability` keys, `MergedTank`) and
`mekanism-helpers` (A5: `WildcardMatcher`, `SidedBlockPos`).

## Reused from earlier packages

| Java | Owned by | Reused as |
|---|---|---|
| `capabilities/item/TransporterItemHandler.java`, `TransporterCapabilityResolver.java` | **B2** | `mekanism_containers::item::{TransporterItemHandler, TransporterCapabilityResolver, LogisticalTransporter}` — not duplicated here |
| `mekanism.api.inventory.IInventorySlot`, `IResourceContainer`, `BasicResourceContainer`, `LargeResourceStack` | **A2** | `mekanism_api::inventory::InventorySlot`, `mekanism_api::resource::{ResourceContainer, LargeResourceStack}` |
| `mekanism.api.AutomationType`, `ConstantPredicates`, `RateLimitTracker` | **A1/A2** | `mekanism_api::{AutomationType, functions::*, transaction::*}` |
| `mekanism.api.transaction.RateLimitTracker`, `ITransactionHelper.orInfinite` | **A1** | `mekanism_api::transaction::{RateLimitTracker, or_infinite}` |
| `mekanism.common.capabilities.Capabilities.FLUID/CHEMICAL/ENERGY.item()` | **B1** | `mekanism_capabilities::capabilities::{FLUID_CAP, CHEMICAL_CAP}.item()`; `ITEM_ENERGY`/`ITEM_FLUIDS`/`ITEM_CHEMICALS` from `mod_api`/`mekanism_api::chemical` |
| `mekanism.common.capabilities.merged.MergedTank` | **B1** | `mekanism_capabilities::merged::{MergedTank, CurrentType}` |
| `mekanism.common.lib.WildcardMatcher` | **A5** | `mekanism_helpers::WildcardMatcher` |
| `mekanism.common.inventory.warning.WarningType`'s `MekanismLang` entries | **A7** | the exact translation keys are repeated in `WarningType::translation_key()` so this crate stays below the mod crate |

## `inventory/slot` (11 files, 1 792 Java lines)

| Java file | Decision & target | Note |
|---|---|---|
| `BasicInventorySlot.java` | **Ported & Mapped** → `slot::basic::BasicInventorySlot` | One journaled contents store (`SlotStorage`, `SnapshotJournal<LargeResourceStack<ItemResource>>`), insert/extract in vanilla's order (`insert`, `extract`, `setContents`, `capacityAsLong` with the item stack limit), plus the menu metadata Java keeps on the slot (`gui_x/gui_y`, `ContainerSlotType`, `SlotOverlay`, `isRecipeCraftingSlot`, `WarningAdder`). Java's overridable `onContentsChanged(originalState)` is the `ContentsChangedHook`, which receives both the original and the current contents because a slot composes instead of subclassing. `createContainerSlot(Player)` is package B9's declarative menu slots. `asItemAccess()` has no `ItemPlace` for a mod container; see gaps. |
| `InputInventorySlot.java` | **Ported** → `slot::basic::InputInventorySlot` | Extract rule `notExternal`; `ContainerSlotType.INPUT`; four factories. |
| `OutputInventorySlot.java` | **Ported** → `slot::basic::OutputInventorySlot` | Insert rule `internalOnly`; `ContainerSlotType.OUTPUT`; `setOnTakeCheck` keeps `on_take`/`on_decrease` (the take path itself is B9's slot click); the decrease hook fires when the resource changes or the amount drops. |
| `InternalInventorySlot.java` | **Ported** → `slot::basic::InternalInventorySlot` | Both rules `internalOnly`; no menu slot. |
| `FuelInventorySlot.java` | **Ported** → `slot::basic::FuelInventorySlot` | Rules `!automation.isExternal() \|\| !has(COOKING_FUEL)` / `isInternal() \|\| has(COOKING_FUEL)`. `burn` halves the burn time, consumes one item in a savepoint and puts the container back or rolls back; the burn time and the container stack are passed in because Sunrise has no host-free `getBurnTime`/`getCraftingRemainder` read (gaps). `has_cooking_fuel_component` reads the stack's effective `cooking_fuel` through the host, prototype values and explicit removals included (`FuelInventorySlot.java:22–25`). |
| `FormulaicCraftingSlot.java` | **Ported** → `slot::basic::FormulaicCraftingSlot` | Insert rule `isInternal() \|\| !autoMode()`, `ContainerSlotType.VALIDITY`. |
| `EntangloporterInventorySlot.java` | **Ported** → `slot::basic::EntangloporterInventorySlot` | No restrictions, never in a menu. |
| `VanillaSlotAccess.java` | **Ported** → `slot::basic::VanillaSlotAccess` | `get`/`set` over a slot, `read_only` refuses writes with `false`. The menu-side `SlotAccess` trait is B9's. |
| `LastTransferDirection.java` | **Ported** → `slot::basic::{LastTransferDirection, LastDirectionJournal}` | Enum with exact serialized names (`unknown`, `fill_from_item`, `drain_into_item`), journaled under `"last_transfer_direction"` via `SnapshotJournal`; `update_direction` takes the transaction, `reset` does not. |
| `BinInventorySlot.java` | **Ported** → `slot::special::BinInventorySlot` | `LockTypeJournal` (journaled `Option<ItemResource>`), lock rules on insert, creative bins void on store and simulate on extract, `copyContents` copies the lock too. The tier is passed as `(capacity, is_creative)` so the crate stays below `common/tier` (A7's `BinTier` call site supplies it). Saving the lock type is the block entity's job (C3) with `ItemResourceCodec`. |
| `SecurityInventorySlot.java` | **Ported with a seam** → `slot::special::SecurityInventorySlot` (`SecuritySlotLookup`, `SecuritySlotWriter`) | The rules (`VALIDATOR` = owner capability present, lock/unlock insert and extract predicates, `canInsertUnlock`) are exact. Owner reads are injected because a container predicate has no host; owner/security-mode writes go through a writer that B3 (`lib/security`) implements, and the slot writes the transformed stack back. |
| `UpgradeInventorySlot.java` | **Ported with a seam** → `slot::special::UpgradeInventorySlot` (`UpgradesLookup`) | Input: extract `notExternal`, insert only an upgrade in the supported tag; output: extract `manualOnly`, insert `internalOnly`, validator "has the upgrade component". The component read and the tag test are injected (A7 owns the upgrade component, B7 the tag lookup). `createContainerSlot` (the upgrade window) is B9's. |
| `FactoryInputInventorySlot.java` | **Ported with a seam** → `slot::special::FactoryInputInventorySlot` (`FactorySlotRules`) | Insert rule `factory.isItemValidForSlot(item) && factory.inputProducesOutput(process, item, output, secondaryOutput, false)`, validator `isValidInputItem`. `TileEntityFactory` is C3/C4's and is injected. |
| `QIODriveSlot.java` | **Deferred to E16** | It exists only to register/unregister drives on a `QIOFrequency` (`QIODriveKey`, `IQIODriveHolder`, `MekanismDataComponents.DRIVE_METADATA`); none of those is committed. Its rules (`notExternal` twice, `has(DRIVE_METADATA)`) are three lines and land with the QIO package. |
| `CraftingWindowInventorySlot.java`, `CraftingWindowOutputInventorySlot.java` | **Deferred to B9/E16** | Both build `VirtualInventoryContainerSlot`/`VirtualCraftingOutputSlot` from `QIOCraftingWindow.getWindowData()`, which are B9 menu types; their rules (`notExternal`/`alwaysTrue` and `manualOnly`/`internalOnly`, plus the input-type-change listener) land with the crafting window. |
| `ResourceHandlerSlot.java` | **Ported & Mapped** → `slot::resource::{ResourceHandlerSlot, fill_container_from_slot*, drain_container_into_slot*, handle_container, try_fill_or_move}` | The whole exchange state machine is ported: `canInput`, `canFill`, `canDrain`, `canRotaryInsert`, `canInsertNonEmpty`, `simulateCanInsert`, `fillContainerFromHandler` (the resource-by-resource scan when the tank is empty), `drainContainerIntoHandler`, the `LastTransferDirection` state machine of `handleContainer`, and `tryFillOrMove`'s "unprocessable item goes to the output slot". Java's `ItemAccess.oneByOne()` is `ItemPlace::OneByOne`; Java's side-effect-free `ItemAccess` is an aborted `scratch_stack`; the item's actual contents move through `scratch_slots` and the final stacks are written back into the slot and the output slot inside the same transaction. `ResourceContainerType`-based overloads (the component-backed container variants) are not ported: they need A9's `createContainer(place, index)` wiring that B9 owns. |
| `FluidInventorySlot.java` | **Ported** → `slot::resource::FluidInventorySlot` | `input`, `rotary`, `fill`, `drain`, `handleTank`, `fillTankFromSlot`, `drainTankIntoSlot`. |
| `ChemicalInventorySlot.java` | **Ported** → `slot::resource::ChemicalInventorySlot` | `rotary`, `fill`, `drain`, `fillOrConvert`, `fillTankFromSlot`, `drainTankIntoSlot`; the conversion lookup is `ChemicalConversions` (B7's `MekanismRecipeType.CHEMICAL_CONVERSION` input cache). |
| `EnergyInventorySlot.java` | **Ported** → `slot::resource::EnergyInventorySlot` | `fillOrConvert`, `fill`, `drain`, `fillContainerOrConvert`, `fillContainerFromSlot`, `drainContainerIntoSlot`; amounts stay `i64` inside and clamp to `u32` at the `mod_api::EnergyHandler` boundary. `EnergyConversions` is B7's `ENERGY_CONVERSION` cache. `ContainerSlotType.POWER` and `SlotOverlay.POWER` as in Java. |
| `HybridInventorySlot.java` | **Ported** → `slot::resource::HybridInventorySlot` | The insert/extract predicates switch on `MergedTank.getCurrentType()` exactly as Java (`FLUID`, `CHEMICAL`, `EMPTY` with `&&`/`||`), and `handleTank` tries the fluid tank first when the merged tank is empty, skipping the chemical one if the fluid exchange succeeded. |

## `inventory/warning` (4 files, 129 lines)

| Java file | Decision & target | Note |
|---|---|---|
| `ISupportsWarning.java` | **Ported** → `warning::{SupportsWarning, WarningAdder, compound_warning}` | `compound` is `compound_warning`; the adder is `Arc<dyn Fn(&dyn SupportsWarning)>`. |
| `IWarningTracker.java` | **Ported** → `warning::WarningTrackerApi` | `track_warning`, `has_warning`, `warnings`, `clear_tracked_warnings`. |
| `WarningTracker.java` | **Ported** → `warning::WarningTracker` | Warnings iterate in `WarningType` ordinal order (`EnumMap`), one message per type, and `NOT_ENOUGH_ENERGY` suppresses `NOT_ENOUGH_ENERGY_REDUCED_RATE`, exactly as Java's loop. Text comes from the exact `MekanismLang` keys. |
| `package-info.java` | **Dropped** | Java `@NullMarked` annotation. |

## `lib/inventory` (14 files, 1 200 Java lines)

| Java file | Decision & target | Note |
|---|---|---|
| `Finder.java` | **Ported** → `transit::{Finder, FinderLookup}` | `ANY`/`NONE`/`item` test directly; `tag`/`modID` need `FinderLookup` (an item's tag list and its mod id are host-side table reads on Sunrise). |
| `TransitRequest.java` | **Ported** → `transit::{TransitRequest, TransitResponse, TransitItemData, SimpleItemData}` | `simple`, `anyItem`, `definedItem` (counting backwards from the last index, `min` filtering), `isEmpty`, `addToInventory` (minimum-accept rule), `createResponse`, `TransitResponse::{isEmpty, getRejected, use, useAll}`. `eject`/`addToInventory(level, pos, …, force)` are deferred: they call `LogisticalTransporterBase.insert` and `TransporterPathfinder.Destination` (E6/E7). |
| `CollectionTransitRequest.java` | **Folded into** `transit::HandlerTransitRequest` | Java's iterator/spliterator/forEach sugar is Rust's slice access (`items()`). |
| `HandlerTransitRequest.java` | **Ported** → `transit::{HandlerTransitRequest, HandlerItemData}` | Per-item slot→amount map; `use` extracts per slot, refuses (returns 0) when the handler gives less than predicted so the caller rolls back, and journals the counts (`JournaledCount`). The `onRootCommit` slot pruning is exposed as `prune_empty_slots`. |
| `IAdvancedTransportEjector.java` | **Ported** → `transit::AdvancedTransportEjector` | Round-robin target/get/set/state, `can_send_home`, `send_home`. The `Destination` overload of `setRoundRobinTarget` lands with E6. |
| `UUIDItemResource.java` | **Ported** → `transit::UUIDItemResource` | The data record; its stream codec is E16/E5 network work (`mod_api::Wire`). |
| `personalstorage/AbstractPersonalStorageItemInventory.java` | **Ported** → `personal_storage::AbstractPersonalStorageItemInventory` | 54 slots (`getContainers`), `getNonEmptyContents`, parent listener, and `MekanismResourceHandler<ItemResource>` with `SlotHandle` containers. |
| `personalstorage/PersonalStorageItemInventory.java` | **Ported** → `personal_storage::{PersonalStorageItemInventory, PersonalStorageSlotData}` | Saved slot list `{ "slot", "type", "amount" }` with partial-read tolerance (invalid entries counted), saving only non-empty slots. |
| `personalstorage/ClientSidePersonalStorageInventory.java` | **Ported** → `personal_storage::ClientSidePersonalStorageInventory` | Change notices are dropped. |
| `personalstorage/PersonalStorageManager.java`, `PersonalStorageData.java` | **Deferred to E17** | Both need a per-player `SavedData` store and the `mekanism:storage_id` component exchange; the mod API has no saved-data handle yet (gaps). The inventory side they manage is ported. |
| `package-info.java` | **Dropped** | Java `@NullMarked` annotation. |

## `capabilities/item` (3 files, 164 lines)

Already ported by **B2** into `mekanism_containers::item` (`TransporterItemHandler`,
`TransporterCapabilityResolver`, the `LogisticalTransporter` seam). Not duplicated.

## Deliberate deviations (all in `docs/gaps/port-b8.md`)

1. Container predicates that read another item's capability take a host: the port stores them as
   `HostAutomationPredicate` (`BasicInventorySlot::create_host_aware`) and uses them in the real
   insert/extract paths. The read-only `is_valid_for_insertion(&dyn Host, …)` query keeps the
   host-free rule (always true for these slots), so a capability-gated container slot may answer
   "valid" to a query it would refuse on a real transfer — the transfer still refuses.
2. `asItemAccess`/`sideEffectFreeAccess` become scratch places (`HostTransaction::scratch_stack` /
   `scratch_slots`), and the slot writes the resulting stack back inside the same transaction.
3. Amounts are `i64`/`i32` inside (Mekanism's `long`/`int`) and clamp to `u32` at the `mod_api`
   capability boundary, so the crate keeps working when handlers read `u64`.
4. Recipe lookups (energy/chemical conversion), burn time, crafting remainder, owner/security and
   upgrade reads are injected traits, because the owning packages (B7, A7, B3, C3) are not
   committed yet.

## Tests

Tests live next to the code they cover, with expected values from Mekanism's own rules:

- `slot::basic` — stack-limit capacity (99 vs the item's 64/16), abort rollback, input/output rule
  truth table, output decrease hook, fuel at half rate with its container, last-direction NBT
  round trip, overlay texture ids.
- `slot::resource` — `canInput`/`canFill`/`canDrain`/`canRotaryInsert` truth tables against a fake
  handler, filling only what the tank accepts (500 of 1000), draining in the item's steps (1000 of
  1500, 500 left), a full tank refusing more of the same resource.
- `slot::special` — a bin holding 4096 with the lock rules, a creative bin voiding on store and
  simulating on extract, the unlock slot's owner rules, upgrade tag filtering.
- `transit` — finder forms, `definedItem` counting backwards and dropping entries below `min`, a
  response using exactly what it sent, a simple request rejected below the target's minimum.
- `personal_storage` — the 9×6 grid's coordinates, saving only non-empty slots with a round trip,
  an out-of-range saved slot counted as invalid.
- `warning` — listing order with the energy/reduced-rate suppression, first-true-per-type,
  `compound_warning`, `expectedWarnings`.
