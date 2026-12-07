# Mekanism Helpers Package A5 — Porting Ledger

Upstream: `mekanism-src/src/main/java/mekanism/common/lib/` (Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`).
Scope: general `common/lib` helpers (`lib/*.java`, `lib/chunkloading`, `lib/codec`, `lib/collection`, `lib/effect`, `lib/math`, `lib/math/voxel`, `lib/radial`, `lib/transaction`). Excluded systems (`multiblock`, `transmitter`, `security`, `frequency`, `radiation`, `distribution`, `inventory`, `recipetransfer`) belong to later packages.
Sunrise reference: `sunrise` (`crates/sunrise-mod-vocab` / `crates/sunrise-mod-api` / `crates/sunrise-core`).

| Java file | Decision & target | Note |
|---|---|---|
| `Color.java` | **Ported** → `mekanism_helpers::color::{Color, ColorFunction, heat_color, scale_color}` (`src/color.rs`) | Preserves double-precision RGBA channels, Java `Math.round` channel conversion, `rgba`/`argb`/`rgb` packing matching vanilla `ARGB.color`, `blend`, `blend_onto`, `darken`, `to_tint`, `hsv`/`hsv_array`, and `ColorFunction.HEAT` / `scale`. |
| `CustomObjectToObjectArrayMap.java` | **Mapped directly** → Rust `Vec<(K, V)>` / `HashMap` | Java FastUtil subclass to avoid allocating `keySet()`/`entrySet()` wrappers and lambda captures; Rust slices/maps iterate with zero heap allocation. |
| `FieldReflectionHelper.java` | **Dropped** | Unused across Mekanism (`0` callers) and pure `java.lang.reflect.Field` reflection; Rust mods interact through `mod_api` traits/hooks. |
| `MekAnnotationScanner.java` | **Dropped** | NeoForge `ModList.get().getAllScanData()` / ASM bytecode annotation scanner used only by `SyncMapper`; Rust container sync fields are declared statically via traits/macros in package B9. |
| `SidedBlockPos.java` | **Ported & Mapped** → `mekanism_helpers::sided_block_pos::{SidedBlockPos, side_difference, side_difference_pos}` (`src/sided_block_pos.rs`) | Uses `mod_api::{BlockPos, Direction}` and derives `mod_api::Wire`; serde preserves `"pos"` and `"side"` keys (`mekanism_api::serialization_constants`) and accepts both vanilla direction names and legacy integer IDs (`0..=5`). |
| `SupportsXpContainment.java` | **Ported** → `mekanism_helpers::xp_containment::SupportsXpContainment` (`src/xp_containment.rs`) | Trait taking `&mut dyn mod_api::ServerHost` and `mod_api::PlayerRef`. |
| `Version.java` | **Ported** → `mekanism_helpers::version::Version` (`src/version.rs`) | 3-part `major.minor.build` record with `Ord`, `Display`, `mod_api::Wire`, and `Version::parse` matching `Version.get(String)` (`'.'` / `':'` separators). NeoForge `ArtifactVersion`/`ModContainer` constructors dropped. |
| `WildcardMatcher.java` | **Ported** → `mekanism_helpers::wildcard::WildcardMatcher` (`src/wildcard.rs`) | Case-insensitive `*`/`?`/`#` matcher with `matches`, `matches_identifier`, and `matches_tag_id`. Uses O(N+M) two-pointer backtracking (fixes Java's overlapping-prefix bug on `"*ab"` vs `"aab"` and avoids exponential blowup while passing all `WildcardMatcherTest` cases). See `docs/gaps/port-a5.md` regarding `TagKey` name access. |
| `package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `chunkloading/IChunkLoader.java` | **Ported & Mapped** → `mekanism_helpers::chunkloading::{CHUNK_LOADER_TICKET_CONTROLLER_ID, ChunkLoader, ChunkTicketDiff, ChunkTicketTracker}` (`src/chunkloading.rs`) | Wired directly onto Sunrise's `mod_api::TicketController` (`world/ticket_controller.rs:117`), `LevelRef::chunk_ref` (`host/level_chunks.rs:13`), `ChunkRef::set_mod_forced` (`host/level_tickets.rs:105`), and `TicketOwner::Block` (`world/mod_chunk_tickets.rs:9`). |
| `chunkloading/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `codec/SequencedCollectionCodec.java` | **Ported & Mapped** → `mekanism_helpers::codec::{BoundedSeqError, validate_seq_len, serialize_bounded_seq, deserialize_bounded_vec}` (`src/codec.rs`) | Serde already serializes ordered collections natively; helpers preserve Mekanism's `[min_size, max_size]` validation and exact `"List is too short/long: ..."` error strings. |
| `codec/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `collection/BiLongMultimap.java` | **Ported** → `mekanism_helpers::collection::BiLongMultimap` (`src/collection/bi_long_multimap.rs`) | `BTreeMap<i64, HashSet<V>>` + `HashMap<V, BTreeSet<i64>>` preserving sorted keys on both forward and reverse lookups; all `BiLongMultimapTest` cases ported. |
| `collection/BiMultimap.java` | **Ported** → `mekanism_helpers::collection::BiMultimap` (`src/collection/bi_multimap.rs`) | Bidirectional `HashMap<K, HashSet<V>>` + `HashMap<V, HashSet<K>>` multimap. |
| `collection/EmptySequencedMap.java` | **Mapped directly** → `std::collections::BTreeMap::new()` | Empty `BTreeMap` does not allocate in Rust; Java only needed a custom empty singleton to avoid `Collections.emptyNavigableMap()`'s unchecked `Comparable` cast. |
| `collection/FilterTransformIterator.java` | **Mapped directly** → `Iterator::filter_map` | Standard Rust iterator combinator. |
| `collection/HashList.java` | **Ported** → `mekanism_helpers::collection::HashList` (`src/collection/hash_list.rs`) | Insertion-ordered unique list (`Vec<T>` + `HashSet<T>`) preserving `add`, `insert`, `set`, `replace`, `swap` (with `post_swap` callback receiving `(original_source, original_target)`), `index_of`, and order-sensitive `Eq`. |
| `collection/IndexedCuboidMap.java` | **Ported** → `mekanism_helpers::collection::{IndexedCuboidMap, CuboidTrackError, chunk_range_closed, packed_block_to_chunk}` (`src/collection/indexed_cuboid_map.rs`) | Chunk-indexed spatial box map over `mod_api::{BlockPos, ChunkPos}` and `BiLongMultimap`; all 20 `IndexedCuboidMapTest` scenarios ported. |
| `collection/LongMultimap.java` | **Ported** → `mekanism_helpers::collection::LongMultimap` (`src/collection/long_multimap.rs`) | Sorted `BTreeMap<i64, Vec<V>>` multimap preserving duplicate values per key and automatic empty-key cleanup. |
| `collection/LRU.java` | **Ported** → `mekanism_helpers::collection::Lru` (`src/collection/lru.rs`) | Mekanism's `LRU` is an unbounded recency-ordered set (used for Z-ordered GUI windows), not an eviction cache. Safe arena-backed doubly-linked list + `HashMap` with O(1) `add`, `move_up`, `remove`, `peek`, and forward/reverse iterators. |
| `collection/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `effect/BoltEffect.java` | **Ported** → `mekanism_helpers::effect::{Vec3f, BoltEffect, BoltRenderInfo, BoltQuads, SpreadFunction, RandomFunction, SegmentSpreader, SpawnFunction, SpawnDelayBounds, FadeFunction, RenderBounds}` (`src/effect.rs`) | Full procedural lightning-bolt quad generator using `mod_api::{RandomSource, LegacyRandomSource}` and `Color`, matching segment counts, branching probabilities, `SegmentSpreader::Memory`, quad stitching, and `BoltRenderInfo::electricity()`. |
| `effect/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `math/Plane.java` | **Ported** → `mekanism_helpers::math::Plane` (`src/math/plane.rs`) | Inner multiblock cuboid plane extraction (`inner_cuboid_plane`) and uniform random point sampling via `mod_api::RandomSource`. |
| `math/Range3D.java` | **Ported** → `mekanism_helpers::math::Range3D` (`src/math/range3d.rs`) | Horizontal XZ range scoped to a dimension `mod_api::Identifier`, deriving `mod_api::Wire` and exact `Display`. |
| `math/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `math/voxel/BlockPosBuilder.java` | **Ported** → `mekanism_helpers::math::voxel::{VoxelAxis, BlockPosBuilder}` (`src/math/voxel/mod.rs`) | Defines `VoxelAxis` (matching `Structure.Axis`) here to break Java's cyclic dependency between `lib/math/voxel` and `lib/multiblock`. |
| `math/voxel/IShape.java` | **Dropped** | Empty marker interface implemented solely by `VoxelCuboid`. |
| `math/voxel/VoxelCuboid.java` | **Ported & Mapped** → `mekanism_helpers::math::voxel::{VoxelCuboid, WallRelative, CuboidRelative, CuboidSide, Face, CuboidBuilder}` (`src/math/voxel/mod.rs`) | Multiblock integer-grid cuboid (`min_pos..=max_pos`), wall/edge/corner queries, serde (`"min"`/`"max"` `[x, y, z]`), `as_aabb() -> [f64; 6]`, and `to_voxel_shape() -> Result<mod_api::VoxelShape, VoxelShapeError>` (`block/voxel_shape.rs:40`). |
| `math/voxel/VoxelPlane.java` | **Ported** → `mekanism_helpers::math::voxel::VoxelPlane` (`src/math/voxel/mod.rs`) | 2D multiblock face accumulator with frame merging and interior block promotion. |
| `math/voxel/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `radial/IGenericRadialModeItem.java` | **Ported & Mapped** → `mekanism_helpers::radial::GenericRadialModeItem` (`src/radial/mod.rs`) | Object-safe trait mapping NeoForge `ItemAccess` → `mod_api::ItemPlace` (`block/item_place.rs:69`), `Player` → `mod_api::PlayerRef`, and `TransactionContext` → `mod_api::TransactionContext`. |
| `radial/IRadialModeItem.java` | **Ported & Mapped** → `mekanism_helpers::radial::RadialModeItem` (`src/radial/mod.rs`) | Typed companion trait with `get_mode_for_data` / `set_mode_for_data` bridge helpers. |
| `radial/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `radial/data/BooleanRadialData.java` | **Mapped / Re-exported** → `mekanism_helpers::radial::BooleanRadialData` (re-export of `mekanism_api::radial::BooleanRadialData`) | Already ported in package A1 (`crates/mekanism-api/src/radial/mod.rs:285`). |
| `radial/data/DisableableEnumRadialData.java` | **Ported** → `mekanism_helpers::radial::DisableableEnumRadialData` (`src/radial/mod.rs`) | Dynamic `DisableableEnum`-filtered radial data returning `-1` for disabled modes and falling back to `default_mode` when decoding a disabled network ordinal. |
| `radial/data/EnumRadialData.java` | **Mapped / Re-exported** → `mekanism_helpers::radial::EnumRadialData` (re-export of `mekanism_api::radial::EnumRadialData`) | Already ported in package A1 (`crates/mekanism-api/src/radial/mod.rs:96`). |
| `radial/data/NestingRadialData.java` | **Ported** → `mekanism_helpers::radial::NestingRadialData` (`src/radial/mod.rs`) | Implements `AnyRadialData` with `from_identifier` / `child_by_identifier` lookup. Note: implementing `RadialData<Mode = NestedRadialMode>` requires `PartialEq` on `mekanism_api::radial::mode::NestedRadialMode` (flagged for A1/coordinator). |
| `radial/data/RadialDataHelper.java` | **Mapped directly** → direct constructors (`EnumRadialData`, `DisableableEnumRadialData`, `TruncatedEnumRadialData`, `BooleanRadialData`) | Java `ServiceLoader` implementation of `IRadialDataHelper`; replaced by direct Rust constructors. |
| `radial/data/TruncatedEnumRadialData.java` | **Mapped / Re-exported** → `mekanism_helpers::radial::TruncatedEnumRadialData` (re-export of `mekanism_api::radial::TruncatedEnumRadialData`) | Already ported in package A1 (`crates/mekanism-api/src/radial/mod.rs:204`). |
| `radial/data/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `transaction/GameTimeBasedJournal.java` | **Ported** → `mekanism_helpers::transaction::GameTimeGate` (`src/transaction.rs`) | Atomic tick-change gate shared by game-time-scoped `SnapshotJournal` implementations. |
| `transaction/LastEnergyTracker.java` | **Ported & Mapped** → `mekanism_helpers::transaction::LastEnergyTracker` (`src/transaction.rs`) | Lock-free atomic per-tick energy tracker enlisted in `mod_api::SnapshotJournal` (`item/transaction.rs:152`). |
| `transaction/RateLimitIntegerJournal.java` | **Mapped / Re-exported** → `mekanism_helpers::transaction::{TickRateLimitTracker, SharedRateLimitTracker}` | Already ported in package A1 (`crates/mekanism-api/src/transaction.rs:89`). |
| `transaction/SimpleDoubleJournal.java` | **Ported & Mapped** → `mekanism_helpers::transaction::SimpleDoubleJournal` (`src/transaction.rs`) | Lock-free atomic `f64` journal implementing `mod_api::SnapshotJournal<Snapshot = f64>`. |
| `transaction/SimpleIntegerJournal.java` | **Ported & Mapped** → `mekanism_helpers::transaction::SimpleIntegerJournal` (`src/transaction.rs`) | Lock-free atomic `i32` journal implementing `mod_api::SnapshotJournal<Snapshot = i32>`. |
| `transaction/SimpleLongJournal.java` | **Ported & Mapped** → `mekanism_helpers::transaction::SimpleLongJournal` (`src/transaction.rs`) | Lock-free atomic `i64` journal implementing `mod_api::SnapshotJournal<Snapshot = i64>`. |
| `transaction/TransactionHelper.java` | **Mapped / Re-exported** → `mekanism_helpers::transaction::*` + `mod_api::HostTransaction::transaction` (`item/transaction.rs:747`) | Rate-limit factories already ported in package A1; `openTransactionSafe()` maps directly to `HostTransaction::transaction`, which already nests inside any open transaction or opens a root one. |
| `transaction/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |

## Shared vanilla codec, not a Mekanism file

| What | Decision & target | Note |
|---|---|---|
| `BlockPos.CODEC` on `NbtOps` | **Ported** → `mekanism_helpers::block_pos::{block_pos_tag, read_block_pos}` (`src/block_pos.rs`) | One implementation for every save format that stores a position (the multiblock framework's `data.rs` and the radiation package's `nbt.rs` both re-export it). `Codec.INT_STREAM` writes through `NbtOps.createIntList`, an `IntArrayTag`; the reader takes an int array, a list of numbers, a long array, or the `{x, y, z}` compound older Mekanism data used. |

## Summary counts (50 Java files)

- **Ported** (including Ported & Mapped onto `mod_api` primitives): **28** Java files
- **Mapped directly / Re-exported** (replaced by Rust std, `mod_api`, or `mekanism-api` A1): **9** Java files
- **Dropped**: **13** Java files (10 `package-info.java` `@NullMarked` stubs, `FieldReflectionHelper.java`, `MekAnnotationScanner.java`, `IShape.java`)
