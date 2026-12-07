// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiFormulaicAssemblicator` (the formulaic assembler's screen).
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiFormulaicAssemblicator` | the power bar (159, 15, 15), the combined output slot (115, 16, 36 × 54), the tall progress arrow (86, 43), the energy tab, the crafting-grid status slot (88, 22), the encode button (7, 45, 14 × 14), the stock-control toggle (26, 75), the empty/fill toggle (44, 75), the craft-single and craft-available buttons (71, 89) and the auto-mode toggle (107, 75) |
//!
//! **What the screen reads comes from the menu's values.** Java's screen calls into
//! `TileEntityFormulaicAssemblicator` (`tile.getAutoMode()`, `tile.hasRecipe()`,
//! `tile.hasValidFormula()`, `tile.formula.isEmpty()`, `tile.usedEnergy()`); a screen on Sunrise has
//! no tile, so [`assemblicator_state_from_values`] reads the same values out of the menu's data
//! slots and payloads (`docs/gaps/port-w37.md`).
//!
//! The formula is the one thing Java's client computes from its own copy of the tile
//! (`GuiFormulaicAssemblicator.setCheckActive` reads the formula slot's stack and its
//! `FormulaComponent`): the port carries the nine formula stacks and eighteen stock-control entries
//! as payloads (`mekanism_miner::FORMULA_PAYLOADS`, `STOCK_CONTROL_PAYLOADS`) and the two flags the
//! client cannot derive — `has_valid_formula` and `formula_blank` — as tracked values
//! (`docs/gaps/port-w43.md`).
//!
//! The builder is `ScreenElements`, which the core mod's `MachineFamily::elements` hands the screen
//! catalogue for `mekanism:formulaic_assemblicator` (`crates/mekanism/src/content/e3b.rs`).

use std::sync::Arc;

use mekanism_miner::FORMULA_PAYLOADS;
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::{ElementSources, ScreenElements};
use mekanism_tile::menu_data::{MenuPlan, MenuValues};
use mod_api::ItemStack;

use crate::advanced::AssemblicatorState;
use crate::miner::pos_of;
use crate::readout::{MachineReadout, menu_values};

/// What `GuiFormulaicAssemblicator` reads, built from the values its menu tracks.
///
/// The six values are `TileEntityFormulaicAssemblicator.addContainerTrackers`'
/// (`TileEntityFormulaicAssemblicator.java:738-745`) plus the port's two flags; the formula's own
/// three reads are the payloads and those flags:
///
/// - `has_valid_formula` is `hasValidFormula`'s tracked value — Java recomputes it from the
///   client's tile copy, which a screen with no tile cannot;
/// - `formula_blank` is the "the formula slot holds a formula item with nothing written on it" half
///   of the encode button's `setCheckActive` (`GuiFormulaicAssemblicator.java:58-64`), which decodes
///   a component and so is a tracked value too;
/// - `formula_empty` is `tile.formula.isEmpty()`: a formula with no recipe and no stack is empty
///   (`crates/mekanism-miner/src/formula.rs`), so all nine formula payloads being empty is the same
///   question.
pub fn assemblicator_state_from_values(values: &MenuValues) -> AssemblicatorState {
    let auto = values.clone();
    let recipe = values.clone();
    let valid = values.clone();
    let blank = values.clone();
    let progress = values.clone();
    let formula = values.clone();
    AssemblicatorState {
        auto_mode: Arc::new(move || auto.bool_at("auto_mode")),
        has_recipe: Arc::new(move || recipe.bool_at("has_recipe")),
        has_valid_formula: Arc::new(move || valid.bool_at("has_valid_formula")),
        formula_empty: Arc::new(move || {
            FORMULA_PAYLOADS.iter().all(|name| {
                formula
                    .payload::<Option<ItemStack>>(name)
                    .flatten()
                    .is_none()
            })
        }),
        formula_blank: Arc::new(move || blank.bool_at("formula_blank")),
        // `getOperatingTicks() / (float) getTicksRequired()`: the assemblicator's own pair, not
        // the progress machine's (`TileEntityFormulaicAssemblicator.java:738-745` tracks both).
        progress: Arc::new(move || {
            mekanism_tile::prefab::scaled_progress(
                progress.i32_at("operating_ticks"),
                progress.i32_at("ticks_required"),
            )
        }),
    }
}

/// `GuiFormulaicAssemblicator`'s elements for one menu opening, from the values its menu tracks.
pub fn formulaic_assemblicator_elements(plan: MenuPlan) -> ScreenElements {
    Arc::new(
        move |screen: &mut MekanismScreen, sources: &ElementSources| {
            let Some(pos) = sources.pos else {
                return;
            };
            let values = menu_values(plan.clone(), sources);
            let read = MachineReadout::from_values(&values, Vec::<RecipeError>::new());
            let state = assemblicator_state_from_values(&values);
            crate::advanced::formulaic_assemblicator(screen, &read, pos_of(pos), &state);
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{elements, screen_for};
    use mekanism_screens::screen::registry::MenuData;
    use mekanism_tile::menu_data::SlotSource;
    use mod_api::wire::Writer;

    /// The assembler's layout, as its crate gives it: the base list, its six, the port's two flags
    /// and its 27 payloads.
    fn assemblicator_plan() -> MenuPlan {
        mekanism_miner::assemblicator::menu_plan()
    }

    /// A client reading `slots` (`AbstractContainerMenu.getData`).
    fn slots_of(slots: Vec<i32>) -> SlotSource {
        Arc::new(move |slot: usize| slots.get(slot).copied())
    }

    /// A payload store answering `bytes` at `property`.
    fn payloads_at(payloads: Vec<(i32, Vec<u8>)>) -> mekanism_tile::menu_data::PayloadSource {
        Arc::new(move |property: i32| {
            payloads
                .iter()
                .find(|(index, _)| *index == property)
                .map(|(_, bytes)| bytes.clone())
        })
    }

    /// `GuiFormulaicAssemblicator`'s three value reads are the menu's own: auto mode, whether the
    /// grid holds a recipe, and the progress pair — plus the two flags the port tracks so a screen
    /// with no tile can answer `hasValidFormula` and the encode button's `setCheckActive`.
    #[test]
    fn the_assemblicators_state_reads_the_values_its_menu_tracks() {
        let plan = assemblicator_plan();
        let mut slots = vec![0i32; plan.width() as usize];
        for (name, value) in [
            ("auto_mode", 1),
            ("has_recipe", 1),
            ("has_valid_formula", 1),
            ("formula_blank", 1),
            ("operating_ticks", 20),
            ("ticks_required", 40),
        ] {
            let slot = plan.extra(name).unwrap_or_else(|| panic!("{name}")).slot as usize;
            slots[slot] = value;
        }
        let values = MenuValues::new(plan, slots_of(slots));
        let state = assemblicator_state_from_values(&values);
        assert!((state.auto_mode)());
        assert!((state.has_recipe)());
        assert!((state.has_valid_formula)());
        assert!((state.formula_blank)());
        // `getOperatingTicks() / (float) getTicksRequired()`.
        assert_eq!((state.progress)(), 0.5);
        // No formula payload arrived, so the formula is empty (`tile.formula.isEmpty()`).
        assert!((state.formula_empty)());
    }

    /// The nine formula payloads are `tile.formula`: a recipe's stacks make the formula non-empty
    /// even with no recipe matched, and a formula with one stack is not blank.
    #[test]
    fn the_assemblicators_formula_comes_from_the_nine_payloads() {
        let mut host = mod_api::testing::FakeHost::new();
        let stone = crate::testkit::item(&mut host, "minecraft:stone");
        let stack = stone.as_stack().clone();
        let mut writer = Writer::new();
        writer.put(&Some(stack));
        let bytes = writer.into_bytes();
        let plan = assemblicator_plan();
        let empty_property = |name: &str| {
            plan.payloads
                .iter()
                .find(|slot| slot.name == Some(name))
                .unwrap_or_else(|| panic!("{name} is one of the assembler's payloads"))
                .property
        };
        let first = empty_property(FORMULA_PAYLOADS[0]);
        let second = empty_property(FORMULA_PAYLOADS[1]);
        assert_eq!(
            (first, second),
            (15, 16),
            "the nine formula payloads follow the base list's seven entries and the eight extras"
        );
        assert_eq!(
            plan.next_property(),
            15 + (FORMULA_PAYLOADS.len() + mekanism_miner::STOCK_CONTROL_PAYLOADS.len()) as i32,
            "fifteen data-slot entries and 27 payloads"
        );

        // One formula stack: the formula is not empty.
        let values = MenuValues::with_payloads(
            plan.clone(),
            slots_of(vec![0; plan.width() as usize]),
            payloads_at(vec![(first, bytes.clone())]),
        );
        let state = assemblicator_state_from_values(&values);
        assert!(!(state.formula_empty)(), "the formula holds a stack");

        // No payload at all: the formula is empty.
        let values = MenuValues::with_payloads(
            plan.clone(),
            slots_of(vec![0; plan.width() as usize]),
            payloads_at(Vec::new()),
        );
        assert!((assemblicator_state_from_values(&values).formula_empty)());
    }

    /// `GuiFormulaicAssemblicator.addGuiElements` over the menu's values.
    #[test]
    fn the_assemblicators_elements_are_its_panel() {
        let plan = assemblicator_plan();
        let mut slots = vec![0i32; plan.width() as usize];
        for (name, value) in [("auto_mode", 1), ("has_recipe", 1), ("ticks_required", 40)] {
            let slot = plan.extra(name).unwrap_or_else(|| panic!("{name}")).slot as usize;
            slots[slot] = value;
        }
        let sources = ElementSources {
            window: 1,
            menu: "mekanism:formulaic_assemblicator".to_owned(),
            block: Some("mekanism:formulaic_assemblicator".to_owned()),
            pos: Some([100, 64, -3]),
            backing_slots: 37,
            player_slots: 36,
            data_slots: plan.width() as usize,
            extra: Vec::new(),
            data: MenuData::new(),
            opening: None,
            payloads: Default::default(),
        };
        sources.data.set(&slots);
        let mut screen = screen_for("mekanism:formulaic_assemblicator");
        formulaic_assemblicator_elements(plan)(&mut screen, &sources);
        assert_eq!(
            elements(&screen),
            [
                ("bar", [159, 15, 6, 17]),
                ("gui_slot", [115, 16, 36, 54]),
                ("progress", [86, 43, 20, 15]),
                ("tab", [-26, 137, 26, 26]),
                ("gui_slot", [88, 22, 18, 18]),
                ("image_button", [7, 45, 14, 14]),
                ("image_button", [26, 75, 16, 16]),
                ("toggle_button", [44, 75, 16, 16]),
                ("image_button", [71, 75, 16, 16]),
                ("image_button", [89, 75, 16, 16]),
                ("image_button", [107, 75, 16, 16]),
            ]
        );
    }
}
