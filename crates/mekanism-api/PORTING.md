# Mekanism API Package A1 — Porting Ledger

Upstream: `mekanism-src/src/api/java/mekanism/api/` (Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`).
Sunrise reference: `sunrise` (`crates/sunrise-mod-vocab` / `crates/sunrise-mod-api` / `crates/sunrise-core`).

Note on upstream 26.3 changes: Mekanism 10.8.0 has already removed `Action` (replaced by NeoForge 26.3's `TransactionContext`) and `FloatingLong` (energy is `long` / `int`); neither exists in `mekanism-src`.

| Java file | Decision & target | Note |
|---|---|---|
| `AutomationType.java` | **Ported** → `mekanism_api::AutomationType` (`src/automation_type.rs`) | Preserves `External`/`Internal`/`Manual`, `handler(Option<Direction>)`, and predicates; derives `mod_api::Wire`. |
| `IAlloyInteraction.java` | **Ported** → `mekanism_api::AlloyInteraction` + `ALLOY_INTERACTION` (`src/capabilities.rs`) | Block capability (`mod_api::CapabilityKey`, `sunrise-mod-vocab/src/item/capability.rs:23`) named `"mekanism:alloy_interaction"`. |
| `IConfigCardAccess.java` | **Ported** → `mekanism_api::ConfigCardAccess` + `CONFIG_CARD` (`src/capabilities.rs`) | Block capability named `"mekanism:config_card"`; `ValueInput`/`ValueOutput` mapped to `mod_api::Tag` (`sunrise-mod-vocab/src/exports/sunrise_world.rs:14`). |
| `IConfigurable.java` | **Ported** → `mekanism_api::Configurable` + `CONFIGURABLE` (`src/capabilities.rs`) | Block capability named `"mekanism:configurable"`; returns `mod_api::InteractionResult` (`sunrise-mod-vocab/src/item/types.rs:830`). |
| `IContentsListener.java` | **Ported** → `mekanism_api::ContentsListener` (`src/lib.rs`) | Trait with blanket `Fn() + Send + Sync` impl for handler change notifications. |
| `IDisableableEnum.java` | **Ported** → `mekanism_api::DisableableEnum` (`src/incremental_enum.rs`) | Extends `IncrementalEnum` with `is_enabled` and `*_enabled` stepping methods. |
| `IDynamicItemHelper.java` | **Ported** → `mekanism_api::DynamicItemHelper` (`src/lib.rs`) | Produces `mod_api::ItemStack` / `mod_api::ItemResource` (`sunrise-mod-vocab/src/content/resource.rs:174`); drops Java `ItemStackTemplate`/`HolderGetter` overloads. |
| `IEvaporationSolar.java` | **Ported** → `mekanism_api::EvaporationSolar` + `EVAPORATION_SOLAR` (`src/capabilities.rs`) | Block capability named `"mekanism:evaporation_solar"`. |
| `IFrequency.java` | **Ported** → `mekanism_api::Frequency` (`src/lib.rs`) | Parameterized by associated `type Security` so A3 (`security::SecurityMode`) and A2 (`IQIOFrequency`) plug in cleanly without circular ownership; UUID is `u128`. |
| `IIncrementalEnum.java` | **Ported** → `mekanism_api::IncrementalEnum` (`src/incremental_enum.rs`) | Wrapping modulo stepping (`rem_euclid`) and predicate-filtered `next_matching`/`previous_matching`/`adjust_matching` with cycle guards. |
| `IMekanismAccess.java` | **Dropped** | Java `ServiceLoader` facade exposing JEI/EMI and ingredient creator singletons to external mods; Rust links crates directly through Cargo and traits. |
| `MekanismAPI.java` | **Ported** → `mekanism_api::{API_VERSION, MEKANISM_MODID, ADDITIONS_MODID, GENERATORS_MODID, TOOLS_MODID, debug, set_debug}` (`src/lib.rs`) | Constants and atomic debug flag ported; `logger` maps to `log` crate; Java `ServiceLoader` helpers (`getService`, `getOptionalService`, `getModBasedServices`) dropped. |
| `MekanismAPITags.java` | **Ported** → `mekanism_api::tags` (`src/tags.rs`) | All 39 tag IDs across 9 registries preserved verbatim as typed `TagId<K>` resolving via `mod_api::Tags::key` (`sunrise-mod-vocab/src/world/tags.rs:190`). |
| `MekanismItemAbilities.java` | **Ported & Mapped** → `mekanism_api::item_abilities` (`src/item_abilities.rs`) → `mod_api` item ability `&str` (`sunrise-mod-vocab/src/hooks/can_perform_action.rs:54`) | All 9 `"wrench_*"` ability names preserved as `&'static str` constants for `ItemPart::can_perform_action`. |
| `MekanismPreconditions.java` | **Ported** → `mekanism_api::preconditions` (`src/preconditions.rs`) | `check_non_negative_i64`, `check_non_negative_f64`, `check_heat_capacity` returning typed `PreconditionError` with exact messages. |
| `MekanismRegistries.java` | **Ported & Mapped** → `mekanism_api::registries::keys` (`src/registries.rs`) → `mod_api::RegistryKey` (`sunrise-mod-vocab/src/world/custom_registries.rs:30`) / datapack registries (`datapack_registry.rs:1`) | All 7 canonical `"mekanism:*"` registry IDs exported; concrete `RegistryKey<T>` bindings live in A2/A3 alongside their value types. |
| `ModBasedService.java` | **Dropped** | `@Internal` Java `ServiceLoader` per-mod marker interface; no Rust/Sunrise equivalent needed. |
| `package-info.java` | **Dropped** | Java `@NullMarked` annotation; Rust expresses nullability via `Option<T>`. |
| `RelativeSide.java` | **Ported** → `mekanism_api::RelativeSide` (`src/relative_side.rs`) | Exact 6-variant enum, `direction`/`from_directions` against `mod_api::Direction` (`sunrise-core/src/geometry/mod.rs:48`), wrapping `by_id`, lowercase serde, `mod_api::Wire`, and `ApiLang` keys. |
| `SerializationConstants.java` | **Ported** → `mekanism_api::serialization_constants` (`src/serialization_constants.rs`) | All serialization string keys ported verbatim (including mixed-case keys like `CustomName`, `typeDisplay`, `maxBurnPerTick`, `methodName`). |
| `SerializerHelper.java` | **Mapped & Ported** → `mekanism_api::codec` (`src/codec.rs`) → `serde` / `serde_json` | Non-negative and `>= 1.0` f64 validators + serde adapters, `validate_dependent_optional`, `validate_one_required`, and `stringify`; DFU `RecordCodecBuilder` plumbing dropped. |
| `SupportsColorMap.java` | **Ported** → `mekanism_api::SupportsColorMap` (`src/color_map.rs`) | Trait with RGB/float/packed-ARGB/TextColor getters and `set_color_from_atlas` backed by lock-free atomics on `EnumColor` and `BaseTier`. |
| `codec/DependentMapCodec.java` | **Mapped & Ported** → `mekanism_api::codec::{decode_dependent_field, encode_dependent_field}` (`src/codec.rs`) → `serde_json` / `mod_api::DatapackFieldKind::Dispatch` (`sunrise-mod-vocab/src/world/datapack_registry.rs:104`) | JSON-map dependent field encode/decode helpers replacing Mojang DFU `MapCodec<ELEMENT>`. |
| `codec/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `event/MekanismTeleportEvent.java` | **Ported & Mapped** → `mekanism_api::event::{MekaToolTeleportEvent, RobitTeleportEvent, TeleporterTeleportEvent, PortableTeleporterTeleportEvent}` (`src/event.rs`) → `mod_api::Event` (`sunrise-mod-vocab/src/mod_events.rs:79-96`) | Four cancellable server-side `#[derive(mod_api::Event)]` structs preserving exact coordinate offsets (`+0.5/+0.3/+0.5` for Robit, `+0.5/+0.0/+0.5` for Teleporter), `is_trans_dimensional`, `BlockHit`, `ItemPlace`, `GlobalPos`. Note: Sunrise dispatches mod events by exact type rather than `EntityTeleportEvent` class inheritance. |
| `event/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `functions/ByteSupplier.java` | **Dropped** | Java primitive-specialization functional interface; use Rust `Fn() -> i8`. |
| `functions/CharPredicate.java` | **Dropped** | Java primitive-specialization functional interface; use Rust `Fn(char) -> bool`. |
| `functions/CharUnaryOperator.java` | **Dropped** | Java primitive-specialization functional interface; use Rust `Fn(char) -> char`. |
| `functions/ConstantPredicates.java` | **Ported** → `mekanism_api::functions` (`src/functions.rs`) | Constant zero-cost predicate/supplier functions (`always_true`, `always_false`, `always_true_bi`, `always_false_bi`, `internal_only`, `not_external`, `manual_only`, `zero_i32`, `zero_i64`). |
| `functions/FloatSupplier.java` | **Dropped** | Java primitive-specialization functional interface; use Rust `Fn() -> f32`. |
| `functions/IntObjectToIntFunction.java` | **Dropped** | Java primitive-specialization functional interface; use Rust `Fn(i32, U) -> i32`. |
| `functions/ShortSupplier.java` | **Dropped** | Java primitive-specialization functional interface; use Rust `Fn() -> i16`. |
| `functions/ToFloatFunction.java` | **Dropped** | Java primitive-specialization functional interface; use Rust `Fn(T) -> f32`. |
| `functions/TriConsumer.java` | **Dropped** | Java 3-arg consumer interface; use Rust `FnMut(T, U, V)`. |
| `functions/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `lasers/ILaserDissipation.java` | **Ported** → `mekanism_api::lasers::{LaserDissipation, LASER_DISSIPATION}` (`src/lasers.rs`) | Item capability (`mod_api::ItemCapabilityKey`, `sunrise-mod-vocab/src/block/item_place.rs:393`) named `"mekanism:laser_dissipation"`. |
| `lasers/ILaserReceptor.java` | **Ported** → `mekanism_api::lasers::{LaserReceptor, LASER_RECEPTOR}` (`src/lasers.rs`) | Block capability named `"mekanism:laser_receptor"` taking `mod_api::TransactionContext` (`sunrise-mod-vocab/src/item/transaction.rs:23`). |
| `lasers/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `math/MathUtils.java` | **Ported** → `mekanism_api::math` (`src/math.rs`) | All 8 helpers (`clamp_to_int`, `clamp_to_long`, `get_by_index_mod`/`index_mod`, `divide_to_level`, `add_clamped_i64`, `multiply_clamped_i64`, `add_clamped_i32`, `multiply_clamped_i32`) matching Java overflow/clamping semantics. |
| `math/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `radial/ClassBasedRadialData.java` | **Mapped** → `mekanism_api::radial::AnyRadialData::try_network_representation` (`src/radial/mod.rs`) | Java needed runtime `Class<MODE>` because of type erasure; Rust uses `std::any::Any::downcast_ref` directly. |
| `radial/IRadialDataHelper.java` | **Ported** → `mekanism_api::radial::{BooleanRadialModes, EnumRadialData, TruncatedEnumRadialData, BooleanRadialData}` (`src/radial/mod.rs`) | Direct Rust constructors replacing Java's `ServiceLoader`-backed helper singleton. |
| `radial/RadialData.java` | **Ported** → `mekanism_api::radial::{RadialData, AnyRadialData, find_nested_by_identifier}` (`src/radial/mod.rs`) | Split into object-safe `AnyRadialData` (for `RadialData<?>`) and typed `RadialData` with associated `Mode`. |
| `radial/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `radial/mode/BasicRadialMode.java` | **Ported** → `mekanism_api::radial::mode::BasicRadialMode` (`src/radial/mode.rs`) | Struct with `new`, `uncolored`, `from_lang` over `mod_api::Text` and `mod_api::Identifier`. |
| `radial/mode/INestedRadialMode.java` | **Ported** → `mekanism_api::radial::mode::INestedRadialMode` (`src/radial/mode.rs`) | Extends `RadialMode` with `nested_data(&self) -> Option<&dyn AnyRadialData>` and `has_nested_data`. |
| `radial/mode/IRadialMode.java` | **Ported** → `mekanism_api::radial::mode::RadialMode` (`src/radial/mode.rs`) | Core slice trait returning `mod_api::Text`, `mod_api::Identifier`, and `Option<EnumColor>`. |
| `radial/mode/NestedRadialMode.java` | **Ported** → `mekanism_api::radial::mode::NestedRadialMode` (`src/radial/mode.rs`) | Holds `Arc<dyn AnyRadialData>`, `Text`, `Identifier`, `Option<EnumColor>`. |
| `radial/mode/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `text/APILang.java` | **Ported** → `mekanism_api::text::ApiLang` (`src/text.rs`) | All 24 API lang keys verified verbatim against `assets/mekanism/lang/en_us.json`. |
| `text/EnumColor.java` | **Ported** → `mekanism_api::text::{EnumColor, DyeColor, TextColor}` (`src/text.rs`) | All 18 colors in ordinal order with exact registry prefixes, English names, RGB hex values, `DyeColor`, vanilla `MapColor.id`, `IncrementalEnum`, `SupportsColorMap` (atomic atlas), `HasTranslationKey`, serde, and `mod_api::Wire`. |
| `text/EnumColorCollection.java` | **Ported** → `mekanism_api::text::EnumColorCollection` (`src/text.rs`) | 18-field generic struct with `VALUES`, `NAMES`, `create`, `prefix_with_color`, `pick`, `pick_dye`, `map`, `zip_apply`, `zip_map_ref`. |
| `text/IHasTextComponent.java` | **Ported** → `mekanism_api::text::HasTextComponent` (`src/text.rs`) | Returns `mod_api::Text` (`sunrise-mod-vocab/src/text/mod.rs:23`); NeoForge `TranslatableEnum` sub-interface folded in. |
| `text/IHasTranslationKey.java` | **Ported** → `mekanism_api::text::HasTranslationKey` (`src/text.rs`) | Returns `&str` key plus default `translated_name() -> Text`; NeoForge `TranslatableEnum` sub-interface folded in. |
| `text/ILangEntry.java` | **Ported** → `mekanism_api::text::LangEntry` (`src/text.rs`) | Extends `HasTranslationKey` with `translate`, `translate_args`, `translate_colored*`, `translate_text_color*`. |
| `text/ITooltipHelper.java` | **Ported** → `mekanism_api::text::TooltipHelper` (`src/text.rs`) | All 7 tooltip formatting methods as a trait for A2 chemical attributes; `ServiceLoader` `INSTANCE` dropped. |
| `text/TextComponentUtil.java` | **Ported & Mapped** → `mekanism_api::text::{TextArg, ChatFormatting, clean_string, get_string, color, translate, translate_args, build, smart_translate}` (`src/text.rs`) → `mod_api::{Text, TextStyle, TextClick, TextHover}` (`sunrise-mod-vocab/src/text/mod.rs:23,123,157,183`) | Exact `build` and `smart_translate` style-caching semantics and NBSP/narrow-NBSP cleanup; host-resolved objects (`Block`, `ItemStack`, etc.) pass pre-resolved `TextArg::Text` or `TextArg::TranslationKey`. |
| `text/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `tier/AlloyTier.java` | **Ported** → `mekanism_api::tier::AlloyTier` (`src/tier.rs`) | 3 variants (`Infused`/`Reinforced`/`Atomic`), base-tier mapping, `by_id`, serde, `mod_api::Wire`, `Tier`, `IAlloyTier`. |
| `tier/BaseTier.java` | **Ported** → `mekanism_api::tier::BaseTier` (`src/tier.rs`) | 5 variants (`Basic`..`Creative`), exact RGB hex values, vanilla `MapColor.id`, `SupportsColorMap` (atomic atlas), `get_tier`, `by_id`, serde, `mod_api::Wire`. |
| `tier/IAlloyTier.java` | **Ported** → `mekanism_api::tier::IAlloyTier` (`src/tier.rs`) | Trait exposing `base_tier_level() -> usize`. |
| `tier/ITier.java` | **Ported** → `mekanism_api::tier::Tier` (`src/tier.rs`) | Trait exposing `base_tier()`, `serialized_name()`, and default `base_tier_level()`. |
| `tier/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `transaction/ITransactionHelper.java` | **Ported & Mapped** → `mekanism_api::transaction::{rate_limit_tracker, internal_only_rate_limit, internal_bypass_rate_limit, manual_bypass_rate_limit, custom_rate_limit_tracker, infinite_rate_limit, or_infinite}` (`src/transaction.rs`) → `mod_api::{TransactionContext, SnapshotJournal}` (`sunrise-mod-vocab/src/item/transaction.rs:23,152`) | Direct constructors backed by Sunrise's `SnapshotJournal`; `ServiceLoader` singleton dropped. |
| `transaction/RateLimitTracker.java` | **Ported & Mapped** → `mekanism_api::transaction::{RateLimitTracker, TickRateLimitTracker, SharedRateLimitTracker, InfiniteRateLimit}` (`src/transaction.rs`) → `mod_api::{TransactionContext, SnapshotJournal}` (`sunrise-mod-vocab/src/item/transaction.rs:23,152`) | Lock-free atomic per-tick rate limiter enlisted in Sunrise's `SnapshotJournal` so aborted transactions restore the remaining tick allowance. |
| `transaction/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |
| `upgrade/IUpgradeHelper.java` | **Ported** → `mekanism_api::upgrade::UpgradeHelper` (`src/upgrade.rs`) | Subtrait of `DynamicItemHelper<Entry = Identifier>`; `ServiceLoader` `INSTANCE` dropped. |
| `upgrade/Upgrade.java` | **Ported** → `mekanism_api::upgrade::{Upgrade, UpgradeColor, UpgradeError}` (`src/upgrade.rs`) | Exact fields, `Either<EnumColor, TextColor>` color parsing/serialization, positive `max` validation, default translation/description keys, and JSON codec matching `Upgrade.DIRECT_CODEC`. See `docs/gaps/port-a1.md` regarding `DatapackFieldKind` text-component decoding. |
| `upgrade/UpgradeIds.java` | **Ported** → `mekanism_api::upgrade::ids` (`src/upgrade.rs`) | All 8 canonical `"mekanism:*"` upgrade identifiers. |
| `upgrade/package-info.java` | **Dropped** | Java `@NullMarked` annotation. |

### The upgrade support tags (`data/mekanism/tags/mekanism/upgrade/upgrade_support/`)

Java resolves a machine's `AttributeUpgradeSupport` tag through `HolderGetter<Upgrade>` and
`Holder#is(TagKey<Upgrade>)`; Sunrise has no registry-tag lookup over a mod's own datapack registry
(`docs/gaps/port-c4.md`). `mekanism_api::upgrade::tag_members(tag)` is therefore the compiled-in
answer: one row per tag Mekanism ships (the eleven `mekanism-blocks`' `upgrade_tags` and
`UPGRADE_TAGS_*` declare), each the tag file's `values` with its `#` reference resolved into the
referencing list. `None` is a tag the table does not carry (a pack's own), and the caller keeps its
current behaviour. Every member list cites the JSON it copies.

## Summary counts (71 Java files)

- **Ported** (including Ported & Mapped onto `mod_api` primitives): **48** Java files
- **Mapped directly** (replaced by Rust/Sunrise built-ins with no separate type): **1** Java file (`ClassBasedRadialData.java`)
- **Dropped**: **22** Java files (12 `package-info.java` `@NullMarked` stubs, 8 Java primitive functional interfaces in `functions/`, `IMekanismAccess.java`, `ModBasedService.java`)
