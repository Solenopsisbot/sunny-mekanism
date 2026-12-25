// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The registries and tag tables a recipe file is resolved against after the data load.
//!
//! A recipe's `decode` runs during the load and has no `Host`
//! (`docs/recipes.md` §3.4), so the port builds its recipes in a second stage: the engine
//! publishes each file's JSON through `Host::recipes_of_type` and package B7's recipe table
//! reads it once per load. That read needs four things from the game — item ids, fluid ids, the
//! item stack a template names, and the members of a `#tag` — and one thing the mod API has no
//! source for: a chemical's `#tag`, which lives in the mod's own registry
//! (`MekanismAPI.CHEMICAL_REGISTRY`) and is not a vanilla registry with a tag lookup
//! ([`docs/gaps/port-b5b.md`]).
//!
//! [`RecipeContext`] is that seam, and it is injected rather than reached for: production passes
//! [`HostContext`] (the host's registries plus the mod's own chemical tags), a unit test passes
//! its own double. Matching stays self-contained — [`InputIngredient`](crate::InputIngredient)
//! tests a stack without a host — so every `#tag` is resolved once, here, at parse time, exactly
//! as vanilla's `Ingredient` holds its resolved candidate set.

use crate::json::{self, RecipeJsonError};
use mekanism_api::chemical::ChemicalResource;
use mod_api::prelude::{BlockStatesHost, ItemsHost, RecipesHost, TagsHost};
use mod_api::serde_json::Value;
use mod_api::{
    FluidKey, FluidStack, Host, Identifier, Ingredient, IngredientKeysError, ItemKey, ItemStack,
    Recipe, ReloadContext, SizedFluidIngredient, TagKey, TagMembers, Tags,
};
use std::sync::Arc;

/// The registries, stacks and tag tables one recipe file is resolved against
/// (`docs/recipes.md` §3.4, the `publish` stage).
pub trait RecipeContext {
    /// The item `id` names, or `None` for an id the game does not know. A bare id is
    /// `minecraft:`'s, as vanilla reads it.
    fn item_key(&self, id: &str) -> Option<ItemKey>;

    /// The fluid `id` names (`Host::fluid_key`).
    fn fluid_key(&self, id: &str) -> Option<FluidKey>;

    /// The item stack a recipe's output template names (`ItemStackTemplate.CODEC`).
    fn item_stack(&self, value: &Value) -> Result<ItemStack, RecipeJsonError>;

    /// The fluid stack a recipe's output template names (`FluidStackTemplate.MAP_CODEC`).
    fn fluid_stack(&self, value: &Value) -> Result<FluidStack, RecipeJsonError>;

    /// Decode a sized ingredient using this recipe generation's fluid registry and tags.
    fn fluid_ingredient(&self, _value: &Value) -> Result<SizedFluidIngredient, RecipeJsonError> {
        Err(RecipeJsonError::invalid(
            "ingredient",
            "this recipe context cannot resolve fluid ingredients",
        ))
    }

    /// The items an engine-resolved ingredient accepts, exactly as the load bound it
    /// (`ReloadContext::recipe_ingredient_item_keys`). A custom predicate cannot be listed.
    fn ingredient_items(
        &self,
        _ingredient: &Ingredient,
    ) -> Result<Vec<ItemKey>, IngredientKeysError> {
        Err(IngredientKeysError::UnknownItem)
    }

    /// The items item tag `#name` holds, or `None` when the tag is not bound (or the tag table
    /// is not loaded). An empty tag is `Some([])`.
    fn item_tag(&self, name: &str) -> Option<Vec<ItemKey>>;

    /// The fluids fluid tag `#name` holds, or `None` when the tag is not bound.
    fn fluid_tag(&self, name: &str) -> Option<Vec<FluidKey>>;

    /// The chemicals chemical tag `#name` holds, or `None` when the tag is not bound.
    ///
    /// Mekanism's own registry, not vanilla's: the mod API has no chemical tag lookup yet
    /// ([`docs/gaps/port-b5b.md`]), so the mod supplies the table
    /// ([`ChemicalTagTable`]).
    fn chemical_tag(&self, name: &str) -> Option<Vec<ChemicalResource>> {
        let _ = name;
        None
    }

    /// The chemical `id` names, or `None` for an unknown id or `mekanism:empty`. A chemical is
    /// an id with no components, so no registry lookup is needed.
    fn chemical(&self, id: &str) -> Option<ChemicalResource> {
        ChemicalResource::parse(&namespaced(id))
    }
}

/// A tag id as a recipe file names it: the text after the `#`, with any stray `#` removed.
pub fn tag_name(name: &str) -> String {
    name.strip_prefix('#').unwrap_or(name).to_owned()
}

/// `minecraft:` in front of a bare id, as vanilla reads `"stone"`.
pub fn namespaced(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

/// A mod's own chemical tags: the `#mekanism:…` names its data files define, over the
/// chemical ids they list.
///
/// The mod API has no chemical registry and so no chemical tag lookup
/// ([`docs/gaps/port-b5b.md`]); Mekanism's chemical tags (`#mekanism:water_vapor`,
/// `#mekanism:refined_obsidian`, `#mekanism:carbon`, …) are read from the mod's own
/// `data/mekanism/tags/chemical/*.json` once per load and kept here, and
/// [`HostContext::with_chemical_tags`] hands them to the ingredient parsers. A tag that no file
/// defines is absent, which the ingredient reports through
/// [`InputIngredient::missing_tags`](crate::InputIngredient::missing_tags).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChemicalTagTable {
    tags: std::collections::HashMap<String, Vec<ChemicalResource>>,
}

impl ChemicalTagTable {
    /// An empty table: no chemical tag is bound, so every `#mekanism:…` chemical tag is
    /// reported missing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Defines tag `name` (without `#`) as the chemical `ids` it lists, in file order.
    ///
    /// Ids are `mekanism:hydrogen`-style; one the port cannot parse (`mekanism:empty`, or a
    /// malformed id) is left out, which leaves the tag fewer members rather than refusing the
    /// load. Call once per tag the mod's data defines.
    pub fn define(&mut self, name: impl AsRef<str>, ids: impl IntoIterator<Item = String>) {
        let members = ids
            .into_iter()
            .filter_map(|id| ChemicalResource::parse(&namespaced(&id)))
            .collect();
        self.tags.insert(tag_name(name.as_ref()), members);
    }

    /// The members of tag `name`, or `None` when no definition names it. `name` is the tag id as
    /// a recipe writes it (`mekanism:water_vapor`, with or without the leading `#`).
    pub fn members(&self, name: &str) -> Option<&[ChemicalResource]> {
        self.tags.get(&tag_name(name)).map(Vec::as_slice)
    }

    /// How many tags the table defines.
    pub fn len(&self) -> usize {
        self.tags.len()
    }

    /// Whether the table defines no tag at all.
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }
}

/// What the recipe readers ask of the game: the parts of the mod API a machine's `Host` and a
/// reload hook's `ReloadContext` both answer (`tags_updated` passes one, package P18).
///
/// One decoder serves the machine tick's host and the publication hook's context. A reload
/// context's inherited `RecipesHost` has more reads than a recipe load needs — a player's known
/// recipes and a book category take `&mut self` — so this seam names exactly the reads the
/// parsers make instead of requiring the whole area.
pub trait RecipeHost: TagsHost + BlockStatesHost {
    /// The recipes of type `kind`, in file order (`RecipesHost::recipes_of_type`).
    fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]>;

    /// The stack a recipe's output template names (`RecipesHost::recipe_result`).
    fn recipe_result(&self, json: &str) -> Result<Option<ItemStack>, mod_api::RecipeJsonError>;

    /// The sized fluid ingredient a recipe names (`RecipesHost::recipe_fluid_ingredient`).
    fn recipe_fluid_ingredient(
        &self,
        json: &str,
    ) -> Result<Option<SizedFluidIngredient>, mod_api::RecipeJsonError>;

    /// `ItemsHost::item_key` / `ReloadContext::item_key`.
    fn recipe_item_key(&self, id: &Identifier) -> Option<ItemKey>;

    /// `Ingredient::item_keys` / `ReloadContext::recipe_ingredient_item_keys`.
    fn ingredient_items(
        &self,
        ingredient: &Ingredient,
    ) -> Result<Arc<[ItemKey]>, IngredientKeysError>;
}

/// Every host type answers the recipe reads from its own area methods. The bound is `Sized`
/// because `Ingredient::item_keys` takes the host as a `&dyn Host`; code that already holds a
/// `&dyn Host` (a client hook's `&dyn ClientHost` coerces to one) uses the object impl below.
impl<T: Host> RecipeHost for T {
    fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
        RecipesHost::recipes_of_type(self, kind)
    }

    fn recipe_result(&self, json: &str) -> Result<Option<ItemStack>, mod_api::RecipeJsonError> {
        RecipesHost::recipe_result(self, json)
    }

    fn recipe_fluid_ingredient(
        &self,
        json: &str,
    ) -> Result<Option<SizedFluidIngredient>, mod_api::RecipeJsonError> {
        RecipesHost::recipe_fluid_ingredient(self, json)
    }

    fn recipe_item_key(&self, id: &Identifier) -> Option<ItemKey> {
        ItemsHost::item_key(self, id)
    }

    fn ingredient_items(
        &self,
        ingredient: &Ingredient,
    ) -> Result<Arc<[ItemKey]>, IngredientKeysError> {
        ingredient.item_keys(self)
    }
}

/// The trait object a caller already holds (`&dyn Host`, which a `&dyn ClientHost` coerces to), so
/// `HostContext` can be built from a host it only knows by its object.
impl RecipeHost for dyn Host + '_ {
    fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
        RecipesHost::recipes_of_type(self, kind)
    }

    fn recipe_result(&self, json: &str) -> Result<Option<ItemStack>, mod_api::RecipeJsonError> {
        RecipesHost::recipe_result(self, json)
    }

    fn recipe_fluid_ingredient(
        &self,
        json: &str,
    ) -> Result<Option<SizedFluidIngredient>, mod_api::RecipeJsonError> {
        RecipesHost::recipe_fluid_ingredient(self, json)
    }

    fn recipe_item_key(&self, id: &Identifier) -> Option<ItemKey> {
        ItemsHost::item_key(self, id)
    }

    fn ingredient_items(
        &self,
        ingredient: &Ingredient,
    ) -> Result<Arc<[ItemKey]>, IngredientKeysError> {
        ingredient.item_keys(self)
    }
}

/// A reload hook's context as the recipe readers' host. A local type, because `Host` and
/// `ReloadContext` are siblings: neither is the other's supertrait.
pub struct ReloadRecipeHost<'a>(pub &'a dyn ReloadContext);

impl TagsHost for ReloadRecipeHost<'_> {
    fn tags(&self) -> &dyn Tags {
        TagsHost::tags(self.0)
    }
}

impl BlockStatesHost for ReloadRecipeHost<'_> {
    fn fluid_key(&self, id: &str) -> Option<FluidKey> {
        BlockStatesHost::fluid_key(self.0, id)
    }
}

impl RecipeHost for ReloadRecipeHost<'_> {
    fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
        RecipesHost::recipes_of_type(self.0, kind)
    }

    fn recipe_result(&self, json: &str) -> Result<Option<ItemStack>, mod_api::RecipeJsonError> {
        RecipesHost::recipe_result(self.0, json)
    }

    fn recipe_fluid_ingredient(
        &self,
        json: &str,
    ) -> Result<Option<SizedFluidIngredient>, mod_api::RecipeJsonError> {
        RecipesHost::recipe_fluid_ingredient(self.0, json)
    }

    fn recipe_item_key(&self, id: &Identifier) -> Option<ItemKey> {
        ReloadContext::item_key(self.0, id)
    }

    fn ingredient_items(
        &self,
        ingredient: &Ingredient,
    ) -> Result<Arc<[ItemKey]>, IngredientKeysError> {
        self.0.recipe_ingredient_item_keys(ingredient)
    }
}

/// The host's registries and tags, plus the mod's own chemical tags.
///
/// Built once per recipe load and passed to each recipe's parser.
///
/// `H` is kept as the caller's own type (a host, or the reload context's [`ReloadRecipeHost`])
/// rather than erased to `&dyn RecipeHost`: a `&dyn Host` passed here stays a `&dyn Host`, which
/// is what the recipe reads are declared on.
pub struct HostContext<'a, H: RecipeHost + ?Sized> {
    host: &'a H,
    chemical_tags: Option<&'a ChemicalTagTable>,
}

impl<'a, H: RecipeHost + ?Sized> HostContext<'a, H> {
    /// The host's registries and item/fluid tags. Chemical tags resolve to nothing, so an
    /// ingredient naming one reports it missing.
    pub fn new(host: &'a H) -> Self {
        Self {
            host,
            chemical_tags: None,
        }
    }

    /// The host, with the mod's own chemical tag table.
    pub fn with_chemical_tags(host: &'a H, chemical_tags: &'a ChemicalTagTable) -> Self {
        Self {
            host,
            chemical_tags: Some(chemical_tags),
        }
    }

    /// A tag key for `#name` bound to registry `K`, when the tag table is loaded.
    fn tag_key<K>(&self, name: &str) -> Option<TagKey<K>> {
        let id = Identifier::parse(&namespaced(name))
            .inspect_err(|error| log::error!("Invalid recipe identifier {name}: {error:?}"))
            .ok()?;
        self.host.tags().key(&id).map(TagKey::typed)
    }
}

impl<H: RecipeHost + ?Sized> RecipeContext for HostContext<'_, H> {
    fn item_key(&self, id: &str) -> Option<ItemKey> {
        let id = Identifier::parse(&namespaced(id))
            .inspect_err(|error| log::error!("Invalid recipe identifier {id}: {error:?}"))
            .ok()?;
        self.host.recipe_item_key(&id)
    }

    fn ingredient_items(
        &self,
        ingredient: &Ingredient,
    ) -> Result<Vec<ItemKey>, IngredientKeysError> {
        Ok(self.host.ingredient_items(ingredient)?.to_vec())
    }

    fn fluid_key(&self, id: &str) -> Option<FluidKey> {
        self.host.fluid_key(&namespaced(id))
    }

    fn item_stack(&self, value: &Value) -> Result<ItemStack, RecipeJsonError> {
        json::item_stack(self.host, "output", value)
    }

    fn fluid_stack(&self, value: &Value) -> Result<FluidStack, RecipeJsonError> {
        json::fluid_stack(self.host, "output", value)
    }

    fn fluid_ingredient(&self, value: &Value) -> Result<SizedFluidIngredient, RecipeJsonError> {
        self.host
            .recipe_fluid_ingredient(&value.to_string())
            .map_err(|error| RecipeJsonError::invalid("ingredient", format!("{error:?}")))?
            .ok_or_else(|| {
                RecipeJsonError::invalid(
                    "ingredient",
                    format!("invalid or unresolved fluid ingredient {value}"),
                )
            })
    }

    fn item_tag(&self, name: &str) -> Option<Vec<ItemKey>> {
        let key: TagKey<ItemKey> = self.tag_key(name)?;
        match Tags::items(self.host.tags(), key) {
            TagMembers::Members(items) => Some(items),
            _ => None,
        }
    }

    fn fluid_tag(&self, name: &str) -> Option<Vec<FluidKey>> {
        let key: TagKey<FluidKey> = self.tag_key(name)?;
        match Tags::fluids(self.host.tags(), key) {
            TagMembers::Members(fluids) => Some(fluids),
            _ => None,
        }
    }

    fn chemical_tag(&self, name: &str) -> Option<Vec<ChemicalResource>> {
        self.chemical_tags?.members(name).map(<[_]>::to_vec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_id_reads_as_minecraft() {
        assert_eq!(namespaced("stone"), "minecraft:stone");
        assert_eq!(namespaced("mekanism:hydrogen"), "mekanism:hydrogen");
    }

    #[test]
    fn the_chemical_tag_table_keeps_the_members_it_knows() {
        let mut table = ChemicalTagTable::new();
        assert!(table.is_empty());
        // `data/mekanism/tags/chemical/water_vapor.json`'s two members.
        table.define("mekanism:water_vapor", ["mekanism:water_vapor".to_owned()]);
        // `data/mekanism/tags/chemical/bio.json`: two ids, one of which the port cannot be a
        // resource (`mekanism:empty` is the empty chemical) and so is left out.
        table.define(
            "mekanism:bio",
            ["mekanism:bio".to_owned(), "mekanism:empty".to_owned()],
        );
        assert_eq!(table.len(), 2);
        let water_vapor = ChemicalResource::parse("mekanism:water_vapor").unwrap();
        assert_eq!(
            table.members("mekanism:water_vapor"),
            Some(&[water_vapor][..])
        );
        // The leading `#` a file may write is not part of the name.
        assert!(table.members("#mekanism:water_vapor").is_some());
        assert_eq!(table.members("mekanism:bio").unwrap().len(), 1);
        assert_eq!(table.members("mekanism:carbon"), None);
    }

    #[test]
    fn a_context_without_chemical_tags_reports_every_chemical_tag_missing() {
        // `HostContext::new` holds no table, so the injected lookup answers nothing: the
        // ingredient layer records the tag as missing instead of matching.
        struct NoTags;
        impl RecipeContext for NoTags {
            fn item_key(&self, _: &str) -> Option<ItemKey> {
                None
            }
            fn fluid_key(&self, _: &str) -> Option<FluidKey> {
                None
            }
            fn item_stack(&self, _: &Value) -> Result<ItemStack, RecipeJsonError> {
                Err(RecipeJsonError::invalid("output", "no registry"))
            }
            fn fluid_stack(&self, _: &Value) -> Result<FluidStack, RecipeJsonError> {
                Err(RecipeJsonError::invalid("output", "no registry"))
            }
            fn item_tag(&self, _: &str) -> Option<Vec<ItemKey>> {
                None
            }
            fn fluid_tag(&self, _: &str) -> Option<Vec<FluidKey>> {
                None
            }
        }
        assert_eq!(NoTags.chemical_tag("water_vapor"), None);
        assert_eq!(
            NoTags.chemical("mekanism:hydrogen"),
            ChemicalResource::parse("mekanism:hydrogen")
        );
        // `mekanism:empty` is not a resource.
        assert_eq!(NoTags.chemical("mekanism:empty"), None);
    }
}
