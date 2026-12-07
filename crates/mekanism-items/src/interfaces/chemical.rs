// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `IChemicalItem`: an item a new stack is filled with a fixed chemical.

use mekanism_api::chemical::ChemicalResource;
use mod_api::{Identifier, ResourceHandler, ServerHost};

/// An item whose creative-tab variant carries a fixed chemical (`IChemicalItem`).
///
/// Java's `IChemicalItem` is a `@FunctionalInterface` over `getChemicalType()` with a default
/// `hasChemical` and a default creative-tab filler (`addItems` → `ContainerType.CHEMICAL
/// .getFilledVariant`). The filler needs package A9's chemical container type and the creative-tab
/// hook, so the trait here carries only the facts, and [`filled_variant`] says what to create.
pub trait ChemicalItem: Send + Sync {
    /// The chemical a new stack is filled with (`getChemicalType`), as a registry id.
    fn chemical_type(&self) -> &'static str;

    /// Whether any chemical tank of this item's stack holds [`Self::chemical_type`]
    /// (`IChemicalItem.hasChemical`).
    fn has_chemical(
        &self,
        host: &mut dyn ServerHost,
        handler: &dyn ResourceHandler<ChemicalResource>,
    ) -> bool {
        has_chemical_of_type(host, handler, self.chemical_type())
    }
}

/// Whether any tank of `handler` holds `chemical` (`ChemicalUtils.hasChemicalOfType`).
pub fn has_chemical_of_type(
    host: &mut dyn ServerHost,
    handler: &dyn ResourceHandler<ChemicalResource>,
    chemical: &str,
) -> bool {
    // `ChemicalUtils.hasChemicalOfType(ItemAccess, ResourceKey<Chemical>)` walks every index and
    // compares the resource's id, so an item with the chemical in one tank out of several answers
    // `true`.
    let Ok(id) = Identifier::parse(chemical) else {
        return false;
    };
    (0..handler.size(host)).any(|index| {
        handler
            .resource(host, index)
            .is_some_and(|resource| resource.id() == &id)
    })
}
