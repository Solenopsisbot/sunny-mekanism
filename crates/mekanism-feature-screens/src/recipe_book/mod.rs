// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The recipe book's Mekanism half (`mekanism.client.gui.recipe_book`, 10 files, 1,150 Java lines).
//!
//! Vanilla's recipe book is a component a screen hosts: a 147 by 166 panel with tabs down its left
//! side, a search box, a filter button and 20 recipe buttons a page. Mekanism subclasses it three
//! ways because its machines look recipes up itself:
//!
//! | Java | Here |
//! |---|---|
//! | `BookComponentType` (10) | [`BookComponentType`] |
//! | `IGhostRecipeComponent` (46) | [`GhostSlot`], [`GhostComponent`] |
//! | `VirtualRecipeBookComponent` (220) | [`VirtualRecipeBook`]: the origin, the background slice, the tab column and the ghost-slot lifetime |
//! | `MekanismRecipeBookComponent` (214) | [`MachineRecipeBook`]: the categories' tabs, which recipes are craftable, and where a recipe's ingredients go |
//! | `FactoryRecipeBookComponent` (66) | [`FactoryRecipeBook`]: grouping a factory's per-process ghost slots |
//! | `VirtualCraftingRecipeBookComponent` (87) | [`CraftingRecipeBook`]: the crafting grid's replacement rule |
//! | `MekanismRecipeButton` (225), `MekanismRecipeBookTabButton` (65), `MekanismOverlayRecipeButton` (214) | [`buttons`] |
//!
//! What is vanilla's stays vanilla's: the book's widget, its page layout, its search box and its
//! overlay are the engine's ([`catalog`]), as is `PlaceRecipeHelper`'s grid placement, which
//! [`place_recipe`] reproduces so a crafting grid can be filled without it.

pub mod buttons;
pub mod catalog;

use mod_api::Text;

use crate::recipe_book::buttons::MekanismRecipeButton;

/// The book's width (`RecipeBookComponent.IMAGE_WIDTH`).
pub const IMAGE_WIDTH: i32 = 147;
/// The book's height (`RecipeBookComponent.IMAGE_HEIGHT`).
pub const IMAGE_HEIGHT: i32 = 166;
/// How far the book's background is drawn inside its panel, so its hard outer border is not drawn
/// (`VirtualRecipeBookComponent.extractRenderState`'s `offset`).
pub const BACKGROUND_OFFSET: i32 = 7;
/// The tab column's left offset from the book's origin (`getXOrigin() - 30`).
pub const TAB_COLUMN_OFFSET: i32 = -30;
/// The first tab's y offset (`getYOrigin() + 3`).
pub const TAB_TOP_OFFSET: i32 = 3;
/// How far apart the tabs are (`yOffset = 27`).
pub const TAB_SPACING: i32 = 27;
/// How many recipe buttons a page holds (`RecipeBookPage.ITEMS_PER_PAGE`).
pub const ITEMS_PER_PAGE: i32 = 20;

/// Which of a ghost recipe's three kinds a component is (`BookComponentType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookComponentType {
    /// An input of the recipe.
    Input,
    /// Something the recipe needs besides its inputs — a machine's extra ingredient — which
    /// applies to every input.
    Extra,
    /// The recipe's result.
    Output,
}

impl BookComponentType {
    /// Whether this is the result (`isResult`).
    pub const fn is_result(self) -> bool {
        matches!(self, Self::Output)
    }
}

/// A ghost slot's contents: the stacks it cycles through, whether it is the result, and the extra
/// data a tank-sized slot needs (`GhostSlot` record).
#[derive(Clone, Debug, PartialEq)]
pub struct GhostSlot<T> {
    /// The stacks the slot cycles through, one per tick (`elements`).
    pub elements: Vec<T>,
    /// Whether this is the result slot (`isResultSlot`).
    pub is_result_slot: bool,
    /// The largest amount any of the recipe's stacks resolves to, for a tank-shaped slot
    /// (`extraData`).
    pub extra_data: i32,
}

impl<T: Clone> GhostSlot<T> {
    /// A ghost slot of `elements` (`new GhostSlot<>(...)`).
    pub fn new(elements: Vec<T>, is_result_slot: bool) -> Self {
        Self {
            elements,
            is_result_slot,
            extra_data: 0,
        }
    }

    /// A ghost slot whose extra data is the largest capacity the recipe's context resolves to
    /// (`createWithMaxTank`).
    pub fn with_max_tank(elements: Vec<T>, is_result_slot: bool, capacities: &[i32]) -> Self {
        let max = capacities.iter().copied().max().unwrap_or(0);
        Self {
            elements,
            is_result_slot,
            extra_data: max,
        }
    }

    /// The stack shown at `index`, wrapping (`get(index)`).
    pub fn get(&self, index: i32) -> Option<&T> {
        if self.elements.is_empty() {
            return None;
        }
        let length = self.elements.len() as i32;
        self.elements.get((index % length) as usize)
    }

    /// The stack shown now (`getCurrent`): the one at the book's current index.
    pub fn current(&self, slot_select_time: i32) -> Option<&T> {
        self.get(slot_select_time)
    }
}

/// The book's slot-select time: vanilla asks how far into its five-second cycle the book is, so
/// every ghost slot shows the same one of its stacks (`SlotSelectTime.currentIndex`).
///
/// Vanilla's component is `() -> Mth.floor(time / 30.0F)` over the book's own clock, which advances
/// by the partial tick on every frame (`RecipeBookComponent.extractRenderState`), so a stack is
/// shown for 30 ticks. [`SlotSelectTime`] is that clock: [`SlotSelectClock`] reads the screen's own
/// frame clock into it, and a ghost slot reads [`SlotSelectTime::index`].
pub const SLOT_SELECT_TICKS: u64 = 30;
/// How long one stack of a ghost slot is shown: [`SLOT_SELECT_TICKS`] ticks at 20 Hz.
pub const SLOT_SELECT_MILLIS: u64 = SLOT_SELECT_TICKS * 50;

/// The index a book `time_ms` into its life shows (`SlotSelectTime.currentIndex`, with `time` in
/// ticks).
pub const fn slot_select_index(time_ms: u64) -> i32 {
    (time_ms / SLOT_SELECT_MILLIS) as i32
}

/// The book's slot-select clock (`SlotSelectTime`): the index every ghost slot shows.
#[derive(Clone, Debug, Default)]
pub struct SlotSelectTime(std::sync::Arc<std::sync::atomic::AtomicI32>);

impl SlotSelectTime {
    /// A book at its first stack.
    pub fn new() -> Self {
        Self::default()
    }

    /// Moves the clock to `time_ms` into the book's life.
    pub fn set_time(&self, time_ms: u64) {
        self.0.store(
            slot_select_index(time_ms),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// The stack every ghost slot shows (`currentIndex`).
    pub fn index(&self) -> i32 {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The clock as the source a [`GhostData`](mekanism_gui::slot::GhostData) index takes.
    pub fn source(&self) -> std::sync::Arc<dyn Fn() -> i32 + Send + Sync> {
        let clock = self.clone();
        std::sync::Arc::new(move || clock.index())
    }
}

/// The element that drives the book's clock (`RecipeBookComponent.extractRenderState`'s
/// `time += partialTick`), drawn at no size.
pub struct SlotSelectClock {
    state: mekanism_gui::element::ElementState,
    clock: SlotSelectTime,
}

impl SlotSelectClock {
    /// A clock element over `clock`.
    pub fn new(clock: SlotSelectTime) -> Self {
        Self {
            state: mekanism_gui::element::ElementState::new(mekanism_gui::geometry::Rect::new(
                0, 0, 0, 0,
            )),
            clock,
        }
    }

    /// The clock it drives.
    pub const fn clock(&self) -> &SlotSelectTime {
        &self.clock
    }
}

impl mekanism_gui::element::Element for SlotSelectClock {
    fn state(&self) -> &mekanism_gui::element::ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut mekanism_gui::element::ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "slot_select_clock"
    }

    /// One frame of the book's clock (`time += partialTick`).
    fn render_widget(&mut self, ctx: &mut mekanism_gui::element::DrawCtx<'_>) {
        self.clock.set_time(ctx.frame.time_opened_ms);
    }
}

/// What a screen must implement to show a recipe's ghost (`IGhostRecipeComponent`).
pub trait GhostComponent: Send + Sync {
    /// Shows `contents` in the slot, with the recipe's whole context for sizing
    /// (`setGhostData`).
    fn set_ghost_data(&self, contents: Entity, is_result_slot: bool);

    /// Empties the slot (`clearGhostData`).
    fn clear_ghost_data(&self);
}

/// What a ghost slot is given: a display it draws and the recipe's context.
///
/// Java passes a `SlotDisplay` and a `ContextMap`; a mod cannot name either, so the caller passes
/// the resolved stacks this port's [`crate::recipe_book`]'s caller already has.
pub type Entity = Vec<mod_api::ItemStack>;

/// Where the book sits and how its tabs are placed (`VirtualRecipeBookComponent`'s `x`, `y` and
/// `updateTabs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BookOrigin {
    /// The book's left edge (`getXOrigin`).
    pub x: i32,
    /// Its top edge (`getYOrigin`).
    pub y: i32,
}

impl BookOrigin {
    /// A book at `(x, y)`.
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// The book's panel (`(x, y, IMAGE_WIDTH, IMAGE_HEIGHT)`).
    pub const fn rect(&self) -> mekanism_gui::geometry::Rect {
        mekanism_gui::geometry::Rect::new(self.x, self.y, IMAGE_WIDTH, IMAGE_HEIGHT)
    }

    /// Moving the book by `(change_x, change_y)` (`move`).
    pub const fn moved(self, change_x: i32, change_y: i32) -> Self {
        Self {
            x: self.x + change_x,
            y: self.y + change_y,
        }
    }

    /// Where tab `index` goes: `(x - 30, y + 3 + 27 * index)` (`updateTabs`).
    pub fn tab_position(&self, index: i32) -> [i32; 2] {
        [
            self.x + TAB_COLUMN_OFFSET,
            self.y + TAB_TOP_OFFSET + TAB_SPACING * index,
        ]
    }

    /// The five rectangles the book's background is sliced into: it is drawn from
    /// `(x + 7, y + 7)` at 147-14 by 166-14, sampling the texture from `1 + 7` so the hard border
    /// stays out (`extractRenderState`).
    pub const fn background_slice(&self) -> [i32; 4] {
        [
            self.x + BACKGROUND_OFFSET,
            self.y + BACKGROUND_OFFSET,
            IMAGE_WIDTH - 2 * BACKGROUND_OFFSET,
            IMAGE_HEIGHT - 2 * BACKGROUND_OFFSET,
        ]
    }

    /// The texture coordinate the slice starts at: `1 + offset` (`1 + 7`).
    pub const fn background_source(&self) -> i32 {
        1 + BACKGROUND_OFFSET
    }
}

/// A machine's recipe book's ghost components, by kind (`MekanismRecipeBookComponent`'s two
/// lists).
#[derive(Default)]
pub struct GhostComponents {
    /// The recipe's inputs, in the machine's order.
    pub inputs: Vec<std::sync::Arc<dyn GhostComponent>>,
    /// The recipe's result.
    pub outputs: Vec<std::sync::Arc<dyn GhostComponent>>,
}

impl GhostComponents {
    /// An empty book.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `component` as `type_`'s kind (`addComponent`); an extra applies to every input, which
    /// is the factory book's rule and not this one's.
    pub fn add(&mut self, component: std::sync::Arc<dyn GhostComponent>, type_: BookComponentType) {
        if type_.is_result() {
            self.outputs.push(component);
        } else {
            self.inputs.push(component);
        }
    }

    /// Empties every ghost (`clearGhostValues`).
    pub fn clear(&self) {
        for component in self.inputs.iter().chain(self.outputs.iter()) {
            component.clear_ghost_data();
        }
    }

    /// How many inputs the book has (`ghostInputs.size()`).
    pub fn input_count(&self) -> usize {
        self.inputs.len()
    }

    /// How many outputs the book has.
    pub fn output_count(&self) -> usize {
        self.outputs.len()
    }
}

/// A factory's recipe book's ghost components, grouped by the process that owns them
/// (`FactoryRecipeBookComponent`).
///
/// A factory runs several processes at once, so its book keeps one group per process: an input
/// after a result starts the next group, and an extra goes into every group (and into groups
/// created later, which is why Java keeps it in a list it copies from).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FactoryGhostGroups {
    /// Each process's inputs.
    pub inputs: Vec<Vec<usize>>,
    /// Each process's outputs.
    pub outputs: Vec<Vec<usize>>,
    /// The extras, which belong to every process.
    pub extras: Vec<usize>,
    /// Which group the next input goes to (`currentIndex`).
    pub current_index: usize,
    /// Whether a result has been seen since the last input (`seenOutput`).
    pub seen_output: bool,
}

impl FactoryGhostGroups {
    /// Adds component `id` as `type_`'s kind (`FactoryRecipeBookComponent.addComponent`).
    ///
    /// A result closes the current input group; an input after a result opens the next one; an
    /// extra joins the extras list, which Java copies into every group.
    pub fn add(&mut self, id: usize, type_: BookComponentType) {
        match type_ {
            BookComponentType::Output => {
                self.seen_output = true;
                self.outputs.resize(self.current_index + 1, Vec::new());
                self.outputs[self.current_index].push(id);
            }
            BookComponentType::Input => {
                if self.seen_output {
                    self.seen_output = false;
                    self.current_index += 1;
                }
                self.inputs.resize(self.current_index + 1, Vec::new());
                self.inputs[self.current_index].push(id);
            }
            BookComponentType::Extra => {
                self.extras.push(id);
                for group in self.inputs.iter_mut() {
                    group.push(id);
                }
            }
        }
    }

    /// The inputs of process `index` (`ghostInputs(cacheIndex)`).
    pub fn inputs_of(&self, index: usize) -> &[usize] {
        self.inputs.get(index).map_or(&[], Vec::as_slice)
    }

    /// The outputs of process `index` (`ghostOutputs(cacheIndex)`).
    pub fn outputs_of(&self, index: usize) -> &[usize] {
        self.outputs.get(index).map_or(&[], Vec::as_slice)
    }

    /// Empties the book (`init`'s reset).
    pub fn reset(&mut self) {
        self.inputs.clear();
        self.outputs.clear();
        // Java's `init` clears the two maps, and the extras live inside every input group, so
        // clearing the groups clears them too.
        self.extras.clear();
        self.current_index = 0;
        self.seen_output = false;
    }
}

/// Which recipes of a collection are shown and craftable
/// (`MekanismRecipeBookComponent.selectMatchingRecipes`).
///
/// Java walks the collection's recipes and, instead of vanilla's `selectRecipes`, decides
/// itself so that a recipe needing only fluids or chemicals is still "craftable" — the port keeps
/// that rule because it is a Mekanism behaviour, and takes the display matches from the caller.
pub fn select_matching<D: Clone>(
    recipes: &[(u64, D)],
    display_matches: impl Fn(&D) -> bool,
    craftable: impl Fn(&D) -> bool,
) -> Vec<(u64, bool, bool)> {
    recipes
        .iter()
        .map(|(id, display)| {
            let selected = display_matches(display);
            (id.to_owned(), selected, selected && craftable(display))
        })
        .collect()
}

/// What a recipe asks of the player's items (`MekanismRecipeBookComponent.canCraft`).
///
/// Java decides craftability in two steps: a recipe with no item requirements is craftable
/// outright (its inputs are fluids or chemicals, which the book cannot transfer), and otherwise the
/// requirements are scaled by how many of each ingredient the recipe's displays resolve to and
/// handed to `StackedItemContents.canCraft` — which is the player's inventory, the caller's here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CraftCheck {
    /// The recipe needs no items, so it is craftable (`craftingRequirements.isEmpty()`).
    NoItems,
    /// The recipe needs these ingredients, one entry per required item; the caller checks them
    /// against the player's stacks.
    Required(Vec<usize>),
    /// The recipe asks for more ingredients than it declares, which Java logs and refuses.
    Malformed,
}

/// The item requirements a recipe has (`canCraft`'s scaling step).
///
/// `requirements` is the recipe's item ingredients, one per item slot; `resolved` is how many of
/// each its displays say are needed, in display order.
pub fn scaled_requirements(requirements: &[usize], resolved: &[i32]) -> CraftCheck {
    if requirements.is_empty() {
        return CraftCheck::NoItems;
    }
    let mut required: Vec<usize> = Vec::new();
    let mut item_index = 0usize;
    for count in resolved {
        if *count > 0 {
            if item_index >= requirements.len() {
                return CraftCheck::Malformed;
            }
            let ingredient = requirements[item_index];
            item_index += 1;
            for _ in 0..*count {
                required.push(ingredient);
            }
        }
    }
    CraftCheck::Required(required)
}

/// Where a shaped or shapeless recipe's ingredients go in a crafting grid
/// (`PlaceRecipeHelper.placeRecipe`), as `(ingredient index, grid slot)`.
///
/// Vanilla snakes down the grid: a recipe narrower than half the grid is centred with its
/// ingredients only in the middle columns, and one shorter than half the grid starts a row lower.
/// Ported from the bytecode of 26.3's `PlaceRecipeHelper` so a crafting window can be filled
/// without the engine's helper.
pub fn place_recipe(
    ingredients: usize,
    grid_width: i32,
    grid_height: i32,
    recipe_width: i32,
    recipe_height: i32,
) -> Vec<(usize, usize)> {
    let mut placed = Vec::new();
    if ingredients == 0 || grid_width <= 0 || grid_height <= 0 {
        return placed;
    }
    let mut index = 0usize;
    let mut row = 0;
    while row < grid_height {
        let taller = (recipe_height as f32) < (grid_height as f32) / 2.0;
        let row_offset = ((grid_height as f32) / 2.0 - (recipe_height as f32) / 2.0).floor() as i32;
        if taller && row_offset > row {
            index += grid_width as usize;
            row += 1;
        }
        let mut column = 0;
        while column < grid_width {
            let Some(ingredient) = next_ingredient(&placed, ingredients) else {
                return placed;
            };
            let wider = (recipe_width as f32) < (grid_width as f32) / 2.0;
            let column_offset =
                ((grid_width as f32) / 2.0 - (recipe_width as f32) / 2.0).floor() as i32;
            let mut end = recipe_width;
            let mut inside = column < recipe_width;
            if wider {
                end = column_offset + recipe_width;
                inside = column >= column_offset && column < column_offset + recipe_width;
            }
            if inside {
                // Vanilla's `addItemToSlot(iterator.next(), k, o, l)`: the slot is the running
                // counter `k`, not one recomputed from the row and column.
                placed.push((ingredient, index));
            } else if end == column {
                index += (grid_width - column) as usize;
                break;
            }
            index += 1;
            column += 1;
        }
        row += 1;
    }
    placed
}

/// The next ingredient's index, or `None` when the recipe's ingredients ran out.
fn next_ingredient(placed: &[(usize, usize)], ingredients: usize) -> Option<usize> {
    (placed.len() < ingredients).then_some(placed.len())
}

/// Whether a crafting display fits the grid (`VirtualCraftingRecipeBookComponent.canDisplay`):
/// a shaped one needs its width and height, a shapeless one as many slots as it has ingredients.
pub fn can_display(
    shaped: Option<(i32, i32)>,
    shapeless_count: Option<usize>,
    grid: (i32, i32),
) -> bool {
    let (grid_width, grid_height) = grid;
    if let Some((width, height)) = shaped {
        return grid_width >= width && grid_height >= height;
    }
    if let Some(count) = shapeless_count {
        return (grid_width * grid_height) as usize >= count;
    }
    false
}

/// The recipe-book tab list a machine's book opens with
/// (`MekanismRecipeBookComponent`'s constructor): the search tab — a compass — first, then one tab
/// per book category (`bookCategories.categories()`).
pub fn tab_entries(
    has_compass: bool,
    categories: &[crate::recipe_book::buttons::TabIcon],
) -> Vec<crate::recipe_book::buttons::TabIcon> {
    let mut tabs = Vec::with_capacity(categories.len() + 1);
    if has_compass {
        tabs.push(crate::recipe_book::buttons::TabIcon::item(
            "minecraft:compass",
        ));
    }
    tabs.extend_from_slice(categories);
    tabs
}

/// A tab's caption, which the filter button's name shows (`getRecipeFilterName`): Mekanism's
/// categories' own name, or the crafting book's "only craftables" line.
pub fn filter_name_text(key: &'static str) -> Text {
    Text::translate(key, Vec::new())
}

/// The recipe button a book's page holds, exposed so a caller can name the type it stores.
pub type Button = MekanismRecipeButton;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_book_is_147_by_166_and_its_tabs_step_27_pixels_down_its_left() {
        // `IMAGE_WIDTH`/`IMAGE_HEIGHT`, `getXOrigin() - 30`, `getYOrigin() + 3`, `yOffset = 27`.
        assert_eq!(IMAGE_WIDTH, 147);
        assert_eq!(IMAGE_HEIGHT, 166);
        let origin = BookOrigin::new(100, 40);
        assert_eq!(
            origin.rect(),
            mekanism_gui::geometry::Rect::new(100, 40, 147, 166)
        );
        assert_eq!(origin.tab_position(0), [70, 43]);
        assert_eq!(origin.tab_position(1), [70, 70]);
        assert_eq!(origin.tab_position(2), [70, 97]);
        assert_eq!(origin.moved(5, -3), BookOrigin::new(105, 37));
    }

    #[test]
    fn the_background_slice_skips_the_textures_hard_border() {
        // `blit(..., xo + 7, yo + 7, 1 + 7, 1 + 7, IMAGE_WIDTH - 14, IMAGE_HEIGHT - 14, 256, 256)`.
        let origin = BookOrigin::new(10, 20);
        assert_eq!(origin.background_slice(), [17, 27, 133, 152]);
        assert_eq!(origin.background_source(), 8);
        assert_eq!(BACKGROUND_OFFSET, 7);
    }

    #[test]
    fn a_ghost_slots_stack_wraps_around_the_books_cycle() {
        // `get(int itemIndex)` is `elements.get(itemIndex % elements.size())`.
        let slot = GhostSlot::new(vec!['a', 'b', 'c'], false);
        assert_eq!(slot.get(0), Some(&'a'));
        assert_eq!(slot.get(2), Some(&'c'));
        assert_eq!(slot.get(3), Some(&'a'));
        assert_eq!(slot.current(4), Some(&'b'));
        assert_eq!(GhostSlot::<char>::new(Vec::new(), false).get(0), None);
        // `createWithMaxTank`: the largest capacity any of the recipe's displays resolves to.
        let tank = GhostSlot::with_max_tank(vec![1], false, &[500, 8_000, 2_000]);
        assert_eq!(tank.extra_data, 8_000);
    }

    #[test]
    fn the_books_clock_shows_each_stack_for_thirty_ticks() {
        // `RecipeBookComponent`: `SlotSelectTime slotSelectTime = () -> Mth.floor(this.time / 30.0F)`
        // and `this.time += partialTick` on every frame, so 30 ticks (1,500 ms at 20 Hz) is one
        // index.
        assert_eq!(SLOT_SELECT_TICKS, 30);
        assert_eq!(slot_select_index(0), 0);
        assert_eq!(slot_select_index(1_499), 0);
        assert_eq!(slot_select_index(1_500), 1);
        assert_eq!(slot_select_index(3_000), 2);
        let clock = SlotSelectTime::new();
        assert_eq!(clock.index(), 0);
        clock.set_time(1_500);
        assert_eq!(clock.index(), 1);
        let source = clock.source();
        assert_eq!(source(), 1);
        // A ghost slot reads that index straight: three elements, index 4 shows the second.
        let slot = GhostSlot::new(vec!['a', 'b', 'c'], false);
        assert_eq!(slot.current(4), Some(&'b'));
        assert_eq!(slot.current(clock.index()), Some(&'b'));
    }

    #[test]
    fn a_factories_ghosts_are_grouped_by_process() {
        // `FactoryRecipeBookComponent.addComponent`: a result closes the current input group, an
        // input after it opens the next, and an extra joins every group.
        let mut groups = FactoryGhostGroups::default();
        groups.add(0, BookComponentType::Input);
        groups.add(1, BookComponentType::Output);
        // A second process starts with its own input.
        groups.add(2, BookComponentType::Input);
        groups.add(3, BookComponentType::Output);
        assert_eq!(groups.inputs_of(0), &[0]);
        assert_eq!(groups.outputs_of(0), &[1]);
        assert_eq!(groups.inputs_of(1), &[2]);
        assert_eq!(groups.outputs_of(1), &[3]);
        assert_eq!(groups.current_index, 1);
        // An extra joins both groups, including ones already made.
        groups.add(4, BookComponentType::Extra);
        assert_eq!(groups.extras, vec![4]);
        assert_eq!(groups.inputs_of(0), &[0, 4]);
        assert_eq!(groups.inputs_of(1), &[2, 4]);
        // And a reset forgets everything.
        groups.reset();
        assert_eq!(groups, FactoryGhostGroups::default());
    }

    #[test]
    fn the_scaled_requirements_are_what_the_player_must_have() {
        // `canCraft`: `craftingRequirements.isEmpty()` returns `true` outright, so a recipe with no
        // item requirements needs nothing from the player, whatever its displays resolve to.
        assert_eq!(scaled_requirements(&[], &[0, 0]), CraftCheck::NoItems);
        assert_eq!(scaled_requirements(&[], &[3]), CraftCheck::NoItems);
        // A recipe asking for more ingredients than it declares is a data error and refuses.
        assert_eq!(scaled_requirements(&[0], &[1, 1]), CraftCheck::Malformed);
        // Two requirements, the first scaled to three: the same ingredient three times, then the
        // second once.
        assert_eq!(
            scaled_requirements(&[7, 9], &[3, 1]),
            CraftCheck::Required(vec![7, 7, 7, 9])
        );
        // A display resolving to nothing contributes nothing.
        assert_eq!(
            scaled_requirements(&[7], &[0, 1]),
            CraftCheck::Required(vec![7])
        );
    }

    #[test]
    fn ingredients_go_into_the_grid_the_way_vanilla_places_them() {
        // A 3x3 grid with a 3x3 recipe fills every slot in order.
        assert_eq!(
            place_recipe(9, 3, 3, 3, 3),
            (0..9).map(|slot| (slot, slot)).collect::<Vec<_>>()
        );
        // A 2x2 recipe in a 3x3 grid takes the top-left 2x2, which is slots 0, 1, 3 and 4.
        assert_eq!(
            place_recipe(4, 3, 3, 2, 2),
            vec![(0, 0), (1, 1), (2, 3), (3, 4)]
        );
        // A single ingredient goes into the middle slot, 4.
        assert_eq!(place_recipe(1, 3, 3, 1, 1), vec![(0, 4)]);
        // A shapeless 3-ingredient recipe in a 3x3 grid starts at the top left.
        assert_eq!(place_recipe(3, 3, 3, 3, 3), vec![(0, 0), (1, 1), (2, 2)]);
    }

    #[test]
    fn a_display_fits_a_grid_when_it_has_room_and_nothing_else_does() {
        // `canDisplay`: shaped needs its width and height; shapeless needs enough slots.
        assert!(can_display(Some((2, 2)), None, (3, 3)));
        assert!(!can_display(Some((3, 3)), None, (2, 2)));
        assert!(can_display(None, Some(9), (3, 3)));
        assert!(!can_display(None, Some(10), (3, 3)));
        // A display that is neither shape is not shown at all.
        assert!(!can_display(None, None, (3, 3)));
    }

    #[test]
    fn the_tab_list_opens_with_a_compass_and_then_the_categories() {
        use crate::recipe_book::buttons::TabIcon;
        let categories = [TabIcon::item("mekanism:enriched_iron")];
        let tabs = tab_entries(true, &categories);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].primary, "minecraft:compass");
        assert_eq!(tabs[1].primary, "mekanism:enriched_iron");
        // A book without the search tab has only its categories.
        assert_eq!(tab_entries(false, &categories).len(), 1);
    }

    #[test]
    fn the_machines_and_the_factories_books_hold_their_ghosts_by_kind() {
        // A machine's book puts an input in the inputs and a result in the outputs.
        assert!(!BookComponentType::Input.is_result());
        assert!(!BookComponentType::Extra.is_result());
        assert!(BookComponentType::Output.is_result());
        // `selectMatchingRecipes`: a recipe is selected by the display's match and craftable only
        // when it also is.
        let recipes = [(1, 1.0f64), (2, 0.5f64)];
        let selected = select_matching(&recipes, |_| true, |value| *value > 0.75);
        assert_eq!(
            selected,
            vec![(1, true, true), (2, true, false)],
            "both match the display, only the first is craftable"
        );
        let none = select_matching(&recipes, |_| false, |_| true);
        assert_eq!(none, vec![(1, false, false), (2, false, false)]);
    }
}
