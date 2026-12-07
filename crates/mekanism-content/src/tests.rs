// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Unit tests for the filter framework, the four filter families and the tank contents.
//!
//! Expected values come from Mekanism's own code: the enum names and ordinals of
//! `FilterType`, the codec field names of `SerializationConstants`, `WildcardMatcher`'s
//! semantics and the tank's `volume * dynamicTankFluidPerTank` capacity rule.

use crate::filter::miner::{MinerItemStackFilter, MinerModIdFilter, MinerTagFilter};
use crate::filter::oredictionificator::OredictionificatorItemFilter;
use crate::filter::qio::QioFilter;
use crate::filter::qio::{QioItemStackFilter, QioModIdFilter, QioTagFilter};
use crate::filter::sorter::{
    SorterFilter, SorterItemStackFilter, SorterModIdFilter, SorterTagFilter,
};
use crate::filter::{
    Filter, FilterClass, FilterKind, FilterManager, FilterType, MinerFilterLookup,
    SortableFilterManager, TagContentLookup,
};
use crate::tank::{
    TankContents, TankKind, edit_mode_from_name, edit_mode_name, next_edit_mode,
    previous_edit_mode, redstone_level,
};
use mekanism_inventory::slot::ContainerEditMode;
use mekanism_inventory::transit::FinderLookup;
use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{
    BlockState, Compound, Identifier, ItemKey, ItemResource, ItemStack, JavaString, Tag,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Every item id this crate's tests use. `FakeHost`'s item table is process-wide and first-wins,
/// so one list is resolved by [`host`] for every test, with a declared stack size.
const ITEMS: &[&str] = &[
    "minecraft:stone",
    "minecraft:cobblestone",
    "minecraft:iron_ore",
    "minecraft:copper_ore",
    "mekanism:osmium_ore",
    "minecraft:diamond_pickaxe",
];

/// The one test host, with [`ITEMS`] resolved and 64 as their stack size.
fn host() -> FakeHost {
    let mut host = FakeHost::new();
    let ids = ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"))
        .collect::<Vec<_>>();
    let _ = host.registries.resolve_items(ids);
    for id in ITEMS {
        host.registries
            .item_component(id, "minecraft:max_stack_size", Tag::Int(64));
    }
    host
}

/// The resource of one of [`ITEMS`].
fn resource(host: &FakeHost, id: &str) -> ItemResource {
    let id = Identifier::parse(id).expect("a valid test item id");
    let key = host.item_key(&id).expect("a resolved test item");
    ItemResource::of(&ItemStack::of(key))
}

/// A save marker that counts how often Mekanism would have marked the container dirty.
fn counter() -> (Arc<AtomicUsize>, crate::filter::SaveMarker) {
    let count = Arc::new(AtomicUsize::new(0));
    let marker = count.clone();
    let save: crate::filter::SaveMarker = Box::new(move || {
        marker.fetch_add(1, Ordering::SeqCst);
    });
    (count, save)
}

/// Item facts for [`FinderLookup`]: each item's tags and namespace, as the mod's `TagCache` would
/// answer them.
struct ItemFacts {
    facts: HashMap<ItemKey, (String, Vec<String>)>,
}

impl ItemFacts {
    fn new(host: &FakeHost, rows: &[(&str, &str, &[&str])]) -> Self {
        let facts = rows
            .iter()
            .map(|(item, namespace, tags)| {
                (
                    resource(host, item).item(),
                    (
                        (*namespace).to_owned(),
                        tags.iter().map(|tag| (*tag).to_owned()).collect(),
                    ),
                )
            })
            .collect();
        Self { facts }
    }
}

impl FinderLookup for ItemFacts {
    fn tag_matches(&self, item: &ItemResource, pattern: &str) -> bool {
        self.facts.get(&item.item()).is_some_and(|(_, tags)| {
            tags.iter()
                .any(|tag| mekanism_helpers::WildcardMatcher::matches(pattern, tag))
        })
    }

    fn namespace_of(&self, item: &ItemResource) -> Option<String> {
        self.facts
            .get(&item.item())
            .map(|(namespace, _)| namespace.clone())
    }
}

/// A block lookup that answers from one fixed block, for the miner's blacklist questions.
struct MinerFacts {
    /// The tags the filtered tag pattern expands to, and whether any is blacklisted.
    blacklisted_tags: Vec<String>,
    /// The namespaces whose items include a blacklisted block.
    blacklisted_namespaces: Vec<String>,
    /// The items whose block is blacklisted.
    blacklisted_items: Vec<ItemKey>,
}

impl MinerFilterLookup for MinerFacts {
    fn block_item(&self, _state: BlockState) -> Option<ItemResource> {
        None
    }

    fn block_tags(&self, _state: BlockState) -> Vec<String> {
        Vec::new()
    }

    fn block_namespace(&self, _state: BlockState) -> Option<String> {
        None
    }

    fn tag_has_miner_blacklisted(&self, pattern: &str) -> bool {
        self.blacklisted_tags
            .iter()
            .any(|tag| mekanism_helpers::WildcardMatcher::matches(pattern, tag))
    }

    fn mod_id_has_miner_blacklisted(&self, pattern: &str) -> bool {
        self.blacklisted_namespaces
            .iter()
            .any(|namespace| mekanism_helpers::WildcardMatcher::matches(pattern, namespace))
    }

    fn item_block_is_miner_blacklisted(&self, item: &ItemResource) -> bool {
        self.blacklisted_items.contains(&item.item())
    }
}

/// Bound item tags for the oredictionificator.
#[derive(Default)]
struct Tags(HashMap<String, Vec<ItemKey>>);

impl TagContentLookup for Tags {
    fn item_tag_members(&self, tag: &Identifier) -> Option<Vec<ItemKey>> {
        self.0.get(&tag.to_string()).cloned()
    }
}

#[test]
fn filter_type_names_ordinals_and_classes_match_mekanism() {
    let expected = [
        (
            FilterType::MinerItemStack,
            "miner_itemstack_filter",
            0u8,
            FilterClass::Miner,
        ),
        (
            FilterType::MinerModId,
            "miner_modid_filter",
            1,
            FilterClass::Miner,
        ),
        (
            FilterType::MinerTag,
            "miner_tag_filter",
            2,
            FilterClass::Miner,
        ),
        (
            FilterType::SorterItemStack,
            "sorter_itemstack_filter",
            3,
            FilterClass::Sorter,
        ),
        (
            FilterType::SorterModId,
            "sorter_modid_filter",
            4,
            FilterClass::Sorter,
        ),
        (
            FilterType::SorterTag,
            "sorter_tag_filter",
            5,
            FilterClass::Sorter,
        ),
        (
            FilterType::OredictionificatorItem,
            "oredictionificator_item_filter",
            6,
            FilterClass::Oredictionificator,
        ),
        (
            FilterType::QioItemStack,
            "qio_itemstack_filter",
            7,
            FilterClass::Qio,
        ),
        (
            FilterType::QioModId,
            "qio_modid_filter",
            8,
            FilterClass::Qio,
        ),
        (FilterType::QioTag, "qio_tag_filter", 9, FilterClass::Qio),
    ];
    assert_eq!(FilterType::ALL.len(), expected.len());
    for (kind, name, ordinal, class) in expected {
        assert_eq!(kind.serialized_name(), name);
        assert_eq!(kind.ordinal(), ordinal);
        assert_eq!(kind.class(), class);
        assert_eq!(FilterType::from_serialized_name(name), Some(kind));
    }
    // `ByIdMap.OutOfBoundsStrategy.WRAP`, and nothing else parses.
    assert_eq!(FilterType::from_ordinal(10), FilterType::MinerItemStack);
    assert_eq!(FilterType::from_ordinal(-1), FilterType::QioTag);
    assert_eq!(FilterType::from_serialized_name("filters"), None);
}

#[test]
fn a_manager_keeps_mekanisms_order_and_its_enabled_cache() {
    let (saves, mark) = counter();
    let mut manager = FilterManager::new(FilterClass::Sorter, mark);
    let first = SorterTagFilter::with(SorterFilter::new(), "c:ores");
    // Insertion order is what the sorter tries, and a disabled filter is skipped.
    manager.add_filter(FilterKind::SorterTag(first.clone()));
    let mut second = SorterModIdFilter::new();
    second.sorter.base.set_enabled(false);
    manager.add_filter(FilterKind::SorterModId(second));
    manager.add_filter(FilterKind::SorterItemStack(SorterItemStackFilter::new()));

    assert_eq!(manager.count(), 3);
    assert_eq!(
        manager
            .enabled_filters()
            .map(Filter::filter_type)
            .collect::<Vec<_>>(),
        vec![FilterType::SorterTag, FilterType::SorterItemStack]
    );
    assert!(manager.has_enabled_filters());
    assert_eq!(saves.load(Ordering::SeqCst), 3);

    // A duplicate is rejected and is not tested twice.
    assert!(!manager.add_filter(FilterKind::SorterTag(first.clone())));
    assert_eq!(manager.count(), 3);
    assert_eq!(manager.enabled_filters().count(), 2);

    // Toggling the disabled one puts it back in its list position.
    manager.toggle_state(1);
    assert_eq!(
        manager
            .enabled_filters()
            .map(Filter::filter_type)
            .collect::<Vec<_>>(),
        vec![
            FilterType::SorterTag,
            FilterType::SorterModId,
            FilterType::SorterItemStack
        ]
    );

    // Removing takes it out of the enabled list too.
    assert!(manager.remove_filter(&FilterKind::SorterItemStack(SorterItemStackFilter::new())));
    assert_eq!(manager.count(), 2);

    // Editing in place keeps the position.
    let replacement = SorterTagFilter::with(SorterFilter::new(), "c:ingots");
    manager.try_edit_filter(
        &FilterKind::SorterTag(first),
        Some(FilterKind::SorterTag(replacement.clone())),
    );
    assert_eq!(manager.filters()[0], FilterKind::SorterTag(replacement));
    // A filter of another class is ignored by both entry points.
    manager.try_add_filter(FilterKind::MinerTag(MinerTagFilter::new()), true);
    assert_eq!(manager.count(), 2);
}

#[test]
fn a_manager_only_holds_its_own_filter_class() {
    let (_saves, mark) = counter();
    let mut manager = FilterManager::new(FilterClass::Oredictionificator, mark);
    manager.try_set_filters(vec![
        FilterKind::SorterTag(SorterTagFilter::new()),
        FilterKind::QioTag(QioTagFilter::new()),
        FilterKind::OredictionificatorItem(OredictionificatorItemFilter::new()),
    ]);
    assert_eq!(manager.count(), 1);
    assert_eq!(
        manager.filters()[0].filter_type(),
        FilterType::OredictionificatorItem
    );
}

#[test]
fn a_sortable_manager_moves_filters_between_positions() {
    let (saves, mark) = counter();
    let mut manager = SortableFilterManager::new(FilterClass::Sorter, mark);
    for tag in ["a:one", "b:two", "c:three"] {
        manager.add_filter(FilterKind::SorterTag(SorterTagFilter::with(
            SorterFilter::new(),
            tag,
        )));
    }
    let tags = |manager: &SortableFilterManager| {
        manager
            .filters()
            .iter()
            .filter_map(FilterKind::as_sorter_tag)
            .map(|filter| filter.tag_name().to_owned())
            .collect::<Vec<_>>()
    };
    manager.move_up(2);
    assert_eq!(tags(&manager), ["a:one", "c:three", "b:two"]);
    manager.move_down(0);
    assert_eq!(tags(&manager), ["c:three", "a:one", "b:two"]);
    manager.move_to_top(2);
    assert_eq!(tags(&manager), ["b:two", "c:three", "a:one"]);
    manager.move_to_bottom(0);
    assert_eq!(tags(&manager), ["c:three", "a:one", "b:two"]);
    // Illegal moves change nothing and save nothing.
    let saves_before = saves.load(Ordering::SeqCst);
    manager.move_to(1, 1);
    manager.move_up(0);
    manager.move_down(2);
    manager.move_to(5, 0);
    assert_eq!(tags(&manager), ["c:three", "a:one", "b:two"]);
    assert_eq!(saves.load(Ordering::SeqCst), saves_before);
    // The enabled list follows the new order.
    assert_eq!(
        manager
            .enabled_filters()
            .filter_map(FilterKind::as_sorter_tag)
            .map(|filter| filter.tag_name().to_owned())
            .collect::<Vec<_>>(),
        ["c:three", "a:one", "b:two"]
    );
}

#[test]
fn filters_round_trip_through_mekanisms_save_format() {
    let host = host();
    let stone = resource(&host, "minecraft:stone");
    let ore = resource(&host, "minecraft:iron_ore");

    let mut sorter = SorterFilter::with(
        true,
        true,
        true,
        4,
        16,
        Some(mekanism_api::text::EnumColor::Red),
    );
    sorter.set_min_max(4, 16).expect("4..=16 fits one stack");
    let mut miner = MinerItemStackFilter::with(true, Some(stone.clone()), true, Some(ore.clone()));
    miner.miner.set_replace_target(Some(stone.clone()));
    let disabled = QioTagFilter::with(false, "c:ores");
    // The sorter filter whose `enabled` byte the saved list carries.
    let mut disabled_sorter = SorterFilter::with(true, false, false, 0, 0, None);
    disabled_sorter.base.set_enabled(false);

    let filters = vec![
        FilterKind::MinerItemStack(miner),
        FilterKind::MinerModId(MinerModIdFilter::with(true, None, false, "mekanism")),
        FilterKind::MinerTag(MinerTagFilter::with(true, None, false, "c:ores/*")),
        FilterKind::SorterItemStack(SorterItemStackFilter::with(
            sorter.clone(),
            Some(stone.clone()),
            true,
        )),
        FilterKind::SorterModId(SorterModIdFilter::with(sorter.clone(), "mek*")),
        FilterKind::SorterTag(SorterTagFilter::with(disabled_sorter, "c:ingots")),
        FilterKind::OredictionificatorItem(OredictionificatorItemFilter::with(
            true,
            Some(Identifier::parse("c:ores").expect("valid tag")),
            Some(ore.item()),
        )),
        FilterKind::QioItemStack(QioItemStackFilter::with(true, Some(stone.clone()), false)),
        FilterKind::QioModId(QioModIdFilter::with(true, "minecraft")),
        FilterKind::QioTag(disabled),
    ];

    let (_saves, mark) = counter();
    let mut manager = FilterManager::new(FilterClass::Sorter, mark);
    manager.try_set_filters(filters.clone());
    // Only sorter filters are kept by a sorter manager; use a per-kind manager for the format.
    assert_eq!(manager.count(), 3);

    let mut saved = Compound::new();
    manager.serialize(&host, &mut saved).unwrap();
    let Some(Tag::List(list)) = saved.get(&JavaString::from("filters")) else {
        panic!("the filters list is written");
    };
    assert_eq!(list.len(), 3);
    let Tag::Compound(first) = &list[0] else {
        panic!("a filter is a compound");
    };
    assert_eq!(
        first.get(&JavaString::from("type")),
        Some(&Tag::String(JavaString::from("sorter_itemstack_filter")))
    );
    // `Codec.optionalFieldOf(ENABLED, true)` omits a value equal to its default
    // (`Codec#optionalFieldOf`'s `lambda$optionalFieldOf$12`), so only a disabled filter writes it.
    assert_eq!(first.get(&JavaString::from("enabled")), None);
    let Tag::Compound(third) = &list[2] else {
        panic!("a filter is a compound");
    };
    assert_eq!(
        third.get(&JavaString::from("type")),
        Some(&Tag::String(JavaString::from("sorter_tag_filter")))
    );
    assert_eq!(third.get(&JavaString::from("enabled")), Some(&Tag::Byte(0)));
    // Its own fields are the defaults, so nothing but `type`, `enabled` and the tag is written.
    assert_eq!(third.get(&JavaString::from("size")), None);
    assert_eq!(third.get(&JavaString::from("min")), None);
    assert_eq!(third.get(&JavaString::from("color")), None);
    // The tag is `fieldOf`, which always writes.
    assert_eq!(
        third.get(&JavaString::from("tag")),
        Some(&Tag::String(JavaString::from("c:ingots")))
    );
    assert_eq!(first.get(&JavaString::from("fuzzy")), Some(&Tag::Byte(1)));
    assert_eq!(
        first.get(&JavaString::from("target_stack")),
        Some(&Tag::Compound(
            stone
                .as_stack()
                .to_nbt(&host)
                .expect("the stone item has an id")
        ))
    );
    // The bounds and colour follow their `optionalFieldOf` defaults.
    assert_eq!(first.get(&JavaString::from("min")), Some(&Tag::Int(4)));
    assert_eq!(first.get(&JavaString::from("max")), Some(&Tag::Int(16)));
    assert_eq!(
        first.get(&JavaString::from("color")),
        Some(&Tag::String(JavaString::from("red")))
    );
    assert_eq!(
        first.get(&JavaString::from("allow_default")),
        Some(&Tag::Byte(1))
    );
    // `size` is `sizeMode`, not the filter's size.
    assert_eq!(first.get(&JavaString::from("size")), Some(&Tag::Byte(1)));

    let mut reloaded = FilterManager::new(FilterClass::Sorter, Box::new(|| {}));
    reloaded.deserialize(&host, &saved);
    assert_eq!(reloaded.filters(), manager.filters());
}

#[test]
fn a_malformed_optional_replacement_rejects_the_filter() {
    // MinerFilter.java:28 is optionalFieldOf, not lenientOptionalFieldOf.
    let host = host();
    let valid = FilterKind::MinerTag(MinerTagFilter::with(true, None, true, "c:ores/*"));
    let mut tag = valid.save(&host).unwrap();
    assert!(FilterKind::load(&host, &tag).is_ok());
    tag.insert(
        mekanism_api::serialization_constants::REPLACE_TARGET.into(),
        Tag::String("Invalid ID".into()),
    );
    assert!(FilterKind::load(&host, &tag).is_err());
}

#[test]
fn level_saved_filters_skip_a_corrupt_row_and_keep_the_order_and_components() {
    // QIOItemStackFilter.java:18–22 uses an ItemResource at target_stack. FilterManager.java:
    // 164–181 iterates the list in order on both save and load.
    let host = host();
    let level: &dyn mod_api::LevelHost = &host;
    let row = |id: &str| {
        Tag::compound([
            ("type", Tag::String("qio_itemstack_filter".into())),
            (
                "target_stack",
                Tag::compound([
                    ("id", Tag::String(id.into())),
                    ("count", Tag::Int(1)),
                    (
                        "components",
                        Tag::compound([(
                            "minecraft:custom_data",
                            Tag::compound([("grade", Tag::Int(3))]),
                        )]),
                    ),
                ]),
            ),
        ])
    };
    let first = row("minecraft:stone");
    let last = Tag::compound([
        ("type", Tag::String("qio_tag_filter".into())),
        ("tag", Tag::String("c:ores".into())),
    ]);
    let key = JavaString::from("filters");
    let source = [(
        key.clone(),
        Tag::List(vec![first.clone(), row("test:unknown"), last.clone()]),
    )]
    .into();
    let mut manager = FilterManager::new(FilterClass::Qio, Box::new(|| {}));
    manager.deserialize(level, &source);
    assert_eq!(manager.count(), 2);
    let mut saved = Compound::new();
    manager.serialize(level, &mut saved).unwrap();
    assert_eq!(saved.get(&key), Some(&Tag::List(vec![first, last])));
    let mut reloaded = FilterManager::new(FilterClass::Qio, Box::new(|| {}));
    reloaded.deserialize(level, &saved);
    assert_eq!(reloaded.filters(), manager.filters());
}

#[test]
fn every_filter_kind_round_trips_through_its_own_manager() {
    let host = host();
    let stone = resource(&host, "minecraft:stone");
    let ore = resource(&host, "minecraft:iron_ore");
    let classes = [
        (
            FilterClass::Miner,
            vec![
                FilterKind::MinerItemStack(MinerItemStackFilter::with(
                    true,
                    Some(stone.clone()),
                    true,
                    Some(ore.clone()),
                )),
                FilterKind::MinerModId(MinerModIdFilter::with(false, None, false, "mek*")),
                FilterKind::MinerTag(MinerTagFilter::with(true, None, true, "c:ores/*")),
            ],
        ),
        (
            FilterClass::Oredictionificator,
            vec![FilterKind::OredictionificatorItem(
                OredictionificatorItemFilter::with(
                    true,
                    Some(Identifier::parse("c:ores").expect("valid tag")),
                    Some(ore.item()),
                ),
            )],
        ),
        (
            FilterClass::Qio,
            vec![
                FilterKind::QioItemStack(QioItemStackFilter::with(true, Some(stone.clone()), true)),
                FilterKind::QioModId(QioModIdFilter::with(false, "minecraft")),
                FilterKind::QioTag(QioTagFilter::with(true, "c:ores")),
            ],
        ),
    ];
    for (class, filters) in classes {
        let (_saves, mark) = counter();
        let mut manager = FilterManager::new(class, mark);
        manager.try_set_filters(filters.clone());
        assert_eq!(manager.filters(), filters.as_slice(), "{class:?}");
        let mut saved = Compound::new();
        manager.serialize(&host, &mut saved).unwrap();
        let mut reloaded = FilterManager::new(class, Box::new(|| {}));
        reloaded.deserialize(&host, &saved);
        assert_eq!(reloaded.filters(), filters.as_slice(), "{class:?}");
    }
}

#[test]
fn an_empty_manager_writes_no_filters_key() {
    let host = host();
    let (_saves, mark) = counter();
    let manager = FilterManager::new(FilterClass::Qio, mark);
    let mut saved = Compound::new();
    manager.serialize(&host, &mut saved).unwrap();
    assert!(saved.get(&JavaString::from("filters")).is_none());
    // And a manager loads an absent list as no filters.
    let mut reloaded = FilterManager::new(FilterClass::Qio, Box::new(|| {}));
    reloaded.deserialize(&host, &saved);
    assert_eq!(reloaded.count(), 0);
}

#[test]
fn item_stack_filters_match_exactly_or_by_item_in_fuzzy_mode() {
    let host = host();
    let stone = resource(&host, "minecraft:stone");
    let cobble = resource(&host, "minecraft:cobblestone");
    let filter = SorterItemStackFilter::with(SorterFilter::new(), Some(stone.clone()), false);
    assert!(filter.test(&stone));
    assert!(!filter.test(&cobble));
    // Fuzzy mode ignores components, so another stone form still matches.
    let mut fuzzy = filter.clone();
    fuzzy.set_fuzzy_mode(true);
    let renamed = stone
        .with_component(
            &host,
            &mod_api::ComponentId::new("minecraft:custom_name").expect("a valid component id"),
            Tag::String(JavaString::from("rock")),
        )
        .expect("the component is written");
    assert!(!filter.test(&renamed), "exact mode compares the components");
    assert!(fuzzy.test(&renamed), "fuzzy mode compares the item");
    // An empty item form matches nothing.
    assert!(!SorterItemStackFilter::new().test(&stone));
    assert!(!SorterItemStackFilter::new().has_filter());
    assert!(filter.has_filter());
}

#[test]
fn tag_and_mod_id_filters_use_wildcard_patterns() {
    let host = host();
    let ore = resource(&host, "minecraft:iron_ore");
    let stone = resource(&host, "minecraft:stone");
    let facts = ItemFacts::new(
        &host,
        &[
            (
                "minecraft:iron_ore",
                "minecraft",
                &["c:ores", "c:ores/iron"],
            ),
            (
                "mekanism:osmium_ore",
                "mekanism",
                &["c:ores", "c:ores/osmium"],
            ),
            ("minecraft:stone", "minecraft", &["c:stones"]),
        ],
    );
    // `*`, `?` and `#` follow `WildcardMatcher`; tag names are the canonical `ns:path`.
    for (pattern, matches) in [
        ("c:ores", true),
        ("c:ores/*", true),
        ("c:*", true),
        ("*", true),
        ("C:ORES/IRON", true),
        ("c:ingots", false),
        ("c:ores/#*", false),
    ] {
        let filter = SorterTagFilter::with(SorterFilter::new(), pattern);
        assert_eq!(filter.test(&ore, &facts), matches, "tag pattern {pattern}");
    }
    let filter = QioTagFilter::with(true, "c:ores/*");
    assert!(filter.test(&ore, &facts));
    assert!(!filter.test(&stone, &facts));

    // Mod ids match the item's namespace, not its path; `WildcardMatcher.matches` lowercases both
    // sides (common/lib/WildcardMatcher.java:19-20), so a pattern's case does not matter.
    let osmium = resource(&host, "mekanism:osmium_ore");
    for (item, pattern, matches) in [
        (&ore, "min*", true),
        (&ore, "minecraft", true),
        (&ore, "MINECRAFT", true),
        (&osmium, "Mek*", true),
        (&ore, "mek", false),
        (&ore, "mekanism", false),
        (&osmium, "MEKANISM", true),
        (&osmium, "mekan?sm", true),
        // `#` is a digit, so it cannot stand for a letter.
        (&osmium, "mekan#sm", false),
        (&osmium, "mekanis?", true),
    ] {
        let filter = SorterModIdFilter::with(SorterFilter::new(), pattern);
        assert_eq!(filter.test(item, &facts), matches, "mod pattern {pattern}");
    }
    assert!(QioModIdFilter::with(true, "meka*").test(&osmium, &facts));
    assert!(!QioModIdFilter::with(true, "meka?").test(&osmium, &facts));
}

#[test]
fn miner_filters_match_tags_namespaces_and_blacklists_by_wildcard() {
    let host = host();
    let ore = resource(&host, "mekanism:osmium_ore");
    let stone = resource(&host, "minecraft:stone");
    let facts = MinerFacts {
        blacklisted_tags: vec!["c:ores/uranium".to_owned()],
        blacklisted_namespaces: vec!["othermod".to_owned()],
        blacklisted_items: vec![stone.item()],
    };

    let tag = MinerTagFilter::with(true, None, false, "c:ores/*");
    assert!(tag.matches_tag("c:ores/osmium"));
    assert!(!tag.matches_tag("c:ingots/osmium"));
    assert!(tag.has_blacklisted_element(&facts));
    assert!(!MinerTagFilter::with(true, None, false, "c:ingots/*").has_blacklisted_element(&facts));

    let mod_id = MinerModIdFilter::with(true, None, false, "MEK*");
    assert!(mod_id.matches_namespace("mekanism"));
    assert!(!mod_id.matches_namespace("minecraft"));
    assert!(MinerModIdFilter::with(true, None, false, "other*").has_blacklisted_element(&facts));

    let item = MinerItemStackFilter::with(true, None, false, Some(stone.clone()));
    assert!(item.has_blacklisted_element(&facts));
    let benign = MinerItemStackFilter::with(true, None, false, Some(ore.clone()));
    assert!(!benign.has_blacklisted_element(&facts));
    assert!(!MinerItemStackFilter::new().has_blacklisted_element(&facts));
    // `hasFilter` follows the pattern, not the replacement target.
    assert!(item.has_filter());
    assert!(!MinerItemStackFilter::new().has_filter());
    assert!(!MinerTagFilter::new().has_filter());
    assert!(!MinerModIdFilter::new().has_filter());
}

#[test]
fn sorter_requests_use_size_mode_bounds_only_for_whole_inventories() {
    let mut sorter = SorterFilter::with(true, false, false, 0, 0, None);
    // Default: one item when single, else a whole stack.
    assert_eq!(sorter.request_bounds(false), (1, 99));
    assert_eq!(sorter.request_bounds(true), (1, 1));
    sorter.set_size_mode(true);
    assert_eq!(sorter.request_bounds(false), (0, 0), "the stored bounds");
    assert_eq!(sorter.request_bounds(true), (1, 1));
    sorter.set_min_max(3, 12).expect("3..=12 fits one stack");
    assert_eq!(sorter.request_bounds(false), (3, 12));
    // `setMinMax` refuses anything outside `0 <= min <= max <= 99`.
    assert!(sorter.set_min_max(-1, 5).is_err());
    assert!(sorter.set_min_max(5, 4).is_err());
    assert!(sorter.set_min_max(0, 100).is_err());
    assert_eq!((sorter.min(), sorter.max()), (3, 12));
    sorter.set_color(Some(mekanism_api::text::EnumColor::BrightGreen));
    assert_eq!(
        sorter.color(),
        Some(mekanism_api::text::EnumColor::BrightGreen)
    );
}

#[test]
fn oredictionificator_picks_the_first_member_and_cycles() {
    let host = host();
    let iron = resource(&host, "minecraft:iron_ore");
    let copper = resource(&host, "minecraft:copper_ore");
    let osmium = resource(&host, "mekanism:osmium_ore");
    let mut tags = Tags::default();
    tags.0.insert(
        "c:ores".to_owned(),
        vec![iron.item(), copper.item(), osmium.item()],
    );
    tags.0.insert("c:empty".to_owned(), Vec::new());

    let mut filter = OredictionificatorItemFilter::new();
    filter.set_filter(&tags, Some(Identifier::parse("c:ores").expect("valid tag")));
    // No selection yet: the tag's first member.
    assert_eq!(filter.get_result(), Some(iron.clone()));
    assert_eq!(filter.get_result_element(), Some(iron.item()));
    filter.next();
    assert_eq!(filter.get_result_element(), Some(copper.item()));
    filter.next();
    assert_eq!(filter.get_result_element(), Some(osmium.item()));
    // `next` wraps forward; `previous` wraps back from the start.
    filter.next();
    assert_eq!(filter.get_result_element(), Some(iron.item()));
    filter.previous();
    assert_eq!(filter.get_result_element(), Some(osmium.item()));

    // A selection outside the tag falls back to its first member.
    filter.set_selected_output(Some(iron.item()));
    filter.flush_cached_tag(&tags);
    assert!(filter.filter_matches(&Identifier::parse("c:ores").unwrap()));
    assert!(filter.has_filter());
    // A bound but empty tag offers nothing; an unknown tag too.
    let mut empty = OredictionificatorItemFilter::with(
        true,
        Some(Identifier::parse("c:empty").expect("valid tag")),
        None,
    );
    empty.flush_cached_tag(&tags);
    assert_eq!(empty.get_result(), None);
    let mut missing = OredictionificatorItemFilter::with(
        true,
        Some(Identifier::parse("c:missing").expect("valid tag")),
        None,
    );
    missing.flush_cached_tag(&tags);
    assert_eq!(missing.get_result(), None);
    assert!(!missing.check_validity(&tags, &HashMap::new()));
}

#[test]
fn oredictionificator_validity_reads_the_configured_prefixes() {
    let host = host();
    let mut tags = Tags::default();
    tags.0.insert(
        "c:ores/x".to_owned(),
        vec![resource(&host, "minecraft:iron_ore").item()],
    );
    let mut prefixes = HashMap::new();
    prefixes.insert("c".to_owned(), vec!["ores/".to_owned()]);

    let mut valid = OredictionificatorItemFilter::with(
        true,
        Some(Identifier::parse("c:ores/x").expect("valid tag")),
        None,
    );
    assert!(valid.check_validity(&tags, &prefixes));
    assert!(valid.has_filter());

    let mut wrong_prefix = OredictionificatorItemFilter::with(
        true,
        Some(Identifier::parse("c:ingots/x").expect("valid tag")),
        None,
    );
    assert!(!wrong_prefix.check_validity(&tags, &prefixes));
    assert!(!wrong_prefix.has_filter());

    let mut other_namespace = OredictionificatorItemFilter::with(
        true,
        Some(Identifier::parse("mekanism:ores/x").expect("valid tag")),
        None,
    );
    assert!(!other_namespace.check_validity(&tags, &prefixes));
}

#[test]
fn a_tanks_capacity_is_its_volume_times_the_configured_rate() {
    // `MekanismConfig.general.dynamicTankFluidPerTank` defaults to 14 buckets per block.
    let mut tank = TankContents::new(14_000);
    assert_eq!(tank.capacity(), 0, "an unformed tank holds nothing");
    assert_eq!(tank.volume(), 0);
    assert!(tank.set_volume(3));
    assert_eq!(tank.volume(), 3);
    assert_eq!(tank.capacity(), 42_000);
    // Java only recomputes the capacity when the volume actually changes.
    tank.set_volume(3);
    assert_eq!(tank.capacity(), 42_000);
    assert!(!tank.set_volume(3));
    assert!(tank.set_volume(4));
    assert_eq!(tank.capacity(), 56_000);
    assert_eq!(tank.filled_percentage(28_000), 0.5);
}

#[test]
fn the_tank_edit_mode_cycles_and_saves_by_name() {
    let mut tank = TankContents::new(14_000);
    assert_eq!(tank.edit_mode(), crate::tank::DEFAULT_EDIT_MODE);
    assert_eq!(tank.edit_mode(), ContainerEditMode::Both);
    assert!(!tank.set_edit_mode(ContainerEditMode::Both));
    assert!(tank.set_edit_mode(next_edit_mode(ContainerEditMode::Both)));
    assert_eq!(tank.edit_mode(), ContainerEditMode::Fill);
    // `ContainerEditMode#getNext` runs BOTH → FILL → EMPTY → BOTH.
    assert_eq!(
        next_edit_mode(ContainerEditMode::Fill),
        ContainerEditMode::Empty
    );
    assert_eq!(
        next_edit_mode(ContainerEditMode::Empty),
        ContainerEditMode::Both
    );
    assert_eq!(
        previous_edit_mode(ContainerEditMode::Both),
        ContainerEditMode::Empty
    );
    assert_eq!(
        previous_edit_mode(ContainerEditMode::Fill),
        ContainerEditMode::Both
    );
    assert_eq!(edit_mode_name(ContainerEditMode::Fill), "fill");
    assert_eq!(edit_mode_from_name("empty"), Some(ContainerEditMode::Empty));

    // `ContainerEditMode`'s `getSerializedName` is `name().toLowerCase(Locale.ROOT)`, and the
    // tank is in FILL after the one `getNext` above.
    let mut saved = Compound::new();
    tank.save(&mut saved);
    assert_eq!(
        saved.get(&JavaString::from("edit_mode")),
        Some(&Tag::String(JavaString::from("fill")))
    );
    let mut reloaded = TankContents::new(14_000);
    assert!(reloaded.set_volume(2));
    reloaded.load(&saved);
    assert_eq!(reloaded.edit_mode(), ContainerEditMode::Fill);
    // An absent key keeps the default; an unknown name is ignored rather than guessed
    // (`input.read(EDIT_MODE, CODEC).orElse(DEFAULT_EDIT_MODE)`).
    let missing = Compound::new();
    reloaded.load(&missing);
    assert_eq!(reloaded.edit_mode(), ContainerEditMode::Fill);
    let mut unknown = Compound::new();
    unknown.insert(
        JavaString::from("edit_mode"),
        Tag::String(JavaString::from("sideways")),
    );
    reloaded.load(&unknown);
    assert_eq!(reloaded.edit_mode(), ContainerEditMode::Fill);
    assert_eq!(reloaded.volume(), 2, "loading does not touch the volume");
    assert_eq!(missing.len(), 0);
}

#[test]
fn the_tank_scale_smooths_towards_the_fill_ratio() {
    // `MekanismUtils.getScale(prevScale, target, empty, full)`
    // (common/util/MekanismUtils.java:271-289): a difference over 0.01 moves a tenth of the way,
    // a full tank snaps to the target, contents snap from a zero scale, and an empty tank under
    // 0.01 rounds to zero.
    let mut tank = TankContents::new(14_000);
    assert!(tank.set_volume(1));
    assert_eq!(tank.capacity(), 14_000);
    // Empty: `getScale(prevScale, 0, capacity, true)` keeps zero.
    assert_eq!(tank.scale(TankKind::Empty, 0, tank.capacity(), true), 0.0);
    // The first non-empty tick moves a tenth of the way to the full ratio, 0.1.
    assert!(tank.update_scale(TankKind::Fluid, 14_000, 14_000, false));
    assert_close(tank.prev_scale(), 0.1);
    // Half full: (9 * 0.1 + 0.5) / 10.
    assert!(tank.update_scale(TankKind::Fluid, 7_000, 14_000, false));
    assert_close(tank.prev_scale(), 0.14);
    // The chemical tank smooths the same way: (9 * 0.14 + 0.5) / 10.
    assert!(tank.update_scale(TankKind::Chemical, 7_000, 14_000, false));
    assert_close(tank.prev_scale(), 0.176);

    // A difference of 0.005 with contents snaps straight to the target from a zero scale.
    let mut fresh = TankContents::new(14_000);
    fresh.set_volume(1);
    assert!(fresh.update_scale(TankKind::Fluid, 70, 14_000, false));
    assert_close(fresh.prev_scale(), 0.005);

    // Empty ticks walk the scale down by a tenth each tick until it rounds to nothing.
    let mut draining = TankContents::new(14_000);
    draining.set_volume(1);
    draining.update_scale(TankKind::Fluid, 14_000, 14_000, false);
    assert_close(draining.prev_scale(), 0.1);
    draining.update_scale(TankKind::Empty, 0, 14_000, true);
    assert_close(draining.prev_scale(), 0.09);
    let mut ticks = 0;
    while draining.prev_scale() > 0.0 {
        assert!(
            draining.update_scale(TankKind::Empty, 0, 14_000, true),
            "each tick still moves the scale"
        );
        ticks += 1;
        assert!(ticks < 100, "the scale reaches zero");
    }
    assert_eq!(draining.prev_scale(), 0.0);
    // Zero is the floor: another empty tick changes nothing and asks for no packet.
    assert!(!draining.update_scale(TankKind::Empty, 0, 14_000, true));
    assert_eq!(draining.prev_scale(), 0.0);
}

/// `assert_eq!` for a smoothed gauge value, which is `f32` arithmetic rather than a constant.
fn assert_close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 1e-6,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn a_formed_tanks_scale_is_against_its_rebuilt_capacity() {
    let mut tank = TankContents::new(14_000);
    tank.set_volume(2);
    assert_eq!(tank.capacity(), 28_000);
    // The scale is against the rebuilt capacity: half of it. `getScale` still smooths, so the
    // first tick only moves a tenth of the way to 0.5.
    assert_close(
        tank.scale(TankKind::Fluid, 14_000, tank.capacity(), false),
        0.05,
    );
    // Each further tick keeps a tenth of the way: prev' = 0.9 * prev + 0.05. Once the remaining
    // gap is at most 0.01 `getScale` stops moving (a full tank would snap instead), and that tick
    // reports no change — the packet-send condition `scaleChanged`.
    let mut ticks = 0;
    while tank.update_scale(TankKind::Fluid, 14_000, tank.capacity(), false) {
        ticks += 1;
        assert!(ticks < 100, "the scale settles");
    }
    assert!(ticks > 0, "the scale moved towards the ratio");
    assert!((tank.prev_scale() - 0.5).abs() <= 0.01);
    assert!(tank.prev_scale() < 0.5, "the smoothing stops short");
}

#[test]
fn the_tank_scale_travels_in_the_update_tag() {
    let mut tank = TankContents::new(14_000);
    tank.set_volume(1);
    tank.update_scale(TankKind::Fluid, 7_000, 14_000, false);
    let mut update = Compound::new();
    tank.write_update_tag(&mut update);
    assert_eq!(
        update.get(&JavaString::from("scale")),
        Some(&Tag::Float(tank.prev_scale().to_bits()))
    );
    let mut read = TankContents::new(14_000);
    read.read_update_tag(&update);
    assert_eq!(read.prev_scale(), tank.prev_scale());
    // The default when nothing was written is zero.
    read.read_update_tag(&Compound::new());
    assert_eq!(read.prev_scale(), 0.0);
}

#[test]
fn an_empty_tank_gives_no_comparator_signal() {
    // `TankMultiblockData#getMultiblockRedstoneLevel` reads `ContainerType.FLUID`/`CHEMICAL`, and
    // `Redstone.SIGNAL_NONE` for an empty merged tank.
    let host = host();
    let fluid = mekanism_containers::BasicFluidTank::create(14_000, None)
        .expect("a 14 bucket tank is valid");
    let chemical = mekanism_containers::VariableCapacityChemicalTank::create(|| 14_000, None);
    assert_eq!(redstone_level(&host, TankKind::Empty, &fluid, &chemical), 0);
    assert_eq!(redstone_level(&host, TankKind::Fluid, &fluid, &chemical), 0);
    assert_eq!(
        redstone_level(&host, TankKind::Chemical, &fluid, &chemical),
        0
    );
}
