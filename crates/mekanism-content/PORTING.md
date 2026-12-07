# Mekanism Content Package E21 — Porting Ledger

Upstream: `mekanism-src/src/main/java/mekanism/common/content/{filter,tank}`
(Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`). The task also names the four filter
*families* whose types `FilterType` dispatches to, so their packages are ported here as data:
`content/miner` (the filters only), `content/transporter/Sorter*Filter` (the filters only),
`content/qio/filter` and `content/oredictionificator`. Each consumer package (E3b digital miner,
E7 transporters, E16 QIO, E3 oredictionificator) keeps the machine or transmitter code it owns.
Sunrise reference: `sunrise` — `crates/sunrise-mod-vocab/src/world/tags.rs`
(`Tags`), `src/content/resource.rs` (`ItemResource`), `src/host/block_states.rs`
(`block_item`/`item_block`).
Crate: `crates/mekanism-content` (`mekanism_content`). It depends on `sunrise-mod-api`,
`mekanism-api` (A1/A2: `serialization_constants`, `EnumColor`, `FluidTank`/`ChemicalTank`),
`mekanism-components` (B1: `FluidContainerType`/`ChemicalContainerType` comparator reads),
`mekanism-containers` (B2: `BasicFluidTank`/`VariableCapacityChemicalTank` for the tank test),
`mekanism-helpers` (A5: `WildcardMatcher`, `HashList`), `mekanism-inventory` (B8: `Finder`,
`FinderLookup`, `TransitRequest`, `ContainerEditMode`, `ABSOLUTE_MAX_STACK_SIZE`) and
`mekanism-util` (A6: `get_scale_counts`/`scale_changed`).

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common/content
wc -l filter/*.java tank/*.java miner/Miner*Filter.java transporter/Sorter*Filter.java \
      qio/filter/*.java oredictionificator/*.java
cd crates/mekanism-content && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where the port went

| Mekanism | Port |
|---|---|
| `filter/IFilter.java` | `filter::Filter` (the interface: `filter_type`, `is_enabled`/`set_enabled`, `has_filter`, `duplicate`, `save`/`save_body`) |
| `filter/BaseFilter.java` | `filter::BaseFilter` (`enabled` + `load`, `equals_with`), `filter::FilterKind::from_type` (`fromType`) |
| `filter/FilterType.java` | `filter::FilterType` (serialized names, ordinals, `from_ordinal`'s wrap, `class`) and `filter::FilterClass` |
| `filter/FilterManager.java` | `filter::FilterManager` |
| `filter/SortableFilterManager.java` | `filter::SortableFilterManager` (`move_up`/`move_down`/`move_to_top`/`move_to_bottom`/`move_to`) |
| `tile/interfaces/ITileFilterHolder.java` | `filter::holder::TileFilterHolder` (`filter_manager`): the trait lives here, beside the manager it names, so a tile crate names it without depending on `mekanism-tile`'s seam |
| `filter/IItemStackFilter.java`, `ITagFilter.java`, `IModIDFilter.java` | the same questions on each concrete type (`item_type`/`target_stack`, `tag_name`, `mod_id`) plus `Filter::has_filter` |
| `miner/MinerFilter.java` | `filter::miner::MinerFilter` (replacement target + requires-replacement), embedded by value |
| `miner/MinerItemStackFilter.java` | `filter::miner::MinerItemStackFilter` (`can_filter`, `has_blacklisted_element`) |
| `miner/MinerModIDFilter.java` | `filter::miner::MinerModIdFilter` (`matches_namespace`, `can_filter`) |
| `miner/MinerTagFilter.java` | `filter::miner::MinerTagFilter` (`matches_tag`, `can_filter`) |
| `transporter/SorterFilter.java` | `filter::sorter::SorterFilter` (colour, allowDefault, sizeMode, min/max, `map_inventory`, `request_bounds`) |
| `transporter/SorterItemStackFilter.java`, `SorterTagFilter.java`, `SorterModIDFilter.java` | `filter::sorter::{SorterItemStackFilter, SorterTagFilter, SorterModIdFilter}` |
| `qio/filter/QIOFilter.java` | `filter::qio::QioFilter` (the `test` trait) |
| `qio/filter/QIOItemStackFilter.java`, `QIOTagFilter.java`, `QIOModIDFilter.java` | `filter::qio::{QioItemStackFilter, QioTagFilter, QioModIdFilter}` |
| `oredictionificator/OredictionificatorFilter.java`, `OredictionificatorItemFilter.java` | `filter::oredictionificator::OredictionificatorItemFilter` (tag, selected output, cached members, `get_result`, `next`/`previous`, `check_validity`) |
| `tank/TankMultiblockData.java`'s tank half | `tank::{TankContents, TankKind, redstone_level}` |
| `tank/TankMultiblockData.java`'s multiblock half, `tank/TankCache.java`, `tank/TankValidator.java` | **not ported here** — they need `lib/multiblock`'s `MultiblockData`/`MultiblockCache`/`CuboidStructureValidator` and the dynamic tank's tiles, which are E8/E9 (see §4) |
| `package-info.java` (2 files) | dropped (`@NullMarked`) |

## 2. Shape decisions, and why

- **One list, four classes.** Java's `FilterManager<FILTER>` is generic over the filter class and
  `tryAddFilter` checks `filterClass.isInstance`. Rust has no such token, so `FilterClass`
  (`Miner`, `Sorter`, `Oredictionificator`, `Qio`) decides membership and `FilterKind` is the
  enum a manager stores — the union `IFilter<?>` Java passes to `trySetFilters`.
- **The enabled cache is rebuilt, not invalidated.** Java keeps `enabledFilters` lazily and nulls
  it on every mutation (`SortableFilterManager`'s `postSwap` only keeps it when the swap cannot
  matter). The port rebuilds the index list on each mutation: same list, same order, no
  invalidation to get wrong. A duplicate that `HashList.add` rejects is not added to the enabled
  list either, so Java's "rejected duplicate tested twice" quirk is gone; matching is unchanged.
- **NBT keeps Mekanism's keys and layout.** `FilterManager::serialize` writes `filters` as a list
  of compounds; each is `FilterType.CODEC.dispatch(...)`'s flat map, i.e. a `type` string from
  `FilterType`'s serialized name (`miner_itemstack_filter`, `miner_modid_filter`, …) beside the
  kind's own fields. `enabled` is written only when false, `replace_target` only when set, and the
  sorter's `size` is `sizeMode` (not a size). Fields follow `optionalFieldOf`'s rule: a value equal
  to its default is omitted, so a default filter writes nothing beyond `type`.
- **`ItemResource.OPTIONAL_CODEC` is the item escape.** `target_stack` writes
  `{id, count, components}` for an item and `{}` (`ExtraCodecs.optionalEmptyMap`) for no item;
  `replace_target` and `selected` write an item id (air for none), so both read back through
  `ItemStack::to_nbt`/`from_nbt` and `Host::item_key`.
- **A filter no longer caches a registry lookup.** `setRegistryAccess(Supplier<HolderLookup>)` is
  gone: a filter is plain data, and matching takes what it reads. Item tag and mod-id matching
  takes `&dyn FinderLookup` (B8's seam, which the sorter and QIO already speak), the miner's block
  questions take `MinerFilterLookup`, and the oredictionificator's tag contents take
  `TagContentLookup`. Each has a host-backed implementation here except the miner's
  (`HostTagLookup`); the mod's `TagCache` should back all three, because `Tags::item_tags` walks
  every bound tag.
- **The holder trait lives with the manager.** Java's `ITileFilterHolder` sits in
  `tile/interfaces`, beside the tiles that implement it. The port's copy lived in
  `mekanism-tile/src/component/filters.rs` with an open `Manager` associated type and no
  implementor; it moved here (`filter::holder`, W53) because the crate that owns `FilterManager` is
  the only one a tile can name without an edge — `mekanism-tile` must not depend on this crate, and
  the trait's whole job is naming the manager (`Option<Arc<Mutex<FilterManager>>>`). The digital
  miner is its first implementor (`crates/mekanism-miner/src/driver.rs`).
- **`SlotDisplay` is not ported.** `IFilter#asSlotDisplay`/`ResourceUtils.asSlotDisplay`/`TagCache`
  previews are client GUI data (D3b/D5's windows); no `mod_api` type names a filter preview.
- **The tank is the part that is not the multiblock.** `TankContents` holds the capacity rule
  (`volume * dynamicTankFluidPerTank`), the edit mode and the smoothed gauge scale, with the save
  formats both halves use.

## 3. Deviations from Java (all in `docs/gaps/port-e21.md` unless noted)

1. **Validity is not recomputed inside the decode.** Java's `OredictionificatorItemFilter`
   constructor (which its codec calls) flushes the tag and rechecks the config. The port's
   `deserialize` has no tag contents and no config, so a machine calls
   `FilterManager::refresh_oredictionificator_tags` and `check_oredictionificator_validity` after
   loading and after a tag or config reload — which is what `TileEntityOredictionificator` does per
   tick and on config invalidation anyway.
2. **`SorterFilter.mapInventory` passes a `Finder`.** Java passes the filter itself as a `Finder`
   (an arbitrary predicate). B8's `TransitRequest::defined_item` takes the `Finder` enum, so an
   exact (non-fuzzy) item-stack filter's component match is approximated by `Finder::Item`. The
   rest of the filter (`min`..=`max`, size mode) is exact.
3. **`Hash`/`PartialEq` follow Java's `equals`/`hashCode` meaning, not its numbers.** Equality is
   the same predicate Java wrote (enabled + class + the fields each subclass compares, items by
   identity); the hash is a Rust hash of the same fields, so only internal consistency matters.
4. **The tank's save split is kept.** `edit_mode` (`TankCache#save`) and `scale`
   (`writeUpdateTag`) are written by their own methods, on the same keys, so an existing world's
   dynamic tank reads its edit mode and gauge back.
5. **`ContainerEditMode`'s cycle is a free function.** `next_edit_mode`/`previous_edit_mode` port
   `getNext`/`getPrevious`; B8's enum has no methods of its own.

## 4. What the next packages receive

**For E3b (digital miner).**

- `filter::holder::TileFilterHolder` for the tile: the miner implements it
  (`crates/mekanism-miner/src/driver.rs`) and the machine value forwards it, which is what the
  `filters` action answers.
- `mekanism_network::filter::filter_values(host, &manager)` is the manager's wire form (the tracked
  payload) and `mekanism_network::to_server::filter::filter_of(host, &value)` its reverse — the two
  halves of `BaseFilter.GENERIC_STREAM_CODEC`.
- `FilterManager::new(FilterClass::Miner, save_marker)` plus `add_filter`/`remove_filter`/
  `try_edit_filter`, `toggle_state`, `sortable` moves through `SortableFilterManager`, and
  `serialize`/`deserialize` for `writeSustainedData`/`readSustainedData`.
- `MinerItemStackFilter::can_filter(state, lookup)`, `MinerTagFilter::can_filter(...)`,
  `MinerModIdFilter::can_filter(...)` and each `has_blacklisted_element(lookup)`. Implement
  `MinerFilterLookup` over the host (`block_item` is `host.block_item(state.block())`, the
  namespace is the block id's) and `TagCache` for `block_tags` and the two blacklist questions.
- `MinerFilter`'s replacement target: `replace_target_matches_item` for the miner's
  "is this the block I put back" test.

**For E7 (logistical transporters).**

- `SorterFilter`'s fields with `map_inventory(host, inventory, single_item, finder, lookup)` and
  `request_bounds`; `SorterItemStackFilter::finder()`/`SorterTagFilter::finder()`/
  `SorterModIdFilter::finder()` give the `Finder` to pass.
- The three `test` methods take `&dyn FinderLookup`; `TagCache` should implement it.
- `SortableFilterManager::move_up`/`move_down`/`move_to_top`/`move_to_bottom` are the GUI's
  reorder buttons.

**For E16 (QIO).** `QioFilter::test(resource, lookup)` over the manager's enabled filters, and the
same serialization.

**For E3 (oredictionificator).** `OredictionificatorItemFilter`: `set_filter`,
`flush_cached_tag`, `check_validity(prefixes from MekanismConfig.general.valid_oredictionificator_filters)`,
`filter_matches(&Identifier)`, `get_result`, `next`/`previous`. `TileEntityOredictionificator`'s
`getResult`/`isValidTarget` loop is three lines over those.

**For E8/E9 (multiblock framework, dynamic tank).** `TankContents` is what `TankMultiblockData`
holds: `set_volume` on formation, `capacity()` for the variable-capacity tanks, `update_scale` in
`tick` (its answer is the update packet's `scale`), `redstone_level` for
`getMultiblockRedstoneLevel`, `save`/`load` for `TankCache`, `write_update_tag`/`read_update_tag`
for the update packet. `TankValidator` is a `CuboidStructureValidator` whose casing type is the
dynamic tank block and whose valve type is the dynamic valve.

## 5. Tests

`crates/mekanism-content/src/tests.rs`, expected values from Mekanism's own code:

- `filter_type_names_ordinals_and_classes_match_mekanism` — all ten names/ordinals/classes,
  `from_serialized_name`, and `from_ordinal`'s wrap (10 → 0, −1 → 9).
- `a_manager_keeps_mekanisms_order_and_its_enabled_cache` — insertion order, a disabled filter
  skipped and restored in place by `toggle_state`, a duplicate refused, removal, in-place edit, a
  foreign class refused, save marks counted.
- `a_manager_only_holds_its_own_filter_class`, `a_sortable_manager_moves_filters_between_positions`
  (up/down/top/bottom and the illegal moves that change nothing).
- `filters_round_trip_through_mekanisms_save_format` — the `filters` list, `type` names,
  `enabled` written only when false, `fuzzy`/`min`/`max`/`color`/`size`, and the empty
  `target_stack` escape.
- `every_filter_kind_round_trips_through_its_own_manager` (all ten kinds, miner/oredictionificator/
  QIO managers) and `an_empty_manager_writes_no_filters_key`.
- `item_stack_filters_match_exactly_or_by_item_in_fuzzy_mode` — a renamed stack fails exact and
  passes fuzzy.
- `tag_and_mod_id_filters_use_wildcard_patterns` — `*`, `?`, `#`, case-insensitivity, canonical
  `ns:path` tag names, namespace-only mod-id matching.
- `miner_filters_match_tags_namespaces_and_blacklists_by_wildcard` — the pattern rules and the
  three `hasBlacklistedElement` answers.
- `sorter_requests_use_size_mode_bounds_only_for_whole_inventories` — `(1,99)`/`(1,1)`/stored
  bounds and `setMinMax`'s refusals.
- `oredictionificator_picks_the_first_member_and_cycles` (first member, `next`/`previous` wrap,
  empty and unbound tags), `oredictionificator_validity_reads_the_configured_prefixes`.
- `a_tanks_capacity_is_its_volume_times_the_configured_rate`,
  `the_tank_edit_mode_cycles_and_saves_by_name` (BOTH → FILL → EMPTY, the `"fill"` name, and an
  absent or unknown `edit_mode` keeping the default), `the_tank_scale_smooths_towards_the_fill_ratio`
  (0.1 → 0.14 → 0.176, the `prev == 0` snap, the drain to a zero floor and the settle that stops
  short of the ratio), `a_formed_tanks_scale_is_against_its_rebuilt_capacity`,
  `the_tank_scale_travels_in_the_update_tag`, `an_empty_tank_gives_no_comparator_signal`.

The save-format test also pins Mojang's optional-field rule: a value equal to its default is
omitted (`Codec#optionalFieldOf`'s `lambda$optionalFieldOf$12`), so `enabled` is written only when
false and `fuzzy`/`size`/`allow_default` only when true, while `tag`/`modid`/`target_stack` always
write.
