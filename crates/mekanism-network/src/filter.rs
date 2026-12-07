// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A filter as the wire carries it (`BaseFilter.GENERIC_STREAM_CODEC`).
//!
//! `BaseFilter.GENERIC_STREAM_CODEC` is
//! `FilterType.STREAM_CODEC.<RegistryFriendlyByteBuf>cast().dispatch(IFilter::getFilterType,
//! FilterType::getStreamCodec)`: a `VAR_INT` type id, then that type's own `StreamCodec`
//! (`FilterType.java:25-34`). Each type's codec is a `StreamCodec.composite` of the shared head
//! and its own fields, written **inline** — `MinerItemStackFilter.STREAM_CODEC`
//! (`miner/MinerItemStackFilter.java:24-31`) is the base codec, then the item; the sorter's is
//! the base, then its five fields, then its own (`transporter/SorterItemStackFilter.java:26-35`).
//!
//! [`FilterValue`] is that dispatch as one Wire enum: a case index (the `FilterType` ordinal)
//! followed by the case's fields in the same order. An item travels as its registry id and is
//! **not** optional, exactly as those codecs write it: `ByteBufCodecs.registry(Registries.ITEM)`
//! has `Items.AIR` as its empty value and `ItemResource.STREAM_CODEC` its empty resource, so
//! `minecraft:air` is what "no item" looks like on the wire. The only optional field is the
//! oredictionificator's `filterLocation`, which Java wraps in `ByteBufCodecs.optional`.
//!
//! An id and a key convert both ways through the host: `ItemsHost::item_key(&Identifier)` resolves
//! one, and `ItemKey::id(host)` names one, so a handler (which has a host) turns a [`FilterValue`]
//! into E21's typed filters ([`crate::to_server::filter::filter_of`]) and back ([`filter_values`]).
//!
//! E21 owns the typed filters (`mekanism-content`'s `filter::FilterKind`), which hold
//! `ItemResource`s; those are process-local (`docs/modding/src/concepts/wire-types.md`), so the
//! payload carries identifiers and the handler converts at the manager.

use mekanism_api::text::EnumColor;
use mekanism_content::filter::{FilterKind, FilterManager};
use mod_api::{Identifier, ItemIdLookup, ItemKey};

/// One filter, as `PacketNewFilter` and `PacketEditFilter` carry it.
///
/// The variant order is `FilterType`'s (`filter/FilterType.java:22-34`), so the case index is the
/// type id, and each variant's fields are its type's `StreamCodec` after the shared `enabled` flag.
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub enum FilterValue {
    /// A digital-miner item-stack filter (`MinerItemStackFilter`).
    MinerItemStack {
        /// Whether the filter takes part in matching (`BaseFilter.enabled`).
        enabled: bool,
        /// The block left behind (`replaceTarget`), `minecraft:air` for none.
        replace_target: Identifier,
        /// Whether a mined block is replaced at all (`requiresReplacement`).
        requires_replacement: bool,
        /// The item whose blocks are mined (`itemType`), `minecraft:air` for none.
        item: Identifier,
    },
    /// A digital-miner mod-id filter (`MinerModIDFilter`).
    MinerModId {
        /// Whether the filter takes part in matching.
        enabled: bool,
        /// The block left behind, `minecraft:air` for none.
        replace_target: Identifier,
        /// Whether a mined block is replaced at all.
        requires_replacement: bool,
        /// The mod id it matches (`modID`).
        mod_id: String,
    },
    /// A digital-miner tag filter (`MinerTagFilter`).
    MinerTag {
        /// Whether the filter takes part in matching.
        enabled: bool,
        /// The block left behind, `minecraft:air` for none.
        replace_target: Identifier,
        /// Whether a mined block is replaced at all.
        requires_replacement: bool,
        /// The tag it matches, without the `#` (`tagName`).
        tag_name: String,
    },
    /// A logistical-sorter item-stack filter (`SorterItemStackFilter`).
    SorterItemStack {
        /// Whether the filter takes part in matching.
        enabled: bool,
        /// Whether an item matching no filter is accepted (`allowDefault`).
        allow_default: bool,
        /// Whether `min..=max` sizes a request (`sizeMode`).
        size_mode: bool,
        /// The smallest total a request needs (`min`).
        min: i32,
        /// The largest total a request takes (`max`).
        max: i32,
        /// The colour it draws in (`color`).
        color: Option<EnumColor>,
        /// The item it matches (`itemType`), `minecraft:air` for none.
        item: Identifier,
        /// Whether it matches by item alone (`fuzzyMode`).
        fuzzy_mode: bool,
    },
    /// A logistical-sorter mod-id filter (`SorterModIDFilter`).
    SorterModId {
        /// Whether the filter takes part in matching.
        enabled: bool,
        /// Whether an item matching no filter is accepted.
        allow_default: bool,
        /// Whether `min..=max` sizes a request.
        size_mode: bool,
        /// The smallest total a request needs.
        min: i32,
        /// The largest total a request takes.
        max: i32,
        /// The colour it draws in.
        color: Option<EnumColor>,
        /// The mod id it matches (`modID`).
        mod_id: String,
    },
    /// A logistical-sorter tag filter (`SorterTagFilter`).
    SorterTag {
        /// Whether the filter takes part in matching.
        enabled: bool,
        /// Whether an item matching no filter is accepted.
        allow_default: bool,
        /// Whether `min..=max` sizes a request.
        size_mode: bool,
        /// The smallest total a request needs.
        min: i32,
        /// The largest total a request takes.
        max: i32,
        /// The colour it draws in.
        color: Option<EnumColor>,
        /// The tag it matches, without the `#` (`tagName`).
        tag_name: String,
    },
    /// An oredictionificator item filter (`OredictionificatorItemFilter`).
    OredictionificatorItem {
        /// Whether the filter takes part in matching.
        enabled: bool,
        /// The converted tag's id (`filterLocation`), `None` while unset.
        filter_location: Option<Identifier>,
        /// The tag member the machine emits (`selectedOutput`), `minecraft:air` for none.
        selected_output: Identifier,
        /// Whether the config lets the machine rewrite the tag (`isValid`).
        is_valid: bool,
    },
    /// A QIO item-stack filter (`QIOItemStackFilter`).
    QioItemStack {
        /// Whether the filter takes part in matching.
        enabled: bool,
        /// The item it matches (`itemType`), `minecraft:air` for none.
        item: Identifier,
        /// Whether it matches by item alone (`fuzzyMode`).
        fuzzy_mode: bool,
    },
    /// A QIO mod-id filter (`QIOModIDFilter`).
    QioModId {
        /// Whether the filter takes part in matching.
        enabled: bool,
        /// The mod id it matches (`modID`).
        mod_id: String,
    },
    /// A QIO tag filter (`QIOTagFilter`).
    QioTag {
        /// Whether the filter takes part in matching.
        enabled: bool,
        /// The tag it matches, without the `#` (`tagName`).
        tag_name: String,
    },
}

/// A filter's type (`FilterType`), in ordinal order: the dispatch's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterType {
    /// `MINER_ITEMSTACK_FILTER`.
    MinerItemStack,
    /// `MINER_MODID_FILTER`.
    MinerModId,
    /// `MINER_TAG_FILTER`.
    MinerTag,
    /// `SORTER_ITEMSTACK_FILTER`.
    SorterItemStack,
    /// `SORTER_MODID_FILTER`.
    SorterModId,
    /// `SORTER_TAG_FILTER`.
    SorterTag,
    /// `OREDICTIONIFICATOR_ITEM_FILTER`.
    OredictionificatorItem,
    /// `QIO_ITEMSTACK_FILTER`.
    QioItemStack,
    /// `QIO_MODID_FILTER`.
    QioModId,
    /// `QIO_TAG_FILTER`.
    QioTag,
}

impl FilterType {
    /// Every type, in ordinal order (`FilterType.values()`).
    pub const ALL: [Self; 10] = [
        Self::MinerItemStack,
        Self::MinerModId,
        Self::MinerTag,
        Self::SorterItemStack,
        Self::SorterModId,
        Self::SorterTag,
        Self::OredictionificatorItem,
        Self::QioItemStack,
        Self::QioModId,
        Self::QioTag,
    ];

    /// The type's id, which is its ordinal.
    pub const fn tag(self) -> u32 {
        match self {
            Self::MinerItemStack => 0,
            Self::MinerModId => 1,
            Self::MinerTag => 2,
            Self::SorterItemStack => 3,
            Self::SorterModId => 4,
            Self::SorterTag => 5,
            Self::OredictionificatorItem => 6,
            Self::QioItemStack => 7,
            Self::QioModId => 8,
            Self::QioTag => 9,
        }
    }

    /// The type for a tag, wrapping out-of-range ids like `ByIdMap.WRAP`.
    pub fn from_tag(tag: u32) -> Self {
        Self::ALL[(tag % Self::ALL.len() as u32) as usize]
    }
}

impl FilterValue {
    /// The value's type (`IFilter#getFilterType`), which is also its case index.
    pub const fn filter_type(&self) -> FilterType {
        match self {
            Self::MinerItemStack { .. } => FilterType::MinerItemStack,
            Self::MinerModId { .. } => FilterType::MinerModId,
            Self::MinerTag { .. } => FilterType::MinerTag,
            Self::SorterItemStack { .. } => FilterType::SorterItemStack,
            Self::SorterModId { .. } => FilterType::SorterModId,
            Self::SorterTag { .. } => FilterType::SorterTag,
            Self::OredictionificatorItem { .. } => FilterType::OredictionificatorItem,
            Self::QioItemStack { .. } => FilterType::QioItemStack,
            Self::QioModId { .. } => FilterType::QioModId,
            Self::QioTag { .. } => FilterType::QioTag,
        }
    }

    /// Whether the filter takes part in matching (`IFilter#isEnabled`).
    pub const fn is_enabled(&self) -> bool {
        match self {
            Self::MinerItemStack { enabled, .. }
            | Self::MinerModId { enabled, .. }
            | Self::MinerTag { enabled, .. }
            | Self::SorterItemStack { enabled, .. }
            | Self::SorterModId { enabled, .. }
            | Self::SorterTag { enabled, .. }
            | Self::OredictionificatorItem { enabled, .. }
            | Self::QioItemStack { enabled, .. }
            | Self::QioModId { enabled, .. }
            | Self::QioTag { enabled, .. } => *enabled,
        }
    }
}

/// `minecraft:air`, the id a `FilterValue` carries for "no item": Java's
/// `ByteBufCodecs.registry(Registries.ITEM)` empty value.
fn air() -> Identifier {
    Identifier::parse("minecraft:air").expect("minecraft:air is a valid id")
}

/// Java encodes air for an absent item. A present item must have a valid registry name.
fn item_id(
    lookup: &(impl ItemIdLookup + ?Sized),
    item: Option<ItemKey>,
) -> Result<Identifier, String> {
    let Some(key) = item else { return Ok(air()) };
    let raw = lookup
        .item_id_of(key)
        .ok_or_else(|| format!("unregistered filter item {key:?}"))?;
    Identifier::parse(raw)
        .map_err(|error| format!("invalid id {raw:?} for filter item {key:?}: {error:?}"))
}

fn id_of_resource(
    lookup: &(impl ItemIdLookup + ?Sized),
    item: Option<&mod_api::ItemResource>,
) -> Result<Identifier, String> {
    item_id(lookup, item.map(mod_api::ItemResource::item))
}

/// One typed filter as the wire carries it, field for field in its `StreamCodec`'s order.
pub fn filter_value(
    host: &(impl ItemIdLookup + ?Sized),
    filter: &FilterKind,
) -> Result<FilterValue, String> {
    Ok(match filter {
        FilterKind::MinerItemStack(filter) => FilterValue::MinerItemStack {
            enabled: filter.miner.base.is_enabled(),
            replace_target: id_of_resource(host, filter.miner.replace_target.as_ref())?,
            requires_replacement: filter.miner.requires_replacement,
            item: id_of_resource(host, filter.item_type.as_ref())?,
        },
        FilterKind::MinerModId(filter) => FilterValue::MinerModId {
            enabled: filter.miner.base.is_enabled(),
            replace_target: id_of_resource(host, filter.miner.replace_target.as_ref())?,
            requires_replacement: filter.miner.requires_replacement,
            mod_id: filter.mod_id.clone(),
        },
        FilterKind::MinerTag(filter) => FilterValue::MinerTag {
            enabled: filter.miner.base.is_enabled(),
            replace_target: id_of_resource(host, filter.miner.replace_target.as_ref())?,
            requires_replacement: filter.miner.requires_replacement,
            tag_name: filter.tag_name.clone(),
        },
        FilterKind::SorterItemStack(filter) => FilterValue::SorterItemStack {
            enabled: filter.sorter.base.is_enabled(),
            allow_default: filter.sorter.allow_default,
            size_mode: filter.sorter.size_mode,
            min: filter.sorter.min,
            max: filter.sorter.max,
            color: filter.sorter.color,
            item: id_of_resource(host, filter.item_type.as_ref())?,
            fuzzy_mode: filter.fuzzy_mode,
        },
        FilterKind::SorterModId(filter) => FilterValue::SorterModId {
            enabled: filter.sorter.base.is_enabled(),
            allow_default: filter.sorter.allow_default,
            size_mode: filter.sorter.size_mode,
            min: filter.sorter.min,
            max: filter.sorter.max,
            color: filter.sorter.color,
            mod_id: filter.mod_id.clone(),
        },
        FilterKind::SorterTag(filter) => FilterValue::SorterTag {
            enabled: filter.sorter.base.is_enabled(),
            allow_default: filter.sorter.allow_default,
            size_mode: filter.sorter.size_mode,
            min: filter.sorter.min,
            max: filter.sorter.max,
            color: filter.sorter.color,
            tag_name: filter.tag_name.clone(),
        },
        FilterKind::OredictionificatorItem(filter) => FilterValue::OredictionificatorItem {
            enabled: filter.base.is_enabled(),
            filter_location: filter.filter_location.clone(),
            selected_output: item_id(host, filter.selected_output)?,
            is_valid: filter.is_valid,
        },
        FilterKind::QioItemStack(filter) => FilterValue::QioItemStack {
            enabled: filter.base.is_enabled(),
            item: id_of_resource(host, filter.item_type.as_ref())?,
            fuzzy_mode: filter.fuzzy_mode,
        },
        FilterKind::QioModId(filter) => FilterValue::QioModId {
            enabled: filter.base.is_enabled(),
            mod_id: filter.mod_id.clone(),
        },
        FilterKind::QioTag(filter) => FilterValue::QioTag {
            enabled: filter.base.is_enabled(),
            tag_name: filter.tag_name.clone(),
        },
    })
}

/// A manager's filters as the wire carries them, in the manager's order: the encode half of
/// `BaseFilter.GENERIC_STREAM_CODEC` (`FilterType.java:25-34`), which
/// [`crate::to_server::filter::filter_of`] reads back.
///
/// `SyncableStreamCodec.filterList`'s getter is this list, so a tracked filter payload is the same
/// bytes a `PacketNewFilter` carries for each filter.
pub fn filter_values(
    host: &(impl ItemIdLookup + ?Sized),
    manager: &FilterManager,
) -> Result<Vec<FilterValue>, String> {
    manager
        .filters()
        .iter()
        .enumerate()
        .map(|(index, filter)| {
            filter_value(host, filter).map_err(|error| format!("filter {index}: {error}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;
    use mod_api::wire::{Reader, Writer};

    fn id(raw: &str) -> Identifier {
        Identifier::parse(raw).expect("a valid id")
    }

    /// `MinerItemStackFilter.STREAM_CODEC`: the base `enabled` flag, the replacement target and
    /// its flag, then the item — all inline behind the type id.
    #[test]
    fn a_miner_item_filter_is_enabled_target_flag_then_item() {
        let filter = FilterValue::MinerItemStack {
            enabled: true,
            replace_target: id("minecraft:cobblestone"),
            requires_replacement: true,
            item: id("minecraft:iron_ore"),
        };
        let mut writer = Writer::new();
        writer.put(&filter);
        assert!(writer.error().is_none());
        let bytes = writer.into_bytes();

        let mut expected = 0u32.to_le_bytes().to_vec(); // FilterType.MINER_ITEMSTACK_FILTER
        expected.push(1u8); // enabled
        let mut inner = Writer::new();
        inner.put(&id("minecraft:cobblestone"));
        expected.extend_from_slice(&inner.into_bytes());
        expected.push(1u8); // requiresReplacement
        let mut inner = Writer::new();
        inner.put(&id("minecraft:iron_ore"));
        expected.extend_from_slice(&inner.into_bytes());
        assert_eq!(bytes, expected);

        let mut reader = Reader::new(&bytes);
        let decoded: FilterValue = reader.take().expect("the filter decodes");
        assert_eq!(decoded, filter);
        assert_eq!(decoded.filter_type(), FilterType::MinerItemStack);
    }

    /// `SorterTagFilter.STREAM_CODEC`: the sorter base's five fields, then the tag name.
    #[test]
    fn a_sorter_tag_filter_is_the_sorter_base_then_its_tag() {
        let filter = FilterValue::SorterTag {
            enabled: false,
            allow_default: true,
            size_mode: false,
            min: 3,
            max: 64,
            color: Some(EnumColor::Red),
            tag_name: String::from("ores"),
        };
        let mut writer = Writer::new();
        writer.put(&filter);
        let bytes = writer.into_bytes();

        let mut expected = 5u32.to_le_bytes().to_vec(); // FilterType.SORTER_TAG_FILTER
        expected.push(0u8); // enabled = false
        expected.push(1u8); // allowDefault
        expected.push(0u8); // sizeMode
        expected.extend_from_slice(&3i32.to_le_bytes());
        expected.extend_from_slice(&64i32.to_le_bytes());
        expected.push(1u8); // Some(EnumColor::Red)
        expected.extend_from_slice(&(EnumColor::Red as u32).to_le_bytes());
        expected.extend_from_slice(&4u32.to_le_bytes()); // the string's length
        expected.extend_from_slice(b"ores");
        assert_eq!(bytes, expected);

        let mut reader = Reader::new(&bytes);
        assert_eq!(reader.take::<FilterValue>().expect("decodes"), filter);
    }

    /// The QIO base is only `enabled`, so a QIO mod filter is the flag and the id.
    #[test]
    fn a_qio_mod_filter_is_the_enabled_flag_then_the_mod_id() {
        let filter = FilterValue::QioModId {
            enabled: true,
            mod_id: String::from("mekanism"),
        };
        let mut writer = Writer::new();
        writer.put(&filter);
        let bytes = writer.into_bytes();
        let mut expected = 8u32.to_le_bytes().to_vec(); // FilterType.QIO_MODID_FILTER
        expected.push(1u8);
        expected.extend_from_slice(&8u32.to_le_bytes());
        expected.extend_from_slice(b"mekanism");
        assert_eq!(bytes, expected);
    }

    /// The item table is process-wide and first-wins: one resolver, as `mekanism-network`'s other
    /// tests keep.
    fn item(host: &mut FakeHost, raw: &str) -> mod_api::ItemResource {
        use mod_api::prelude::ItemsHost;
        let identifier = id(raw);
        let _ = host.registries.resolve_items([identifier.clone()]);
        let key = host.item_key(&identifier).expect("the resolved test item");
        mod_api::ItemResource::of(&mod_api::ItemStack::of(key))
    }

    /// `filter_values` is `BaseFilter.GENERIC_STREAM_CODEC`'s encode half: each family's filter
    /// comes back as the wire value whose `filter_of` builds the same [`FilterKind`].
    ///
    /// One manager holds one family's filters (`FilterClass.accepts`, `FilterManager`'s class), so
    /// the three shapes the round names come from three managers: a miner item-stack filter with a
    /// replacement target (`MinerItemStackFilter.STREAM_CODEC`, `miner/MinerItemStackFilter.java:24-31`),
    /// a sorter mod-id filter (`SorterModIDFilter.STREAM_CODEC`) and an oredictionificator item
    /// filter (`OredictionificatorItemFilter.STREAM_CODEC`).
    #[test]
    fn filter_values_are_the_wire_form_of_the_typed_filters() {
        use mekanism_content::filter::FilterClass;
        use mekanism_content::filter::miner::{MinerFilter, MinerItemStackFilter};
        use mekanism_content::filter::oredictionificator::OredictionificatorItemFilter;
        use mekanism_content::filter::sorter::{SorterFilter, SorterModIdFilter};

        let mut host = FakeHost::new();
        let stone = item(&mut host, "minecraft:stone");

        // A miner filter that leaves the mined block's block behind.
        let miner = FilterKind::MinerItemStack(MinerItemStackFilter {
            miner: MinerFilter::with(true, Some(stone.clone()), true),
            item_type: Some(stone.clone()),
        });
        let mut miner_manager = FilterManager::new(FilterClass::Miner, Box::new(|| {}));
        miner_manager.add_filter(miner.clone());

        // A sorter filter on a mod id, with every one of the sorter base's five fields set.
        let sorter = FilterKind::SorterModId(SorterModIdFilter {
            sorter: SorterFilter::with(true, true, true, 3, 64, Some(EnumColor::Red)),
            mod_id: String::from("mekanism"),
        });
        let mut sorter_manager = FilterManager::new(FilterClass::Sorter, Box::new(|| {}));
        sorter_manager.add_filter(sorter.clone());

        // An oredictionificator filter on a converted tag.
        let oredictionificator = FilterKind::OredictionificatorItem(
            OredictionificatorItemFilter::with(true, Some(id("mekanism:ores")), Some(stone.item())),
        );
        let mut oredictionificator_manager =
            FilterManager::new(FilterClass::Oredictionificator, Box::new(|| {}));
        oredictionificator_manager.add_filter(oredictionificator.clone());

        let stone_id = id("minecraft:stone");
        assert_eq!(
            filter_values(&host, &miner_manager).unwrap(),
            vec![FilterValue::MinerItemStack {
                enabled: true,
                replace_target: stone_id.clone(),
                requires_replacement: true,
                item: stone_id.clone(),
            }],
            "the miner filter's fields in `MinerItemStackFilter.STREAM_CODEC`'s order"
        );
        assert_eq!(
            filter_values(&host, &sorter_manager).unwrap(),
            vec![FilterValue::SorterModId {
                enabled: true,
                allow_default: true,
                size_mode: true,
                min: 3,
                max: 64,
                color: Some(EnumColor::Red),
                mod_id: String::from("mekanism"),
            }],
            "the sorter base's five fields, then the mod id"
        );
        assert_eq!(
            filter_values(&host, &oredictionificator_manager).unwrap(),
            vec![FilterValue::OredictionificatorItem {
                enabled: true,
                filter_location: Some(id("mekanism:ores")),
                selected_output: stone_id,
                is_valid: false,
            }],
            "the tag, the output it emits and the validity the config decided"
        );

        // And back: the wire value builds the filter it came from.
        for (manager, original) in [
            (&miner_manager, miner),
            (&sorter_manager, sorter),
            (&oredictionificator_manager, oredictionificator),
        ] {
            let values = filter_values(&host, manager).unwrap();
            assert_eq!(values.len(), 1);
            assert_eq!(
                crate::to_server::filter::filter_of(&host, &values[0]).unwrap(),
                original,
                "`filter_of` reads back what `filter_values` wrote"
            );
        }
    }
}
