// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The mod's chemical tags, read once per load (`MekanismAPI.CHEMICAL_REGISTRY`'s tags).
//!
//! Mekanism's chemical ingredients are mostly tags (`#mekanism:water_vapor`,
//! `#mekanism:bio`, `#mekanism:colorable/*`), and chemicals are Mekanism's own registry — there is
//! no vanilla tag kind for them. The mod declares `mekanism:chemical` as a datapack registry
//! (package B3, `DatapackRegister::declare_chemicals`), so the engine reads
//! `data/<namespace>/tags/mekanism/chemical/*.json` like any other registry's tags and answers them
//! through `Tags::registry_tag`, a data pack's additions included.
//!
//! This module turns that into the [`ChemicalTagTable`] the ingredient parsers take, once per
//! load, before the recipes are read. Java resolves the same tags from its registry through
//! `HolderSet`s; the port's table is the same member list, resolved one step earlier.
//!
//! A tag that resolved to nothing stays in the table as an empty member list (a pack emptied it),
//! and a tag the engine has no definition for is absent — both are what an ingredient reports
//! through `missing_tags`, which is Java's "Empty tag:" log.

use mekanism_recipes::ChemicalTagTable;
use mod_api::prelude::TagsHost;
use mod_api::{Identifier, TagMembers};

/// The datapack registry the mod's chemicals live in (`Mekanism.MODID` + `"chemical"`).
pub const CHEMICAL_REGISTRY: &str = "mekanism:chemical";

/// Every bound `mekanism:chemical` tag, as the chemical tags a recipe may name.
///
/// Reads the tag names once (`Tags::registry_tag_names`) and each one's members in vanilla's
/// order. An unavailable tag table (no world yet, or a client that has not received the
/// registry's tags) yields an empty table, and every chemical tag ingredient then reports its tag
/// missing — the same answer Java gives with no data loaded, and the reason this is called on
/// `tags_updated` rather than at registration.
pub fn chemical_tags<H: TagsHost + ?Sized>(host: &H) -> ChemicalTagTable {
    let mut table = ChemicalTagTable::new();
    let Ok(registry) = Identifier::parse(CHEMICAL_REGISTRY) else {
        return table;
    };
    let tags = host.tags();
    let Some(names) = tags.registry_tag_names(&registry) else {
        log::debug!(
            "mekanism: the {CHEMICAL_REGISTRY} tag table is not loaded yet; chemical tag ingredients will report their tags missing"
        );
        return table;
    };
    for name in names {
        match tags.registry_tag(&registry, &name) {
            TagMembers::Members(members) => table.define(
                name.as_str(),
                members.iter().map(|member| member.as_str().to_owned()),
            ),
            TagMembers::Missing => {
                // Bound and empty: an entry that resolved to nothing, which the ingredient layer
                // reports as a missing tag.
                table.define(name.as_str(), []);
            }
            // `TagMembers` is non-exhaustive; anything else means "not readable now".
            _ => {}
        }
    }
    table
}
