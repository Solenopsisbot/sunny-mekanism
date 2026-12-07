// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Adding and editing a machine's filters: the two payloads a filter window sends.
//!
//! The filter travels as [`FilterValue`] — the `FilterType` dispatch and the type's own fields,
//! inline — and the handler hands it to the filter manager E21 ported
//! (`mekanism_content::filter::FilterManager`) for the tile it may access.

use crate::filter::FilterValue;
use crate::utils;
use mekanism_content::filter::miner::{
    MinerFilter, MinerItemStackFilter, MinerModIdFilter, MinerTagFilter,
};
use mekanism_content::filter::oredictionificator::OredictionificatorItemFilter;
use mekanism_content::filter::qio::{QioItemStackFilter, QioModIdFilter, QioTagFilter};
use mekanism_content::filter::sorter::{
    SorterFilter, SorterItemStackFilter, SorterModIdFilter, SorterTagFilter,
};
use mekanism_content::filter::{BaseFilter, FilterKind, FilterManager};
use mod_api::{
    BlockPos, Host, IPayloadContext, Identifier, ItemKey, ItemResource, ItemStack, PayloadId,
    PayloadRegistrar,
};

/// A new filter for a machine (`PacketNewFilter`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct NewFilter {
    /// The machine's position (`pos`).
    pub pos: BlockPos,
    /// The filter to add (`filter`).
    pub filter: FilterValue,
}

/// The payload's channel (`PacketNewFilter.TYPE`).
pub const NEW_FILTER_ID: &str = "mekanism:new_filter";

/// An edit to an existing filter, or its deletion (`PacketEditFilter`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct EditFilter {
    /// The machine's position (`pos`).
    pub pos: BlockPos,
    /// The filter as the client has it (`filter`), which names the one to replace.
    pub filter: FilterValue,
    /// The edited filter, or `None` to delete `filter` (`edited`).
    pub edited: Option<FilterValue>,
}

/// The payload's channel (`PacketEditFilter.TYPE`).
pub const EDIT_FILTER_ID: &str = "mekanism:edit_filter";

impl EditFilter {
    /// The delete form (`PacketEditFilter.delete`).
    pub const fn delete(pos: BlockPos, filter: FilterValue) -> Self {
        Self {
            pos,
            filter,
            edited: None,
        }
    }
}

payload_token!(NEW_FILTER_CHANNEL, new_filter_channel, NewFilter, ToServer);
payload_token!(
    EDIT_FILTER_CHANNEL,
    edit_filter_channel,
    EditFilter,
    ToServer
);

/// The registry codec carries air for the empty resource.
fn key_of(host: &dyn Host, id: &Identifier) -> Result<Option<ItemKey>, String> {
    if id.as_str() == "minecraft:air" {
        return Ok(None);
    }
    host.item_key(id)
        .map(Some)
        .ok_or_else(|| format!("unknown filter item {id}"))
}

fn item_of(host: &dyn Host, id: &Identifier) -> Result<Option<ItemResource>, String> {
    Ok(key_of(host, id)?.map(|key| ItemResource::of(&ItemStack::of(key))))
}

/// The typed filter a [`FilterValue`] names (`FilterType`'s `getStreamCodec` half, which reads the
/// type's own fields into E21's filter).
pub fn filter_of(host: &dyn Host, value: &FilterValue) -> Result<FilterKind, String> {
    Ok(match value {
        FilterValue::MinerItemStack {
            enabled,
            replace_target,
            requires_replacement,
            item,
        } => FilterKind::MinerItemStack(MinerItemStackFilter {
            miner: MinerFilter::with(
                *enabled,
                item_of(host, replace_target)?,
                *requires_replacement,
            ),
            item_type: item_of(host, item)?,
        }),
        FilterValue::MinerModId {
            enabled,
            replace_target,
            requires_replacement,
            mod_id,
        } => FilterKind::MinerModId(MinerModIdFilter {
            miner: MinerFilter::with(
                *enabled,
                item_of(host, replace_target)?,
                *requires_replacement,
            ),
            mod_id: mod_id.clone(),
        }),
        FilterValue::MinerTag {
            enabled,
            replace_target,
            requires_replacement,
            tag_name,
        } => FilterKind::MinerTag(MinerTagFilter {
            miner: MinerFilter::with(
                *enabled,
                item_of(host, replace_target)?,
                *requires_replacement,
            ),
            tag_name: tag_name.clone(),
        }),
        FilterValue::SorterItemStack {
            enabled,
            allow_default,
            size_mode,
            min,
            max,
            color,
            item,
            fuzzy_mode,
        } => FilterKind::SorterItemStack(SorterItemStackFilter {
            sorter: SorterFilter::with(*enabled, *allow_default, *size_mode, *min, *max, *color),
            item_type: item_of(host, item)?,
            fuzzy_mode: *fuzzy_mode,
        }),
        FilterValue::SorterModId {
            enabled,
            allow_default,
            size_mode,
            min,
            max,
            color,
            mod_id,
        } => FilterKind::SorterModId(SorterModIdFilter {
            sorter: SorterFilter::with(*enabled, *allow_default, *size_mode, *min, *max, *color),
            mod_id: mod_id.clone(),
        }),
        FilterValue::SorterTag {
            enabled,
            allow_default,
            size_mode,
            min,
            max,
            color,
            tag_name,
        } => FilterKind::SorterTag(SorterTagFilter {
            sorter: SorterFilter::with(*enabled, *allow_default, *size_mode, *min, *max, *color),
            tag_name: tag_name.clone(),
        }),
        FilterValue::OredictionificatorItem {
            enabled,
            filter_location,
            selected_output,
            ..
        } => FilterKind::OredictionificatorItem(OredictionificatorItemFilter::with(
            *enabled,
            filter_location.clone(),
            key_of(host, selected_output)?,
        )),
        FilterValue::QioItemStack {
            enabled,
            item,
            fuzzy_mode,
        } => FilterKind::QioItemStack(QioItemStackFilter {
            base: BaseFilter::with_enabled(*enabled),
            item_type: item_of(host, item)?,
            fuzzy_mode: *fuzzy_mode,
        }),
        FilterValue::QioModId { enabled, mod_id } => FilterKind::QioModId(QioModIdFilter {
            base: BaseFilter::with_enabled(*enabled),
            mod_id: mod_id.clone(),
        }),
        FilterValue::QioTag { enabled, tag_name } => FilterKind::QioTag(QioTagFilter {
            base: BaseFilter::with_enabled(*enabled),
            tag_name: tag_name.clone(),
        }),
    })
}

/// `FilterManager.tryAddFilter(filter, true)`: adds the value's filter when the manager's family
/// accepts it, answering whether it went in (a duplicate of an equal filter does not).
pub fn add_filter(
    manager: &mut FilterManager,
    host: &dyn Host,
    value: &FilterValue,
) -> Result<bool, String> {
    let before = manager.count();
    manager.try_add_filter(filter_of(host, value)?, true);
    Ok(manager.count() != before)
}

/// `FilterManager.tryEditFilter(filter, edited)`: replaces the named filter, or deletes it when
/// `edited` is `None`, answering whether the manager changed.
///
/// `PacketEditFilter`'s decoder refuses an edit whose type differs from the filter it replaces
/// (`DecoderException`), so an `edited` of another type is refused here too.
pub fn edit_filter(
    manager: &mut FilterManager,
    host: &dyn Host,
    filter: &FilterValue,
    edited: Option<&FilterValue>,
) -> Result<bool, String> {
    if edited.is_some_and(|edited| edited.filter_type() != filter.filter_type()) {
        return Err("edited filter type differs from original".into());
    }
    let before = manager.filters().to_vec();
    let current = filter_of(host, filter)?;
    let replacement = edited.map(|edited| filter_of(host, edited)).transpose()?;
    manager.try_edit_filter(&current, replacement);
    Ok(manager.filters() != before.as_slice())
}

/// Registers the two filter payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_server_typed::<NewFilter>(
        PayloadId(NEW_FILTER_ID.to_owned()),
        |value, context| handle_new_filter(context, value),
    );
    install_once!(NEW_FILTER_CHANNEL, channel);
    let channel = view.play_to_server_typed::<EditFilter>(
        PayloadId(EDIT_FILTER_ID.to_owned()),
        |value, context| handle_edit_filter(context, value),
    );
    install_once!(EDIT_FILTER_CHANNEL, channel);
}

/// `PacketNewFilter#handle`: `filterManager.tryAddFilter(filter, true)`.
///
/// `PacketUtils.filterManager` asks C3's `ITileFilterHolder` for E21's manager; the manager lives in
/// the tile, which this crate cannot name, so it arrives through
/// [`crate::to_server::misc::ServerActions`].
fn handle_new_filter(context: &mut dyn IPayloadContext, value: NewFilter) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("new_filter outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("new_filter: {error:?}"))?;
    let Some(tile) = utils::accessible_block_entity(host, player, value.pos) else {
        return Ok(());
    };
    let Some(actions) = crate::to_server::misc::actions() else {
        utils::later("new_filter", "the tile's filter manager (C3)");
        return Ok(());
    };
    let Some(manager) = actions.filters(host, tile) else {
        return Ok(());
    };
    let Ok(mut manager) = manager.lock() else {
        return Ok(());
    };
    if !add_filter(&mut manager, host, &value.filter).map_err(|error| {
        let message = format!("new_filter from {player:?} at {:?}: {error}", value.pos);
        log::error!("{message}");
        message
    })? {
        log::debug!(
            "mekanism: new_filter {:?} was refused by the manager",
            value.filter.filter_type()
        );
    }
    Ok(())
}

/// `PacketEditFilter#handle`: `filterManager.tryEditFilter(filter, edited)`.
///
/// The decode refuses an edit whose type differs from the filter it replaces
/// (`PacketEditFilter`'s `DecoderException`); [`edit_filter`] holds the same rule for a caller that
/// built the value itself.
fn handle_edit_filter(context: &mut dyn IPayloadContext, value: EditFilter) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("edit_filter outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("edit_filter: {error:?}"))?;
    let Some(tile) = utils::accessible_block_entity(host, player, value.pos) else {
        return Ok(());
    };
    let Some(actions) = crate::to_server::misc::actions() else {
        utils::later("edit_filter", "the tile's filter manager (C3)");
        return Ok(());
    };
    let Some(manager) = actions.filters(host, tile) else {
        return Ok(());
    };
    let Ok(mut manager) = manager.lock() else {
        return Ok(());
    };
    if !edit_filter(&mut manager, host, &value.filter, value.edited.as_ref()).map_err(|error| {
        let message = format!("edit_filter from {player:?} at {:?}: {error}", value.pos);
        log::error!("{message}");
        message
    })? {
        log::debug!("mekanism: edit_filter changed nothing");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_content::filter::{Filter, FilterClass};
    use mod_api::testing::FakeHost;

    fn mod_id(enabled: bool, mod_id: &str) -> FilterValue {
        FilterValue::QioModId {
            enabled,
            mod_id: mod_id.to_owned(),
        }
    }

    /// `PacketNewFilter` adds one filter (`tryAddFilter`), and `PacketEditFilter` writes the fields
    /// the wire carried or deletes the filter; a duplicate is one filter, as `HashList` keeps one.
    #[test]
    fn a_new_filter_grows_the_manager_and_an_edit_writes_what_the_wire_carried() {
        let host = FakeHost::new();
        let mut manager = FilterManager::new(FilterClass::Qio, Box::new(|| {}));
        let value = mod_id(true, "mekanism");

        assert!(add_filter(&mut manager, &host, &value).unwrap());
        assert_eq!(manager.count(), 1);
        // `tryAddFilter` on an equal filter adds nothing.
        assert!(!add_filter(&mut manager, &host, &value).unwrap());
        assert_eq!(manager.count(), 1);

        let edited = mod_id(false, "mekanismadditions");
        assert!(edit_filter(&mut manager, &host, &value, Some(&edited)).unwrap());
        assert_eq!(manager.count(), 1);
        let FilterKind::QioModId(filter) = &manager.filters()[0] else {
            panic!("the edit kept the filter's type");
        };
        assert_eq!(filter.mod_id, "mekanismadditions");
        assert!(!filter.is_enabled());

        // A delete form removes it.
        assert!(edit_filter(&mut manager, &host, &edited, None).unwrap());
        assert_eq!(manager.count(), 0);
    }

    #[test]
    fn unknown_wire_item_rejects_the_whole_add_or_edit() {
        // PacketEditFilter.java:22–34 decodes both values before the manager is reached at :49.
        let host = FakeHost::new();
        let mut manager = FilterManager::new(FilterClass::Qio, Box::new(|| {}));
        let item = |id: &str| FilterValue::QioItemStack {
            enabled: true,
            item: Identifier::parse(id).unwrap(),
            fuzzy_mode: false,
        };
        let empty = item("minecraft:air");
        let unknown = item("test:missing_filter_item");
        assert!(add_filter(&mut manager, &host, &empty).unwrap());
        let original = manager.filters().to_vec();
        assert!(add_filter(&mut manager, &host, &unknown).is_err());
        assert!(edit_filter(&mut manager, &host, &empty, Some(&unknown)).is_err());
        assert!(edit_filter(&mut manager, &host, &unknown, None).is_err());
        assert_eq!(manager.filters(), original);
    }

    /// `PacketEditFilter`'s decoder refuses an edit whose type differs from the filter it replaces
    /// (`DecoderException`), so the manager is not touched.
    #[test]
    fn an_edit_of_another_filter_type_is_refused() {
        let host = FakeHost::new();
        let mut manager = FilterManager::new(FilterClass::Qio, Box::new(|| {}));
        let value = mod_id(true, "mekanism");
        assert!(add_filter(&mut manager, &host, &value).unwrap());
        let tag = FilterValue::QioTag {
            enabled: true,
            tag_name: "ores".to_owned(),
        };
        assert!(edit_filter(&mut manager, &host, &value, Some(&tag)).is_err());
        assert_eq!(manager.filters(), [filter_of(&host, &value).unwrap()]);
    }
}
