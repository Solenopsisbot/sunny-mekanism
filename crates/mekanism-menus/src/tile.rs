// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismTileContainer` and the layouts its subclasses override — a machine's menu.
//!
//! A machine's menu adds the upgrade slots first (so a shift-click into the machine fills them
//! before its own inventory), then the machine's own slots, then the player's inventory at the
//! menu's offsets. The offsets and the optional armour sidebar come from how the menu type was
//! declared (`ContainerTypeDeferredRegister.ContainerBuilder`), which is why they are data here.
//!
//! `stillValid` is the machine's, not the menu's: a machine whose chunk unloaded, whose block was
//! replaced or whose GUI was turned off closes its menu.

use std::sync::Arc;

use mekanism_inventory::BasicInventorySlot;
use mod_api::ServerHost;

use crate::container::{
    BASE_Y_OFFSET, InventoryOffsets, MenuLayout, MenuOwner, RecipeMenuHandler, Validity,
    add_armor_slots, add_player_inventory,
};
use crate::slot::MenuSlot;
use crate::virtual_slot::VirtualSlot;

/// An armour sidebar beside the machine's own slots (`ContainerBuilder.armorSideBar`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArmorSideBar {
    /// The sidebar's left edge (`armorSlotsX`).
    pub x: i32,
    /// The helmet's top edge (`armorSlotsY`).
    pub y: i32,
    /// How far below the boots the offhand slot sits, `-1` for none (`offhandOffset`).
    pub offhand_offset: i32,
}

impl ArmorSideBar {
    /// The sidebar every menu that asks for one gets: left of the inventory, level with the
    /// machine slots (`armorSideBar()`).
    pub const DEFAULT: Self = Self {
        x: -20,
        y: 67,
        offhand_offset: 0,
    };

    /// A sidebar at `(x, y)` with no offhand slot (`armorSideBar(x, y)`).
    pub const fn at(x: i32, y: i32) -> Self {
        Self {
            x,
            y,
            offhand_offset: -1,
        }
    }

    /// A sidebar at `(x, y)` whose offhand slot sits `offhand_offset` below the boots
    /// (`armorSideBar(x, y, offhandOffset)`).
    pub const fn with_offhand(x: i32, y: i32, offhand_offset: i32) -> Self {
        Self {
            x,
            y,
            offhand_offset,
        }
    }
}

/// How a machine's menu type lays its view out (`ContainerBuilder`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileMenuOptions {
    /// Added to the player inventory's base offsets (`offset(x, y)`).
    pub offset: [i32; 2],
    /// The armour sidebar, when the menu type declares one (`armorSideBar`).
    pub armor: Option<ArmorSideBar>,
    /// Whether a multiblock answers the recipe question instead of the block entity
    /// (`multiblock()`).
    pub multiblock: bool,
}

impl TileMenuOptions {
    /// The options of a menu type declared with no adjustments (`CONTAINER_TYPES.register(...)`).
    pub const PLAIN: Self = Self {
        offset: [0, 0],
        armor: None,
        multiblock: false,
    };

    /// A menu whose player inventory sits `(x, y)` from the base offsets (`offset`).
    pub const fn offset(x: i32, y: i32) -> Self {
        Self {
            offset: [x, y],
            armor: None,
            multiblock: false,
        }
    }

    /// With an armour sidebar (`armorSideBar`).
    pub const fn with_armor(mut self, armor: ArmorSideBar) -> Self {
        self.armor = Some(armor);
        self
    }

    /// With the multiblock's recipe handler (`multiblock`).
    pub const fn multiblock(mut self) -> Self {
        self.multiblock = true;
        self
    }

    /// The player inventory's offsets (`getInventoryXOffset`/`getInventoryYOffset` plus the
    /// declared offset).
    pub const fn inventory_offsets(self) -> InventoryOffsets {
        InventoryOffsets {
            x: crate::container::INVENTORY_X_OFFSET + self.offset[0],
            y: BASE_Y_OFFSET + self.offset[1],
        }
    }
}

/// What a machine's menu reads from the machine (`MekanismTileContainer` and `TileEntityMekanism`).
///
/// The menu never owns the machine: on Sunrise the resident block entity is behind a
/// `BlockEntityScope`, and the menu's part reads these answers from it (`subject.with_view(...)`).
pub trait TileMenuOwner: MenuOwner + RecipeMenuHandler {
    /// Whether the machine has a GUI at all (`hasGui`), which an upgraded machine turns off while
    /// its block entity is mid-change.
    fn has_gui(&self) -> bool;

    /// Whether the block entity was removed (`isRemoved`).
    fn is_removed(&self) -> bool;

    /// Whether the machine's chunk is loaded with the entity in it (`WorldUtils.isBlockLoaded`).
    fn is_block_loaded(&self) -> bool;

    /// Whether the machine shows its own slots (`hasInventory`).
    fn has_inventory(&self) -> bool;

    /// Whether the machine has upgrades, and so shows the upgrade slots (`supportsUpgrades`).
    fn supports_upgrades(&self) -> bool;

    /// The machine's upgrade input and output slots (`TileComponentUpgrade`), in that order.
    fn upgrade_slots(&self) -> Option<(Arc<BasicInventorySlot>, Arc<BasicInventorySlot>)>;

    /// The machine's own slots in menu order (`getInventorySlots`).
    fn inventory_slots(&self) -> Vec<Arc<BasicInventorySlot>>;

    /// The machine's declared menu options.
    fn options(&self) -> TileMenuOptions {
        TileMenuOptions::PLAIN
    }
}

/// A machine's menu: its layout and the two upgrade slots it keeps handles to
/// (`MekanismTileContainer`).
pub struct TileMenu {
    layout: MenuLayout,
    upgrade_slot: Option<VirtualSlot>,
    upgrade_output_slot: Option<VirtualSlot>,
}

impl TileMenu {
    /// The menu's layout.
    pub fn layout(&self) -> &MenuLayout {
        &self.layout
    }

    /// The menu's layout, for a part that adds more slots or tracks values.
    pub fn layout_mut(&mut self) -> &mut MenuLayout {
        &mut self.layout
    }

    /// The upgrade window's input slot (`getUpgradeSlot`).
    pub fn upgrade_slot(&self) -> Option<&VirtualSlot> {
        self.upgrade_slot.as_ref()
    }

    /// The upgrade window's output slot (`getUpgradeOutputSlot`).
    pub fn upgrade_output_slot(&self) -> Option<&VirtualSlot> {
        self.upgrade_output_slot.as_ref()
    }

    /// Whether the menu is still valid (`MekanismTileContainer.stillValid`): the machine has a GUI,
    /// was not removed, and its chunk is loaded.
    pub fn still_valid(owner: &dyn TileMenuOwner) -> Validity {
        if owner.has_gui() && !owner.is_removed() && owner.is_block_loaded() {
            Validity::Valid
        } else {
            Validity::Invalid
        }
    }
}

/// Builds a machine's menu (`MekanismTileContainer`'s constructor, `addSlots` and
/// `addInventorySlots`).
///
/// The order is Mekanism's and matters: the upgrade input and output slots come before the
/// machine's own slots so a shift-click fills them first, and all of them come before the player's
/// inventory. `empty` is `IEmptyContainer`: no player inventory and no machine slots, which a
/// machine uses for a screen that shows only its own widgets.
pub fn build_tile_menu(owner: &dyn TileMenuOwner, empty: bool) -> TileMenu {
    let options = owner.options();
    let mut layout = MenuLayout::new();
    let mut upgrade_slot = None;
    let mut upgrade_output_slot = None;
    if !empty {
        if owner.supports_upgrades()
            && let Some((input, output)) = owner.upgrade_slots()
        {
            let window = crate::selected_window::SelectedWindowData::of(
                crate::selected_window::WindowType::Upgrade,
            );
            let input_slot = VirtualSlot::new(input, window, [152, 8], None);
            let output_slot = VirtualSlot::new(output, window, [152, 26], None);
            layout.add_menu_slot(MenuSlot::Virtual(input_slot.clone()));
            layout.add_menu_slot(MenuSlot::Virtual(output_slot.clone()));
            upgrade_slot = Some(input_slot);
            upgrade_output_slot = Some(output_slot);
        }
        if owner.has_inventory() {
            for slot in owner.inventory_slots() {
                layout.add_slot(slot);
            }
        }
        add_player_inventory(layout.slots_mut(), options.inventory_offsets());
        if let Some(armor) = options.armor {
            add_armor_slots(layout.slots_mut(), armor.x, armor.y, armor.offhand_offset);
        }
    }
    TileMenu {
        layout,
        upgrade_slot,
        upgrade_output_slot,
    }
}

/// A factory's player inventory offsets (`FactoryContainer`): the secondary resource bar and the
/// sawmill's own bar push the inventory down, and the ultimate tier is wider.
pub const fn factory_offsets(
    has_secondary_resource_bar: bool,
    is_sawing_factory: bool,
    ultimate: bool,
) -> InventoryOffsets {
    let y = if has_secondary_resource_bar {
        95
    } else if is_sawing_factory {
        105
    } else {
        85
    };
    InventoryOffsets {
        x: if ultimate { 26 } else { 8 },
        y,
    }
}

/// The digital miner's configuration menu offsets (`DigitalMinerConfigContainer`): the config grid
/// sits under the machine's own, so the player inventory moves right and down.
pub const fn digital_miner_config_offsets() -> InventoryOffsets {
    InventoryOffsets {
        x: crate::container::INVENTORY_X_OFFSET + 50,
        y: BASE_Y_OFFSET + 88,
    }
}

/// The formulaic assemblicator's offsets (`FormulaicAssemblicatorContainer`): its crafting grid is
/// taller, so the inventory starts at 148.
pub const fn formulaic_assemblicator_offsets() -> InventoryOffsets {
    InventoryOffsets {
        x: crate::container::INVENTORY_X_OFFSET,
        y: 148,
    }
}

/// The upgrade window's two positions, which a menu's screen draws (`MekanismTileContainer`'s
/// upgrade slots).
pub const UPGRADE_SLOT: [i32; 2] = [152, 8];
/// The upgrade window's output slot position.
pub const UPGRADE_OUTPUT_SLOT: [i32; 2] = [152, 26];

/// Tells the machine a player opened its menu (`tile.open(player)`).
pub fn open_tile_menu(owner: &dyn TileMenuOwner, host: &mut dyn ServerHost, player: u128) {
    owner.menu_opened(host, player);
}

/// Tells the machine a player closed its menu (`tile.close(player)`).
pub fn close_tile_menu(owner: &dyn TileMenuOwner, host: &mut dyn ServerHost, player: u128) {
    owner.menu_closed(host, player);
}

#[cfg(test)]
mod tests;
