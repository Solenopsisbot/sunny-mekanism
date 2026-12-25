// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemConfigurationCard`: copies a block's settings and pastes them onto another.
//!
//! The card's payload is a compound in package A9's `mekanism:configuration_data` component. Java
//! writes three keys into it — the block's translation key (shown as the card's name), the block
//! type the settings came from, and the block's own configuration under `config` — so a card can be
//! applied to another block of the same type. This module owns that payload; the copy and paste
//! themselves go through the block's [`ConfigCardAccess`](mekanism_api::capabilities::ConfigCardAccess)
//! capability, which is package C3's.

use crate::item::{declare, encoded};
use crate::lang;
use mekanism_api::serialization_constants;
use mekanism_components::ConfigurationData;
use mekanism_components::registry::descriptors;
use mod_api::{Compound, Identifier, Item, ItemStack, JavaString, Rarity, Tag, Text};

/// A configuration card (`ItemConfigurationCard`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemConfigurationCard;

impl ItemConfigurationCard {
    /// The item declaration: one item, uncommon, starting with no stored configuration.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Uncommon),
            vec![encoded(
                &descriptors::CONFIGURATION_DATA,
                ConfigurationData::NONE,
            )],
        )
    }

    /// The card's stored configuration (`getData`), if it has any.
    pub fn data(stack: &ItemStack) -> Option<ConfigurationData> {
        stack.get(&descriptors::CONFIGURATION_DATA)
    }

    /// Whether the card holds a copied configuration (`hasData`): a payload with a stored name.
    pub fn has_data(stack: &ItemStack) -> bool {
        Self::data(stack).is_some_and(|data| data.data_name_key().is_some())
    }

    /// The card's name for its stored block (`getConfigCardName`): the block's translation key, or
    /// [`lang::NONE`] when the card is empty.
    pub fn config_card_name(stack: &ItemStack) -> String {
        Self::data(stack)
            .and_then(|data| data.data_name_key())
            .unwrap_or_else(|| lang::NONE.to_owned())
    }

    /// The payload a copy writes (`useOn` while sneaking).
    ///
    /// `name_key` is the block's translation key, `block_type` the block the settings came from, and
    /// `config` the block's own configuration data — dropped from the payload when it is empty, as
    /// Java's `configOutput.discard` does, so two empty configurations produce the same card.
    pub fn copy(name_key: &str, block_type: &str, config: Option<Tag>) -> ConfigurationData {
        let mut payload = Compound::new();
        payload.insert(
            JavaString::from(serialization_constants::DATA_NAME),
            Tag::String(JavaString::from(name_key)),
        );
        payload.insert(
            JavaString::from(serialization_constants::DATA_TYPE),
            Tag::String(JavaString::from(block_type)),
        );
        if let Some(config) = config.filter(|config| !is_empty(config)) {
            payload.insert(JavaString::from(serialization_constants::CONFIG), config);
        }
        ConfigurationData::new(Some(payload))
    }

    /// The block type a stored payload came from (`input.read(DATA_TYPE, BLOCK_CODEC)`).
    pub fn stored_block_type(data: &ConfigurationData) -> Option<String> {
        let payload = data.configuration()?;
        match payload.get(&JavaString::from(serialization_constants::DATA_TYPE)) {
            Some(Tag::String(block)) => Some(block.to_string_lossy()),
            _ => None,
        }
    }

    /// The stored configuration itself (`input.child(CONFIG)`).
    pub fn stored_config(data: &ConfigurationData) -> Option<&Tag> {
        data.configuration()?
            .get(&JavaString::from(serialization_constants::CONFIG))
    }

    /// The click that wipes the card (`use` while sneaking): the payload becomes empty and the click
    /// is consumed with `configuration_card.mekanism.cleared` shown.
    pub const fn cleared() -> ConfigurationData {
        ConfigurationData::NONE
    }

    /// The overlay line a copy shows (`MekanismLang.CONFIG_CARD_GOT`), naming the block.
    pub fn got_line(stack: &ItemStack) -> mod_api::Text {
        crate::item::colored(
            Text::translate(
                lang::CONFIG_CARD_GOT,
                vec![Text::translate(Self::config_card_name(stack), Vec::new())],
            ),
            mekanism_api::text::EnumColor::Indigo,
        )
    }

    /// The block this card may be pasted onto, as an identifier, or `None` when the card is empty
    /// (`useOn` without sneaking reads the stored type first).
    pub fn stored_block_key(stack: &ItemStack) -> Option<Identifier> {
        Self::data(stack)
            .and_then(|data| Self::stored_block_type(&data))
            // ItemConfigurationCard.java:92 reads an optional block type.
            .and_then(|block| Identifier::parse(&block).ok())
    }
}

/// Whether a tag carries nothing at all (`ValueOutput.isEmpty` for an empty child).
fn is_empty(tag: &Tag) -> bool {
    match tag {
        Tag::End => true,
        Tag::Compound(map) => map.is_empty(),
        Tag::List(list) => list.is_empty(),
        Tag::ByteArray(bytes) => bytes.is_empty(),
        Tag::IntArray(values) => values.is_empty(),
        Tag::LongArray(values) => values.is_empty(),
        _ => false,
    }
}

impl ItemConfigurationCard {
    fn write(
        host: &mut dyn mod_api::ServerHost,
        place: &mod_api::ItemPlace,
        data: ConfigurationData,
    ) -> bool {
        use mod_api::HostTransaction;
        match host.transaction(|host, tx| {
            crate::interfaces::mode::set_held_mode(
                host,
                tx,
                place,
                &descriptors::CONFIGURATION_DATA,
                data,
            )
        }) {
            Ok(()) => true,
            Err(error) => {
                log::warn!("configuration card write refused: {error:?}");
                false
            }
        }
    }
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for ItemConfigurationCard {
    fn use_item(
        &self,
        side: mod_api::HostSide<'_>,
        event: &mut mod_api::UseItemEvent<'_>,
    ) -> Option<mod_api::InteractionResult> {
        use mod_api::{HostSide, InteractionResult::*};
        let reader: &dyn mod_api::Host = match &side {
            HostSide::Server(host) => &**host,
            HostSide::Client(host) => &**host,
        };
        let player = reader.player(event.player)?;
        if !player.body(reader)?.entity().is_shift_key_down(reader)? {
            return Some(Pass);
        }
        if let HostSide::Server(host) = side {
            let Some(place) = crate::parts::clicked_hand(host, player, event.hand, event.stack)
            else {
                return Some(Fail);
            };
            if !Self::write(host, &place, Self::cleared()) {
                return Some(Fail);
            }
            crate::parts::overlay(
                host,
                player,
                Text::translate(lang::CONFIG_CARD_CLEARED, vec![]),
            );
        }
        Some(SuccessServer)
    }

    fn use_on(
        &self,
        side: mod_api::HostSide<'_>,
        event: &mut mod_api::UseOnEvent<'_>,
    ) -> Option<mod_api::InteractionResult> {
        use mod_api::{Component, ComponentId, HostSide, InteractionResult::*};
        let HostSide::Server(host) = side else {
            return None;
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let face = crate::parts::clicked_face(event.face)?;
        let target = level.capability(host, &mekanism_api::CONFIG_CARD, event.pos, Some(face))?;
        if !crate::parts::can_access(host, player, level, event.pos) {
            return Some(Fail);
        }
        let Some(place) = crate::parts::clicked_hand(host, player, event.hand, event.stack) else {
            return Some(Fail);
        };
        let feedback = if player.body(host)?.entity().is_shift_key_down(host)? {
            let block = target.configuration_data_type(host).id(host)?.to_owned();
            let name = target.config_card_name(host);
            let saved = target.write_configuration_data(host, player);
            if !Self::write(host, &place, Self::copy(&name, &block, Some(saved))) {
                return Some(Fail);
            }
            Text::translate(lang::CONFIG_CARD_GOT, vec![Text::translate(&name, vec![])])
        } else {
            let component = descriptors::CONFIGURATION_DATA;
            let resource = place.resource(host)?;
            let data =
                component.decode(&resource.value(host, &ComponentId::new(component.id())?)?)?;
            let stored = host.block_key(&Self::stored_block_type(&data)?)?;
            if target.is_configuration_data_compatible(host, stored) {
                if let Some(config) = Self::stored_config(&data) {
                    target.set_configuration_data(host, config, player);
                }
                target.configuration_data_set(host);
                let name = data
                    .data_name_key()
                    .unwrap_or_else(|| lang::NONE.to_owned());
                Text::translate(lang::CONFIG_CARD_SET, vec![Text::translate(&name, vec![])])
            } else {
                crate::item::colored(
                    Text::translate(lang::CONFIG_CARD_UNEQUAL, vec![]),
                    mekanism_api::text::EnumColor::Red,
                )
            }
        };
        crate::parts::overlay(host, player, feedback);
        Some(SuccessServer)
    }
}
