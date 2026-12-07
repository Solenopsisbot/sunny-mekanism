// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The server half of both machines' menus (`DigitalMinerContainer`, `DigitalMinerConfigContainer`
//! and `FormulaicAssemblicatorContainer`).
//!
//! A machine's menu is package B9's [`build_tile_menu`]: it adds the upgrade slots, then the
//! machine's own slots in menu order, then the player's inventory at the type's declared offsets.
//! What the machine supplies is [`TileMenuOwner`] — its slots, whether it has a GUI, and whether the
//! menu is still valid. The screens that draw these menus are package D5's.
//!
//! Both menu types are declared by C1/C2's block types; the offsets are already in
//! `mekanism_menus::tile` ([`digital_miner_config_offsets`] and
//! [`formulaic_assemblicator_offsets`]).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use mekanism_inventory::BasicInventorySlot;
use mekanism_menus::container::{MenuOwner, RecipeContainers, RecipeMenuHandler, Validity};
use mekanism_menus::tile::{
    TileMenu, TileMenuOptions, TileMenuOwner, build_tile_menu, digital_miner_config_offsets,
    formulaic_assemblicator_offsets,
};
use mod_api::ServerHost;

/// The players that have a machine's menu open (`TileEntityMekanism.playersUsing`).
#[derive(Clone, Debug, Default)]
pub struct PlayersUsing {
    players: Arc<Mutex<BTreeSet<u128>>>,
}

impl PlayersUsing {
    /// No player has it open.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `player` has the menu open.
    pub fn contains(&self, player: u128) -> bool {
        self.lock().contains(&player)
    }

    /// How many players have it open.
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Whether nobody has it open.
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// Records a player opening it (`tile.open(player)`).
    pub fn open(&self, player: u128) {
        self.lock().insert(player);
    }

    /// Records a player closing it (`tile.close(player)`).
    pub fn close(&self, player: u128) {
        self.lock().remove(&player);
    }

    /// Forgets everyone (`closeInvalidScreens`' iteration source).
    pub fn players(&self) -> Vec<u128> {
        self.lock().iter().copied().collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeSet<u128>> {
        self.players
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

/// The digital miner's menu (`DigitalMinerContainer`), and its configuration window
/// (`DigitalMinerConfigContainer`).
///
/// The main menu shows the machine's own slots; the configuration window shows the box's numbers,
/// the filter list and the mode buttons, and moves the player's inventory to make room
/// (`digital_miner_config_offsets`).
pub struct MinerMenu {
    /// The machine's 27 main slots (`mainSlots`).
    pub slots: Vec<Arc<BasicInventorySlot>>,
    /// The energy slot, which the menu shows (`energySlot`).
    pub energy_slot: Arc<BasicInventorySlot>,
    /// The machine's upgrade slots, when it has the upgrade component.
    pub upgrade_slots: Option<(Arc<BasicInventorySlot>, Arc<BasicInventorySlot>)>,
    /// The menu type's options (C1/C2's declared offsets).
    pub options: TileMenuOptions,
    /// The players that have this menu open.
    pub players: PlayersUsing,
}

impl MinerMenu {
    /// The miner's main menu, with the declared options.
    pub fn new(slots: Vec<Arc<BasicInventorySlot>>, energy_slot: Arc<BasicInventorySlot>) -> Self {
        Self {
            slots,
            energy_slot,
            upgrade_slots: None,
            options: TileMenuOptions::PLAIN,
            players: PlayersUsing::new(),
        }
    }

    /// The configuration window's options (`DigitalMinerConfigContainer`).
    pub const fn config_offsets(&self) -> mekanism_menus::container::InventoryOffsets {
        digital_miner_config_offsets()
    }

    /// The machine's own slots plus the energy slot, in menu order (`getInventorySlots`).
    pub fn menu_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        let mut slots = self.slots.clone();
        slots.push(Arc::clone(&self.energy_slot));
        slots
    }

    /// The menu (`build_tile_menu(this, false)`).
    pub fn build(&self) -> TileMenu {
        build_tile_menu(self, false)
    }
}

impl MenuOwner for MinerMenu {
    fn menu_opened(&self, _host: &mut dyn ServerHost, player: u128) {
        self.players.open(player);
    }

    fn menu_closed(&self, _host: &mut dyn ServerHost, player: u128) {
        self.players.close(player);
    }

    fn menu_still_valid(&self, _host: &dyn ServerHost, player: u128) -> Validity {
        let _ = player;
        Validity::Valid
    }
}

impl RecipeMenuHandler for MinerMenu {
    fn recipe_containers(&self, _cache_index: usize) -> Option<RecipeContainers> {
        None
    }
}

impl TileMenuOwner for MinerMenu {
    fn has_gui(&self) -> bool {
        true
    }

    fn is_removed(&self) -> bool {
        false
    }

    fn is_block_loaded(&self) -> bool {
        true
    }

    fn has_inventory(&self) -> bool {
        true
    }

    fn supports_upgrades(&self) -> bool {
        self.upgrade_slots.is_some()
    }

    fn upgrade_slots(&self) -> Option<(Arc<BasicInventorySlot>, Arc<BasicInventorySlot>)> {
        self.upgrade_slots.clone()
    }

    fn inventory_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        self.menu_slots()
    }

    fn options(&self) -> TileMenuOptions {
        self.options
    }
}

/// The formulaic assemblicator's menu (`FormulaicAssemblicatorContainer`).
///
/// Its slots in menu order: the formula slot, eighteen input slots, the 3×3 crafting grid, six
/// output slots, then the energy slot (`getInitialInventory`'s order, which is also the
/// shift-click order).
pub struct AssemblicatorMenu {
    /// The formula slot (`formulaSlot`).
    pub formula_slot: Arc<BasicInventorySlot>,
    /// The eighteen input slots (`inputSlots`).
    pub input_slots: Vec<Arc<BasicInventorySlot>>,
    /// The 3×3 crafting grid (`craftingGridSlots`).
    pub grid: Vec<Arc<BasicInventorySlot>>,
    /// The six output slots (`outputSlots`).
    pub output_slots: Vec<Arc<BasicInventorySlot>>,
    /// The energy slot (`energySlot`).
    pub energy_slot: Arc<BasicInventorySlot>,
    /// The machine's upgrade slots.
    pub upgrade_slots: Option<(Arc<BasicInventorySlot>, Arc<BasicInventorySlot>)>,
    /// The players that have this menu open.
    pub players: PlayersUsing,
}

impl AssemblicatorMenu {
    /// The menu's own slots in menu order (`getInitialInventory`'s order).
    pub fn menu_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        let mut slots = Vec::new();
        slots.push(Arc::clone(&self.formula_slot));
        slots.extend(self.input_slots.iter().cloned());
        slots.extend(self.grid.iter().cloned());
        slots.extend(self.output_slots.iter().cloned());
        slots.push(Arc::clone(&self.energy_slot));
        slots
    }

    /// The menu type's options (`FormulaicAssemblicatorContainer`'s offsets).
    pub const fn options(&self) -> TileMenuOptions {
        TileMenuOptions {
            offset: [
                formulaic_assemblicator_offsets().x - mekanism_menus::container::INVENTORY_X_OFFSET,
                formulaic_assemblicator_offsets().y - mekanism_menus::container::BASE_Y_OFFSET,
            ],
            armor: None,
            multiblock: false,
        }
    }

    /// The menu (`build_tile_menu(this, false)`).
    pub fn build(&self) -> TileMenu {
        build_tile_menu(self, false)
    }
}

impl MenuOwner for AssemblicatorMenu {
    fn menu_opened(&self, _host: &mut dyn ServerHost, player: u128) {
        self.players.open(player);
    }

    fn menu_closed(&self, _host: &mut dyn ServerHost, player: u128) {
        self.players.close(player);
    }

    fn menu_still_valid(&self, _host: &dyn ServerHost, player: u128) -> Validity {
        let _ = player;
        Validity::Valid
    }
}

impl RecipeMenuHandler for AssemblicatorMenu {
    fn recipe_containers(&self, _cache_index: usize) -> Option<RecipeContainers> {
        // The assembler has no recipe cache of its own: it matches its own grid.
        None
    }
}

impl TileMenuOwner for AssemblicatorMenu {
    fn has_gui(&self) -> bool {
        true
    }

    fn is_removed(&self) -> bool {
        false
    }

    fn is_block_loaded(&self) -> bool {
        true
    }

    fn has_inventory(&self) -> bool {
        true
    }

    fn supports_upgrades(&self) -> bool {
        self.upgrade_slots.is_some()
    }

    fn upgrade_slots(&self) -> Option<(Arc<BasicInventorySlot>, Arc<BasicInventorySlot>)> {
        self.upgrade_slots.clone()
    }

    fn inventory_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        self.menu_slots()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_menus::container::{BASE_Y_OFFSET, INVENTORY_X_OFFSET};

    /// The assembler's menu puts the player's inventory where its container type declares
    /// (`FormulaicAssemblicatorContainer`: x 8, y 148), and the crafting grid is part of the menu.
    #[test]
    fn the_assemblicator_menu_lays_its_slots_out_as_declared() {
        let slot = || BasicInventorySlot::at(None, 0, 0);
        let menu = AssemblicatorMenu {
            formula_slot: slot(),
            input_slots: (0..18).map(|_| slot()).collect(),
            grid: (0..9).map(|_| slot()).collect(),
            output_slots: (0..6).map(|_| slot()).collect(),
            energy_slot: slot(),
            upgrade_slots: None,
            players: PlayersUsing::new(),
        };
        assert_eq!(menu.menu_slots().len(), 1 + 18 + 9 + 6 + 1);
        let offsets = menu.options().inventory_offsets();
        assert_eq!(offsets.x, INVENTORY_X_OFFSET);
        assert_eq!(offsets.y, 148);
        assert_eq!(BASE_Y_OFFSET, 84);
        let built = menu.build();
        // 35 machine slots plus the player's 36.
        assert_eq!(built.layout().slots().len(), 35 + 36);
        assert!(!menu.players.contains(7));
    }

    /// The miner's configuration window moves the player's inventory down and right
    /// (`DigitalMinerConfigContainer`: 58/172).
    #[test]
    fn the_miner_config_window_moves_the_inventory() {
        let offsets = digital_miner_config_offsets();
        assert_eq!(offsets.x, INVENTORY_X_OFFSET + 50);
        assert_eq!(offsets.y, BASE_Y_OFFSET + 88);
    }
}
