// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The progress and bar handlers a viewer's recipe screen animates (`RecipeViewerUtils`).
//!
//! A viewer shows a machine recipe's arrow moving and its processing bar filling without a machine
//! behind it: the arrow runs one full sweep every `process_time` ticks, and a bar shows the same
//! fraction with the time it takes as its tooltip. Every slot that cycles through several stacks
//! (a tag's contents, a chemical's item forms) does so one a second, all on the same index.
//!
//! Java reads the clock itself (`Util.getMillis()`); the port takes the time so the behaviour is
//! testable and the caller decides which clock a screen animates on.

use mekanism_api::lang::MekanismLang;
use mod_api::Text;

/// Milliseconds in one tick (`SharedConstants.MILLIS_PER_TICK`).
pub const MILLIS_PER_TICK: u64 = 50;
/// Milliseconds in one second (`TimeUtil.MILLISECONDS_PER_SECOND`).
pub const MILLIS_PER_SECOND: u64 = 1_000;

/// A progress arrow that never moves (`RecipeViewerUtils.CONSTANT_PROGRESS`).
pub const CONSTANT_PROGRESS: f64 = 1.0;
/// A bar that is always full (`RecipeViewerUtils.FULL_BAR`).
pub const FULL_BAR: f64 = 1.0;

/// How far through one operation a viewer's arrow is at `millis` (`progressHandler`).
///
/// The arrow sweeps from 0 to 1 over `process_time` ticks and starts again. A non-positive
/// `process_time` cannot make progress, and answers 0 rather than dividing by zero.
pub fn progress_at(process_time: i32, millis: u64) -> f64 {
    let Some(time) = operation_millis(process_time) else {
        return 0.0;
    };
    (millis % time) as f64 / time as f64
}

/// A processing bar's animated fill and its "N ticks required" tooltip (`barProgressHandler`).
#[derive(Clone, Debug, PartialEq)]
pub struct BarProgress {
    process_time: i32,
    tooltip: Text,
}

impl BarProgress {
    /// The bar for an operation of `process_time` ticks, its tooltip
    /// `MekanismLang.TICKS_REQUIRED.translate(processTime)`.
    pub fn new(process_time: i32) -> Self {
        Self {
            process_time,
            tooltip: Text::translate(
                MekanismLang::TicksRequired.key(),
                vec![Text::literal(process_time.to_string())],
            ),
        }
    }

    /// The operation's length in ticks (`processTime`).
    pub const fn process_time(&self) -> i32 {
        self.process_time
    }

    /// The bar's tooltip.
    pub const fn tooltip(&self) -> &Text {
        &self.tooltip
    }

    /// How full the bar is at `millis`, from 0 to 1.
    pub fn level_at(&self, millis: u64) -> f64 {
        progress_at(self.process_time, millis)
    }
}

/// The stack a cycling slot shows at `millis`: index `millis / 1000 % len` (`RecipeViewerUtils.getIndex`).
///
/// Every cycling slot of a screen shares one index, so the whole recipe changes at the same
/// moment. An empty list has no current stack.
pub fn current_index(len: usize, millis: u64) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some((millis / MILLIS_PER_SECOND % len as u64) as usize)
}

/// The element of `elements` a cycling slot shows at `millis` (`RecipeViewerUtils.getCurrent`).
pub fn current<T>(elements: &[T], millis: u64) -> Option<&T> {
    elements.get(current_index(elements.len(), millis)?)
}

/// How long one operation takes, in milliseconds; `None` when it takes no time.
fn operation_millis(process_time: i32) -> Option<u64> {
    (process_time > 0).then(|| process_time as u64 * MILLIS_PER_TICK)
}

/// The recipes the Nutritional Liquifier shows (`RecipeViewerUtils.getLiquificationRecipes`): its
/// own recipe files first, then one synthetic recipe for every item that has a food value.
///
/// Java loops the item registry and asks `TileEntityNutritionalLiquifier.createDynamicRecipe` for
/// each item, keeping the recipes it answers.
pub fn liquification_recipes<R>(
    explicit: Vec<R>,
    items: impl IntoIterator<Item = mod_api::ItemKey>,
    mut dynamic: impl FnMut(mod_api::ItemKey) -> Option<R>,
) -> Vec<R> {
    let mut recipes = explicit;
    for item in items {
        if let Some(recipe) = dynamic(item) {
            recipes.push(recipe);
        }
    }
    recipes
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::ItemsHost;

    /// `progressHandler(20)`: a 20-tick operation takes 1,000 ms, so the arrow is a fifth of the
    /// way through 200 ms in and starts again after 1,000.
    #[test]
    fn the_arrow_sweeps_once_per_operation() {
        assert_eq!(progress_at(20, 0), 0.0);
        assert_eq!(progress_at(20, 200), 0.2);
        assert_eq!(progress_at(20, 999), 0.999);
        assert_eq!(progress_at(20, 1_000), 0.0);
        assert_eq!(progress_at(20, 1_250), 0.25);
        // A machine with no processing time cannot make progress.
        assert_eq!(progress_at(0, 500), 0.0);
        assert_eq!(progress_at(-20, 500), 0.0);
    }

    /// `barProgressHandler`: the bar follows the same clock and says how long the operation takes,
    /// as `MekanismLang.TICKS_REQUIRED` with the tick count.
    #[test]
    fn a_bar_shows_the_operation_time_as_its_tooltip() {
        let bar = BarProgress::new(200);
        assert_eq!(bar.process_time(), 200);
        assert_eq!(bar.level_at(2_500), 0.25);
        assert_eq!(
            bar.tooltip(),
            &Text::translate("gui.mekanism.ticks_required", vec![Text::literal("200")])
        );
    }

    /// `getIndex`: cycling slots change one a second, and every one of them changes together.
    #[test]
    fn cycling_slots_change_one_a_second() {
        let stacks = ["a", "b", "c"];
        assert_eq!(current(&stacks, 0), Some(&"a"));
        assert_eq!(current(&stacks, 999), Some(&"a"));
        assert_eq!(current(&stacks, 1_000), Some(&"b"));
        assert_eq!(current(&stacks, 2_000), Some(&"c"));
        assert_eq!(current(&stacks, 3_000), Some(&"a"));
        assert_eq!(current::<&str>(&[], 5_000), None);
    }

    /// `getLiquificationRecipes`: the explicit recipes keep their order and each item with a food
    /// value adds one after them.
    #[test]
    fn liquification_recipes_append_the_food_items() {
        let host = crate::test_support::host_with(&["minecraft:apple", "minecraft:stone"]);
        let apple = host
            .item_key(&mod_api::Identifier::parse("minecraft:apple").expect("a valid id"))
            .expect("a resolved item");
        let stone = host
            .item_key(&mod_api::Identifier::parse("minecraft:stone").expect("a valid id"))
            .expect("a resolved item");
        let recipes = liquification_recipes(vec!["explicit"], [apple, stone], |item| {
            (item == apple).then_some("apple")
        });
        assert_eq!(recipes, vec!["explicit", "apple"]);
    }
}
