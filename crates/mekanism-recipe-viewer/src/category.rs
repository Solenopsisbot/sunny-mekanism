// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One recipe-viewer category (`IRecipeViewerRecipeType` and its five Java records).
//!
//! A category is what a viewer lists a recipe type under: an identity, the icon and name its tab
//! shows, the recipe type whose recipes it holds, the machine GUI region it pictures, and the
//! catalysts (workstations) that make its recipes.
//!
//! Java expresses the five kinds of category as five records that differ in which of those fields
//! are real, and gives each a constructor that fills the rest:
//!
//! | Java | Icon | Catalysts | `requiresHolder` | Size |
//! |---|---|---|---|---|
//! | `RVRecipeTypeWrapper` | the machine item | the machine, then the alternatives | `true` | given |
//! | `SimpleRVRecipeType` | a GUI texture | only the alternatives | `true` | given |
//! | `FakeRVRecipeType` | a GUI texture or an item | optionally the icon, then the alternatives | `false` | given |
//! | `VanillaRVRecipeType` | an item | that item, then the alternatives | `true` | `0, 0, 100, 100` |
//! | `RotaryRVRecipeType` | the rotary condensentrator | the rotary condensentrator | `true` | `-3, -12, 170, 64` |
//!
//! The port keeps all five as constructors of one type: the differences are data, and a caller
//! reads the assembled answers, never a class. Java's `recipeClass()` — a reflective way of naming
//! the recipe type — is [`recipe_type`](RvRecipeType::recipe_type).

use mekanism_api::lang::MekanismLang;

/// What a category's tab draws (`icon()` and `iconStack()`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// A registered item (`iconStack()`), drawn as an item.
    Stack(&'static str),
    /// A GUI sprite (`icon()`), drawn from the mod's texture atlas, with an empty icon stack.
    Texture(&'static str),
}

/// One entry of a category's catalyst list (`workstations()`), which is a slot display.
///
/// A plain machine is [`Catalyst::Item`]. A factory expands into several items and has no single
/// slot, so Java builds a composite slot display out of them (`IRecipeViewerRecipeType.asWorkStations`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Catalyst {
    /// One registered item.
    Item(&'static str),
    /// Several items in one slot display (`SlotDisplay.Composite`).
    Composite(&'static [&'static str]),
}

impl Catalyst {
    /// The first item the catalyst shows, for a caller that can draw only one icon: an item's own
    /// id, or a composite's first member.
    pub const fn first_item(self) -> &'static str {
        match self {
            Self::Item(id) => id,
            Self::Composite(items) => items[0],
        }
    }
}

/// What a category is named after (`IHasTextComponent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    /// A translation key ([`MekanismLang`]).
    Lang(MekanismLang),
    /// An item's own name: what Java's `TextComponentUtil.build(item)` shows.
    Item(&'static str),
}

impl Name {
    /// The name's translation key, for a viewer that localizes it itself.
    ///
    /// `None` for an item's name: the game resolves that through the item
    /// (`Host::hover_name`), not through a key here.
    pub const fn lang_key(self) -> Option<&'static str> {
        match self {
            Self::Lang(lang) => Some(lang.key()),
            Self::Item(_) => None,
        }
    }
}

/// The items a factory item expands into in a catalyst slot (`MekanismUtils.compactDisplay`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FactoryDisplays {
    /// The block-item tag holding every factory of the type, when the game has it
    /// (`MekanismTags.BlockItems.FACTORY_SUPPORTED`). Java shows the tag alone when it exists.
    pub tag: Option<&'static str>,
    /// The four factory tiers of the type, shown beside the base item when there is no tag.
    pub tiers: [&'static str; 4],
}

/// `IRecipeViewerRecipeType.asWorkStations`: the catalyst display for each of `items`, expanding
/// a factory into its tag, or into its base item and four tiers.
///
/// `factory` answers the factory a registered item belongs to (`Item`'s `FACTORY_TYPE` component);
/// `None` for an ordinary machine. Only the JEI/EMI adapters need this — no category in
/// [`crate::table`] lists a factory as its catalyst — but it is the rule their category setup was
/// built on, so it stays here rather than in dropped adapter code.
pub fn as_workstations(
    items: &[&'static str],
    factory: impl Fn(&str) -> Option<FactoryDisplays>,
) -> Vec<Catalyst> {
    items
        .iter()
        .map(|item| match factory(item) {
            Some(displays) => match displays.tag {
                // `new SlotDisplay.TagSlotDisplay(tag)`: the tag alone.
                Some(tag) => Catalyst::Composite(tag_slice(tag)),
                // The base item and every tier, in tier order.
                None => {
                    let mut all: [&'static str; 5] = [*item; 5];
                    all[1..].copy_from_slice(&displays.tiers);
                    // A fixed five-entry list: the base item plus `FactoryTier.VALUES`.
                    Catalyst::Composite(leak_five(all))
                }
            },
            None => Catalyst::Item(item),
        })
        .collect()
}

/// A one-entry composite, which a match arm cannot promote to `'static` on its own.
fn tag_slice(tag: &'static str) -> &'static [&'static str] {
    Box::leak(Box::new([tag]))
}

/// The port has no allocation in a `const`, and a composite is a `&'static [&'static str]`; the
/// factory expansion's five entries are interned once per distinct item.
fn leak_five(items: [&'static str; 5]) -> &'static [&'static str] {
    // A factory's expansion is a handful of entries per item and the table is small; a leak is
    // bounded by the number of factory items a mod registers, once per process.
    Box::leak(Box::new(items))
}

/// One recipe-viewer category (the five Java records in one type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RvRecipeType {
    id: &'static str,
    name: Name,
    icon: Icon,
    recipe_type: Option<&'static str>,
    book_type: Option<&'static str>,
    requires_holder: bool,
    x_offset: i32,
    y_offset: i32,
    width: i32,
    height: i32,
    /// The alternatives `asWorkStations` was called with; the icon a wrapper, fake or vanilla
    /// category adds is prepended by [`catalysts`](Self::catalysts), as Java's constructors do.
    alternatives: &'static [Catalyst],
    /// Whether the icon is also a catalyst (Java's `FakeRVRecipeType` `iconIsWorkstation`).
    icon_is_workstation: bool,
}

impl RvRecipeType {
    /// `RVRecipeTypeWrapper`: a machine's own category, whose icon is the machine and whose
    /// catalysts start with it.
    #[allow(clippy::too_many_arguments)]
    pub const fn wrapper(
        id: &'static str,
        recipe_type: &'static str,
        book_type: Option<&'static str>,
        icon: &'static str,
        x_offset: i32,
        y_offset: i32,
        width: i32,
        height: i32,
        alternatives: &'static [Catalyst],
    ) -> Self {
        Self {
            id,
            name: Name::Item(icon),
            icon: Icon::Stack(icon),
            recipe_type: Some(recipe_type),
            book_type,
            requires_holder: true,
            x_offset,
            y_offset,
            width,
            height,
            alternatives,
            icon_is_workstation: true,
        }
    }

    /// `SimpleRVRecipeType`: a category whose tab is a GUI texture and which lists only the
    /// catalysts it is given (the energy and chemical conversion categories).
    #[allow(clippy::too_many_arguments)]
    pub const fn simple(
        id: &'static str,
        recipe_type: &'static str,
        book_type: Option<&'static str>,
        name: MekanismLang,
        texture: &'static str,
        x_offset: i32,
        y_offset: i32,
        width: i32,
        height: i32,
        catalysts: &'static [Catalyst],
    ) -> Self {
        Self {
            id,
            name: Name::Lang(name),
            icon: Icon::Texture(texture),
            recipe_type: Some(recipe_type),
            book_type,
            requires_holder: true,
            x_offset,
            y_offset,
            width,
            height,
            alternatives: catalysts,
            icon_is_workstation: false,
        }
    }

    /// `FakeRVRecipeType`: a category whose recipes are not a recipe type — the boiler's and the
    /// SPS's — so it needs no holder and holds no recipe lookup.
    ///
    /// `icon_is_workstation` is Java's argument of the same name: the boiler's icon (its casing) is
    /// also a catalyst, the SPS's (an antimatter pellet) is not.
    #[allow(clippy::too_many_arguments)]
    pub const fn fake(
        id: &'static str,
        name: MekanismLang,
        icon: Icon,
        x_offset: i32,
        y_offset: i32,
        width: i32,
        height: i32,
        icon_is_workstation: bool,
        alternatives: &'static [Catalyst],
    ) -> Self {
        Self {
            id,
            name: Name::Lang(name),
            icon,
            recipe_type: None,
            book_type: None,
            requires_holder: false,
            x_offset,
            y_offset,
            width,
            height,
            alternatives,
            icon_is_workstation,
        }
    }

    /// `VanillaRVRecipeType`: one of vanilla's own recipe types, at Java's fixed, unused geometry.
    ///
    /// Java names it after the recipe type's `toString` and comments that the value does not
    /// matter; the port names it after the icon item, which a viewer can show.
    #[allow(clippy::too_many_arguments)]
    pub const fn vanilla(
        id: &'static str,
        recipe_type: &'static str,
        icon: &'static str,
        alternatives: &'static [Catalyst],
    ) -> Self {
        Self {
            id,
            name: Name::Item(icon),
            icon: Icon::Stack(icon),
            recipe_type: Some(recipe_type),
            book_type: None,
            requires_holder: true,
            x_offset: 0,
            y_offset: 0,
            width: 100,
            height: 100,
            alternatives,
            icon_is_workstation: true,
        }
    }

    /// `RotaryRVRecipeType`: the rotary condensentrator's two directions, which share one recipe
    /// type and one geometry.
    pub const fn rotary(id: &'static str, name: MekanismLang, icon: &'static str) -> Self {
        Self {
            id,
            name: Name::Lang(name),
            icon: Icon::Stack(icon),
            recipe_type: Some("mekanism:rotary"),
            book_type: Some("mekanism:rotary"),
            requires_holder: true,
            x_offset: -3,
            y_offset: -12,
            width: 170,
            height: 64,
            alternatives: &[],
            icon_is_workstation: true,
        }
    }

    /// The category's identity: its recipe type's id, or the synthetic id a fake category uses
    /// (`id()`).
    pub const fn id(&self) -> &'static str {
        self.id
    }

    /// The recipe type whose recipes this category lists (`recipeClass()` in Java, which names the
    /// type reflectively); `None` for a fake category.
    pub const fn recipe_type(&self) -> Option<&'static str> {
        self.recipe_type
    }

    /// The Mekanism recipe book type this category's recipes are filed under
    /// (`RVRecipeTypeWrapper`'s `BOOK_CATEGORY` parameter), whose categories are the viewer's
    /// sub-tabs. `None` for vanilla recipes and for fake categories.
    pub const fn book_type(&self) -> Option<&'static str> {
        self.book_type
    }

    /// Whether a machine must hold the recipe for the viewer to look it up (`requiresHolder()`).
    pub const fn requires_holder(&self) -> bool {
        self.requires_holder
    }

    /// What the tab draws (`icon()`/`iconStack()`).
    pub const fn icon(&self) -> Icon {
        self.icon
    }

    /// What the tab is called (`IHasTextComponent`).
    pub const fn name(&self) -> Name {
        self.name
    }

    /// The offset that returns the recipe viewer screen to a `0, 0` origin compared to the
    /// machine's GUI (`xOffset()`), almost always negative.
    pub const fn x_offset(&self) -> i32 {
        self.x_offset
    }

    /// [`x_offset`](Self::x_offset)'s vertical counterpart (`yOffset()`).
    pub const fn y_offset(&self) -> i32 {
        self.y_offset
    }

    /// The pictured GUI region's width (`width()`).
    pub const fn width(&self) -> i32 {
        self.width
    }

    /// The pictured GUI region's height (`height()`).
    pub const fn height(&self) -> i32 {
        self.height
    }

    /// The catalysts that make this category's recipes (`workstations()`), in the order Java's
    /// constructors assemble them: the icon first when it is a catalyst, then the alternatives.
    pub fn catalysts(&self) -> Vec<Catalyst> {
        let icon = match self.icon {
            Icon::Stack(item) if self.icon_is_workstation => Some(Catalyst::Item(item)),
            // A texture icon is not an item, and a fake category may say its icon is not a
            // workstation even when it is an item (the SPS's antimatter pellet).
            _ => None,
        };
        let mut all = Vec::with_capacity(self.alternatives.len() + usize::from(icon.is_some()));
        all.extend(icon);
        all.extend_from_slice(self.alternatives);
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `RVRecipeTypeWrapper`'s compact constructor: the icon is a workstation, and the
    /// alternatives follow it (`RVRecipeTypeWrapper.java:31-37`).
    #[test]
    fn a_wrapper_category_puts_its_machine_first() {
        let category = RvRecipeType::wrapper(
            "mekanism:smelting",
            "mekanism:smelting",
            Some("mekanism:smelting"),
            "mekanism:energized_smelter",
            -28,
            -16,
            144,
            54,
            &[Catalyst::Item("mekanism:robit")],
        );
        assert_eq!(
            category.catalysts(),
            vec![
                Catalyst::Item("mekanism:energized_smelter"),
                Catalyst::Item("mekanism:robit"),
            ]
        );
    }

    /// `SimpleRVRecipeType`: the icon is a texture, so the catalysts are exactly the ones given —
    /// the energy conversion category lists its four cubes as one composite and nothing else.
    #[test]
    fn a_simple_category_lists_only_its_own_catalysts() {
        let category = RvRecipeType::simple(
            "mekanism:energy_conversion",
            "mekanism:energy_conversion",
            None,
            MekanismLang::ConversionEnergy,
            "mekanism:transmission/energy",
            -20,
            -12,
            132,
            62,
            &[Catalyst::Composite(&[
                "mekanism:basic_energy_cube",
                "mekanism:advanced_energy_cube",
                "mekanism:elite_energy_cube",
                "mekanism:ultimate_energy_cube",
            ])],
        );
        assert_eq!(
            category.icon(),
            Icon::Texture("mekanism:transmission/energy")
        );
        assert_eq!(
            category.catalysts(),
            vec![Catalyst::Composite(&[
                "mekanism:basic_energy_cube",
                "mekanism:advanced_energy_cube",
                "mekanism:elite_energy_cube",
                "mekanism:ultimate_energy_cube",
            ])]
        );
        assert!(category.requires_holder());
    }

    /// `FakeRVRecipeType`'s two-argument constructors: the icon is a workstation only when Java
    /// says so. The boiler's casing is one (`FakeRVRecipeType.java:24-27`), the SPS's antimatter
    /// pellet is not (`RecipeViewerRecipeType.java:144`).
    #[test]
    fn a_fake_category_adds_its_icon_only_when_it_is_a_workstation() {
        let casing_included = RvRecipeType::fake(
            "mekanism:boiler_casing",
            MekanismLang::Boiler,
            Icon::Stack("mekanism:boiler_casing"),
            -6,
            -13,
            180,
            60,
            true,
            &[Catalyst::Item("mekanism:boiler_valve")],
        );
        let pellet_excluded = RvRecipeType::fake(
            "mekanism:sps_casing",
            MekanismLang::Sps,
            Icon::Stack("mekanism:antimatter_pellet"),
            -3,
            -12,
            168,
            74,
            false,
            &[Catalyst::Item("mekanism:sps_casing")],
        );
        assert_eq!(
            casing_included.catalysts(),
            vec![
                Catalyst::Item("mekanism:boiler_casing"),
                Catalyst::Item("mekanism:boiler_valve"),
            ]
        );
        assert_eq!(
            pellet_excluded.catalysts(),
            vec![Catalyst::Item("mekanism:sps_casing")]
        );
        assert!(!casing_included.requires_holder());
        assert!(!pellet_excluded.requires_holder());
    }

    /// `VanillaRVRecipeType`: the geometry is Java's constant, unused values (`0, 0, 100, 100`),
    /// and the icon item is the first catalyst (`VanillaRVRecipeType.java:44-63`).
    #[test]
    fn a_vanilla_category_uses_the_constant_geometry() {
        let category = RvRecipeType::vanilla(
            "minecraft:crafting",
            "minecraft:crafting",
            "minecraft:crafting_table",
            &[
                Catalyst::Item("mekanism:formulaic_assemblicator"),
                Catalyst::Item("mekanism:robit"),
            ],
        );
        assert_eq!(
            (
                category.x_offset(),
                category.y_offset(),
                category.width(),
                category.height()
            ),
            (0, 0, 100, 100)
        );
        assert_eq!(
            category.catalysts(),
            vec![
                Catalyst::Item("minecraft:crafting_table"),
                Catalyst::Item("mekanism:formulaic_assemblicator"),
                Catalyst::Item("mekanism:robit"),
            ]
        );
    }

    /// `RotaryRVRecipeType`: both directions are the condensentrator's, at `-3, -12, 170, 64`
    /// (`RotaryRVRecipeType.java:55-72`), and the condensentrator is the only catalyst.
    #[test]
    fn a_rotary_category_is_the_condensentrators() {
        let category = RvRecipeType::rotary(
            "mekanism:condensentrating",
            MekanismLang::Condensentrating,
            "mekanism:rotary_condensentrator",
        );
        assert_eq!(category.recipe_type(), Some("mekanism:rotary"));
        assert_eq!(
            (
                category.x_offset(),
                category.y_offset(),
                category.width(),
                category.height()
            ),
            (-3, -12, 170, 64)
        );
        assert_eq!(
            category.catalysts(),
            vec![Catalyst::Item("mekanism:rotary_condensentrator")]
        );
    }

    /// `IRecipeViewerRecipeType.asWorkStations`: a factory becomes its supported-block tag when the
    /// game has one, and its base item plus four tiers otherwise (`IRecipeViewerRecipeType.java:48-72`).
    #[test]
    fn a_factory_expands_into_its_tag_or_its_tiers() {
        let factory = |item: &str| match item {
            "mekanism:basic_smelting_factory" => Some(FactoryDisplays {
                tag: None,
                tiers: [
                    "mekanism:basic_smelting_factory",
                    "mekanism:advanced_smelting_factory",
                    "mekanism:elite_smelting_factory",
                    "mekanism:ultimate_smelting_factory",
                ],
            }),
            "mekanism:enrichment_chamber" => Some(FactoryDisplays {
                tag: Some("#mekanism:factory_supported/enriching"),
                tiers: [
                    "mekanism:basic_enriching_factory",
                    "mekanism:advanced_enriching_factory",
                    "mekanism:elite_enriching_factory",
                    "mekanism:ultimate_enriching_factory",
                ],
            }),
            _ => None,
        };
        let workstations = as_workstations(
            &[
                "mekanism:crusher",
                "mekanism:basic_smelting_factory",
                "mekanism:enrichment_chamber",
            ],
            factory,
        );
        assert_eq!(
            workstations,
            vec![
                Catalyst::Item("mekanism:crusher"),
                Catalyst::Composite(&[
                    "mekanism:basic_smelting_factory",
                    "mekanism:basic_smelting_factory",
                    "mekanism:advanced_smelting_factory",
                    "mekanism:elite_smelting_factory",
                    "mekanism:ultimate_smelting_factory",
                ]),
                Catalyst::Composite(&["#mekanism:factory_supported/enriching"]),
            ]
        );
    }
}
