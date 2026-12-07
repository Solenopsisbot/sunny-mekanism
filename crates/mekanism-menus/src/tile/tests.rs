// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismTileContainer`'s layouts and validity, against Mekanism's own numbers.

use std::sync::Arc;

use mekanism_inventory::BasicInventorySlot;
use mod_api::ServerHost;

use super::*;
use crate::container::{INVENTORY_X_OFFSET, MenuLayout, RecipeContainers};

/// A machine whose answers the test sets.
struct TestTile {
    has_gui: bool,
    removed: bool,
    loaded: bool,
    inventory: Vec<Arc<BasicInventorySlot>>,
    upgrades: Option<(Arc<BasicInventorySlot>, Arc<BasicInventorySlot>)>,
    options: TileMenuOptions,
    opened: std::sync::Mutex<Vec<u128>>,
    closed: std::sync::Mutex<Vec<u128>>,
}

impl TestTile {
    fn new(inventory_slots: usize) -> Self {
        Self {
            has_gui: true,
            removed: false,
            loaded: true,
            inventory: (0..inventory_slots)
                .map(|_| BasicInventorySlot::at(None, 0, 0))
                .collect(),
            upgrades: None,
            options: TileMenuOptions::PLAIN,
            opened: std::sync::Mutex::new(Vec::new()),
            closed: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn with_upgrades(mut self) -> Self {
        self.upgrades = Some((
            BasicInventorySlot::at(None, 0, 0),
            BasicInventorySlot::at(None, 0, 0),
        ));
        self
    }

    fn with_options(mut self, options: TileMenuOptions) -> Self {
        self.options = options;
        self
    }
}

impl RecipeMenuHandler for TestTile {
    fn recipe_containers(&self, _cache_index: usize) -> Option<RecipeContainers> {
        None
    }
}

impl MenuOwner for TestTile {
    fn menu_opened(&self, _host: &mut dyn ServerHost, player: u128) {
        self.opened.lock().unwrap().push(player);
    }

    fn menu_closed(&self, _host: &mut dyn ServerHost, player: u128) {
        self.closed.lock().unwrap().push(player);
    }

    fn menu_still_valid(
        &self,
        _host: &dyn ServerHost,
        _player: u128,
    ) -> crate::container::Validity {
        TileMenu::still_valid(self)
    }
}

impl TileMenuOwner for TestTile {
    fn has_gui(&self) -> bool {
        self.has_gui
    }

    fn is_removed(&self) -> bool {
        self.removed
    }

    fn is_block_loaded(&self) -> bool {
        self.loaded
    }

    fn has_inventory(&self) -> bool {
        !self.inventory.is_empty()
    }

    fn supports_upgrades(&self) -> bool {
        self.upgrades.is_some()
    }

    fn upgrade_slots(&self) -> Option<(Arc<BasicInventorySlot>, Arc<BasicInventorySlot>)> {
        self.upgrades.clone()
    }

    fn inventory_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        self.inventory.clone()
    }

    fn options(&self) -> TileMenuOptions {
        self.options
    }
}

fn positions(menu: &MenuLayout) -> Vec<[i32; 2]> {
    menu.slots()
        .all()
        .iter()
        .map(|slot| slot.position())
        .collect()
}

#[test]
fn a_machines_menu_starts_with_its_upgrade_slots_then_its_own_then_the_players() {
    let tile = TestTile::new(3).with_upgrades();
    let menu = build_tile_menu(&tile, false);
    // Two upgrade slots, three machine slots, then the 3×9 main inventory and the 9 hotbar slots.
    assert_eq!(menu.layout().slots().len(), 2 + 3 + 27 + 9);
    // The upgrade slots are window slots, so they are the first two and only exist while the
    // upgrade window is open.
    assert_eq!(
        menu.layout().slots().get(0).unwrap().slot_type(),
        mekanism_inventory::ContainerSlotType::Ignored
    );
    assert!(menu.upgrade_slot().is_some());
    assert!(menu.upgrade_output_slot().is_some());
    // The first machine slot is the third menu slot, and the first player slot is the sixth.
    assert!(menu.layout().slots().get(2).unwrap().is_container_slot());
    assert_eq!(
        menu.layout()
            .slots()
            .get(5)
            .unwrap()
            .player_slot()
            .unwrap()
            .inventory_index,
        9
    );
}

#[test]
fn the_player_inventory_starts_at_the_base_offsets() {
    let tile = TestTile::new(0);
    let menu = build_tile_menu(&tile, false);
    let positions = positions(menu.layout());
    // The main inventory's first slot is at the base offset, the hotbar 58 below it.
    assert_eq!(positions[0], [INVENTORY_X_OFFSET, BASE_Y_OFFSET]);
    assert_eq!(positions[1], [INVENTORY_X_OFFSET + 18, BASE_Y_OFFSET]);
    assert_eq!(
        positions[26],
        [INVENTORY_X_OFFSET + 8 * 18, BASE_Y_OFFSET + 2 * 18]
    );
    assert_eq!(positions[27], [INVENTORY_X_OFFSET, BASE_Y_OFFSET + 58]);
}

#[test]
fn an_armour_sidebar_lays_the_armour_out_from_the_helmet_down() {
    let tile = TestTile::new(0)
        .with_options(TileMenuOptions::PLAIN.with_armor(ArmorSideBar::with_offhand(-20, 67, 0)));
    let menu = build_tile_menu(&tile, false);
    let positions = positions(menu.layout());
    let armor_start = 36;
    // `addArmorSlots` adds the helmet first, 18 pixels apart, then the offhand.
    assert_eq!(positions[armor_start], [-20, 67]);
    assert_eq!(positions[armor_start + 1], [-20, 85]);
    assert_eq!(positions[armor_start + 2], [-20, 103]);
    assert_eq!(positions[armor_start + 3], [-20, 121]);
    assert_eq!(positions[armor_start + 4], [-20, 67 + 4 * 18]);
}

#[test]
fn an_empty_menu_shows_no_slots_at_all() {
    // `IEmptyContainer`: no machine slots, no player inventory.
    let tile = TestTile::new(3).with_upgrades();
    let menu = build_tile_menu(&tile, true);
    assert!(menu.layout().slots().is_empty());
    assert!(menu.upgrade_slot().is_none());
}

#[test]
fn the_menu_closes_when_the_machine_stops_having_a_gui_or_its_chunk_unloads() {
    let mut tile = TestTile::new(0);
    assert_eq!(
        TileMenu::still_valid(&tile),
        crate::container::Validity::Valid
    );
    tile.has_gui = false;
    assert_eq!(
        TileMenu::still_valid(&tile),
        crate::container::Validity::Invalid
    );
    tile.has_gui = true;
    tile.removed = true;
    assert_eq!(
        TileMenu::still_valid(&tile),
        crate::container::Validity::Invalid
    );
    tile.removed = false;
    tile.loaded = false;
    assert_eq!(
        TileMenu::still_valid(&tile),
        crate::container::Validity::Invalid
    );
}

#[test]
fn the_factory_offsets_follow_its_bars_and_tier() {
    // `FactoryContainer`'s numbers.
    assert_eq!(
        factory_offsets(false, false, false),
        crate::container::InventoryOffsets { x: 8, y: 85 }
    );
    assert_eq!(
        factory_offsets(true, false, false),
        crate::container::InventoryOffsets { x: 8, y: 95 }
    );
    assert_eq!(
        factory_offsets(false, true, false),
        crate::container::InventoryOffsets { x: 8, y: 105 }
    );
    assert_eq!(
        factory_offsets(false, false, true),
        crate::container::InventoryOffsets { x: 26, y: 85 }
    );
}

#[test]
fn the_other_machine_menus_offset_their_inventory_the_way_they_declare() {
    // `DigitalMinerConfigContainer`: right 50, down 88.
    assert_eq!(
        digital_miner_config_offsets(),
        crate::container::InventoryOffsets { x: 58, y: 172 }
    );
    // `FormulaicAssemblicatorContainer`: 148.
    assert_eq!(
        formulaic_assemblicator_offsets(),
        crate::container::InventoryOffsets { x: 8, y: 148 }
    );
    // A declared `offset(30, 64)`.
    assert_eq!(
        TileMenuOptions::offset(30, 64).inventory_offsets(),
        crate::container::InventoryOffsets { x: 38, y: 148 }
    );
}

#[test]
fn opening_and_closing_tell_the_machine_which_player() {
    let tile = TestTile::new(0);
    let mut host = mod_api::testing::FakeHost::new();
    let server: &mut dyn ServerHost = &mut host;
    open_tile_menu(&tile, server, 7);
    close_tile_menu(&tile, server, 7);
    assert_eq!(*tile.opened.lock().unwrap(), vec![7]);
    assert_eq!(*tile.closed.lock().unwrap(), vec![7]);
}
