// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The recipe book's three buttons: `MekanismRecipeButton` (225 lines),
//! `MekanismRecipeBookTabButton` (65) and `MekanismOverlayRecipeButton` (214).
//!
//! - [`MekanismRecipeButton`] is vanilla's recipe button with Mekanism's displays: it cycles
//!   through the collection's recipes' results, including fluids and chemicals, and it shows the
//!   result's stack count (`MekanismRecipeButton.java:40-130`).
//! - [`TabIcon`] is a tab's icon: an item, or a fluid or chemical that draws as a tiled sprite
//!   (`MekanismRecipeBookTabButton`).
//! - [`OverlayCell`] is one ingredient of an overlay button, and [`overlay_cells`] places them by
//!   the number of the recipe's inputs (`MekanismOverlayRecipeButton.construct`).

use mekanism_gui::geometry::Rect;

/// Vanilla's recipe button is 25 by 25 (`RecipeButton.BACKGROUND_SIZE`).
pub const RECIPE_BUTTON_SIZE: i32 = 25;
/// Vanilla's tab button is 35 by 27 (`RecipeBookTabButton.WIDTH`/`HEIGHT`).
pub const TAB_WIDTH: i32 = 35;
/// The tab's height.
pub const TAB_HEIGHT: i32 = 27;
/// The overlay's item scale (`OverlayRecipeComponent.ITEM_RENDER_SCALE`).
pub const OVERLAY_SCALE: f32 = 0.375;
/// The overlay's button size (`OverlayRecipeComponent.BUTTON_SIZE`).
pub const OVERLAY_BUTTON_SIZE: i32 = 25;
/// How far one overlay cell is from the next: `3 + gridX * 7` (`createFluidGridPos`).
pub const OVERLAY_CELL_STEP: i32 = 7;
/// The overlay cell's own inset, `3`.
pub const OVERLAY_CELL_INSET: i32 = 3;

/// One of the stacks a recipe button cycles through: a recipe's result resolved to a stack
/// (`MekanismRecipeButton.ResolvedEntry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedEntry {
    /// The recipe's id (`RecipeDisplayId`).
    pub id: u64,
    /// The result's stacks, which the button cycles through.
    pub display: Vec<String>,
}

impl ResolvedEntry {
    /// The stack shown at `index`, wrapping; an empty result is the empty stack
    /// (`ResolvedEntry.select`).
    pub fn select(&self, index: i32) -> Option<&String> {
        if self.display.is_empty() {
            return None;
        }
        let length = self.display.len() as i32;
        self.display.get((index % length) as usize)
    }
}

/// Java's `ResolvedEntry.select` returns `ItemStack.EMPTY` for an empty display, which the port
/// spells as `None`; the button's tooltip and drawing treat both the same.
///
/// Vanilla's recipe button with Mekanism's displays (`MekanismRecipeButton`), whose state is
/// [`RecipeButtonState`].
pub type MekanismRecipeButton = RecipeButtonState;

/// The recipe button's state: which recipes the collection shows, and where in them it is
/// (`MekanismRecipeButton`'s `selectedEntries` and the book's slot-select time).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecipeButtonState {
    /// The collection's selected recipes (`selectedEntries`).
    pub entries: Vec<ResolvedEntry>,
}

impl RecipeButtonState {
    /// A button over `entries`.
    pub fn new(entries: Vec<ResolvedEntry>) -> Self {
        Self { entries }
    }

    /// How many recipes the collection has (`selectedEntries.size()`).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the collection is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether the button shows a "there are more recipes" dot (`hasMultipleRecipes`).
    pub fn has_multiple_recipes(&self) -> bool {
        self.entries.len() > 1
    }

    /// Whether the button is a single recipe, so a press places it without an overlay
    /// (`isOnlyOption`).
    pub fn is_only_option(&self) -> bool {
        self.entries.len() == 1
    }

    /// The entry the book's current index shows (`getGeneralDisplayStack`'s arithmetic):
    /// `offsetIndex = current / entryCount`, `entryIndex = current - entryCount * offsetIndex`.
    pub fn current_entry(&self, current_index: i32) -> Option<(usize, i32)> {
        if self.entries.is_empty() {
            return None;
        }
        let count = self.entries.len() as i32;
        let offset_index = current_index / count;
        let entry_index = current_index - count * offset_index;
        Some((entry_index as usize, offset_index))
    }

    /// The stack the button draws now, cycling through the current entry's results
    /// (`getGeneralDisplayStack`).
    pub fn current_stack(&self, current_index: i32) -> Option<&String> {
        let (entry, offset) = self.current_entry(current_index)?;
        self.entries.get(entry)?.select(offset)
    }

    /// The recipe a press places (`getCurrentRecipe`): `current % entries.size()`.
    pub fn current_recipe(&self, current_index: i32) -> Option<u64> {
        if self.entries.is_empty() {
            return None;
        }
        let index = current_index % self.entries.len() as i32;
        self.entries.get(index as usize).map(|entry| entry.id)
    }

    /// Whether every recipe of the collection has the same result display
    /// (`allRecipesHaveSameResultDisplay`): fewer than two recipes always agree, and any two
    /// results that differ disagree.
    pub fn all_same_result(&self) -> bool {
        let mut seen: Option<&String> = None;
        for entry in &self.entries {
            for stack in &entry.display {
                match seen {
                    None => seen = Some(stack),
                    Some(first) if first == stack => {}
                    Some(_) => return false,
                }
            }
        }
        true
    }
}

/// The offset a recipe's own stack is drawn at inside its 25-pixel button
/// (`MekanismRecipeButton.extractDisplayRenderState`): 4, and one less (3) with the "multiple
/// recipes" dot at 5.
pub fn display_offset(multiple: bool) -> [i32; 2] {
    if multiple { [3, 3] } else { [4, 4] }
}

/// Where the "multiple recipes" dot is drawn: `(offset + 1, offset + 1)` with `offset = 4`
/// (`getX() + offset + 1`).
pub const MULTIPLE_DOT_AT: [i32; 2] = [5, 5];

/// A tab's icon (`MekanismRecipeBookTabButton`'s `primaryIcon`/`secondaryIcon`): an item, or a
/// fluid or chemical drawn as a tiled sprite with its tint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabIcon {
    /// The item id, or the sprite id for a fluid or a chemical.
    pub primary: String,
    /// A second icon, drawn `14` pixels in and behind the first (`secondaryIcon`).
    pub secondary: Option<String>,
    /// The tint a fluid or chemical icon is drawn with; `None` for an item.
    pub tint: Option<u32>,
}

impl TabIcon {
    /// An item's icon (`new TabInfo(new ItemStack(...), ...)`).
    pub fn item(id: impl Into<String>) -> Self {
        Self {
            primary: id.into(),
            secondary: None,
            tint: None,
        }
    }

    /// A fluid's or a chemical's icon, drawn as a tiled sprite.
    pub fn sprite(id: impl Into<String>, tint: u32) -> Self {
        Self {
            primary: id.into(),
            secondary: None,
            tint: Some(tint),
        }
    }

    /// With a second icon (`TabInfo`'s secondary icon).
    pub fn with_secondary(mut self, id: impl Into<String>) -> Self {
        self.secondary = Some(id.into());
        self
    }

    /// Where the secondary icon is drawn: `(x + 14 + moveLeft, y + 5)` (`extractIcon`).
    pub fn secondary_at(tab: Rect, selected: bool) -> [i32; 2] {
        [tab.x + 14 + move_left(selected), tab.y + 5]
    }

    /// Where the primary icon is drawn: `(x + moveLeft + (secondary ? 3 : 9), y + 5)`
    /// (`extractPrimaryIcon`).
    pub fn primary_at(tab: Rect, selected: bool, has_secondary: bool) -> [i32; 2] {
        let inset = if has_secondary { 3 } else { 9 };
        [tab.x + move_left(selected) + inset, tab.y + 5]
    }
}

/// How far a selected tab's icon moves left: two pixels (`selected ? -2 : 0`).
pub fn move_left(selected: bool) -> i32 {
    if selected { -2 } else { 0 }
}

/// One ingredient cell of an overlay button (`OverlayRecipeButton.Pos`, `FluidPos`,
/// `ChemicalPos`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayCell {
    /// The cell's x inside the button (`3 + gridX * 7`).
    pub x: i32,
    /// Its y (`3 + gridY * 7`).
    pub y: i32,
    /// The grid column it came from.
    pub grid_x: i32,
    /// The grid row it came from.
    pub grid_y: i32,
}

/// The grid cell an overlay ingredient goes in, by how many inputs the recipe has
/// (`MekanismOverlayRecipeButton.construct`'s switch).
///
/// One input sits at `(1, 1)`; two sit left and right at `(0, 1)` and `(2, 1)`; three form a
/// diamond at `(0, 2)`, `(1, 0)` and `(2, 2)`; more than three fill a 3-wide grid row by row.
pub fn overlay_grid_position(index: i32, input_count: i32) -> [i32; 2] {
    match input_count {
        1 => [1, 1],
        2 => [if index == 0 { 0 } else { 2 }, 1],
        3 => [index, if index == 1 { 0 } else { 2 }],
        _ => [index % 3, index / 3],
    }
}

/// The overlay's cells for a recipe with `input_count` inputs.
pub fn overlay_cells(input_count: i32) -> Vec<OverlayCell> {
    (0..input_count)
        .map(|index| {
            let [grid_x, grid_y] = overlay_grid_position(index, input_count);
            OverlayCell {
                x: OVERLAY_CELL_INSET + grid_x * OVERLAY_CELL_STEP,
                y: OVERLAY_CELL_INSET + grid_y * OVERLAY_CELL_STEP,
                grid_x,
                grid_y,
            }
        })
        .collect()
}

/// The sprite an overlay button draws for a recipe with `input_count` inputs, and whether the
/// recipe is craftable and the button hovered.
///
/// Java's one-, two- and three-input sprites are the smelting overlay's for one and the crafting
/// overlay's for the rest (`MekanismOverlayRecipeButton`'s `ONE_INPUT`/`TWO_INPUT`/`THREE_INPUT`/
/// `FALLBACK_INPUT`; the two- and three-input ones are the fallback because 26.3 has no dedicated
/// sprites yet).
pub fn overlay_sprite(input_count: i32, craftable: bool, hovered: bool) -> &'static str {
    match (input_count, craftable, hovered) {
        (1, true, false) => "minecraft:recipe_book/furnace_overlay",
        (1, false, false) => "minecraft:recipe_book/furnace_overlay_disabled",
        (1, true, true) => "minecraft:recipe_book/furnace_overlay_highlighted",
        (1, false, true) => "minecraft:recipe_book/furnace_overlay_disabled_highlighted",
        (_, true, false) => "minecraft:recipe_book/crafting_overlay",
        (_, false, false) => "minecraft:recipe_book/crafting_overlay_disabled",
        (_, true, true) => "minecraft:recipe_book/crafting_overlay_highlighted",
        (_, false, true) => "minecraft:recipe_book/crafting_overlay_disabled_highlighted",
    }
}

/// Where an overlay cell's own count is drawn: `(17 - textWidth, 9)` inside the scaled cell
/// (`extractSpriteState`: `graphics.text(font, amountText, 17 - font.width(amountText), 9, ...)`).
pub fn overlay_count_at(text_width: i32) -> [i32; 2] {
    [17 - text_width, 9]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u64, stacks: &[&str]) -> ResolvedEntry {
        ResolvedEntry {
            id,
            display: stacks.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn the_buttons_are_the_sizes_vanilla_declares() {
        // `RecipeButton.BACKGROUND_SIZE = 25`, `RecipeBookTabButton.WIDTH/HEIGHT = 35/27`,
        // `OverlayRecipeComponent.BUTTON_SIZE = 25` and `ITEM_RENDER_SCALE = 0.375f`.
        assert_eq!(RECIPE_BUTTON_SIZE, 25);
        assert_eq!((TAB_WIDTH, TAB_HEIGHT), (35, 27));
        assert_eq!(OVERLAY_BUTTON_SIZE, 25);
        assert!((OVERLAY_SCALE - 0.375).abs() < f32::EPSILON);
    }

    #[test]
    fn a_button_cycles_through_its_recipes_and_their_results() {
        // With two recipes of two results each, `getGeneralDisplayStack` walks
        // `offsetIndex = current / count` and `entryIndex = current - count * offsetIndex`.
        let state = RecipeButtonState::new(vec![entry(10, &["a", "b"]), entry(11, &["c", "d"])]);
        assert_eq!(state.current_entry(0), Some((0, 0)));
        assert_eq!(state.current_stack(0).map(String::as_str), Some("a"));
        // Index 2: `offsetIndex = 2 / 2 = 1`, `entryIndex = 2 - 2 * 1 = 0`, so the first entry's
        // second result — Java walks the entries innermost and their results outermost.
        assert_eq!(state.current_stack(2).map(String::as_str), Some("b"));
        assert_eq!(state.current_stack(3).map(String::as_str), Some("d"));
        // And a press places `current % count`.
        assert_eq!(state.current_recipe(0), Some(10));
        assert_eq!(state.current_recipe(2), Some(10));
        assert_eq!(state.current_recipe(3), Some(11));
        assert!(state.has_multiple_recipes());
        assert!(!state.is_only_option());
    }

    #[test]
    fn a_button_with_one_recipe_places_it_directly() {
        let state = RecipeButtonState::new(vec![entry(5, &["iron"])]);
        assert!(state.is_only_option());
        assert!(!state.has_multiple_recipes());
        assert_eq!(state.current_recipe(7), Some(5));
        assert!(RecipeButtonState::default().current_recipe(0).is_none());
    }

    #[test]
    fn the_multiple_recipe_dot_shifts_the_stack_by_one_pixel() {
        // `extractDisplayRenderState`: offset 4 normally, 3 with the dot at +1.
        assert_eq!(display_offset(false), [4, 4]);
        assert_eq!(display_offset(true), [3, 3]);
        assert_eq!(MULTIPLE_DOT_AT, [5, 5]);
    }

    #[test]
    fn all_the_results_agree_only_when_none_differs() {
        // `allRecipesHaveSameResultDisplay`: fewer than two entries always agree.
        assert!(RecipeButtonState::new(Vec::new()).all_same_result());
        assert!(RecipeButtonState::new(vec![entry(1, &["a"])]).all_same_result());
        assert!(RecipeButtonState::new(vec![entry(1, &["a"]), entry(2, &["a"])]).all_same_result());
        assert!(
            !RecipeButtonState::new(vec![entry(1, &["a"]), entry(2, &["b"])]).all_same_result()
        );
    }

    #[test]
    fn a_tabs_icons_move_two_pixels_left_when_selected() {
        // `extractIcon`: the secondary at `(x + 14 + moveLeft, y + 5)`, the primary at
        // `(x + moveLeft + (secondary ? 3 : 9), y + 5)`, and `moveLeft = selected ? -2 : 0`.
        let tab = Rect::new(70, 43, TAB_WIDTH, TAB_HEIGHT);
        assert_eq!(move_left(false), 0);
        assert_eq!(move_left(true), -2);
        assert_eq!(TabIcon::secondary_at(tab, false), [84, 48]);
        assert_eq!(TabIcon::secondary_at(tab, true), [82, 48]);
        // A tab with two icons centres them; one with a single icon keeps it centred at +9.
        assert_eq!(TabIcon::primary_at(tab, false, false), [79, 48]);
        assert_eq!(TabIcon::primary_at(tab, false, true), [73, 48]);
        assert_eq!(TabIcon::primary_at(tab, true, false), [77, 48]);
        // The icons themselves: an item, or a tinted sprite.
        assert!(TabIcon::item("minecraft:compass").tint.is_none());
        assert_eq!(
            TabIcon::sprite("mekanism:liquid/water", 0xFF00_00FF).tint,
            Some(0xFF00_00FF)
        );
    }

    #[test]
    fn the_overlays_cells_follow_the_input_counts_diamond() {
        // One input at (1, 1); two at (0, 1) and (2, 1); three at (0, 2), (1, 0), (2, 2).
        assert_eq!(overlay_grid_position(0, 1), [1, 1]);
        assert_eq!(overlay_grid_position(0, 2), [0, 1]);
        assert_eq!(overlay_grid_position(1, 2), [2, 1]);
        assert_eq!(overlay_grid_position(0, 3), [0, 2]);
        assert_eq!(overlay_grid_position(1, 3), [1, 0]);
        assert_eq!(overlay_grid_position(2, 3), [2, 2]);
        // More than three fill a 3-wide grid.
        assert_eq!(overlay_grid_position(4, 9), [1, 1]);
        assert_eq!(overlay_grid_position(8, 9), [2, 2]);
        // And the cells are 7 pixels apart, 3 in from the button's corner.
        let cells = overlay_cells(3);
        assert_eq!(cells.len(), 3);
        assert_eq!([cells[0].x, cells[0].y], [3, 17]);
        assert_eq!([cells[1].x, cells[1].y], [10, 3]);
        assert_eq!([cells[2].x, cells[2].y], [17, 17]);
    }

    #[test]
    fn an_overlays_sprite_names_the_recipes_shape_and_state() {
        // One input uses the smelting overlay's sprites, two and three (and more) the crafting
        // overlay's, because 26.3 has no dedicated sprites for them yet.
        assert_eq!(
            overlay_sprite(1, true, false),
            "minecraft:recipe_book/furnace_overlay"
        );
        assert_eq!(
            overlay_sprite(1, false, true),
            "minecraft:recipe_book/furnace_overlay_disabled_highlighted"
        );
        assert_eq!(
            overlay_sprite(2, true, false),
            "minecraft:recipe_book/crafting_overlay"
        );
        assert_eq!(
            overlay_sprite(5, false, true),
            "minecraft:recipe_book/crafting_overlay_disabled_highlighted"
        );
        // A count is drawn right-aligned at 17 - its width, nine pixels down.
        assert_eq!(overlay_count_at(6), [11, 9]);
    }
}
