// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemHazmatSuitArmor`: the four-piece hazmat suit.
//!
//! The suit is the only armour Mekanism gives a radiation-shielding *item capability* to
//! (`RadiationShieldingHandler.create(getShieldingByArmor(armorType))`), and it takes no
//! enchantments at all: it sets no `minecraft:enchantable`, which
//! [`SpecialArmor::supports_enchantment`](crate::gear::special_armor::SpecialArmor::supports_enchantment)
//! turns into a refusal.

use crate::declar::{ArmorPiece, declare, equippable};
use mekanism_api::radiation::capability::{RADIATION_SHIELDING, RadiationShielding};
use mod_api::{Host, ItemCapabilityKey, Rarity, Registrar};

/// How much of a radiation dose each piece absorbs (`getShieldingByArmor`), in `0.0..=1.0`.
///
/// A full suit adds up to exactly one: 0.25 + 0.4 + 0.2 + 0.15.
pub const fn shielding_by_piece(piece: ArmorPiece) -> f64 {
    match piece {
        ArmorPiece::Helmet => 0.25,
        ArmorPiece::Chestplate => 0.4,
        ArmorPiece::Leggings => 0.2,
        ArmorPiece::Boots => 0.15,
        ArmorPiece::Body => 0.0,
    }
}

/// `MekanismItems.HAZMAT_*`: the item ids and pieces, in registration order.
pub const PIECES: [(&str, ArmorPiece); 4] = [
    ("mekanism:hazmat_mask", ArmorPiece::Helmet),
    ("mekanism:hazmat_gown", ArmorPiece::Chestplate),
    ("mekanism:hazmat_pants", ArmorPiece::Leggings),
    ("mekanism:hazmat_boots", ArmorPiece::Boots),
];

/// The equipment asset every piece draws with (`MekanismEquipmentAssets.HAZMAT`).
pub const ASSET: &str = "mekanism:hazmat";

/// `ItemHazmatSuitArmor`: one piece of the hazmat suit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HazmatSuit {
    /// Which piece this is.
    pub piece: ArmorPiece,
}

impl HazmatSuit {
    /// The suit's helmet (`HAZMAT_MASK`).
    pub const MASK: Self = Self {
        piece: ArmorPiece::Helmet,
    };
    /// The suit's chestplate (`HAZMAT_GOWN`).
    pub const GOWN: Self = Self {
        piece: ArmorPiece::Chestplate,
    };
    /// The suit's leggings (`HAZMAT_PANTS`).
    pub const PANTS: Self = Self {
        piece: ArmorPiece::Leggings,
    };
    /// The suit's boots (`HAZMAT_BOOTS`).
    pub const BOOTS: Self = Self {
        piece: ArmorPiece::Boots,
    };

    /// The four pieces in registration order.
    pub const ALL: [Self; 4] = [Self::MASK, Self::GOWN, Self::PANTS, Self::BOOTS];

    /// The shielding this piece provides (`getShieldingByArmor(armorType)`).
    pub const fn shielding(self) -> f64 {
        shielding_by_piece(self.piece)
    }

    /// The item declaration: one item, uncommon, equippable in this piece's slot, and nothing else
    /// (no `enchantable`, which is what refuses enchantments).
    pub fn declaration(self, id: &str) -> mod_api::Item {
        declare(
            id,
            "minecraft:leather_chestplate",
            Some(1),
            Some(Rarity::Uncommon),
            vec![equippable(self.piece, ASSET)],
        )
    }

    /// Registers this piece's radiation-shielding capability (`attachCapabilities`).
    pub fn register(self, registrar: &mut dyn Registrar) {
        let Some((id, _)) = PIECES
            .iter()
            .find(|(_, piece)| *piece == self.piece)
            .copied()
        else {
            return;
        };
        registrar.item_capability(&HAZMAT_SHIELDING, id, move |_host, _place| {
            Some(Box::new(HazmatShielding {
                ratio: shielding_by_piece(self.piece),
            }))
        });
    }

    /// Registers all four pieces.
    pub fn register_all(registrar: &mut dyn Registrar) {
        for piece in Self::ALL {
            piece.register(registrar);
        }
    }
}

/// The hazmat suit's shielding as an item capability.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HazmatShielding {
    /// The ratio this piece absorbs (`RadiationShieldingHandler.create(ratio)`).
    pub ratio: f64,
}

impl RadiationShielding for HazmatShielding {
    fn radiation_shielding(&self, _host: &dyn Host) -> f64 {
        self.ratio
    }
}

/// The capability key the hazmat suit registers under
/// (`mekanism:radiation_shielding`, the same one [`RADIATION_SHIELDING`] names).
const HAZMAT_SHIELDING: ItemCapabilityKey<dyn RadiationShielding> = RADIATION_SHIELDING;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_suit_shields_a_whole_dose() {
        // `getShieldingByArmor`: 0.25 + 0.4 + 0.2 + 0.15.
        let total: f64 = HazmatSuit::ALL.iter().map(|piece| piece.shielding()).sum();
        assert_eq!(total, 1.0);
        assert_eq!(HazmatSuit::MASK.shielding(), 0.25);
        assert_eq!(HazmatSuit::GOWN.shielding(), 0.4);
        assert_eq!(HazmatSuit::PANTS.shielding(), 0.2);
        assert_eq!(HazmatSuit::BOOTS.shielding(), 0.15);
    }

    #[test]
    fn the_ids_are_mekanism_items_ids() {
        assert_eq!(PIECES[0].0, "mekanism:hazmat_mask");
        assert_eq!(PIECES[1].0, "mekanism:hazmat_gown");
        assert_eq!(PIECES[2].0, "mekanism:hazmat_pants");
        assert_eq!(PIECES[3].0, "mekanism:hazmat_boots");
    }
}
