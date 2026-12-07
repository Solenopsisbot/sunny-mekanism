// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The tags Mekanism Generators ships (`mekanism.generators.common.GeneratorTags`).
//!
//! Java's `BlockItemTagId` names one id in both the block and the item registry; here a
//! [`BlockItemTag`] carries the two typed descriptors. The fluid and chemical tags are lives
//! beside them. The block/item tags drive `BuildCommand`'s structure pieces and the recipe
//! viewer; the fluid and chemical ones are what the generators' tanks accept.

use mekanism_api::tags::TagId;
use mod_api::{BlockKey, ItemKey};

/// One tag that is both a block tag and an item tag (`BlockItemTagId.create(tag, tag)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockItemTag {
    /// The block-registry descriptor (`minecraft:block`).
    pub block: TagId<BlockKey>,
    /// The item-registry descriptor (`minecraft:item`).
    pub item: TagId<ItemKey>,
}

impl BlockItemTag {
    const fn new(id: &'static str) -> Self {
        Self {
            block: TagId::new("minecraft:block", id),
            item: TagId::new("minecraft:item", id),
        }
    }

    /// The shared id both registries carry.
    pub const fn id(self) -> &'static str {
        self.block.id()
    }
}

/// `GeneratorTags.BlockItems`.
pub mod block_items {
    use super::BlockItemTag;

    /// `mekanismgenerators:structures/turbine`: the turbine's structural blocks.
    pub const STRUCTURES_TURBINE: BlockItemTag =
        BlockItemTag::new("mekanismgenerators:structures/turbine");
    /// `mekanismgenerators:structures/reactors`: both reactors' structural blocks.
    pub const STRUCTURES_REACTORS: BlockItemTag =
        BlockItemTag::new("mekanismgenerators:structures/reactors");
    /// `mekanismgenerators:structures/reactors/fission`.
    pub const STRUCTURES_FISSION: BlockItemTag =
        BlockItemTag::new("mekanismgenerators:structures/reactors/fission");
    /// `mekanismgenerators:structures/reactors/fusion`.
    pub const STRUCTURES_FUSION: BlockItemTag =
        BlockItemTag::new("mekanismgenerators:structures/reactors/fusion");

    /// The four structure tags, in `GeneratorTags.BlockItems`' order.
    pub const ALL: [BlockItemTag; 4] = [
        STRUCTURES_TURBINE,
        STRUCTURES_REACTORS,
        STRUCTURES_FISSION,
        STRUCTURES_FUSION,
    ];
}

/// `GeneratorTags.Fluids`: the conventional (`c:`) fluid tags the module's tanks read.
pub mod fluids {
    use super::TagId;
    use mod_api::FluidKey;

    /// `c:bioethanol`.
    pub const BIOETHANOL: TagId<FluidKey> = TagId::new("minecraft:fluid", "c:bioethanol");
    /// `minecraft:lava`, the tag `FluidTags.LAVA` names (vanilla's own fluid tag).
    pub const LAVA: TagId<FluidKey> = TagId::new("minecraft:fluid", "minecraft:lava");
    /// `c:deuterium`.
    pub const DEUTERIUM: TagId<FluidKey> = TagId::new("minecraft:fluid", "c:deuterium");
    /// `c:fusion_fuel`.
    pub const FUSION_FUEL: TagId<FluidKey> = TagId::new("minecraft:fluid", "c:fusion_fuel");
    /// `c:tritium`.
    pub const TRITIUM: TagId<FluidKey> = TagId::new("minecraft:fluid", "c:tritium");

    /// The four fluid tags, in `GeneratorTags.Fluids`' order.
    pub const ALL: [TagId<FluidKey>; 4] = [BIOETHANOL, DEUTERIUM, FUSION_FUEL, TRITIUM];
}

/// `GeneratorTags.Chemicals`: the `mekanismgenerators:` chemical tags the module's tanks read.
pub mod chemicals {
    use super::TagId;
    use mekanism_api::chemical::ChemicalResource;

    /// `mekanismgenerators:deuterium`.
    pub const DEUTERIUM: TagId<ChemicalResource> =
        TagId::new("mekanism:chemical", "mekanismgenerators:deuterium");
    /// `mekanismgenerators:tritium`.
    pub const TRITIUM: TagId<ChemicalResource> =
        TagId::new("mekanism:chemical", "mekanismgenerators:tritium");
    /// `mekanismgenerators:fusion_fuel`.
    pub const FUSION_FUEL: TagId<ChemicalResource> =
        TagId::new("mekanism:chemical", "mekanismgenerators:fusion_fuel");

    /// The three chemical tags, in `GeneratorTags.Chemicals`' order.
    pub const ALL: [TagId<ChemicalResource>; 3] = [DEUTERIUM, TRITIUM, FUSION_FUEL];
}

/// The `mekanismgenerators:no_wind` dimension-type tag. Mekanism's wind generator reads the core
/// mod's `c:no_wind` instead ([`NO_WIND`]); this constant is the module's own name kept for the
/// data files that also carry it.
pub const NO_WIND_DIMENSION_TAG: &str = "mekanismgenerators:no_wind";

/// The core mod's `c:no_wind` dimension-type tag, which a dimension without wind carries
/// (`MekanismAPITags.DimensionTypes.NO_WIND`).
pub const NO_WIND: mekanism_api::tags::TagId<mekanism_api::tags::DimensionTypeTag> =
    mekanism_api::tags::dimension_types::NO_WIND;

/// The `c:fuels/bio` item tag (`MekanismTags.Items.FUELS_BIO`), accepted by the bio generator.
pub const BIO_FUEL_TAG: &str = "c:fuels/bio";

/// The `c:fuels/bio/block` item tag (`MekanismTags.Items.FUELS_BLOCK_BIO`), worth nine items.
pub const BIO_FUEL_BLOCK_TAG: &str = "c:fuels/bio/block";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_carry_the_generators_namespace_or_the_convention() {
        assert_eq!(
            block_items::STRUCTURES_TURBINE.id(),
            "mekanismgenerators:structures/turbine"
        );
        assert_eq!(fluids::BIOETHANOL.id(), "c:bioethanol");
        assert_eq!(fluids::BIOETHANOL.registry(), "minecraft:fluid");
        assert_eq!(chemicals::DEUTERIUM.registry(), "mekanism:chemical");
        assert_eq!(
            chemicals::FUSION_FUEL.id(),
            "mekanismgenerators:fusion_fuel"
        );
        // A block/item tag names the same id in both registries, as `BlockItemTagId` does.
        assert_eq!(
            block_items::STRUCTURES_REACTORS.block.id(),
            block_items::STRUCTURES_REACTORS.item.id()
        );
    }
}
