// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Container types — what a Mekanism menu opens on, and how the client finds it.
//!
//! A Mekanism menu type is a `MenuType` whose factory is handed whatever it opens on: a
//! `MekanismContainerType.tile` resolves a block entity from the position in the opening packet,
//! `.entity` an entity from its id, and a `MekanismItemContainerType.item` the hand and item access
//! from the hand it was opened with. Each provider writes that identity first in its client-side
//! data (`TileContainerProvider.TILE_DATA`, `EntityContainerProvider.ENTITY_DATA`,
//! `ItemContainerProvider.ITEM_DATA`), and the type reads it back before building the menu.
//!
//! Sunrise's menus have no factory a mod supplies: a mod menu type is declared in data, and the
//! opening context is the mod's own bytes (`ModMenuOpen::extra`, written by the `menu_extra_data`
//! hook). So the port keeps what a menu must still do with it — write the identity, read it back,
//! and refuse a payload that names nothing — as [`ContainerTarget`].
//!
//! The byte layout is the port's, not vanilla's: the opening bytes are the mod's own, so nothing
//! outside this module reads them. A tile is three `i32`s, an entity its variable-length id, and an
//! item a hand byte, each behind a one-byte tag.

use mod_api::Hand;

/// What a menu type opens on (`MekanismContainerType.tile`/`.entity`, `MekanismItemContainerType.item`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContainerTargetKind {
    /// A block entity at a position (`tile`).
    Tile,
    /// An entity by id (`entity`).
    Entity,
    /// A held item (`item`).
    Item,
    /// A menu with no owner: a status screen a command or an item opens.
    None,
}

/// The identity a menu type resolves its menu from, written first in the opening's extra data
/// (`TileContainerProvider`, `EntityContainerProvider` and `ItemContainerProvider`'s
/// `writeClientSideData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerTarget {
    /// A block entity at `pos` (`TileContainerProvider.TILE_DATA`).
    Tile {
        /// The block entity's position.
        pos: [i32; 3],
    },
    /// An entity by id (`EntityContainerProvider.ENTITY_DATA`).
    Entity {
        /// The entity's network id.
        id: i32,
    },
    /// A held item (`ItemContainerProvider.ITEM_DATA`).
    Item {
        /// The hand it was opened from.
        hand: Hand,
    },
}

/// Why an opening's extra data did not name a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningError {
    /// The payload ended before the target did.
    Truncated,
    /// The tag names no target kind.
    UnknownTag(u8),
    /// A value is out of range for its field.
    InvalidValue,
}

impl ContainerTarget {
    /// The kind of target this is.
    pub const fn kind(self) -> ContainerTargetKind {
        match self {
            Self::Tile { .. } => ContainerTargetKind::Tile,
            Self::Entity { .. } => ContainerTargetKind::Entity,
            Self::Item { .. } => ContainerTargetKind::Item,
        }
    }

    /// Writes the target as the first bytes of a menu opening's extra data.
    pub fn write(self, out: &mut Vec<u8>) {
        match self {
            Self::Tile { pos } => {
                out.push(TAG_TILE);
                for coordinate in pos {
                    out.extend_from_slice(&coordinate.to_be_bytes());
                }
            }
            Self::Entity { id } => {
                out.push(TAG_ENTITY);
                write_varint(out, id);
            }
            Self::Item { hand } => {
                out.push(TAG_ITEM);
                out.push(hand_byte(hand));
            }
        }
    }

    /// The bytes [`Self::write`] produces.
    pub fn to_bytes(self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write(&mut out);
        out
    }

    /// Reads a target from the start of a menu opening's extra data, returning it and how many bytes
    /// it took, so a provider's own data can follow it.
    pub fn read(bytes: &[u8]) -> Result<(Self, usize), OpeningError> {
        let (&tag, rest) = bytes.split_first().ok_or(OpeningError::Truncated)?;
        match tag {
            TAG_TILE => {
                if rest.len() < 12 {
                    return Err(OpeningError::Truncated);
                }
                let mut pos = [0i32; 3];
                for (index, coordinate) in pos.iter_mut().enumerate() {
                    let start = index * 4;
                    *coordinate = i32::from_be_bytes([
                        rest[start],
                        rest[start + 1],
                        rest[start + 2],
                        rest[start + 3],
                    ]);
                }
                Ok((Self::Tile { pos }, 13))
            }
            TAG_ENTITY => {
                let (id, used) = read_varint(rest)?;
                Ok((Self::Entity { id }, 1 + used))
            }
            TAG_ITEM => {
                let (&byte, _) = rest.split_first().ok_or(OpeningError::Truncated)?;
                let hand = hand_from_byte(byte)?;
                Ok((Self::Item { hand }, 2))
            }
            other => Err(OpeningError::UnknownTag(other)),
        }
    }
}

const TAG_TILE: u8 = 0;
const TAG_ENTITY: u8 = 1;
const TAG_ITEM: u8 = 2;

/// `InteractionHand`'s wire form: the main hand is 0, the off hand 1.
const fn hand_byte(hand: Hand) -> u8 {
    match hand {
        Hand::Main => 0,
        Hand::Off => 1,
    }
}

fn hand_from_byte(byte: u8) -> Result<Hand, OpeningError> {
    match byte {
        0 => Ok(Hand::Main),
        1 => Ok(Hand::Off),
        _ => Err(OpeningError::InvalidValue),
    }
}

/// Vanilla's `FriendlyByteBuf.writeVarInt`: seven bits a byte, the top bit says another follows.
fn write_varint(out: &mut Vec<u8>, value: i32) {
    let mut value = value as u32;
    loop {
        if value & !0x7f == 0 {
            out.push(value as u8);
            return;
        }
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
}

fn read_varint(bytes: &[u8]) -> Result<(i32, usize), OpeningError> {
    let mut value = 0u32;
    let mut shift = 0;
    for (index, byte) in bytes.iter().enumerate() {
        if shift >= 35 {
            return Err(OpeningError::InvalidValue);
        }
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok((value as i32, index + 1));
        }
        shift += 7;
    }
    Err(OpeningError::Truncated)
}

/// A menu type's declaration (`BaseMekanismContainerType` plus the menu data file's layout).
///
/// Sunrise declares the same three numbers in `data/<mod>/sunrise/menu/<name>.json` (`slots`,
/// `player_inventory`, `data_slots`); the type's identity here is its `namespace:path` id, and the
/// number a menu's data slots end at is what [`crate::sync`] splits a value across.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainerType {
    /// The menu type's id (`mekanism:factory`), which is also its data file's name.
    pub id: &'static str,
    /// What it opens on.
    pub target: ContainerTargetKind,
    /// How many container slots the menu declares.
    pub slots: u16,
    /// Whether it shows the player's inventory.
    pub player_inventory: bool,
    /// How many data slots it declares.
    pub data_slots: u16,
}

impl ContainerType {
    /// Whether `target` is one this type can build a menu for (`MekanismContainerType.create`
    /// answers `null` for anything else).
    pub const fn accepts(&self, target: ContainerTarget) -> bool {
        matches!(
            (self.target, target),
            (ContainerTargetKind::Tile, ContainerTarget::Tile { .. })
                | (ContainerTargetKind::Entity, ContainerTarget::Entity { .. })
                | (ContainerTargetKind::Item, ContainerTarget::Item { .. })
                | (ContainerTargetKind::None, _)
        )
    }
}

/// The menu types this package declares, by id (`MekanismContainerTypes`' non-block entries).
///
/// The per-block machine menus (`mekanism:crusher`, `mekanism:factory`, …) belong to the packages
/// that own those blocks; these are the ones a package above B9 opens itself.
pub mod ids {
    /// The module tweaker, opened from a MekaSuit piece (`MODULE_TWEAKER`).
    pub const MODULE_TWEAKER: &str = "mekanism:module_tweaker";
    /// The dictionary, opened from the dictionary item (`DICTIONARY`).
    pub const DICTIONARY: &str = "mekanism:dictionary";
    /// The portable teleporter (`PORTABLE_TELEPORTER`).
    pub const PORTABLE_TELEPORTER: &str = "mekanism:portable_teleporter";
    /// The seismic reader (`SEISMIC_READER`).
    pub const SEISMIC_READER: &str = "mekanism:seismic_reader";
    /// The portable QIO dashboard's frequency selector (`QIO_FREQUENCY_SELECT_ITEM`).
    pub const QIO_FREQUENCY_SELECT_ITEM: &str = "mekanism:qio_frequency_select_item";
    /// The portable QIO dashboard (`PORTABLE_QIO_DASHBOARD`).
    pub const PORTABLE_QIO_DASHBOARD: &str = "mekanism:portable_qio_dashboard";
    /// The QIO dashboard on a block (`QIO_DASHBOARD`).
    pub const QIO_DASHBOARD: &str = "mekanism:qio_dashboard";
    /// The robit's main screen (`MAIN_ROBIT`).
    pub const MAIN_ROBIT: &str = "mekanism:main_robit";
    /// The robit's inventory (`INVENTORY_ROBIT`).
    pub const INVENTORY_ROBIT: &str = "mekanism:inventory_robit";
    /// The robit's smelting screen (`SMELTING_ROBIT`).
    pub const SMELTING_ROBIT: &str = "mekanism:smelting_robit";
    /// The robit's crafting screen (`CRAFTING_ROBIT`).
    pub const CRAFTING_ROBIT: &str = "mekanism:crafting_robit";
    /// The robit's repair screen (`REPAIR_ROBIT`).
    pub const REPAIR_ROBIT: &str = "mekanism:repair_robit";
    /// The personal storage item's contents (`PERSONAL_STORAGE_ITEM`).
    pub const PERSONAL_STORAGE_ITEM: &str = "mekanism:personal_storage_item";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_target_round_trips_with_its_position() {
        let target = ContainerTarget::Tile {
            pos: [-1234, 64, 987_654],
        };
        let bytes = target.to_bytes();
        // The tag plus three `i32`s.
        assert_eq!(bytes.len(), 13);
        let (read, used) = ContainerTarget::read(&bytes).expect("the target reads back");
        assert_eq!(read, target);
        assert_eq!(used, bytes.len());
    }

    #[test]
    fn an_entity_target_round_trips_through_a_varint() {
        // A small id is one byte, a large one five, as `FriendlyByteBuf.writeVarInt` packs them.
        let small = ContainerTarget::Entity { id: 42 };
        assert_eq!(small.to_bytes(), vec![TAG_ENTITY, 42]);
        let large = ContainerTarget::Entity { id: 100_000 };
        assert_eq!(large.to_bytes().len(), 1 + 3);
        for target in [small, large, ContainerTarget::Entity { id: -1 }] {
            let bytes = target.to_bytes();
            let (read, used) = ContainerTarget::read(&bytes).expect("the target reads back");
            assert_eq!(read, target);
            assert_eq!(used, bytes.len());
        }
    }

    #[test]
    fn an_item_target_round_trips_both_hands() {
        for hand in [Hand::Main, Hand::Off] {
            let target = ContainerTarget::Item { hand };
            let bytes = target.to_bytes();
            assert_eq!(bytes.len(), 2);
            let (read, used) = ContainerTarget::read(&bytes).expect("the target reads back");
            assert_eq!(read, target);
            assert_eq!(used, 2);
        }
    }

    #[test]
    fn a_providers_own_data_can_follow_the_target() {
        let mut bytes = ContainerTarget::Item { hand: Hand::Off }.to_bytes();
        bytes.extend_from_slice(&[9, 9, 9]);
        let (read, used) = ContainerTarget::read(&bytes).expect("the target reads back");
        assert_eq!(read, ContainerTarget::Item { hand: Hand::Off });
        assert_eq!(&bytes[used..], &[9, 9, 9]);
    }

    #[test]
    fn a_truncated_or_unknown_opening_is_refused_rather_than_guessed() {
        assert_eq!(ContainerTarget::read(&[]), Err(OpeningError::Truncated));
        assert_eq!(
            ContainerTarget::read(&[TAG_TILE, 0, 0, 0]),
            Err(OpeningError::Truncated)
        );
        assert_eq!(
            ContainerTarget::read(&[TAG_ITEM]),
            Err(OpeningError::Truncated)
        );
        assert_eq!(
            ContainerTarget::read(&[TAG_ITEM, 2]),
            Err(OpeningError::InvalidValue)
        );
        assert_eq!(
            ContainerTarget::read(&[7, 1, 2]),
            Err(OpeningError::UnknownTag(7))
        );
        // A varint whose continuation bits never end.
        assert_eq!(
            ContainerTarget::read(&[TAG_ENTITY, 0x80, 0x80]),
            Err(OpeningError::Truncated)
        );
    }

    #[test]
    fn a_type_only_accepts_the_target_kind_it_opens_on() {
        let tile = ContainerType {
            id: "mekanism:factory",
            target: ContainerTargetKind::Tile,
            slots: 14,
            player_inventory: true,
            data_slots: 4,
        };
        assert!(tile.accepts(ContainerTarget::Tile { pos: [0, 0, 0] }));
        assert!(!tile.accepts(ContainerTarget::Entity { id: 1 }));
        assert!(!tile.accepts(ContainerTarget::Item { hand: Hand::Main }));
        let none = ContainerType {
            target: ContainerTargetKind::None,
            ..tile
        };
        assert!(none.accepts(ContainerTarget::Entity { id: 1 }));
    }
}
