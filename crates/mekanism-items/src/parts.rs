// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The item [`ItemPart`]s this package can already run.
//!
//! Most of Mekanism's item behaviour needs a moment another package owns (a menu, a frequency, a
//! transmitter network), so the contracts in [`crate::interfaces`] and [`crate::item`] wait for
//! those packages' parts. What the mod API already covers is here: the charge bar of an energized
//! item, which vanilla asks for every frame a stack is drawn and which needs nothing but the stack
//! and the item's capacity.

use crate::item::energized::ItemEnergized;
use mekanism_components::registry::descriptors;
use mod_api::{ClientHost, ItemBarEvent, ItemPart};

/// The bar an energized item shows (`ItemEnergized.isBarVisible`/`getBarWidth`/`getBarColor`).
///
/// The item's capacity is a registration fact, so it is captured once when the part is built rather
/// than read from the world: Mekanism compares the charge to the capacity the same stack's energy
/// container reports, and every stack of one item has the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnergizedBar {
    capacity: i64,
}

impl EnergizedBar {
    /// The bar for an item whose energy container holds `capacity`.
    pub const fn new(capacity: i64) -> Self {
        Self { capacity }
    }

    /// The capacity this bar divides by.
    pub const fn capacity(self) -> i64 {
        self.capacity
    }
}

#[mod_api::sunrise_part]
impl ItemPart for EnergizedBar {
    fn item_bar(&self, _: &dyn ClientHost, event: &mut ItemBarEvent<'_>) {
        let stored = event.stack.get(&descriptors::ATTACHED_ENERGY).unwrap_or(0);
        *event.bar = ItemEnergized::bar(stored, self.capacity);
    }
}

/// The live hand that produced an item-use event. Refuse a stale callback before
/// changing either the held item or its target.
pub fn clicked_hand(
    host: &mut dyn mod_api::ServerHost,
    player: mod_api::PlayerRef,
    hand: mod_api::Hand,
    stack: &mod_api::ItemStack,
) -> Option<mod_api::ItemPlace> {
    let place = mod_api::ItemPlace::PlayerHand {
        player: player.uuid(),
        hand,
    };
    (place.resource(host).as_ref() == Some(&mod_api::ItemResource::of(stack))
        && place.amount(host) == stack.count())
    .then_some(place)
}

pub(crate) fn clicked_face(normal: [i32; 3]) -> Option<mod_api::Direction> {
    mod_api::Direction::ALL
        .into_iter()
        .find(|face| face.normal() == normal)
}

pub fn can_access(
    host: &mut dyn mod_api::ServerHost,
    player: mod_api::PlayerRef,
    level: mod_api::LevelRef,
    [x, y, z]: [i32; 3],
) -> bool {
    use mekanism_api::security::BlockSecurityUtils as _;
    mekanism_security::security::block::BlockSecurityUtils::get().can_access_or_display_error(
        host,
        player,
        level,
        mod_api::BlockPos::new(x, y, z),
    )
}

pub(crate) fn overlay(
    host: &mut dyn mod_api::ServerHost,
    player: mod_api::PlayerRef,
    text: mod_api::Text,
) {
    match player.action_bar(host, text) {
        Ok(true) => {}
        Ok(false) => log::warn!("item feedback player unavailable"),
        Err(error) => log::warn!("item feedback refused: {error:?}"),
    }
}
