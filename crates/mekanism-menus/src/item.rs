// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismItemContainer` and its subclasses — a menu opened from a held item.
//!
//! An item's menu shows whatever the item holds (the personal storage's 54 slots), tracks the
//! player's hands so the item's own stack, durability or energy bar follows, and closes when the
//! hand stops holding the item it was opened from. The hotbar slot the item was opened from is
//! locked, and the F-swap that would move the item while its storage is open is refused, so a
//! player cannot pull the item out from under the menu.

use std::sync::Arc;

use mekanism_inventory::BasicInventorySlot;
use mod_api::{Hand, Host, ItemStack, ServerHost};

use crate::container::{
    BASE_Y_OFFSET, InventoryOffsets, MenuLayout, MenuOwner, RecipeMenuHandler, Validity,
    add_armor_slots, add_player_inventory,
};
use crate::slot::{MenuSlot, PlayerSlotKind};

/// The dictionary's player inventory offsets (`DictionaryContainer.getInventoryYOffset`): five
/// pixels lower than a machine's.
pub const DICTIONARY_OFFSETS: InventoryOffsets = InventoryOffsets {
    x: crate::container::INVENTORY_X_OFFSET,
    y: BASE_Y_OFFSET + 5,
};

/// The personal storage's offsets (`PersonalStorageItemContainer.getInventoryYOffset`): the
/// item's 9×6 grid sits above them.
pub const PERSONAL_STORAGE_OFFSETS: InventoryOffsets = InventoryOffsets {
    x: crate::container::INVENTORY_X_OFFSET,
    y: 140,
};

/// What an item menu reads from the item (`MekanismItemContainer`).
pub trait ItemMenuOwner: MenuOwner + RecipeMenuHandler {
    /// The hand the menu was opened from (`getHand`).
    fn hand(&self) -> Hand;

    /// Whether the hand still holds this menu's item (`isValidType`), which is what keeps the menu
    /// open (`stillValid`).
    fn is_valid_type(&self, host: &dyn Host) -> bool;

    /// The item's own slots, in menu order: the personal storage's grid, or nothing.
    fn inventory_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        Vec::new()
    }

    /// Whether the menu shows the player's inventory (`IEmptyContainer`).
    fn is_empty_container(&self) -> bool {
        false
    }

    /// The player inventory's offsets for this menu.
    fn inventory_offsets(&self) -> InventoryOffsets {
        InventoryOffsets::BASE
    }
}

/// An item's menu.
pub struct ItemMenu {
    layout: MenuLayout,
    hand: Hand,
}

impl ItemMenu {
    /// The menu's layout.
    pub fn layout(&self) -> &MenuLayout {
        &self.layout
    }

    /// The menu's layout, for a part that tracks values.
    pub fn layout_mut(&mut self) -> &mut MenuLayout {
        &mut self.layout
    }

    /// The hand the menu was opened from.
    pub const fn hand(&self) -> Hand {
        self.hand
    }

    /// Whether the menu is still valid (`MekanismItemContainer.stillValid`): the hand still holds
    /// the item.
    pub fn still_valid(owner: &dyn ItemMenuOwner, host: &dyn Host) -> Validity {
        if owner.is_valid_type(host) {
            Validity::Valid
        } else {
            Validity::Invalid
        }
    }
}

/// Builds an item's menu (`MekanismItemContainer`'s constructor, `addSlots` and
/// `addInventorySlots`).
///
/// The item's own slots come first, then the player's inventory at the menu's offsets; an
/// `IEmptyContainer` menu (the seismic reader, the portable teleporter's status screen) shows none.
pub fn build_item_menu(owner: &dyn ItemMenuOwner, empty: bool) -> ItemMenu {
    let mut layout = MenuLayout::new();
    if !empty && !owner.is_empty_container() {
        for slot in owner.inventory_slots() {
            layout.add_slot(slot);
        }
    }
    if !empty && !owner.is_empty_container() {
        add_player_inventory(layout.slots_mut(), owner.inventory_offsets());
    }
    ItemMenu {
        layout,
        hand: owner.hand(),
    }
}

/// Whether the personal storage's menu lets this click through (`PersonalStorageItemContainer.clicked`).
///
/// A swap click (F) is refused when the storage is in the offhand and the click would put it there,
/// and when it would take it out of the hotbar slot it was opened from; every other click is the
/// menu's ordinary one. `locked_hotbar` is the hotbar index the storage was opened from, `None` when
/// the menu was opened from the offhand.
pub fn personal_storage_allows_swap(hand: Hand, button: i32, locked_hotbar: Option<usize>) -> bool {
    match hand {
        Hand::Off => button != OFFHAND_SLOT,
        Hand::Main => match locked_hotbar {
            // `Inventory.isHotbarSlot(button)` and that slot may not be picked up.
            Some(locked) => !(0..9).contains(&button) || button as usize != locked,
            None => true,
        },
    }
}

/// The offhand's inventory index (`Inventory.SLOT_OFFHAND`).
pub const OFFHAND_SLOT: i32 = 40;

/// The hand-tracking values an item menu adds (`MekanismItemContainer.addInventorySlots`).
///
/// A menu that shows no offhand slot tracks the offhand stack, and one that shows no hotbar slot
/// tracks the main hand and the other hotbar stacks, because the item's own stack can change under
/// the menu and the other hotbar stacks' durability bars follow their energy.
pub fn hand_tracking(
    inventory: &dyn crate::slot::PlayerInventory,
    host: &dyn Host,
    shows_offhand: bool,
    shows_hot_bar: bool,
    hand: Hand,
    selected_slot: usize,
) -> Vec<(usize, Option<ItemStack>)> {
    crate::container::item_container_tracked_hands(
        inventory,
        host,
        shows_offhand,
        shows_hot_bar,
        selected_slot,
    )
    .into_iter()
    .filter(|(index, _)| !(hand == Hand::Main && *index == selected_slot))
    .collect()
}

/// Whether a slot of an item menu is the locked hotbar slot the item was opened from
/// (`MekanismItemContainer.createHotBarSlot`'s override in `PersonalStorageItemContainer`).
pub fn locked_hot_bar_slot(
    hand: Hand,
    selected_slot: usize,
    slot: &crate::slot::PlayerSlot,
) -> bool {
    hand == Hand::Main
        && slot.kind == PlayerSlotKind::HotBar
        && slot.inventory_index == selected_slot
}

/// The player's inventory is never shown by an `IEmptyContainer` item menu, so `armor` slots are
/// only added by a subclass that asks for them (the module tweaker's read-only sidebar).
pub fn add_item_armor_slots(layout: &mut MenuLayout, x: i32, y: i32, offhand_offset: i32) {
    add_armor_slots(layout.slots_mut(), x, y, offhand_offset);
}

/// A display-only slot list: the module tweaker shows the player's armour, hotbar and offhand so
/// the player can see what it will tweak, but nothing may be taken from or put into them
/// (`ModuleTweakerContainer.addInventorySlots`'s anonymous slots).
pub fn module_tweaker_slots() -> Vec<MenuSlot> {
    let mut slots = Vec::new();
    for (index, armor) in crate::slot::ArmorSlot::TOP_DOWN.iter().enumerate() {
        slots.push(MenuSlot::Player(crate::slot::PlayerSlot::armor(
            *armor,
            [8, 8 + index as i32 * 18],
        )));
    }
    for slot_x in 0..9 {
        slots.push(MenuSlot::Player(crate::slot::PlayerSlot::hot_bar(
            slot_x,
            [58 + slot_x as i32 * 18, 161],
        )));
    }
    slots.push(MenuSlot::Player(crate::slot::PlayerSlot::offhand([
        8,
        16 + 18 * 4,
    ])));
    slots
}

/// The module tweaker's menu is display only: every slot refuses a pickup and a placement.
pub const MODULE_TWEAKER_DISPLAY_ONLY: bool = true;

/// Checks the player's hotbar, armour and off hand (ModuleTweakerContainer.java:68–84).
/// The caller checks the live item and its security capability at each Java inventory index.
pub fn has_tweakable_item(is_tweakable: impl FnMut(i32) -> bool) -> bool {
    (0..9).chain(36..=OFFHAND_SLOT).any(is_tweakable)
}

/// Tells the item's container a player opened its menu (`entity.open`/`tile.open` for an item
/// container tracker).
pub fn open_item_menu(owner: &dyn ItemMenuOwner, host: &mut dyn ServerHost, player: u128) {
    owner.menu_opened(host, player);
}

/// Tells the item's container a player closed its menu.
pub fn close_item_menu(owner: &dyn ItemMenuOwner, host: &mut dyn ServerHost, player: u128) {
    owner.menu_closed(host, player);
}

/// The dashboard stores three nine-slot input grids in the held item's component.
/// The viewer supplies each grid's derived result separately
/// (`PortableQIODashboardInventory.java:31–56`).
fn portable_dashboard_places(
    hand: Hand,
    results: [mod_api::MenuSlotPlace; 3],
) -> Vec<mod_api::MenuSlotPlace> {
    let mut places = Vec::with_capacity(30);
    for (window, result) in results.into_iter().enumerate() {
        for input in 0..9 {
            places.push(mod_api::MenuSlotPlace::HeldItem {
                hand,
                slot: window * 9 + input,
            });
        }
        places.push(result);
    }
    places
}

/// The QIO viewer prepares its result places and opening payload before replacing a window.
/// If any place is unavailable the player keeps the current window, cursor and inventory.
pub fn dashboard_backing_ready(
    host: &mut dyn ServerHost,
    player: mod_api::PlayerRef,
    hand: Hand,
    results: [mod_api::MenuSlotPlace; 3],
) -> Option<Vec<mod_api::MenuSlotPlace>> {
    let places = portable_dashboard_places(hand, results);
    places
        .iter()
        .all(|place| place.resolves(host, player))
        .then_some(places)
}

/// The held-menu checks shared by the portable items and the dashboard's frequency selector.
struct HeldMenuPart;

#[mod_api::sunrise_part]
impl mod_api::MenuPart for HeldMenuPart {
    fn menu_still_valid(
        &self,
        _: &dyn mod_api::LoopContext,
        event: &mut mod_api::MenuStillValidEvent<'_>,
    ) {
        event.valid &= event.opening_item.is_some_and(|item| item.stack_matches);
    }

    fn menu_slot_rules(&self, host: &dyn Host, event: &mut mod_api::MenuSlotRulesEvent<'_>) {
        use mod_api::{MenuContainer, MenuSlotBacking, MenuSlotPlace};
        if host.is_client_side()
            || event.menu != crate::container_type::ids::PORTABLE_QIO_DASHBOARD
            || event.container != MenuContainer::Player
        {
            return;
        }
        let Some(player) = event.context.player.and_then(|uuid| host.player(uuid)) else {
            return;
        };
        let Some(menu) = player.container_menu(host) else {
            return;
        };
        if matches!(
            menu.slot_backing(host, 0),
            Some(MenuSlotBacking::Place(MenuSlotPlace::HeldItem {
                hand: Hand::Main,
                ..
            }))
        ) && player.selected_slot(host) == Some(event.slot)
        {
            event.may_pickup = false;
            event.may_place = false;
        }
    }

    fn menu_clicked(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::MenuClickedEvent<'_>,
    ) -> mod_api::Flow {
        use crate::container_type::ids::PORTABLE_QIO_DASHBOARD;
        use mod_api::{MenuSlotBacking, MenuSlotPlace};
        if event.menu != PORTABLE_QIO_DASHBOARD {
            return mod_api::Flow::Continue;
        }
        let Some(player) = host.player(event.uuid) else {
            return mod_api::Flow::Cancel;
        };
        let Some(menu) = player.container_menu(host) else {
            return mod_api::Flow::Cancel;
        };
        let Some(MenuSlotBacking::Place(MenuSlotPlace::HeldItem { hand, .. })) =
            menu.slot_backing(host, 0)
        else {
            // An unbound crafting grid must never receive the default click.
            return mod_api::Flow::Cancel;
        };
        // PortableQIODashboardContainer.clicked: number-key and F swaps can move
        // the opening item even when the clicked slot is somewhere else.
        if event.mode == 2
            && !personal_storage_allows_swap(hand, event.button, player.selected_slot(host))
        {
            return mod_api::Flow::Cancel;
        }
        mod_api::Flow::Continue
    }
}

/// The dictionary's container type declaration (`MekanismContainerTypes.DICTIONARY`,
/// `MekanismContainerTypes.java:93`, `DictionaryContainer.java:10–25`): held item, no container
/// slots, player inventory shown at [`DICTIONARY_OFFSETS`].
pub const DICTIONARY_MENU_TYPE: crate::container_type::ContainerType =
    crate::container_type::ContainerType {
        id: crate::container_type::ids::DICTIONARY,
        target: crate::container_type::ContainerTargetKind::Item,
        slots: 0,
        player_inventory: true,
        data_slots: 0,
    };

/// The seismic reader's container type declaration (`MekanismContainerTypes.SEISMIC_READER`,
/// `MekanismContainerTypes.java:95`, `SeismicReaderContainer.java:11–21`): held item,
/// `IEmptyContainer` (no container slots and no player inventory).
pub const SEISMIC_READER_MENU_TYPE: crate::container_type::ContainerType =
    crate::container_type::ContainerType {
        id: crate::container_type::ids::SEISMIC_READER,
        target: crate::container_type::ContainerTargetKind::Item,
        slots: 0,
        player_inventory: false,
        data_slots: 0,
    };

/// Attach to the declared held-item menu types during common registration
/// (`MekanismContainerTypes.java:93–97`).
pub fn register_held_menu_parts(registrar: &mut dyn mod_api::Registrar) {
    use crate::container_type::ids::{
        DICTIONARY, PORTABLE_QIO_DASHBOARD, PORTABLE_TELEPORTER, QIO_FREQUENCY_SELECT_ITEM,
        SEISMIC_READER,
    };
    for id in [
        DICTIONARY,
        PORTABLE_TELEPORTER,
        SEISMIC_READER,
        PORTABLE_QIO_DASHBOARD,
        QIO_FREQUENCY_SELECT_ITEM,
    ] {
        registrar.menu_part(id, HeldMenuPart);
    }
}

#[cfg(test)]
mod portable_tests {
    use super::*;
    use crate::container_type::ids::{DICTIONARY, SEISMIC_READER};
    use mod_api::{
        Hooks, LoadedMods, LoopContext, LoopSide, MenuOpeningItem, MenuPlaceProvider,
        MenuSlotPlace, ModEntry, Registrar, RegistrationContext,
    };

    struct TestLoop;

    impl TestLoop {
        fn new() -> Self {
            Self
        }
    }

    impl LoopContext for TestLoop {
        fn is_in_tag(
            &self,
            _: mod_api::ItemKey,
            _: mod_api::TagKey<mod_api::ItemKey>,
        ) -> Option<bool> {
            None
        }

        fn items_in_tag(
            &self,
            _: mod_api::TagKey<mod_api::ItemKey>,
        ) -> Option<&[mod_api::ItemKey]> {
            None
        }

        fn mod_recipe_property_contains(&self, _: &str, _: mod_api::ItemKey) -> bool {
            false
        }

        fn side(&self) -> LoopSide {
            LoopSide::Server
        }

        fn registry(&self, _: &str) -> Option<&[String]> {
            None
        }

        fn setting(&self, _: &str, _: &str) -> Option<&str> {
            None
        }

        fn mods(&self) -> &LoadedMods {
            unreachable!("no mod inventory read in menu_still_valid")
        }
    }

    #[test]
    fn dictionary_and_seismic_reader_menus_require_the_opening_hand_stack() {
        // DictionaryContainer.java:22 and SeismicReaderContainer.java:18–19 (`stillValid`
        // delegates to `isValidType(itemAccess.getResource())`).
        struct HeldMenus;

        #[mod_api::__subscriptions]
        impl Hooks for HeldMenus {
            fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
                register_held_menu_parts(registrar);
            }
        }

        let entries = || vec![ModEntry::new("mekanism", Box::new(HeldMenus))];
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let ctx = TestLoop::new();
            for menu in [DICTIONARY, SEISMIC_READER] {
                for hand in [Hand::Main, Hand::Off] {
                    let mut valid = true;
                    mod_api::dispatch_menu_still_valid(
                        &ctx,
                        7,
                        menu,
                        None,
                        [0.0, 64.0, 0.0],
                        Some(MenuOpeningItem::new(hand, true)),
                        &mut valid,
                    );
                    assert!(
                        valid,
                        "{menu} stays valid while {hand:?} holds the opening stack"
                    );

                    let mut valid = true;
                    mod_api::dispatch_menu_still_valid(
                        &ctx,
                        7,
                        menu,
                        None,
                        [0.0, 64.0, 0.0],
                        Some(MenuOpeningItem::new(hand, false)),
                        &mut valid,
                    );
                    assert!(
                        !valid,
                        "{menu} invalidates when {hand:?} holds a replacement stack"
                    );
                }

                let mut valid = true;
                mod_api::dispatch_menu_still_valid(
                    &ctx,
                    7,
                    menu,
                    None,
                    [0.0, 64.0, 0.0],
                    None,
                    &mut valid,
                );
                assert!(!valid, "{menu} invalidates without an opening hand");
            }
        });
    }

    #[test]
    fn dashboard_results_are_interleaved_with_inputs_from_the_opening_hand() {
        // PortableQIODashboardInventory.java:31–56 saves table * 9 + input;
        // QIOItemViewerContainer.java:185–194 adds each table's result immediately after.
        let results = [5, 6, 7].map(|key| MenuSlotPlace::Mod {
            provider: MenuPlaceProvider::new("mekanism:test_crafting_result"),
            key,
        });
        for hand in [Hand::Main, Hand::Off] {
            let places = portable_dashboard_places(hand, results);
            assert_eq!([places[9], places[19], places[29]], results);
            let inputs: Vec<_> = places
                .iter()
                .filter_map(|place| match *place {
                    MenuSlotPlace::HeldItem { hand: bound, slot } if bound == hand => Some(slot),
                    _ => None,
                })
                .collect();
            assert_eq!(inputs, (0..27).collect::<Vec<_>>());
        }
    }
}
