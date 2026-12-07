// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The formulaic assemblicator (`TileEntityFormulaicAssemblicator`).
//!
//! A crafting table with a formula slot: put a Crafting Formula in it and the machine keeps nine
//! input slots stocked with the recipe's ingredients, crafts from its 3×3 grid into six output
//! slots while auto mode runs, and can be told to craft one or everything by hand.
//!
//! # What the machine keeps
//!
//! | Key | Field |
//! |---|---|
//! | `auto` | whether auto mode crafts (`autoMode`) |
//! | `progress` | the crafting progress (`operatingTicks`) |
//! | `pulse` | the operations a redstone pulse still owes (`pulseOperations`) |
//! | `stock_control` | whether the input slots are kept per ingredient (`stockControl`) |
//!
//! Everything else (the formula, the last result, the remaining items, the stock map) is rebuilt:
//! the formula from the formula slot's component, the result from the engine's match of the grid.
//!
//! # The tile
//!
//! Java's tile holds its slots, its energy container and the crafting grid. The port's machine is
//! a value in the block entity's part state, so [`FormulaicTick`] names the slots (package B8's)
//! and the energy container (B1's), and [`AssemblicatorTile`] is the object that owns them: one
//! value a block entity builds, ticks and saves, like the miner's [`MinerTile`](crate::MinerTile).
//!
//! | Java | Here |
//! |---|---|
//! | `TileEntityFormulaicAssemblicator`'s constructor | [`AssemblicatorTile::new`] |
//! | `getInitialInventory`'s 35 slots | [`AssemblicatorTile::menu_slots`] |
//! | `getInitialEnergyContainer`'s `MachineEnergyContainer.input` | [`AssemblicatorTile::energy`] |
//! | `onUpdateServer` | [`AssemblicatorTile::tick`] |
//! | `saveAdditional`/`loadAdditional` | [`AssemblicatorTile::save`]/[`AssemblicatorTile::load`] |
//! | `addContainerTrackers` | [`AssemblicatorTile::track_container`] |
//! | `consume`'s eight arms | [`GuiArms`] for [`AssemblicatorTile`] |
//!
//! # Deviations
//!
//! Java's tile reads its own fields from every tracked getter and every slot rule. The port's
//! machine is behind the block entity's lock, so every tracked value reads it through W41's and
//! W45's seam (`MenuPlan::track_machine`, `MenuPlan::track_payload_machine`) — the six scalars, the
//! two port-only flags and the 27 payloads. What a **slot rule** reads stays one shared cell
//! ([`AssemblicatorView`]): the formula the input slots' rule and the grid's mode read, the stock
//! map, and the level the rule asks its recipe table through, refreshed where those values change.
//! Java's two slot listeners cannot reach the machine from the port's slots, so each sets a flag
//! the tick applies. See `docs/gaps/port-w43.md` and `docs/gaps/port-w47.md`.

use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};

use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_api::{AutomationType, ContentsListener, serialization_constants as keys};
use mekanism_capabilities::energy::{
    EnergyAttribute, MachineEnergyAttribute, MachineEnergyContainer, MachineEnergyTile,
    MultiTickProcessing, UpgradeAwareTile, UpgradeMaxLookup,
};
use mekanism_capabilities::holder::single::SingleConfigHolder;
use mekanism_capabilities::{EnergyHandlerManager, SideConfiguration};
use mekanism_components::FormulaComponent;
use mekanism_components::nbt_codec::HostComponentCodec;
use mekanism_inventory::BasicInventorySlot;
use mekanism_inventory::slot::{
    EnergyConversions, EnergyInventorySlot, FormulaicCraftingSlot, InputInventorySlot,
    OutputInventorySlot,
};
use mekanism_tile::component::upgrade::{MachineUpgrades, TileComponentUpgrade};
use mekanism_tile::facts::TileFacts;
use mekanism_tile::gui_interaction::{GuiArms, InteractionOutcome, ordinal};
use mekanism_tile::menu_data::{
    BaseValues, MenuPlan, MenuScalar, MenuShape, SyncValue, TrackedList, track,
};
use mekanism_tile::redstone::RedstoneControl;
use mekanism_tile::state::SharedState;
use mekanism_util::upgrade::get_ticks;
use mod_api::{
    BlockState, Compound, Host, HostTransaction, ItemResource, ItemStack, JavaString, LevelRef,
    ServerHost, Tag,
};

use crate::formula::{CraftingLookup, GRID_SLOTS, LevelCrafting, RecipeFormula};
use crate::miner::{boolean_or, int_or};

/// The recipes a stock control map has room for: eighteen input slots, two per ingredient
/// (`stockControlMap`).
pub const STOCK_CONTROL_SLOTS: usize = 18;

/// The assemblicator's own menu values after the base list, in Java's order, as `(name, width)`.
///
/// `TileEntityFormulaicAssemblicator.addContainerTrackers`
/// (`TileEntityFormulaicAssemblicator.java:738-745`): auto mode, the operating ticks, the ticks
/// required, whether the grid holds a recipe, stock control and `usedEnergy`. Its other eighteen
/// are payloads (`SyncableItemStack` nine times and `SyncableResource` eighteen times,
/// `:746-754`), which travel on the menu's payload channel ([`FORMULA_PAYLOADS`],
/// [`STOCK_CONTROL_PAYLOADS`]).
///
/// The last two are the port's own, and they are tracked values rather than payloads
/// (`docs/gaps/port-w32.md`'s `getActive` precedent): Java's screen recomputes both from the
/// formula on the client's own tile copy (`GuiFormulaicAssemblicator.addGuiElements`), which a
/// screen with no tile cannot do. `has_valid_formula` is `hasValidFormula`, and `formula_blank` is
/// the "the formula slot holds a formula item with nothing written on it" half of the encode
/// button's `setCheckActive`.
pub const MENU_VALUES: [(&str, usize); 8] = [
    ("auto_mode", <bool as SyncValue>::WIDTH),
    ("operating_ticks", <i32 as SyncValue>::WIDTH),
    ("ticks_required", <i32 as SyncValue>::WIDTH),
    ("has_recipe", <bool as SyncValue>::WIDTH),
    ("stock_control", <bool as SyncValue>::WIDTH),
    ("used_energy", <bool as SyncValue>::WIDTH),
    ("has_valid_formula", <bool as SyncValue>::WIDTH),
    ("formula_blank", <bool as SyncValue>::WIDTH),
];

/// The nine formula stacks the menu carries as payloads, in grid order
/// (`SyncableItemStack.create(() -> formula.getInputStack(i), …)`,
/// `TileEntityFormulaicAssemblicator.java:746-748`).
pub const FORMULA_PAYLOADS: [&str; GRID_SLOTS] = [
    "formula_0",
    "formula_1",
    "formula_2",
    "formula_3",
    "formula_4",
    "formula_5",
    "formula_6",
    "formula_7",
    "formula_8",
];

/// The eighteen stock-control entries the menu carries as payloads, in input-slot order
/// (`SyncableResource.createItem(() -> stockControlMap[i], …)`, `:749-752`).
///
/// Java sends the item resource; `mod_api::ItemResource` is process-local and not `Wire`
/// (`crates/sunrise-mod-vocab/src/content/resource.rs`), so each travels as a count-1
/// `Option<ItemStack>` and the client reads the stack (`docs/briefs/wiring-8.md` § W43).
pub const STOCK_CONTROL_PAYLOADS: [&str; STOCK_CONTROL_SLOTS] = [
    "stock_control_0",
    "stock_control_1",
    "stock_control_2",
    "stock_control_3",
    "stock_control_4",
    "stock_control_5",
    "stock_control_6",
    "stock_control_7",
    "stock_control_8",
    "stock_control_9",
    "stock_control_10",
    "stock_control_11",
    "stock_control_12",
    "stock_control_13",
    "stock_control_14",
    "stock_control_15",
    "stock_control_16",
    "stock_control_17",
];

/// The layout of every value the assemblicator's menu carries: `TileEntityMekanism`'s base list
/// (the redstone set, the energy container with the upgrade pair — the block supports upgrades —
/// and `getActive`), then [`MENU_VALUES`], then the two payload lists.
///
/// Its width is the menu file's `data_slots` (17: the base list's nine and the machine's eight),
/// and its payload entries take a property index and no data slot.
pub fn menu_plan() -> MenuPlan {
    MenuPlan::of(&menu_shape())
}

/// The shape [`menu_plan`] lays out.
pub fn menu_shape() -> MenuShape {
    let facts = mekanism_blocks::block_type("mekanism:formulaic_assemblicator")
        .map_or(TileFacts::PLAIN, |block_type| {
            TileFacts::of(block_type, true)
        });
    AssemblicatorTile::shape_over(facts)
}

/// How long one craft takes at the base rate (`BASE_TICKS_REQUIRED = 2 * 20`).
pub const BASE_TICKS_REQUIRED: i32 = 2 * 20;

/// The upgrades the assemblicator's block type supports
/// (`AttributeUpgradeSupport.SIMPLE_MACHINE_UPGRADES`: energy and speed).
pub const ASSEMBLICATOR_UPGRADES: [&str; 2] = [upgrade_ids::SPEED, upgrade_ids::ENERGY];

/// The view [`MachineEnergyContainer::input`] takes (`MachineEnergyTile`).
pub struct AssemblicatorEnergyTile {
    attribute: EnergyAttribute,
    installed: Arc<dyn Fn(&str) -> u32 + Send + Sync>,
}

impl AssemblicatorEnergyTile {
    /// A view with the block type's `attribute` and the tile's installed upgrades.
    pub fn new(
        attribute: EnergyAttribute,
        installed: Arc<dyn Fn(&str) -> u32 + Send + Sync>,
    ) -> Self {
        Self {
            attribute,
            installed,
        }
    }
}

impl UpgradeAwareTile for AssemblicatorEnergyTile {
    fn supports_upgrade(&self, upgrade_id: &str) -> bool {
        ASSEMBLICATOR_UPGRADES.contains(&upgrade_id)
    }

    fn installed_upgrades(&self, upgrade_id: &str) -> u32 {
        if !self.supports_upgrade(upgrade_id) {
            return 0;
        }
        (self.installed)(upgrade_id)
    }
}

impl MachineEnergyTile for AssemblicatorEnergyTile {
    fn energy_attribute(&self) -> &dyn MachineEnergyAttribute {
        &self.attribute
    }

    fn multi_tick_processing(&self) -> Option<&dyn MultiTickProcessing> {
        None
    }
}

/// The formulaic assemblicator's state (`TileEntityFormulaicAssemblicator`).
#[derive(Clone, Debug)]
pub struct FormulaicAssemblicator {
    ticks_required: i32,
    operating_ticks: i32,
    used_energy: bool,
    auto_mode: bool,
    /// Whether the crafting grid matches a recipe (`isRecipe`).
    is_recipe: bool,
    stock_control: bool,
    /// Whether the input slots must be reorganised (`needsOrganize`).
    needs_organize: bool,
    /// Whether moving items into the grid may still work (`canTryToMove`).
    can_try_move: bool,
    /// Which ingredient each input slot is kept stocked with (`stockControlMap`).
    stock_control_map: [Option<ItemResource>; STOCK_CONTROL_SLOTS],
    pulse_operations: i32,
    /// The formula the formula slot holds (`formula`).
    formula: RecipeFormula,
    /// What the current recipe assembles (`lastOutputStack`).
    last_output: Option<ItemStack>,
    /// What it leaves behind (`lastRemainingItems`).
    last_remaining: Vec<ItemStack>,
    /// The formula slot's stack when the formula was last read (`lastFormulaStack`).
    last_formula_stack: Option<ItemResource>,
}

impl Default for FormulaicAssemblicator {
    fn default() -> Self {
        Self::new()
    }
}

impl FormulaicAssemblicator {
    /// An assembler at its defaults.
    pub fn new() -> Self {
        Self {
            ticks_required: BASE_TICKS_REQUIRED,
            operating_ticks: 0,
            used_energy: false,
            auto_mode: false,
            is_recipe: false,
            stock_control: false,
            needs_organize: true,
            can_try_move: true,
            stock_control_map: std::array::from_fn(|_| None),
            pulse_operations: 0,
            formula: RecipeFormula::EMPTY,
            last_output: None,
            last_remaining: Vec::new(),
            last_formula_stack: None,
        }
    }

    /// The formula (`formula`).
    pub const fn formula(&self) -> &RecipeFormula {
        &self.formula
    }

    /// Sets the formula directly, as a decoded save or the formula slot's component would.
    #[cfg(test)]
    pub(crate) fn set_formula_for_test(&mut self, formula: RecipeFormula) {
        self.formula = formula;
    }

    /// Sets auto mode directly.
    #[cfg(test)]
    pub(crate) fn set_auto_mode_for_test(&mut self, auto_mode: bool) {
        self.auto_mode = auto_mode;
    }

    /// Sets the crafting progress directly.
    #[cfg(test)]
    pub(crate) fn set_operating_ticks_for_test(&mut self, ticks: i32) {
        self.operating_ticks = ticks;
    }

    /// Sets the outstanding pulse operations directly.
    #[cfg(test)]
    pub(crate) fn set_pulse_for_test(&mut self, operations: i32) {
        self.pulse_operations = operations;
    }

    /// Sets stock control directly.
    #[cfg(test)]
    pub(crate) fn set_stock_control_for_test(&mut self, stock_control: bool) {
        self.stock_control = stock_control;
    }

    /// Whether a recipe is in the grid (`hasRecipe`).
    pub const fn has_recipe(&self) -> bool {
        self.is_recipe
    }

    /// The crafting progress (`getOperatingTicks`).
    pub const fn operating_ticks(&self) -> i32 {
        self.operating_ticks
    }

    /// The ticks one craft takes (`getTicksRequired`).
    pub const fn ticks_required(&self) -> i32 {
        self.ticks_required
    }

    /// Whether the input slots are kept stocked per ingredient (`getStockControl`).
    pub const fn stock_control(&self) -> bool {
        self.stock_control
    }

    /// Whether auto mode runs (`getAutoMode`).
    pub const fn auto_mode(&self) -> bool {
        self.auto_mode
    }

    /// Whether the last tick spent energy (`usedEnergy`).
    pub const fn used_energy(&self) -> bool {
        self.used_energy
    }

    /// Sets the last matched output directly, for a test that needs a machine which has matched
    /// something without asking a level's recipe table (`FakeHost` answers none, Sunrise #7746).
    #[cfg(test)]
    pub(crate) fn set_last_output_for_test(&mut self, output: Option<ItemStack>) {
        self.last_output = output;
    }

    /// The stock control map (`stockControlMap`).
    pub const fn stock_control_map(&self) -> &[Option<ItemResource>; STOCK_CONTROL_SLOTS] {
        &self.stock_control_map
    }

    /// Whether there is a formula with a recipe (`hasValidFormula`).
    pub fn has_valid_formula(&self) -> bool {
        !self.formula.is_empty() && self.formula.valid()
    }

    /// What the current recipe assembles (`lastOutputStack`).
    pub fn last_output(&self) -> Option<&ItemStack> {
        self.last_output.as_ref()
    }

    /// What it leaves behind (`lastRemainingItems`).
    pub fn last_remaining(&self) -> &[ItemStack] {
        &self.last_remaining
    }

    /// Reads the formula slot and rebuilds the formula (`checkFormula`).
    ///
    /// A formula item whose component is invalid or holds nothing clears the formula; a component
    /// that names a different formula resets the progress.
    pub fn check_formula(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        formula_slot: &BasicInventorySlot,
    ) {
        let Some(formula_stack) = formula_slot.resource() else {
            self.formula = RecipeFormula::EMPTY;
            self.last_formula_stack = None;
            return;
        };
        // Java keeps the component as an object on the stack; the port decodes a tag, so a tick
        // whose formula slot did not change (`listenAndRecheckRecipe`'s other half) needs none:
        // an `ItemResource` names its item, its damage and its components, so an unchanged one has
        // an unchanged component.
        if !self.formula.is_empty() && self.last_formula_stack.as_ref() == Some(&formula_stack) {
            return;
        }
        let component = formula_component(&*host, &formula_stack);
        match component {
            Some(component) if !component.is_empty() && !component.invalid => {
                if self.formula.is_empty()
                    || self.last_formula_stack.as_ref() != Some(&formula_stack)
                {
                    self.load_formula(host, lookup, formula_slot, &formula_stack, &component);
                }
            }
            _ => self.formula = RecipeFormula::EMPTY,
        }
        // Loading can overwrite the stack, so the stored value is read back (`lastFormulaStack`).
        self.last_formula_stack = formula_slot.resource();
    }

    /// A formula built from the component, or the formula slot marked invalid
    /// (`loadFormula`).
    fn load_formula(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        formula_slot: &BasicInventorySlot,
        formula_stack: &ItemResource,
        component: &FormulaComponent,
    ) {
        let recipe = RecipeFormula::from_component(&*host, lookup, component);
        if recipe.valid() {
            if !self.formula.is_empty() && self.formula != recipe {
                // A different formula: the old progress does not carry over.
                self.operating_ticks = 0;
            }
            self.formula = recipe;
            return;
        }
        // The grid does not make anything: mark the item's component invalid
        // (`formulaSlot.setContents(stack.with(FORMULA_HOLDER, attachment.asInvalid()))`).
        let invalid = component.as_invalid();
        write_formula_component(host, formula_slot, formula_stack, &invalid);
        self.formula = RecipeFormula::EMPTY;
    }

    /// Writes the grid's recipe onto a blank formula item (`encodeFormula`).
    ///
    /// A formula item that already holds a component is left alone, whatever it holds; a grid that
    /// matches no recipe is not encoded at all.
    pub fn encode_formula(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        formula_slot: &BasicInventorySlot,
        grid: &[Arc<BasicInventorySlot>],
    ) {
        let Some(current) = formula_slot.resource() else {
            return;
        };
        let component = formula_component(&*host, &current).unwrap_or_else(FormulaComponent::empty);
        if !component.is_empty() {
            return;
        }
        let grid_stacks = grid_to_stacks(grid);
        let inventory: [Option<ItemResource>; GRID_SLOTS] =
            std::array::from_fn(|index| grid_stacks[index].as_ref().map(ItemResource::of));
        let formula = RecipeFormula::create(&*host, lookup, inventory);
        if !formula.valid() {
            return;
        }
        let encoded = FormulaComponent::new(formula.inventory().clone(), false);
        write_formula_component(host, formula_slot, &current, &encoded);
    }

    /// Re-matches the crafting grid (`recalculateRecipe`).
    pub fn recalculate_recipe(
        &mut self,
        host: &dyn Host,
        lookup: &dyn CraftingLookup,
        grid: &[Option<ItemStack>; GRID_SLOTS],
    ) {
        let was_recipe = self.is_recipe;
        let previous_output = self.last_output.clone();
        let previous_remaining_size = self.last_remaining.len();
        let previous_remaining = self.last_remaining.clone();
        if self.has_valid_formula() {
            let matched = lookup.match_grid(host, grid);
            match matched {
                None => {
                    self.is_recipe = false;
                    self.last_output = None;
                    self.last_remaining.clear();
                }
                Some(matched) => {
                    self.is_recipe = self.formula.recipe() == Some(&matched.recipe);
                    if self.is_recipe {
                        self.last_output = Some(matched.output.clone());
                        self.last_remaining =
                            matched.remainders.iter().flatten().cloned().collect();
                    } else {
                        self.last_output = None;
                        self.last_remaining.clear();
                    }
                }
            }
        } else {
            self.last_remaining.clear();
            let matched = lookup.match_grid(host, grid);
            match matched {
                None => self.last_output = None,
                Some(matched) => {
                    self.last_output = Some(matched.output.clone());
                    self.last_remaining = matched.remainders.iter().flatten().cloned().collect();
                }
            }
            self.is_recipe = self
                .last_output
                .as_ref()
                .is_some_and(|output| output.count() > 0);
        }
        // A changed result or remainder set lets the machine try again.
        let changed = self.is_recipe != was_recipe
            || self.last_output != previous_output
            || self.last_remaining.len() != previous_remaining_size
            || self
                .last_remaining
                .iter()
                .zip(previous_remaining.iter())
                .any(|(new, old)| !new.same_item(old) || !new.same_components(old));
        if changed {
            self.needs_organize = true;
            self.can_try_move = true;
        }
    }

    /// One server tick (`onUpdateServer`).
    pub fn server_tick(&mut self, tick: FormulaicTick<'_>) -> AssemblicatorTickResult {
        let FormulaicTick {
            host,
            level,
            energy,
            energy_slot,
            formula_slot,
            grid,
            inputs,
            outputs,
            redstone,
            can_function,
            lookup,
        } = tick;
        let mut result = AssemblicatorTickResult::default();
        // `checkFormula(level)` runs every tick: a formula item swapped for another, or taken out,
        // is read the tick it changes (`TileEntityFormulaicAssemblicator.java:242`). When the
        // loaded formula changes, re-match the grid immediately so `is_recipe`, `last_output`, and
        // `last_remaining` stay synchronized with the active formula.
        let formula_before = self.formula.clone();
        self.check_formula(host, lookup, formula_slot);
        if self.formula != formula_before {
            self.recalculate_recipe(&*host, lookup, &grid_to_stacks(grid));
            self.needs_organize = true;
            self.can_try_move = true;
        }
        if !self.formula.is_empty() && self.stock_control && self.needs_organize {
            self.build_stock_control_map();
            self.organize_stock(host, inputs);
            self.needs_organize = false;
        }
        // `energySlot.fillContainerOrConvert(null)`, after the stock organization and before the
        // machine spends anything (`:244`).
        energy_slot.fill_container_or_convert(host);
        if redstone != RedstoneControl::Pulse {
            self.pulse_operations = 0;
        } else if can_function {
            self.pulse_operations += 1;
        }
        if self.auto_mode && self.formula.is_empty() {
            self.next_mode(host, level, grid, inputs);
        }

        let mut client_energy_used = 0;
        let pulse_ready = redstone == RedstoneControl::Pulse && self.pulse_operations > 0;
        if self.auto_mode && !self.formula.is_empty() && (pulse_ready || can_function) {
            let mut can_operate = true;
            if !self.is_recipe {
                can_operate = self.move_items_to_grid(host, lookup, grid, inputs);
            }
            if can_operate {
                self.is_recipe = true;
                if self.operating_ticks >= self.ticks_required {
                    if self.do_single_craft(host, lookup, grid, inputs, outputs) {
                        self.operating_ticks = 0;
                        if self.pulse_operations > 0 {
                            self.pulse_operations -= 1;
                        }
                    }
                } else {
                    let energy_per_tick = energy.energy_per_tick();
                    let spent = host.transaction(|host, tx| -> Result<(), ()> {
                        let extracted = energy
                            .extract_energy(energy_per_tick, host, tx, AutomationType::Internal)
                            .map_err(|e| log::error!("Extracting assemblicator energy: {e}"))?;
                        if extracted != energy_per_tick {
                            return Err(());
                        }
                        Ok(())
                    });
                    if spent.is_ok() {
                        client_energy_used = energy_per_tick;
                        self.operating_ticks += 1;
                    }
                }
            } else {
                self.operating_ticks = 0;
            }
        } else {
            self.operating_ticks = 0;
        }
        self.used_energy = client_energy_used > 0;
        result.auto_mode = self.auto_mode;
        result.stock_control = self.stock_control;
        result.full = self.ticks_required;
        result
    }

    /// Executes the atomic craft transaction over `grid` and `outputs` without post-craft stock
    /// refill. If either the main output or any crafting remainder fails admission (e.g. full or
    /// refused output slots), the entire transaction rolls back leaving `grid` and `outputs`
    /// untouched (`TileEntityFormulaicAssemblicator.java:370-401`).
    fn craft_grid_atomically(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        grid: &[Arc<BasicInventorySlot>],
        outputs: &[Arc<BasicInventorySlot>],
    ) -> bool {
        // Menu actions and craftAll can run again before the root transaction delivers the
        // grid listener. Match the ingredients this operation would actually consume.
        self.recalculate_recipe(host, lookup, &grid_to_stacks(grid));
        let Some(output) = self.last_output.clone() else {
            return false;
        };
        let mut crafted = false;
        let outcome = host.transaction(|host, tx| -> Result<(), ()> {
            if !insert_into(host, tx, outputs, &output)? {
                return Err(());
            }
            for remaining in &self.last_remaining {
                if remaining.count() > 0 && !insert_into(host, tx, outputs, remaining)? {
                    return Err(());
                }
            }
            for slot in grid {
                if let Some(resource) = slot.resource()
                    && slot
                        .extract(&resource, 1, host, tx, AutomationType::Internal)
                        .map_err(|e| log::error!("Moving assemblicator inventory: {e}"))?
                        == 0
                {
                    return Err(());
                }
            }
            crafted = true;
            Ok(())
        });
        outcome.is_ok() && crafted
    }

    /// Crafts one item from the grid (`doSingleCraft`), or nothing when an output or remainder
    /// does not fit.
    pub fn do_single_craft(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        grid: &[Arc<BasicInventorySlot>],
        inputs: &[Arc<BasicInventorySlot>],
        outputs: &[Arc<BasicInventorySlot>],
    ) -> bool {
        if !self.craft_grid_atomically(host, lookup, grid, outputs) {
            return false;
        }
        if !self.formula.is_empty() {
            self.move_items_to_grid(host, lookup, grid, inputs);
        }
        true
    }

    /// Crafts one item (`craftSingle`), moving items into the grid first when it is stale.
    ///
    /// Both the optional stock-to-grid staging and the craft/remainder admission run inside one
    /// atomic server transaction: if output or remainder admission is refused, the entire
    /// transaction rolls back leaving the formula, stock, crafting grid, and outputs untouched.
    pub fn craft_single(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        grid: &[Arc<BasicInventorySlot>],
        inputs: &[Arc<BasicInventorySlot>],
        outputs: &[Arc<BasicInventorySlot>],
    ) -> bool {
        let saved_can_try_move = self.can_try_move;
        let saved_needs_organize = self.needs_organize;
        let saved_is_recipe = self.is_recipe;
        let saved_output = self.last_output.clone();
        let saved_remaining = self.last_remaining.clone();

        let committed = host.transaction(|host, _tx| -> Result<(), ()> {
            let mut can_operate = true;
            if !self.formula.is_empty() && !self.formula_matches_grid(&*host, lookup, grid) {
                can_operate = self.move_items_to_grid(host, lookup, grid, inputs);
            }
            if !can_operate || !self.craft_grid_atomically(host, lookup, grid, outputs) {
                return Err(());
            }
            Ok(())
        });
        if committed.is_err() {
            self.can_try_move = saved_can_try_move;
            self.needs_organize = saved_needs_organize;
            self.is_recipe = saved_is_recipe;
            self.last_output = saved_output;
            self.last_remaining = saved_remaining;
            return false;
        }
        if !self.formula.is_empty() {
            self.move_items_to_grid(host, lookup, grid, inputs);
        }
        true
    }

    /// Crafts until nothing more fits (`craftAll`).
    pub fn craft_all(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        grid: &[Arc<BasicInventorySlot>],
        inputs: &[Arc<BasicInventorySlot>],
        outputs: &[Arc<BasicInventorySlot>],
    ) {
        while self.craft_single(host, lookup, grid, inputs, outputs) {}
    }

    /// Fills the grid from the formula (`fillGrid`).
    pub fn fill_grid(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        grid: &[Arc<BasicInventorySlot>],
        inputs: &[Arc<BasicInventorySlot>],
    ) {
        if !self.formula.is_empty() {
            self.move_items_to_grid(host, lookup, grid, inputs);
        }
    }

    /// Empties the grid into the input slots (`emptyGrid`).
    pub fn empty_grid(
        &mut self,
        host: &mut dyn ServerHost,
        grid: &[Arc<BasicInventorySlot>],
        inputs: &[Arc<BasicInventorySlot>],
    ) {
        if self.formula.is_empty() {
            self.move_items_to_input(host, &NoRecipes, grid, inputs, true);
        }
    }

    /// Whether the grid holds exactly the formula (`formula.matches`).
    fn formula_matches_grid(
        &self,
        host: &dyn Host,
        lookup: &dyn CraftingLookup,
        grid: &[Arc<BasicInventorySlot>],
    ) -> bool {
        let slots = grid_to_stacks(grid);
        self.formula.matches(host, lookup, &slots)
    }

    /// Moves the input slots' items into the grid where the formula wants them
    /// (`moveItemsToGrid`).
    fn move_items_to_grid(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        grid: &[Arc<BasicInventorySlot>],
        inputs: &[Arc<BasicInventorySlot>],
    ) -> bool {
        if !self.can_try_move {
            return false;
        }
        let mut can_operate = true;
        for index in 0..grid.len().min(GRID_SLOTS) {
            let slot = &grid[index];
            let wanted =
                self.formula
                    .is_ingredient_in_pos(&*host, lookup, slot.resource().as_ref(), index);
            if !wanted && !self.try_move_to_grid(host, lookup, grid, inputs, index) {
                can_operate = false;
            }
        }
        if !can_operate {
            // Nothing stocked fits, so nothing changes until an input slot does.
            self.can_try_move = false;
        }
        can_operate
    }

    /// Moves one ingredient into grid slot `index` (`tryMoveToGrid`).
    fn try_move_to_grid(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        grid: &[Arc<BasicInventorySlot>],
        inputs: &[Arc<BasicInventorySlot>],
        index: usize,
    ) -> bool {
        let slot = &grid[index];
        // Whatever is in the slot and does not belong there goes back to the input slots.
        if let Some(resource) = slot.resource() {
            let stored = slot.amount_as_int();
            let moved = host.transaction(|host, tx| -> Result<(), ()> {
                let extracted = slot
                    .extract(&resource, stored, host, tx, AutomationType::Internal)
                    .map_err(|e| log::error!("Moving assemblicator inventory: {e}"))?;
                if extracted < stored {
                    return Err(());
                }
                if insert_resource(host, tx, inputs, &resource, stored)? {
                    Ok(())
                } else {
                    Err(())
                }
            });
            if moved.is_err() {
                return false;
            }
        }
        // Then find a stocked item the formula wants there.
        let mut tried: Vec<(ItemResource, bool)> = Vec::new();
        for stock in inputs {
            let Some(resource) = stock.resource() else {
                continue;
            };
            let valid = match tried.iter().find(|(known, _)| *known == resource) {
                Some((_, valid)) => *valid,
                None => {
                    let valid =
                        self.formula
                            .is_ingredient_in_pos(&*host, lookup, Some(&resource), index);
                    tried.push((resource.clone(), valid));
                    valid
                }
            };
            if !valid {
                continue;
            }
            let placed = host.transaction(|host, tx| -> Result<(), ()> {
                if stock
                    .extract(&resource, 1, host, tx, AutomationType::Internal)
                    .map_err(|e| log::error!("Moving assemblicator inventory: {e}"))?
                    == 0
                {
                    return Err(());
                }
                if slot
                    .insert(&resource, 1, host, tx, AutomationType::Internal)
                    .map_err(|e| log::error!("Moving assemblicator inventory: {e}"))?
                    != 1
                {
                    return Err(());
                }
                Ok(())
            });
            if placed.is_ok() {
                return true;
            }
        }
        false
    }

    /// Pushes the grid back into the input slots (`moveItemsToInput`,
    /// `TileEntityFormulaicAssemblicator.java:519-538`).
    fn move_items_to_input(
        &mut self,
        host: &mut dyn ServerHost,
        lookup: &dyn CraftingLookup,
        grid: &[Arc<BasicInventorySlot>],
        inputs: &[Arc<BasicInventorySlot>],
        force_push: bool,
    ) {
        for (index, slot) in grid.iter().enumerate() {
            if slot.is_empty() {
                continue;
            }
            let Some(resource) = slot.resource() else {
                continue;
            };
            let belongs = self
                .formula
                .is_ingredient_in_pos(host, lookup, Some(&resource), index);
            // Java: `if (forcePush || !formula.isEmpty() && !formula.isIngredientInPos(...))`.
            if !force_push && (self.formula.is_empty() || belongs) {
                continue;
            }
            let moved = host.transaction(|host, tx| -> Result<(), ()> {
                let amount = slot.amount_as_int();
                let inserted = crate::lookup::insert_stacking(
                    host,
                    tx,
                    inputs,
                    &resource,
                    amount,
                    AutomationType::Internal,
                )
                .map_err(|e| log::error!("Returning grid contents: {e}"))?;
                if inserted > 0
                    && slot
                        .extract(&resource, inserted, host, tx, AutomationType::Internal)
                        .map_err(|e| log::error!("Moving assemblicator inventory: {e}"))?
                        == inserted
                {
                    Ok(())
                } else {
                    Err(())
                }
            });
            if let Err(error) = moved
                && error != mod_api::TransactionError::Aborted(())
            {
                log::error!("Returning grid contents: {error:?}");
            }
        }
    }

    /// Steps the machine's mode (`nextMode`): auto mode on needs a formula, and turning it on
    /// loosens the grid.
    pub fn next_mode(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        grid: &[Arc<BasicInventorySlot>],
        inputs: &[Arc<BasicInventorySlot>],
    ) {
        if self.auto_mode {
            self.operating_ticks = 0;
            self.auto_mode = false;
        } else if !self.formula.is_empty() {
            let lookup = LevelCrafting::new(level);
            self.move_items_to_input(host, &lookup, grid, inputs, false);
            self.auto_mode = true;
        }
    }

    /// The previous mode (`previousMode`): there are only two.
    pub fn previous_mode(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        grid: &[Arc<BasicInventorySlot>],
        inputs: &[Arc<BasicInventorySlot>],
    ) {
        self.next_mode(host, level, grid, inputs);
    }

    /// An input slot changed (`inputSlotChanged`, `TileEntityFormulaicAssemblicator.java:151-158`):
    /// stock control may owe an organisation, and the grid may take an item again.
    ///
    /// Java writes both lines inside the slot's listener; the port's listener sets a flag and the
    /// tick calls this before the work the listener would have preceded (`docs/gaps/port-w47.md`).
    pub fn input_slot_changed(&mut self) {
        self.needs_organize = self.stock_control;
        self.can_try_move = true;
    }

    /// Turns stock control on or off (`toggleStockControl`).
    pub fn toggle_stock_control(
        &mut self,
        host: &mut dyn ServerHost,
        _level: LevelRef,
        formula_empty: bool,
        inputs: &[Arc<BasicInventorySlot>],
    ) {
        // Server only: the caller's tick is a server tick (`toggleStockControl`'s
        // `!level.isClientSide()` guard).
        if formula_empty {
            return;
        }
        self.stock_control = !self.stock_control;
        if self.stock_control {
            self.build_stock_control_map();
            self.organize_stock(host, inputs);
        }
        self.needs_organize = false;
    }

    /// Reorganises the input slots so each ingredient has its own (`organizeStock`).
    pub fn organize_stock(
        &mut self,
        host: &mut dyn ServerHost,
        inputs: &[Arc<BasicInventorySlot>],
    ) {
        if self.formula.is_empty() {
            return;
        }
        let organized = host.transaction(|host, tx| -> Result<(), ()> {
            // What is stored, in first-seen order, then clear the slots.
            let mut stored: Vec<(ItemResource, i32)> = Vec::new();
            for slot in inputs {
                if let Some(resource) = slot.resource() {
                    let amount = slot.amount_as_int();
                    if let Some((_, count)) =
                        stored.iter_mut().find(|(known, _)| *known == resource)
                    {
                        *count += amount;
                    } else {
                        stored.push((resource.clone(), amount));
                    }
                    slot.set_contents(empty_contents(), Some((host, tx)))
                        .map_err(|e| log::error!("Setting organized slot: {e:?}"))?;
                }
            }
            // Fill the controlled slots first, then the free ones.
            let mut free = std::collections::VecDeque::new();
            for (index, slot) in inputs.iter().enumerate() {
                let Some(item) = self.stock_control_map.get(index).and_then(Option::as_ref) else {
                    free.push_front(slot);
                    continue;
                };
                let count = stored
                    .iter_mut()
                    .find(|(known, count)| known == item && *count > 0);
                if let Some((_, count)) = count {
                    let take = (*count).min(stock_capacity(host, slot, item)?);
                    slot.set_contents(
                        stack_contents(item, take)
                            .map_err(|e| log::error!("Organizing stock: {e}"))?,
                        Some((host, tx)),
                    )
                    .map_err(|e| log::error!("Setting organized slot: {e:?}"))?;
                    *count -= take;
                } else {
                    free.push_back(slot);
                }
            }
            for (item, mut left) in stored {
                while left > 0 {
                    let Some(slot) = free.pop_front() else { break };
                    let take = left.min(stock_capacity(host, slot, &item)?);
                    slot.set_contents(
                        stack_contents(&item, take)
                            .map_err(|e| log::error!("Organizing stock: {e}"))?,
                        Some((host, tx)),
                    )
                    .map_err(|e| log::error!("Setting organized slot: {e:?}"))?;
                    left -= take;
                }
                if left > 0 {
                    // Cannot fit it all: let the whole thing roll back.
                    return Err(());
                }
            }
            Ok(())
        });
        if let Err(error) = organized
            && error != mod_api::TransactionError::Aborted(())
        {
            log::error!("Organizing assemblicator stock: {error:?}");
        }
    }

    /// Rebuilds which input slot holds which ingredient (`buildStockControlMap`): two slots per
    /// ingredient occurrence, the rest uncontrolled.
    pub fn build_stock_control_map(&mut self) {
        if self.formula.is_empty() {
            return;
        }
        let mut index = 0;
        for (item, count) in self.formula.inputs() {
            for _ in 0..count {
                if index < STOCK_CONTROL_SLOTS {
                    self.stock_control_map[index] = Some(item.clone());
                    index += 1;
                }
                if index < STOCK_CONTROL_SLOTS {
                    self.stock_control_map[index] = Some(item.clone());
                    index += 1;
                }
            }
        }
        for slot in self.stock_control_map.iter_mut().skip(index) {
            *slot = None;
        }
    }
}

/// What a tick of the assembler tells the block entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AssemblicatorTickResult {
    /// The auto mode after the tick (the machine may have stepped it).
    pub auto_mode: bool,
    /// The stock control setting after the tick.
    pub stock_control: bool,
    /// The ticks one craft needs after the tick.
    pub full: i32,
}

/// What the assembler's tick reads from its block entity.
pub struct FormulaicTick<'a> {
    /// The server host.
    pub host: &'a mut dyn ServerHost,
    /// The level the machine stands in.
    pub level: LevelRef,
    /// Its energy container.
    pub energy: &'a MachineEnergyContainer<AssemblicatorEnergyTile>,
    /// Its charging slot (`energySlot`), which fills the container before the machine spends
    /// anything (`energySlot.fillContainerOrConvert(null)`).
    pub energy_slot: &'a EnergyInventorySlot,
    /// Its formula slot.
    pub formula_slot: &'a BasicInventorySlot,
    /// Its 3×3 crafting grid (`craftingGridSlots`).
    pub grid: &'a [Arc<BasicInventorySlot>],
    /// Its eighteen input slots (`inputSlots`).
    pub inputs: &'a [Arc<BasicInventorySlot>],
    /// Its six output slots (`outputSlots`).
    pub outputs: &'a [Arc<BasicInventorySlot>],
    /// Its redstone mode.
    pub redstone: RedstoneControl,
    /// Whether redstone lets it run (`canFunction`).
    pub can_function: bool,
    /// The engine's crafting match.
    pub lookup: &'a dyn CraftingLookup,
}

/// A [`CraftingLookup`] that never matches, for the moves that only need "does the formula want
/// this here" and not a fresh match, and for the input slot's rule before the first tick has
/// reported the level it would ask the recipe table through.
struct NoRecipes;

impl CraftingLookup for NoRecipes {
    fn match_grid(
        &self,
        _host: &dyn Host,
        _slots: &[Option<ItemStack>; GRID_SLOTS],
    ) -> Option<mod_api::RecipeMatch> {
        None
    }
}

// organizeStock redistributes existing contents. Java's validator accepts any item here;
// the formula restriction belongs to the insertion predicate and does not reduce capacity.
fn stock_capacity(
    host: &dyn Host,
    slot: &BasicInventorySlot,
    item: &ItemResource,
) -> Result<i32, ()> {
    let max = host
        .max_stack_size(item.item())
        .ok_or_else(|| log::error!("Unknown stack size while organizing {item:?}"))?;
    Ok(i64::from(max).min(slot.raw_capacity()) as i32)
}

/// An empty stack of items.
fn empty_contents() -> mekanism_api::resource::LargeResourceStack<ItemResource> {
    mekanism_api::resource::LargeResourceStack::empty()
}

/// `count` of `item` as a slot's contents.
fn stack_contents(
    item: &ItemResource,
    count: i32,
) -> Result<mekanism_api::resource::LargeResourceStack<ItemResource>, mekanism_api::PreconditionError>
{
    mekanism_api::resource::LargeResourceStack::of_opt(Some(item.clone()), i64::from(count))
}

/// The grid's slots as the engine's crafting input.
fn grid_to_stacks(grid: &[Arc<BasicInventorySlot>]) -> [Option<ItemStack>; GRID_SLOTS] {
    std::array::from_fn(|index| {
        grid.get(index)
            .and_then(|slot| slot.resource())
            .and_then(|resource| resource.to_stack(1))
    })
}

/// Inserts one stack into the given slots, stacking first (`IMekanismResourceHandler.insert`).
fn insert_into(
    host: &mut dyn ServerHost,
    tx: &mod_api::TransactionContext,
    slots: &[Arc<BasicInventorySlot>],
    stack: &ItemStack,
) -> Result<bool, ()> {
    insert_resource(
        host,
        tx,
        slots,
        &ItemResource::of(stack),
        stack.count() as i32,
    )
}

/// Inserts `amount` of `resource` into the given slots, stacking first
/// (`IMekanismResourceHandler.insert`'s distribution).
fn insert_resource(
    host: &mut dyn ServerHost,
    tx: &mod_api::TransactionContext,
    slots: &[Arc<BasicInventorySlot>],
    resource: &ItemResource,
    amount: i32,
) -> Result<bool, ()> {
    Ok(
        crate::lookup::insert_stacking(host, tx, slots, resource, amount, AutomationType::Internal)
            .map_err(|e| log::error!("Stacking assemblicator inventory: {e}"))?
            == amount,
    )
}

/// The formula component a stack holds (`MekanismDataComponents.FORMULA_HOLDER`).
fn formula_component(host: &dyn mod_api::Host, stack: &ItemResource) -> Option<FormulaComponent> {
    let id = mod_api::ComponentId::new("mekanism:formula")?;
    let value = stack.value(host, &id)?;
    mekanism_components::descriptors::FORMULA_HOLDER.decode(host, &value)
}

/// Writes `component` onto the formula slot's stack
/// (`formulaSlot.setContents(stack.with(FORMULA_HOLDER, component), …)`).
fn write_formula_component(
    host: &mut dyn ServerHost,
    formula_slot: &BasicInventorySlot,
    stack: &ItemResource,
    component: &FormulaComponent,
) {
    let Some(tag) = mekanism_components::descriptors::FORMULA_HOLDER.encode(&*host, component)
    else {
        return;
    };
    let Some(mut patched) = stack.to_stack(formula_slot.amount_as_int().max(1) as u32) else {
        return;
    };
    let mut patch = Compound::new();
    patch.insert(JavaString::from("mekanism:formula"), tag);
    if let Err(error) = patched.apply_components(&patch) {
        log::error!("Writing encoded formula component: {error:?}");
        return;
    }
    let contents = match stack_contents(&ItemResource::of(&patched), formula_slot.amount_as_int()) {
        Ok(contents) => contents,
        Err(error) => {
            log::error!("Building encoded formula stack: {error}");
            return;
        }
    };
    if let Err(error) =
        host.transaction(|host, tx| formula_slot.set_contents(contents, Some((host, tx))))
    {
        log::error!("Writing encoded formula to slot: {error:?}");
    }
}

/// Writes the assembler's own fields (`saveAdditional`).
pub fn write_additional(assembler: &FormulaicAssemblicator, output: &mut Compound) {
    output.insert(
        JavaString::from(keys::AUTO),
        Tag::Byte(assembler.auto_mode as i8),
    );
    output.insert(
        JavaString::from(keys::PROGRESS),
        Tag::Int(assembler.operating_ticks),
    );
    output.insert(
        JavaString::from(keys::PULSE),
        Tag::Int(assembler.pulse_operations),
    );
    output.insert(
        JavaString::from(keys::STOCK_CONTROL),
        Tag::Byte(assembler.stock_control as i8),
    );
}

/// Reads the assembler's own fields (`loadAdditional`).
pub fn read_additional(assembler: &mut FormulaicAssemblicator, input: &Compound) {
    assembler.auto_mode = boolean_or(input, keys::AUTO, false);
    assembler.operating_ticks = int_or(input, keys::PROGRESS, 0);
    assembler.pulse_operations = int_or(input, keys::PULSE, 0);
    assembler.stock_control = boolean_or(input, keys::STOCK_CONTROL, false);
}

/// Whether the assembler accepts a redstone mode: every mode, `PULSE` included
/// (`supportsMode`).
pub const fn supports_mode(_mode: RedstoneControl) -> bool {
    true
}

/// Applies the speed upgrades to the craft time (`recalculateUpgrades`).
pub fn recalculate_upgrades(
    assembler: &mut FormulaicAssemblicator,
    speed_installed: i32,
    speed_max: u32,
) {
    assembler.ticks_required = get_ticks(BASE_TICKS_REQUIRED, speed_installed, speed_max);
}

// ============================================================================================
// The tile: one block entity's worth of the machine
// ============================================================================================

/// The formula item (`MekanismItems.CRAFTING_FORMULA`), which is all the formula slot accepts
/// (`FORMULA_SLOT_VALIDATOR`).
pub const FORMULA_ITEM: &str = "mekanism:crafting_formula";

/// `listenAndRecheckRecipe`: the formula slot or a grid slot changed, so the grid must be matched
/// again. Java's listener calls `recalculateRecipe` inside the slot's write; the port's slots are
/// built before the tile exists, so it sets this flag and the tick applies it
/// (`docs/gaps/port-w47.md`).
const FLAG_RECHECK: u8 = 1;

/// `inputSlotChanged`: an input slot changed, so stock control may owe a re-organisation and the
/// grid may take an item again.
const FLAG_INPUT_CHANGED: u8 = 2;

/// The values a slot's own rule reads, where they change.
///
/// A slot's validator is a `'static` closure with no machine to borrow (`docs/gaps/port-w42.md`:
/// a validator is given a `&dyn Host` but no level), so the tile publishes them here: the formula
/// the input slots' rule reads, the stock map, and the level the rule asks the recipe table
/// through. One cell, refreshed where those values change — the tick, a load and a GUI arm — and
/// never locked while the machine's own lock is held (`docs/briefs/wiring-8.md`, rule 7).
///
/// The machine's own tracked values do not read it: they read the machine through the list's
/// reader (`MachineTile::menu_value`/`menu_payload`, W45).
#[derive(Clone, Debug, PartialEq)]
pub struct AssemblicatorView {
    /// `formula`: what the input slots' rule reads.
    pub formula: RecipeFormula,
    /// `stockControl`: whether the input slots are kept per ingredient.
    pub stock_control: bool,
    /// `stockControlMap`: which ingredient each input slot is kept stocked with.
    pub stock_control_map: [Option<ItemResource>; STOCK_CONTROL_SLOTS],
    /// The level the last tick ran in (`level` and `worldPosition`), which the input slots' rule
    /// asks the recipe table through (`isValidIngredient(level, …)`). `None` before the first tick.
    pub level: Option<LevelRef>,
    /// `getAutoMode`: the grid slots refuse external inserts while it is on
    /// (`FormulaicCraftingSlot`).
    pub auto_mode: bool,
}

impl Default for AssemblicatorView {
    fn default() -> Self {
        Self {
            formula: RecipeFormula::EMPTY,
            stock_control: false,
            stock_control_map: std::array::from_fn(|_| None),
            level: None,
            auto_mode: false,
        }
    }
}

/// One formulaic assemblicator block entity's value: its slots, its energy container, the machine
/// and the values a menu payload reads.
pub struct AssemblicatorTile {
    /// The machine itself (`TileEntityFormulaicAssemblicator`'s own fields).
    assembler: FormulaicAssemblicator,
    /// The formula slot (`formulaSlot`, `BasicInventorySlot.at(FORMULA_SLOT_VALIDATOR, …, 6, 26)`).
    formula_slot: Arc<BasicInventorySlot>,
    /// The eighteen input slots (`inputSlots`, 9 by 2 at (8, 98)).
    input_slots: Vec<Arc<BasicInventorySlot>>,
    /// The 3×3 crafting grid (`craftingGridSlots`, at (26, 17)).
    grid: Vec<Arc<BasicInventorySlot>>,
    /// The six output slots (`outputSlots`, 2 by 3 at (116, 17)).
    output_slots: Vec<Arc<BasicInventorySlot>>,
    /// The charging slot (`energySlot`, `fillOrConvert(…, 152, 76)`).
    energy_slot: Arc<EnergyInventorySlot>,
    /// The machine's energy buffer (`MachineEnergyContainer.input`).
    energy: MachineEnergyContainer<AssemblicatorEnergyTile>,
    /// Installed upgrades (`TileComponentUpgrade::upgrades_of`), which the energy tile also reads.
    upgrades: Arc<dyn Fn(&str) -> u32 + Send + Sync>,
    /// The tile's upgrade component (`TileEntityMekanism.upgradeComponent`), `None` for a block
    /// type that declares no `AttributeUpgradeSupport` (`supportsUpgrades()`).
    upgrade_component: Option<Arc<MachineUpgrades>>,
    /// The block type's support flags (`setSupportedTypes`).
    facts: TileFacts,
    /// The block type's attributes, for the facing read.
    attributes: &'static mekanism_blocks::AttributeSet,
    /// The tile's live state (`currentActive`, the redstone mode, the comparator level).
    state: SharedState,
    /// The block's place (`level` and `worldPosition`). Java's tile holds both from the moment it
    /// is built; the port's learns them from its tick ([`Self::tick`], the only source), so a GUI
    /// arm that arrives before the first tick answers `Ignored` and the input slots' rule falls
    /// back to the formula's own items.
    place: Option<(LevelRef, [i32; 3])>,
    /// The values a slot's rule reads ([`AssemblicatorView`]).
    view: Arc<std::sync::Mutex<AssemblicatorView>>,
    /// Java's two slot listeners' flags ([`FLAG_RECHECK`], [`FLAG_INPUT_CHANGED`]): the slots are
    /// built before the tile exists, so each writes here and the tick applies it.
    flags: Arc<AtomicU8>,
    /// The formula slot's stack `formula_blank` was last read from, and that read: a component
    /// decode per tick would be a decode per tick for a value that only changes with the stack.
    blank: Option<(Option<ItemResource>, bool)>,
    /// Sided `ENERGY` capability holder (`TileEntityFormulaicAssemblicator.java:146-149`:
    /// `SingleConfigHolder.energy`), bound once by the resident.
    energy_handler: OnceLock<EnergyHandlerManager>,
    /// Last observed server game time, read by `energy_handler`'s `LastEnergyTracker`.
    game_time: Arc<AtomicI64>,
    /// A test's stand-in for the level's recipe table: `FakeHost` answers none (`Sunrise #7746`,
    /// PR #7764), so a test that needs the machine to match a grid sets this and the tick and the
    /// arms ask [`NoRecipes`] instead of [`LevelCrafting`] (`docs/gaps/port-w43.md`).
    #[cfg(test)]
    no_recipes: bool,
}

impl std::fmt::Debug for AssemblicatorTile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssemblicatorTile")
            .field("auto_mode", &self.assembler.auto_mode())
            .field("operating_ticks", &self.assembler.operating_ticks())
            .field("has_recipe", &self.assembler.has_recipe())
            .finish()
    }
}

impl AssemblicatorTile {
    /// `TileEntityFormulaicAssemblicator`'s constructor: the formula slot, the eighteen input
    /// slots, the 3×3 grid, the six output slots, the charging slot over a
    /// `MachineEnergyContainer`, and the block type's facts.
    ///
    /// `energy_attribute` and `conversions` are the block type's `AttributeEnergy` (as
    /// `mekanism_machines::base::energy_attribute`) and the energy-conversion table
    /// `EnergyInventorySlot.fillOrConvert` reads, which the content table passes in: the
    /// assemblicator sits below `mekanism-machines` (that crate depends on
    /// `mekanism-machine-screens`, which depends on this one), so it cannot read either itself.
    ///
    /// `None` when the block type declares no energy the container will take, which is what
    /// `MachineEnergyContainer` refuses.
    pub fn new(
        block_type: &'static mekanism_blocks::content::blocktype::BlockType,
        energy_attribute: EnergyAttribute,
        conversions: Arc<dyn EnergyConversions>,
    ) -> Option<Self> {
        let assembler = FormulaicAssemblicator::new();
        // `TileEntityMekanism`'s base class builds the component before anything reads the
        // installed upgrades (`TileEntityMekanism.java:325-327`), and the energy container keeps
        // this query from construction, so the component comes first.
        let upgrade_component = MachineUpgrades::new(block_type);
        let upgrades: Arc<dyn Fn(&str) -> u32 + Send + Sync> = match &upgrade_component {
            Some(component) => component.query(),
            None => Arc::new(|_| 0),
        };
        let energy = match MachineEnergyContainer::input(
            Arc::new(AssemblicatorEnergyTile::new(
                energy_attribute,
                Arc::clone(&upgrades),
            )),
            None,
        ) {
            Ok(energy) => energy,
            Err(error) => {
                log::error!("Creating assemblicator energy container: {error}");
                return None;
            }
        };
        let view = Arc::new(std::sync::Mutex::new(AssemblicatorView::default()));
        // Java installs two listeners before its slots exist
        // (`TileEntityFormulaicAssemblicator.java:151-166`); the port's slots are built before the
        // tile exists, so each writes a flag the tick applies. The first tick must match the grid,
        // which is what `matched: None` did.
        let flags = Arc::new(AtomicU8::new(FLAG_RECHECK));
        let recheck: Arc<dyn ContentsListener> = {
            let flags = Arc::clone(&flags);
            Arc::new(move || {
                flags.fetch_or(FLAG_RECHECK, Ordering::Relaxed);
            })
        };
        let input_changed: Arc<dyn ContentsListener> = {
            let flags = Arc::clone(&flags);
            Arc::new(move || {
                flags.fetch_or(FLAG_INPUT_CHANGED, Ordering::Relaxed);
            })
        };
        // `BasicInventorySlot.at(FORMULA_SLOT_VALIDATOR, listenAndRecheckRecipe, 6, 26)`.
        let formula_slot = BasicInventorySlot::at_capacity(
            1,
            |host: &dyn Host, resource: &ItemResource| is_formula_item(host, resource),
            Some(Arc::clone(&recheck)),
            6,
            26,
        );
        // `for (int slotY = 0; slotY < 2; slotY++) for (int slotX = 0; slotX < 9; slotX++)`:
        // `InputInventorySlot.at(isItemValid, …, inputSlotChanged, 8 + slotX * 18, 98 + slotY * 18)`.
        let input_slots = (0..2i32)
            .flat_map(|row| (0..9i32).map(move |column| (row * 9 + column, row, column)))
            .map(|(index, row, column)| {
                InputInventorySlot::at_validated(
                    input_rule(&view, usize::try_from(index).expect("an input slot index")),
                    Some(Arc::clone(&input_changed)),
                    8 + column * 18,
                    98 + row * 18,
                )
                .base()
                .clone()
            })
            .collect();
        // `for (int slotY = 0; slotY < 3; slotY++) for (int slotX = 0; slotX < 3; slotX++)`:
        // `FormulaicCraftingSlot.at(this::getAutoMode, listenAndRecheckRecipe, …, 26 + slotX * 18,
        // 17 + slotY * 18)`.
        let auto_mode = Arc::clone(&view);
        let grid = (0..3i32)
            .flat_map(|row| (0..3i32).map(move |column| (row, column)))
            .map(|(row, column)| {
                FormulaicCraftingSlot::at(
                    auto_mode_supplier(&auto_mode),
                    Some(Arc::clone(&recheck)),
                    26 + column * 18,
                    17 + row * 18,
                )
                .base()
                .clone()
            })
            .collect();
        // `for (int slotY = 0; slotY < 3; slotY++) for (int slotX = 0; slotX < 2; slotX++)`:
        // `OutputInventorySlot.at(listener, 116 + slotX * 18, 17 + slotY * 18)`.
        let output_slots = (0..3i32)
            .flat_map(|row| (0..2i32).map(move |column| (row, column)))
            .map(|(row, column)| {
                OutputInventorySlot::at(None, 116 + column * 18, 17 + row * 18)
                    .base()
                    .clone()
            })
            .collect();
        // `EnergyInventorySlot.fillOrConvert(energyContainer, this::getLevel, listener, 152, 76)`.
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            Arc::new(energy.clone()) as Arc<dyn EnergyContainer>,
            conversions,
            None,
            152,
            76,
        );
        Some(Self {
            assembler,
            formula_slot,
            input_slots,
            grid,
            output_slots,
            energy_slot,
            energy,
            upgrades,
            upgrade_component: upgrade_component.map(Arc::new),
            facts: TileFacts::of(block_type, true),
            attributes: block_type.attributes(),
            state: SharedState::empty(),
            place: None,
            view,
            flags,
            blank: None,
            energy_handler: OnceLock::new(),
            game_time: Arc::new(AtomicI64::new(0)),
            #[cfg(test)]
            no_recipes: false,
        })
    }

    /// The block type's support flags.
    pub const fn facts(&self) -> TileFacts {
        self.facts
    }

    /// The tile's live state (`currentActive`, the redstone mode, `progress`).
    pub fn state(&self) -> SharedState {
        self.state.clone_handle()
    }

    /// The block type's attributes, for the active state's read and write.
    pub const fn attributes(&self) -> &'static mekanism_blocks::AttributeSet {
        self.attributes
    }

    /// The machine itself (`TileEntityFormulaicAssemblicator`'s own fields).
    pub const fn assembler(&self) -> &FormulaicAssemblicator {
        &self.assembler
    }

    /// The machine itself, for a menu's edits (`nextMode`, the craft buttons).
    pub const fn assembler_mut(&mut self) -> &mut FormulaicAssemblicator {
        &mut self.assembler
    }

    /// The formula slot (`formulaSlot`).
    pub const fn formula_slot(&self) -> &Arc<BasicInventorySlot> {
        &self.formula_slot
    }

    /// The eighteen input slots (`inputSlots`).
    pub fn input_slots(&self) -> &[Arc<BasicInventorySlot>] {
        &self.input_slots
    }

    /// The 3×3 crafting grid (`craftingGridSlots`).
    pub fn grid(&self) -> &[Arc<BasicInventorySlot>] {
        &self.grid
    }

    /// The six output slots (`outputSlots`).
    pub fn output_slots(&self) -> &[Arc<BasicInventorySlot>] {
        &self.output_slots
    }

    /// The charging slot (`energySlot`).
    pub const fn energy_slot(&self) -> &Arc<EnergyInventorySlot> {
        &self.energy_slot
    }

    /// The machine's energy buffer (`MachineEnergyContainer`).
    pub const fn energy(&self) -> &MachineEnergyContainer<AssemblicatorEnergyTile> {
        &self.energy
    }

    /// The machine's energy buffer as a trait object (`MachineTile::energy_container`).
    pub fn energy_container(&self) -> Arc<dyn EnergyContainer> {
        Arc::new(self.energy.clone())
    }

    /// Binds the assembler's sided `ENERGY` handler
    /// (`TileEntityFormulaicAssemblicator.java:146-149`: `SingleConfigHolder.energy`).
    pub fn bind_energy_handler(
        &self,
        sides: Arc<dyn SideConfiguration>,
    ) -> Option<&EnergyHandlerManager> {
        Some(self.energy_handler.get_or_init(|| {
            let holder = SingleConfigHolder::energy(self.energy_container(), sides);
            let clock = Arc::clone(&self.game_time);
            EnergyHandlerManager::new(Arc::new(holder), move || clock.load(Ordering::Relaxed))
        }))
    }

    /// The bound sided `ENERGY` handler (`MachineTile::energy_handler`).
    pub fn energy_handler(&self) -> Option<&EnergyHandlerManager> {
        self.energy_handler.get()
    }

    /// Rotates the energy handler's received-energy tracker for the current level tick.
    pub fn check_energy_tick(&self, game_time: i64) {
        self.game_time.store(game_time, Ordering::Relaxed);
        if let Some(manager) = self.energy_handler.get() {
            manager.last_energy_tracker().check_tick_changed();
        }
    }

    /// The block's place (`level` and `worldPosition`): what the last tick reported, which the
    /// GUI's arms read. `None` before the first tick.
    pub const fn place(&self) -> Option<(LevelRef, [i32; 3])> {
        self.place
    }

    /// Sets the place the tick would report, for the GUI arms' tests: `tick` also re-matches the
    /// grid through the level, which a fake host answers with no recipe at all
    /// (`docs/gaps/port-w43.md`).
    #[cfg(test)]
    pub(crate) fn set_place_for_test(&mut self, level: LevelRef, pos: [i32; 3]) {
        self.place = Some((level, pos));
    }

    /// Asks [`NoRecipes`] instead of the level's recipe table, for a test: `FakeHost` implements
    /// no `Backend::level_recipe_for` yet (Sunrise #7746, PR #7764), so a test that drives an arm
    /// which matches the grid must not reach it (`docs/gaps/port-w43.md`).
    #[cfg(test)]
    pub(crate) fn use_no_recipes_for_test(&mut self) {
        self.no_recipes = true;
    }

    /// The menu's own slots in `getInitialInventory`'s order: the formula slot, the eighteen input
    /// slots, the 3×3 grid, the six output slots and the charging slot.
    pub fn menu_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        let mut slots = Vec::with_capacity(
            1 + self.input_slots.len() + self.grid.len() + self.output_slots.len() + 1,
        );
        slots.push(Arc::clone(&self.formula_slot));
        slots.extend(self.input_slots.iter().cloned());
        slots.extend(self.grid.iter().cloned());
        slots.extend(self.output_slots.iter().cloned());
        slots.push(self.energy_slot.base().clone());
        slots
    }

    /// Installed upgrades (`TileComponentUpgrade::upgrades_of`).
    pub fn upgrades(&self) -> &(dyn Fn(&str) -> u32 + Send + Sync) {
        &*self.upgrades
    }

    /// The tile's upgrade component (`IUpgradeTile.getComponent`), `None` for a block type that
    /// declares no `AttributeUpgradeSupport` (`supportsUpgrades()`).
    ///
    /// A clone of the component behind [`MachineUpgrades`], which is what the `upgrades` action and
    /// the upgrade slots reach (`crates/mekanism/src/content/mod.rs`, `MachineTile::upgrades`).
    pub fn upgrades_component(&self) -> Option<TileComponentUpgrade> {
        self.upgrade_component
            .as_ref()
            .map(|component| (**component.component()).clone())
    }

    /// `TileComponentUpgrade.tickServer`, then the assembler's own numbers when an upgrade changed
    /// (`TileEntityFormulaicAssemblicator.recalculateUpgrades`,
    /// `TileEntityFormulaicAssemblicator.java:724-729`).
    ///
    /// C3's order calls this at step 3 (`mekanism_tile::tick::run`), before the machine's own tick
    /// at step 7, so a speed upgrade installed this tick already shortens this tick's craft — the
    /// same tick Java's `setUpgrades` → `recalculateUpgrades` ran in. Nothing happens for a block
    /// type with no upgrade support.
    pub fn tick_upgrades(&mut self, host: &mut dyn ServerHost) {
        let Some(component) = &self.upgrade_component else {
            return;
        };
        component.tick_server(host);
        if !component.take_recalculated() {
            return;
        }
        // The `SPEED` arm: `UpgradeUtils.getTicks(BASE_TICKS_REQUIRED, speed, installed)` over the
        // speed upgrade's datapack maximum, the same maximum the machines' `Upgrades` carries.
        let max = UpgradeMaxLookup::DEFAULT_MEKANISM.speed_max.unwrap_or(0);
        let speed = (self.upgrades)(upgrade_ids::SPEED) as i32;
        recalculate_upgrades(&mut self.assembler, speed, max);
        // `super.recalculateUpgrades` (`TileEntityMekanism.java:1216-1224`): the energy container's
        // rates follow a speed or energy upgrade, and the port recomputes both rather than tracking
        // which upgrade moved.
        self.energy
            .update_energy(UpgradeMaxLookup::DEFAULT_MEKANISM);
    }

    /// The machine's own scalar a tracked menu value reads, by the name
    /// [`Self::track_container`] tracks it under (`TileEntityFormulaicAssemblicator`'s getters,
    /// which Java's `Syncable*.create(this::getX, …)` closes over).
    ///
    /// `formula_blank` is one of them: Java's screen recomputes it from the formula item's
    /// component (`GuiFormulaicAssemblicator.java:58-64`), which the tile memoises with a host
    /// ([`Self::refresh_view`]) and this answers without one (`docs/briefs/wiring-9.md`, rule 3).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        let assembler = &self.assembler;
        Some(match name {
            "auto_mode" => MenuScalar::Bool(assembler.auto_mode()),
            "operating_ticks" => MenuScalar::Int(assembler.operating_ticks()),
            "ticks_required" => MenuScalar::Int(assembler.ticks_required()),
            "has_recipe" => MenuScalar::Bool(assembler.has_recipe()),
            "stock_control" => MenuScalar::Bool(assembler.stock_control()),
            "used_energy" => MenuScalar::Bool(assembler.used_energy()),
            "has_valid_formula" => MenuScalar::Bool(assembler.has_valid_formula()),
            "formula_blank" => {
                MenuScalar::Bool(self.blank.as_ref().is_some_and(|(_, blank)| *blank))
            }
            _ => return None,
        })
    }

    /// The machine's own payload value, as its `Wire` bytes, by the name [`Self::track_container`]
    /// tracks it under: `TileEntityFormulaicAssemblicator`'s nine formula stacks
    /// (`SyncableItemStack.create(() -> formula.getInputStack(i), …)`, `:746-748`) and eighteen
    /// stock-control entries (`SyncableResource.createItem(() -> stockControlMap[i], …)`,
    /// `:749-752`).
    ///
    /// Each travels as a count-1 `Option<ItemStack>` because an `ItemResource` is process-local and
    /// not `Wire`, so `MenuPlan::track_payload_machine` decodes the bytes as `Option<ItemStack>`
    /// and the client reads the stack (W43's row). `None` for a name that is not a payload.
    pub fn menu_payload(&self, name: &str) -> Option<Vec<u8>> {
        let stack: Option<ItemStack> = if let Some(index) = payload_index(name, "formula_") {
            if index >= GRID_SLOTS {
                return None;
            }
            self.assembler
                .formula()
                .input_stack(index)
                .and_then(|item| item.to_stack(1))
        } else {
            let index = payload_index(name, "stock_control_")?;
            if index >= STOCK_CONTROL_SLOTS {
                return None;
            }
            self.assembler
                .stock_control_map()
                .get(index)
                .and_then(Option::as_ref)
                .map(|item| item.as_stack().clone())
        };
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&stack);
        Some(writer.into_bytes())
    }

    /// What a mixin-free save has to write: `TileState`'s scalars, the machine's own keys and the
    /// upgrade component's child compound (`component_upgrade`).
    pub fn save(&self, tag: &mut Compound) {
        self.save_with_host(&crate::save::RegistryItems, tag);
    }

    pub fn save_with_host(
        &self,
        lookup: &(impl mod_api::ItemIdLookup + ?Sized),
        tag: &mut Compound,
    ) {
        self.state.lock().write(self.facts, tag);
        write_additional(&self.assembler, tag);
        tag.remove(&JavaString::from(keys::ENERGY_CONTAINER));
        mekanism_components::save_single_to_nbt(
            tag,
            keys::ENERGY_CONTAINER,
            Some(&self.energy),
            |e, t| e.serialize_tag(t),
        );
        if let Some(component) = &self.upgrade_component {
            component.save_with_host(lookup, tag);
        }
    }

    /// `loadAdditional`: the tile's state and the machine's own keys, the upgrade component's child
    /// compound (`TileComponentUpgrade.deserialize`), stored energy, then the values a slot's rule
    /// reads and the formula slot's blank memo.
    ///
    /// `host` is the load's own, so the component reads its two slots as well as its counts.
    pub fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) {
        {
            let mut tile = self.state.lock();
            tile.read(self.facts, tag);
        }
        read_additional(&mut self.assembler, tag);
        if let Some(component) = &self.upgrade_component {
            component.load_with_host(host, tag);
            let max = UpgradeMaxLookup::DEFAULT_MEKANISM.speed_max.unwrap_or(0);
            let speed = (self.upgrades)(upgrade_ids::SPEED) as i32;
            recalculate_upgrades(&mut self.assembler, speed, max);
            self.energy
                .update_energy(UpgradeMaxLookup::DEFAULT_MEKANISM);
        }
        if let Err(error) = self.energy.set_energy(0, None) {
            log::error!("mekanism: resetting assemblicator energy before load: {error}");
        }
        mekanism_components::read_single_from_nbt(
            tag,
            keys::ENERGY_CONTAINER,
            Some(&self.energy),
            |e, t| e.deserialize_tag(t),
        );
        // Java's `onLoad` reads the formula and re-matches; the port has no level here (a load's
        // host has none for a recipe read), so the first tick does both and this publishes what
        // the load restored.
        self.refresh_view(&*host);
    }

    /// Publishes the values a slot's rule reads ([`AssemblicatorView`]), and memoises the formula
    /// slot's blank read that [`Self::menu_value`] answers.
    ///
    /// The lock is taken for the write only: a slot's rule takes it while the tick moves items, so
    /// holding it across the tick would deadlock a non-reentrant mutex
    /// (`docs/briefs/wiring-8.md`, rule 7).
    pub fn refresh_view(&mut self, host: &dyn Host) {
        let slot_stack = self.formula_slot.resource();
        if !matches!(&self.blank, Some((seen, _)) if *seen == slot_stack) {
            let blank = formula_blank(host, &self.formula_slot);
            self.blank = Some((slot_stack, blank));
        }
        let assembler = &self.assembler;
        let next = AssemblicatorView {
            formula: assembler.formula().clone(),
            stock_control: assembler.stock_control(),
            stock_control_map: assembler.stock_control_map().clone(),
            level: self.place.map(|(level, _)| level),
            auto_mode: assembler.auto_mode(),
        };
        *self
            .view
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = next;
    }

    /// The base values the assembler's menu tracks (`TileEntityMekanism.addContainerTrackers`).
    pub fn base_values(&self) -> BaseValues {
        let container = self.energy.clone();
        let per_tick = self.energy.clone();
        let adjustable = self.facts.supports_upgrades || container.adjustable_rates();
        BaseValues::new(self.facts, &self.state).with_energy(
            Arc::new(container) as Arc<dyn EnergyContainer>,
            Arc::new(move || per_tick.energy_per_tick()),
            adjustable,
        )
    }

    /// What the assembler tracks, without values: the base list's shape, its own values in Java's
    /// order (`MENU_VALUES`), then its payloads (`FORMULA_PAYLOADS`, `STOCK_CONTROL_PAYLOADS`).
    pub fn menu_shape(&self) -> MenuShape {
        Self::shape_over(self.facts)
    }

    /// The shape of the assembler's menu values over `facts` alone, which is what a client screen
    /// has (no block entity): `menu_shape` for a live machine and this for its screen.
    pub fn shape_over(facts: TileFacts) -> MenuShape {
        let mut payloads =
            Vec::with_capacity(FORMULA_PAYLOADS.len() + STOCK_CONTROL_PAYLOADS.len());
        payloads.extend_from_slice(&FORMULA_PAYLOADS);
        payloads.extend_from_slice(&STOCK_CONTROL_PAYLOADS);
        MenuShape {
            redstone: facts.supports_redstone,
            energy: Some(facts.supports_upgrades),
            active: true,
            extras: MENU_VALUES.to_vec(),
            payloads,
            ..MenuShape::default()
        }
    }

    /// The layout of every value [`Self::track_container`] tracks: the base list, then the
    /// assembler's own (`TrackedList::next_slot()` once tracked, which is the menu file's
    /// `data_slots`).
    pub fn menu_plan(&self) -> MenuPlan {
        MenuPlan::of(&self.menu_shape())
    }

    /// Tracks every value the assembler's menu carries (`addContainerTrackers`), in Java's order:
    /// the base list, its six, the two port-only flags, then the nine formula stacks and the
    /// eighteen stock-control entries.
    pub fn track_container(&self, tracked: &mut TrackedList) {
        let mut plan = track(tracked, &self.base_values());
        let assembler = &self.assembler;
        plan.track_machine(tracked, "auto_mode", assembler.auto_mode());
        plan.track_machine(tracked, "operating_ticks", assembler.operating_ticks());
        plan.track_machine(tracked, "ticks_required", assembler.ticks_required());
        plan.track_machine(tracked, "has_recipe", assembler.has_recipe());
        plan.track_machine(tracked, "stock_control", assembler.stock_control());
        plan.track_machine(tracked, "used_energy", assembler.used_energy());
        plan.track_machine(tracked, "has_valid_formula", assembler.has_valid_formula());
        // The two port-only flags: `has_valid_formula` is a machine read, and `formula_blank` is
        // the memoised component read `menu_value` answers by name.
        plan.track_machine(
            tracked,
            "formula_blank",
            self.blank.as_ref().is_some_and(|(_, blank)| *blank),
        );
        // `SyncableItemStack.create(() -> formula.getInputStack(i), …)`, then
        // `SyncableResource.createItem(() -> stockControlMap[i], …)`: 27 payloads read from the
        // machine through the list's reader (W47).
        for name in FORMULA_PAYLOADS {
            plan.track_payload_machine::<Option<ItemStack>>(tracked, name, None);
        }
        for name in STOCK_CONTROL_PAYLOADS {
            plan.track_payload_machine::<Option<ItemStack>>(tracked, name, None);
        }
        debug_assert_eq!(plan.width(), self.menu_plan().width());
        debug_assert_eq!(plan.next_property(), self.menu_plan().next_property());
    }

    /// `onUpdateServer`: the two slot listeners' flags, the energy slot, the machine's tick and the
    /// values a slot's rule reads. `true` would ask for an update packet, which the base tile's
    /// flag owns (`mekanism_tile::tick::run`, as for the miner).
    pub fn tick(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        _state: BlockState,
    ) -> bool {
        // `TileEntityFormulaicAssemblicator` holds its `level` and `worldPosition` from
        // construction; the port's tile learns them here, and the GUI's own arms read them.
        self.place = Some((level, pos));
        if self.energy_handler.get().is_some()
            && let Some(time) = level.game_time(&*host)
        {
            self.check_energy_tick(time);
        }
        let level_lookup = LevelCrafting::new(level);
        #[cfg(test)]
        let lookup: &dyn CraftingLookup = if self.no_recipes {
            &NoRecipes
        } else {
            &level_lookup
        };
        #[cfg(not(test))]
        let lookup: &dyn CraftingLookup = &level_lookup;
        // Decode any newly inserted/swapped formula BEFORE applying `FLAG_RECHECK` so
        // `recalculate_recipe` validates the grid against the active formula on the same tick.
        let formula_before = self.assembler.formula().clone();
        self.assembler
            .check_formula(host, lookup, &self.formula_slot);
        let formula_changed = *self.assembler.formula() != formula_before;
        // Java's two slot listeners (`listenAndRecheckRecipe`, `inputSlotChanged`): the port's slots
        // are built before the tile exists, so each sets a flag and the tick applies it before the
        // work the listener would have preceded (`docs/gaps/port-w47.md`). The first tick matches
        // because `new` starts the flags at `FLAG_RECHECK`.
        let flags = self.flags.swap(0, Ordering::Relaxed);
        if formula_changed || (flags & FLAG_RECHECK != 0) {
            let grid = grid_to_stacks(&self.grid);
            self.assembler.recalculate_recipe(&*host, lookup, &grid);
        }
        if formula_changed || (flags & FLAG_INPUT_CHANGED != 0) {
            self.assembler.input_slot_changed();
        }
        let (redstone, can_function) = {
            let tile = self.state.lock();
            (
                tile.redstone.control_type(),
                tile.redstone
                    .is_redstone_activated(self.facts.supports_redstone),
            )
        };
        self.assembler.server_tick(FormulaicTick {
            host,
            level,
            energy: &self.energy,
            energy_slot: &self.energy_slot,
            formula_slot: &self.formula_slot,
            grid: &self.grid,
            inputs: &self.input_slots,
            outputs: &self.output_slots,
            redstone,
            can_function,
            lookup,
        });
        // The values a slot's rule reads (the formula, the stock map, the level, the mode): one
        // cell, published before the tick that broadcasts it.
        self.refresh_view(&*host);
        false
    }

    /// The recipe viewer's "+": the crafting grid is the input and the six output slots the
    /// result (`FormulaicRecipeTransferInfo`'s `getRecipeSlots`/`getInventorySlots`).
    pub fn recipe_containers(&self) -> mekanism_tile::menu_data::RecipeContainers {
        mekanism_tile::menu_data::RecipeContainers::new(
            self.grid.clone(),
            self.output_slots.clone(),
        )
    }
}

impl GuiArms for AssemblicatorTile {
    /// `TileEntityFormulaicAssemblicator.consume`'s eight arms
    /// (`PacketGuiInteract.GuiInteraction`): `ENCODE_FORMULA` (`encodeFormula`),
    /// `STOCK_CONTROL_BUTTON` (`toggleStockControl`), `CRAFT_SINGLE`/`CRAFT_ALL`,
    /// `EMPTY_GRID`/`FILL_GRID` and `NEXT_MODE`/`PREVIOUS_MODE`.
    ///
    /// Every one of them reads the machine's level in Java (`(level, tile, _, _)`), which the port
    /// builds its crafting lookup from, so an arm that arrives before the first tick reports the
    /// place answers `Ignored` (as the miner's three place-reading arms do,
    /// `docs/gaps/port-w40.md`).
    fn consume(
        &mut self,
        host: &mut dyn ServerHost,
        interaction: u16,
        _extra: i32,
    ) -> InteractionOutcome {
        let Some((level, _)) = self.place else {
            return InteractionOutcome::Ignored;
        };
        let level_lookup = LevelCrafting::new(level);
        #[cfg(test)]
        let lookup: &dyn CraftingLookup = if self.no_recipes {
            &NoRecipes
        } else {
            &level_lookup
        };
        #[cfg(not(test))]
        let lookup: &dyn CraftingLookup = &level_lookup;
        match interaction {
            ordinal::ENCODE_FORMULA => {
                self.assembler
                    .encode_formula(host, lookup, &self.formula_slot, &self.grid)
            }
            ordinal::STOCK_CONTROL_BUTTON => {
                let formula_empty = self.assembler.formula().is_empty();
                self.assembler
                    .toggle_stock_control(host, level, formula_empty, &self.input_slots);
            }
            ordinal::CRAFT_SINGLE => {
                self.assembler.craft_single(
                    host,
                    lookup,
                    &self.grid,
                    &self.input_slots,
                    &self.output_slots,
                );
            }
            ordinal::CRAFT_ALL => self.assembler.craft_all(
                host,
                lookup,
                &self.grid,
                &self.input_slots,
                &self.output_slots,
            ),
            ordinal::EMPTY_GRID => {
                self.assembler
                    .empty_grid(host, &self.grid, &self.input_slots);
            }
            ordinal::FILL_GRID => {
                self.assembler
                    .fill_grid(host, lookup, &self.grid, &self.input_slots);
            }
            ordinal::NEXT_MODE => {
                self.assembler
                    .next_mode(host, level, &self.grid, &self.input_slots);
            }
            ordinal::PREVIOUS_MODE => {
                self.assembler
                    .previous_mode(host, level, &self.grid, &self.input_slots);
            }
            _ => return InteractionOutcome::Ignored,
        }
        // The values a slot's rule reads (the formula, the stock map, the mode): one cell,
        // published before the tick that broadcasts it.
        self.refresh_view(&*host);
        InteractionOutcome::Handled
    }
}

/// The formula slot's rule (`FORMULA_SLOT_VALIDATOR`): a crafting formula item only.
fn is_formula_item(host: &dyn Host, resource: &ItemResource) -> bool {
    let Ok(id) = mod_api::Identifier::parse(FORMULA_ITEM) else {
        return false;
    };
    host.item_key(&id) == Some(resource.item())
}

/// The payload index a name carries (`"formula_3"` → `3`), or `None` when `name` does not start
/// with `prefix` or the rest is not a number.
fn payload_index(name: &str, prefix: &str) -> Option<usize> {
    name.strip_prefix(prefix)?.parse().ok()
}

/// The formula slot holds a formula item with nothing written on it
/// (`GuiFormulaicAssemblicator.setCheckActive`'s read: `CRAFTING_FORMULA.is(resource) &&
/// resource.getOrDefault(FORMULA_HOLDER, FormulaComponent.EMPTY).isEmpty()`).
fn formula_blank(host: &dyn Host, formula_slot: &BasicInventorySlot) -> bool {
    let Some(resource) = formula_slot.resource() else {
        return false;
    };
    if !is_formula_item(host, &resource) {
        return false;
    }
    formula_component(host, &resource).is_none_or(|component| component.is_empty())
}

/// Java's input slot rule (`InputInventorySlot.at`'s `isItemValid`,
/// `TileEntityFormulaicAssemblicator.java:172-185`): with no formula anything goes; an invalid
/// formula takes nothing; stock control pins the slot to its ingredient; otherwise the item must be
/// one of the recipe's.
fn input_rule(
    view: &Arc<std::sync::Mutex<AssemblicatorView>>,
    index: usize,
) -> impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static {
    let view = Arc::clone(view);
    move |host: &dyn Host, item: &ItemResource| {
        let view = view
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        if view.formula.is_empty() {
            return true;
        }
        if !view.formula.valid() {
            return false;
        }
        if view.stock_control
            && let Some(stock) = view.stock_control_map.get(index).cloned().flatten()
        {
            return stock.matches(item.as_stack());
        }
        match view.level {
            Some(level) => view
                .formula
                .is_valid_ingredient(host, &LevelCrafting::new(level), item),
            // Before the first tick there is no level to ask the recipe table through, so the
            // formula's own items are what it accepts (`docs/gaps/port-w43.md`).
            None => view.formula.is_valid_ingredient(host, &NoRecipes, item),
        }
    }
}

/// `this::getAutoMode`, which the grid slots read (`FormulaicCraftingSlot`).
fn auto_mode_supplier(
    view: &Arc<std::sync::Mutex<AssemblicatorView>>,
) -> Arc<dyn Fn() -> bool + Send + Sync> {
    let view = Arc::clone(view);
    Arc::new(move || {
        view.lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .auto_mode
    })
}

#[cfg(test)]
mod p77_tests {
    use super::*;
    use crate::formula::CRAFTING_RECIPE_TYPE;
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_blocks::content::blocktype::block_type;
    use mod_api::prelude::*;
    use mod_api::{Identifier, LevelHost as _, RecipeMatch};

    fn test_tile() -> AssemblicatorTile {
        let block = block_type("mekanism:formulaic_assemblicator").expect("assemblicator block");
        AssemblicatorTile::new(
            block,
            EnergyAttribute::constant(100, BASE_TICKS_REQUIRED),
            Arc::new(crate::test_support::NoConversions),
        )
        .expect("assemblicator tile")
    }

    fn seed_remainder_recipe(
        host: &mut mekanism_test_host::TestHost,
        coal: &ItemResource,
        planks: &ItemResource,
        diamond: &ItemResource,
        stick: &ItemResource,
    ) {
        let mut pattern = vec![None; GRID_SLOTS];
        pattern[0] = Some(coal.item());
        pattern[1] = Some(planks.item());
        let mut remainders = vec![None; GRID_SLOTS];
        remainders[0] = Some(stick.to_stack(1).expect("stick remainder 1"));
        remainders[1] = Some(stick.to_stack(1).expect("stick remainder 2"));
        host.crafting_recipes.insert(
            (CRAFTING_RECIPE_TYPE.to_owned(), 3, 3, pattern),
            RecipeMatch::new(
                Identifier::parse("mekanism:p77_remainder_recipe").expect("recipe id"),
                diamond.to_stack(1).expect("diamond output"),
                remainders,
                0.0,
                0,
            ),
        );
    }

    fn encoded_formula_stack(
        host: &dyn Host,
        formula_item: &ItemResource,
        coal: &ItemResource,
        planks: &ItemResource,
    ) -> ItemResource {
        let mut inv: [Option<ItemResource>; GRID_SLOTS] = std::array::from_fn(|_| None);
        inv[0] = Some(coal.clone());
        inv[1] = Some(planks.clone());
        let component = FormulaComponent::new(inv, false);
        let tag = mekanism_components::descriptors::FORMULA_HOLDER
            .encode(host, &component)
            .expect("encoded formula tag");
        let mut stack = formula_item.to_stack(1).expect("formula stack");
        let mut patch = Compound::new();
        patch.insert(JavaString::from("mekanism:formula"), tag);
        stack.apply_components(&patch).expect("apply formula patch");
        ItemResource::of(&stack)
    }

    /// Failed remainder admission in `craft_single` (both from a populated grid and when pulling
    /// from stock) rolls back atomically, preserving the formula, stock, crafting grid, outputs,
    /// and energy; freeing room for the remainders commits output + remainders cleanly
    /// (`TileEntityFormulaicAssemblicator.java:370-414`).
    #[test]
    fn failed_remainder_admission_rolls_back_formula_stock_grid_and_energy() {
        let mut fake = mod_api::testing::FakeHost::new();
        let coal = crate::test_support::item(&mut fake, "minecraft:coal");
        let planks = crate::test_support::item(&mut fake, "minecraft:oak_planks");
        let diamond = crate::test_support::item(&mut fake, "minecraft:diamond");
        let stick = crate::test_support::item(&mut fake, "minecraft:stick");
        let stone = crate::test_support::item(&mut fake, "minecraft:stone");
        let formula_item = crate::test_support::item(&mut fake, "mekanism:crafting_formula");
        let mut host = mekanism_test_host::TestHost::from(fake);
        let level = host.fake.level.level();
        let state = host.fake.block_state([0, 64, 0]).expect("state");

        seed_remainder_recipe(&mut host, &coal, &planks, &diamond, &stick);
        let formula_res = encoded_formula_stack(&host, &formula_item, &coal, &planks);

        let mut tile = test_tile();
        tile.energy().set_energy(2_000, None).expect("set energy");
        tile.formula_slot()
            .set_contents(
                LargeResourceStack::of(formula_res.clone(), 1).expect("f"),
                None,
            )
            .expect("set formula");

        // Occupy output slots 0..=4 with full stacks of stone so ONLY output slot 5 is empty:
        // slot 5 can hold the `diamond` output, leaving ZERO room for the `stick` remainders!
        let max_stone = host.max_stack_size(stone.item()).expect("stone max") as i64;
        for slot in &tile.output_slots()[0..5] {
            slot.set_contents(
                LargeResourceStack::of(stone.clone(), max_stone).expect("stone"),
                None,
            )
            .expect("block output slot");
        }

        // Put ingredients directly in grid slots 0 & 1 AND backup stock in input slots 0 & 1.
        tile.grid()[0]
            .set_contents(LargeResourceStack::of(coal.clone(), 2).expect("coal"), None)
            .expect("grid 0");
        tile.grid()[1]
            .set_contents(
                LargeResourceStack::of(planks.clone(), 2).expect("planks"),
                None,
            )
            .expect("grid 1");
        tile.input_slots()[0]
            .set_contents(
                LargeResourceStack::of(coal.clone(), 3).expect("stock coal"),
                None,
            )
            .expect("stock 0");
        tile.input_slots()[1]
            .set_contents(
                LargeResourceStack::of(planks.clone(), 3).expect("stock planks"),
                None,
            )
            .expect("stock 1");

        // Tick once to bind `place`, load formula, and match grid (`check_formula` runs before
        // `recalculate_recipe`!).
        tile.tick(&mut host, level, [0, 64, 0], state);
        assert!(tile.assembler().has_valid_formula());
        assert!(tile.assembler().has_recipe());
        assert_eq!(tile.assembler().last_remaining().len(), 2);

        // 1. Trigger `CRAFT_SINGLE` with populated grid: remainder admission fails -> atomic rollback!
        assert_eq!(
            tile.consume(&mut host, ordinal::CRAFT_SINGLE, 0),
            InteractionOutcome::Handled
        );
        assert_eq!(tile.formula_slot().resource(), Some(formula_res.clone()));
        assert!(tile.assembler().has_valid_formula());
        assert_eq!(tile.grid()[0].amount_as_int(), 2, "grid 0 preserved");
        assert_eq!(tile.grid()[1].amount_as_int(), 2, "grid 1 preserved");
        assert_eq!(
            tile.input_slots()[0].amount_as_int(),
            3,
            "stock 0 preserved"
        );
        assert_eq!(
            tile.input_slots()[1].amount_as_int(),
            3,
            "stock 1 preserved"
        );
        assert!(
            tile.output_slots()[5].is_empty(),
            "output slot 5 rolled back cleanly when remainder admission failed"
        );
        assert_eq!(tile.energy().amount_as_long(), 2_000, "energy untouched");

        // 2. Empty the grid so `craft_single` must stage ingredients from stock before crafting:
        // failed remainder admission must ALSO roll back the stock->grid move!
        tile.grid()[0]
            .set_contents(LargeResourceStack::empty(), None)
            .expect("clear grid 0");
        tile.grid()[1]
            .set_contents(LargeResourceStack::empty(), None)
            .expect("clear grid 1");
        assert_eq!(
            tile.consume(&mut host, ordinal::CRAFT_SINGLE, 0),
            InteractionOutcome::Handled
        );
        assert!(tile.grid()[0].is_empty(), "grid 0 stayed empty on rollback");
        assert!(tile.grid()[1].is_empty(), "grid 1 stayed empty on rollback");
        assert_eq!(
            tile.input_slots()[0].amount_as_int(),
            3,
            "stock 0 rolled back when remainder admission failed"
        );
        assert_eq!(
            tile.input_slots()[1].amount_as_int(),
            3,
            "stock 1 rolled back when remainder admission failed"
        );
        assert!(tile.output_slots()[5].is_empty());
        assert_eq!(tile.formula_slot().resource(), Some(formula_res.clone()));
        assert_eq!(tile.energy().amount_as_long(), 2_000);

        // 3. Free output slot 4 (so slot 4 gets diamond, slot 5 gets 2 stick remainders) -> commits!
        tile.output_slots()[4]
            .set_contents(LargeResourceStack::empty(), None)
            .expect("free output 4");
        assert_eq!(
            tile.consume(&mut host, ordinal::CRAFT_SINGLE, 0),
            InteractionOutcome::Handled
        );
        assert_eq!(tile.output_slots()[4].resource(), Some(diamond));
        assert_eq!(tile.output_slots()[4].amount_as_int(), 1);
        assert_eq!(tile.output_slots()[5].resource(), Some(stick));
        assert_eq!(tile.output_slots()[5].amount_as_int(), 2);
        // Stock decremented once for the craft and once to refill the grid (3 - 1 - 1 = 1).
        assert_eq!(tile.input_slots()[0].amount_as_int(), 1);
        assert_eq!(tile.input_slots()[1].amount_as_int(), 1);
        assert_eq!(tile.grid()[0].amount_as_int(), 1);
        assert_eq!(tile.grid()[1].amount_as_int(), 1);
        assert_eq!(tile.formula_slot().resource(), Some(formula_res));
    }

    /// Auto-mode crafting preserves formula, grid, stock, operating progress, and energy when
    /// remainder admission fails at `operating_ticks >= ticks_required`, and commits once output
    /// space becomes available (`TileEntityFormulaicAssemblicator.java:248-274`).
    #[test]
    fn auto_mode_preserves_state_on_failed_remainder_then_commits_when_space_opens() {
        let mut fake = mod_api::testing::FakeHost::new();
        let coal = crate::test_support::item(&mut fake, "minecraft:coal");
        let planks = crate::test_support::item(&mut fake, "minecraft:oak_planks");
        let diamond = crate::test_support::item(&mut fake, "minecraft:diamond");
        let stick = crate::test_support::item(&mut fake, "minecraft:stick");
        let stone = crate::test_support::item(&mut fake, "minecraft:stone");
        let formula_item = crate::test_support::item(&mut fake, "mekanism:crafting_formula");
        let mut host = mekanism_test_host::TestHost::from(fake);
        let level = host.fake.level.level();
        let state = host.fake.block_state([0, 64, 0]).expect("state");

        seed_remainder_recipe(&mut host, &coal, &planks, &diamond, &stick);
        let formula_res = encoded_formula_stack(&host, &formula_item, &coal, &planks);

        let mut tile = test_tile();
        tile.energy().set_energy(4_000, None).expect("charge");
        tile.formula_slot()
            .set_contents(
                LargeResourceStack::of(formula_res.clone(), 1).expect("f"),
                None,
            )
            .expect("formula");
        tile.grid()[0]
            .set_contents(LargeResourceStack::of(coal.clone(), 1).expect("coal"), None)
            .expect("grid 0");
        tile.grid()[1]
            .set_contents(
                LargeResourceStack::of(planks.clone(), 1).expect("planks"),
                None,
            )
            .expect("grid 1");

        // Block outputs 0..=4 so only slot 5 is open (fits diamond, NOT stick remainders).
        let max_stone = host.max_stack_size(stone.item()).expect("stone max") as i64;
        for slot in &tile.output_slots()[0..5] {
            slot.set_contents(
                LargeResourceStack::of(stone.clone(), max_stone).expect("stone"),
                None,
            )
            .expect("fill");
        }

        tile.assembler_mut().set_auto_mode_for_test(true);
        tile.assembler_mut()
            .set_operating_ticks_for_test(BASE_TICKS_REQUIRED);

        // Tick at `operating_ticks == ticks_required`: remainder fails -> nothing consumed, energy
        // untouched, operating_ticks preserved at `BASE_TICKS_REQUIRED`.
        tile.tick(&mut host, level, [0, 64, 0], state);
        assert_eq!(tile.grid()[0].amount_as_int(), 1);
        assert_eq!(tile.grid()[1].amount_as_int(), 1);
        assert!(tile.output_slots()[5].is_empty());
        assert_eq!(tile.energy().amount_as_long(), 4_000);
        assert_eq!(tile.assembler().operating_ticks(), BASE_TICKS_REQUIRED);
        assert_eq!(tile.formula_slot().resource(), Some(formula_res));

        // Open output slot 4 -> next tick commits the craft and resets operating_ticks to 0.
        tile.output_slots()[4]
            .set_contents(LargeResourceStack::empty(), None)
            .expect("free output 4");
        tile.tick(&mut host, level, [0, 64, 0], state);
        assert!(tile.grid()[0].is_empty());
        assert!(tile.grid()[1].is_empty());
        assert_eq!(tile.output_slots()[4].resource(), Some(diamond));
        assert_eq!(tile.output_slots()[5].resource(), Some(stick));
        assert_eq!(tile.output_slots()[5].amount_as_int(), 2);
        assert_eq!(tile.assembler().operating_ticks(), 0);
    }

    /// P41 persistence finding: `AssemblicatorTile::save_with_host` / `load` persist stored energy
    /// under `energy_container` (honoring Energy Upgrade capacity) and reset to 0 when absent.
    #[test]
    fn assemblicator_persists_energy_across_save_and_load() {
        let mut fake = mod_api::testing::FakeHost::new();
        let base = crate::test_support::item(&mut fake, "mekanism:upgrade");
        let mut upgrade_stack = base.to_stack(1).expect("upgrade stack");
        upgrade_stack
            .set(
                &mekanism_components::registry::descriptors::UPGRADE_TYPE,
                Identifier::parse(upgrade_ids::SPEED).expect("speed upgrade id"),
            )
            .expect("upgrade type");
        let upgrade_res = ItemResource::of(&upgrade_stack);

        let mut host = mekanism_test_host::TestHost::from(fake);
        host.registry_entry_tags
            .entry(mekanism_api::registries::keys::UPGRADES.to_owned())
            .or_default()
            .entry(upgrade_ids::SPEED.to_owned())
            .or_default()
            .insert("mekanism:upgrade_support/simple_machine".to_owned());

        let mut tile = test_tile();
        let input = Arc::clone(
            tile.upgrades_component()
                .expect("assembler upgrades")
                .input_slot()
                .base(),
        );
        input
            .set_contents(LargeResourceStack::of(upgrade_res, 1).expect("u"), None)
            .expect("seed upgrade");
        for _ in 0..21 {
            tile.tick_upgrades(&mut host);
        }
        let upgraded_cap = tile.energy().capacity_as_long();
        assert!(
            upgraded_cap > 4_000,
            "speed upgrade expanded energy capacity"
        );
        let stored = upgraded_cap - 77;
        tile.energy().set_energy(stored, None).expect("set energy");

        let mut saved = Compound::new();
        tile.save_with_host(&host, &mut saved);
        assert!(saved.contains_key(&JavaString::from(keys::ENERGY_CONTAINER)));

        let mut reloaded = test_tile();
        reloaded.load(&mut host, &saved);
        assert_eq!(reloaded.energy().capacity_as_long(), upgraded_cap);
        assert_eq!(reloaded.energy().amount_as_long(), stored);

        // Reloading an empty tag resets stored energy to 0.
        reloaded.load(&mut host, &Compound::new());
        assert_eq!(reloaded.energy().amount_as_long(), 0);
    }
}
