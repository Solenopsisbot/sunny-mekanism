// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two items bound to a frequency: the Portable Teleporter and the Portable QIO Dashboard.
//!
//! Both are `ItemEnergized`s that open a menu, both claim an owner before they open it
//! (`ItemSecurityUtils.claimOrOpenGui`), and the dashboard additionally wears its frequency's colour.
//! The frequencies themselves are package B3's and the menus package B9's, so what this module owns
//! is the declaration, the frequency each item binds to, and the dashboard's colour tick.

use crate::interfaces::ColoredItem;
use crate::item::{ComponentPatch, declare};
use mekanism_api::lang::MekanismLang;
use mekanism_api::security::TypedSecurityUtils;
use mekanism_api::text::LangEntry;
use mekanism_blocks::item::behaviour::{DroppableContents, GuiItem};
use mekanism_components::registry::descriptors;
use mekanism_menus::container_type::{ContainerTarget, ids};
use mekanism_security::security::{ItemSecurityUtils, SecurityUtils, protection_allowed};
use mekanism_util::item_access::player_hand_access;
use mod_api::{
    Hand, Item, ItemPlace, ItemStack, MenuRef, MenuReplace, ModMenuOpen, OpenMenuError, PlayerRef,
    Rarity, ServerHost, Tag,
};

/// `SharedConstants.TICKS_PER_SECOND`.
pub const TICKS_PER_SECOND: i64 = 20;

/// The Portable Teleporter (`ItemPortableTeleporter`): opens a teleporter bound to a frequency.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemPortableTeleporter;

impl ItemPortableTeleporter {
    /// The item declaration: one item, rare (`Properties.rarity(RARE).stacksTo(1)`).
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Rare),
            Vec::<ComponentPatch>::new(),
        )
    }

    /// The frequency kind the item binds to (`FrequencyTypes.TELEPORTER`).
    pub const fn frequency_type() -> &'static str {
        "mekanism:teleporter"
    }

    /// The component that carries the frequency (`MekanismDataComponents.TELEPORTER_FREQUENCY`).
    pub const fn frequency_component() -> &'static str {
        "mekanism:teleporter_frequency"
    }
}

impl GuiItem for ItemPortableTeleporter {
    /// `MekanismContainerTypes.PORTABLE_TELEPORTER`, registered from the item's own name.
    fn container(&self) -> &'static str {
        ids::PORTABLE_TELEPORTER
    }
}

/// The Portable QIO Dashboard (`ItemPortableQIODashboard`): opens the QIO dashboard, and wears its
/// frequency's colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemPortableQIODashboard;

impl ItemPortableQIODashboard {
    /// The item declaration: one item, rare, flagged to be inserted into its frequency
    /// (`INSERT_INTO_FREQUENCY`, true).
    ///
    /// Java also writes `PortableDashboardContents.EMPTY` into `mekanism:qio_dashboard`; that codec
    /// is host-decoded (package A9's `PortableDashboardContentsCodec`), and a stack without the
    /// component reads as empty, so the declaration leaves it to the default.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Rare),
            vec![(
                "mekanism:insert_into_frequency".to_owned(),
                Some(Tag::Byte(1)),
            )],
        )
    }

    /// The frequency kind the item binds to (`FrequencyTypes.QIO`).
    pub const fn frequency_type() -> &'static str {
        "mekanism:qio"
    }

    /// The component that carries the frequency (`MekanismDataComponents.QIO_FREQUENCY`).
    pub const fn frequency_component() -> &'static str {
        "mekanism:qio_frequency"
    }

    /// How often the stack's colour follows its frequency (`inventoryTick`: every five seconds).
    pub const fn color_sync_interval() -> i64 {
        5 * TICKS_PER_SECOND
    }

    /// Whether this tick re-reads the frequency's colour (`inventoryTick`):
    /// `level.getGameTime() % (5 * TICKS_PER_SECOND) == 0`.
    pub const fn syncs_color_now(game_time: i64) -> bool {
        game_time % Self::color_sync_interval() == 0
    }
}

impl GuiItem for ItemPortableQIODashboard {
    /// `MekanismContainerTypes.PORTABLE_QIO_DASHBOARD`, registered from the item's own name.
    fn container(&self) -> &'static str {
        ids::PORTABLE_QIO_DASHBOARD
    }
}

impl ColoredItem for ItemPortableQIODashboard {
    /// `getFrequencyComponent`: `MekanismDataComponents.QIO_FREQUENCY`.
    fn frequency_component(&self) -> Option<&'static str> {
        Some(Self::frequency_component())
    }
}

impl DroppableContents for ItemPortableQIODashboard {
    /// `onDestroyed` spills the dashboard's contents: every slot, scaled by one item.
    fn can_contents_drop(&self, _stack: &ItemStack) -> bool {
        true
    }
}

/// The two providers used by `PacketItemButtonPress`.
#[derive(Clone, Copy)]
pub enum HeldItemWindow {
    /// The menu supplied by the actual held item's GuiItem implementation.
    Back,
    /// The QIO selector whose owner is a portable dashboard, independent of a block.
    QioFrequencySelect,
}

fn gui_item(id: &str) -> Option<&'static dyn GuiItem> {
    match id {
        ids::PORTABLE_TELEPORTER => Some(&ItemPortableTeleporter),
        ids::PORTABLE_QIO_DASHBOARD => Some(&ItemPortableQIODashboard),
        _ => None,
    }
}

fn held_gui_item(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
) -> Option<(ItemPlace, ItemStack, &'static dyn GuiItem)> {
    let place = player_hand_access(host, player, hand)?;
    let stack = place.with_stack(host, |stack| stack.project()).flatten()?;
    let item = gui_item(stack.item().id(host)?)?;
    if stack.count() != 1 {
        return None;
    }
    // Both Java items expose OwnerObject only. The owner component is authoritative
    // even in a load where no capability provider was installed for the item.
    if let Some(owner) = stack.get(&descriptors::OWNER)
        && owner != player.uuid()
        && protection_allowed()
        && !SecurityUtils::get().is_op(host, player)
    {
        return None;
    }
    ItemSecurityUtils::get()
        .can_access_player(host, player, Some(&place))
        .then_some((place, stack, item))
}

/// The portable viewer's bulk payload and three derived result places. Each result belongs
/// to the same opening as its crafting window (PortableQIODashboardInventory.java:31–56).
pub struct PortableDashboardView {
    pub bulk_data: Vec<u8>,
    pub results: [mod_api::MenuSlotPlace; 3],
}

/// Open a window from an item button. The dashboard viewer supplies its opening data only
/// when its live backing is available. A refused preparation leaves the old window in place.
pub fn open_held_item_window(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    window: HeldItemWindow,
    prepare_dashboard: impl FnOnce(
        &mut dyn ServerHost,
        PlayerRef,
        &ItemPlace,
    ) -> Option<PortableDashboardView>,
) -> Result<Option<MenuRef>, OpenMenuError> {
    open_window(
        host,
        player,
        hand,
        window,
        prepare_dashboard,
        |host, stack| host.hover_name(stack),
    )
}

fn open_window(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    window: HeldItemWindow,
    prepare_dashboard: impl FnOnce(
        &mut dyn ServerHost,
        PlayerRef,
        &ItemPlace,
    ) -> Option<PortableDashboardView>,
    hover_name: impl FnOnce(
        &dyn mod_api::Host,
        &ItemStack,
    ) -> Result<mod_api::Text, mod_api::TextFormError>,
) -> Result<Option<MenuRef>, OpenMenuError> {
    let Some((place, stack, item)) = held_gui_item(host, player, hand) else {
        return Ok(None);
    };
    let (id, title) = match window {
        HeldItemWindow::Back => (item.container(), hover_name(host, &stack)?),
        // QIOFrequencySelectItemContainer.isValidType requires a portable dashboard.
        HeldItemWindow::QioFrequencySelect if item.container() == ids::PORTABLE_QIO_DASHBOARD => (
            ids::QIO_FREQUENCY_SELECT_ITEM,
            MekanismLang::QioFrequencySelect.translate(),
        ),
        HeldItemWindow::QioFrequencySelect => return Ok(None),
    };
    let menu = mekanism_registration::menu::menu_key(host, id).ok_or(OpenMenuError::NotModMenu)?;
    let mut request = ModMenuOpen::new(menu, title);
    request.replace = MenuReplace::InPlace;
    request.opening_hand = Some(hand);
    request.extra = ContainerTarget::Item { hand }.to_bytes();
    let backing = if id == ids::PORTABLE_QIO_DASHBOARD {
        // A menu opened inside a transaction receives a staged handle. Only a live handle
        // can be bound, so decide before asking the game to replace the current window.
        if !host.transaction_matches(None) {
            return Ok(None);
        }
        let Some(view) = prepare_dashboard(host, player, &place) else {
            return Ok(None);
        };
        let Some(places) =
            mekanism_menus::item::dashboard_backing_ready(host, player, hand, view.results)
        else {
            return Ok(None);
        };
        // Preparation can query live handlers. Recheck the slot and item before applying it.
        if !held_gui_item(host, player, hand)
            .is_some_and(|(live, held, _)| live == place && held == stack)
        {
            return Ok(None);
        }
        request.extra.extend(view.bulk_data);
        Some(places)
    } else {
        None
    };
    let Some(opened) = player.open_mod_menu(host, request)? else {
        return Ok(None);
    };
    if let Some(places) = backing {
        if !held_gui_item(host, player, hand)
            .is_some_and(|(live, held, _)| live == place && held == stack)
        {
            opened.close_container(host);
            return Ok(None);
        }
        if let Err(error) = opened.back_slots(host, places) {
            // An open listener may have changed the storage since preflight. Close only this
            // generation; a replacement window installed by the listener belongs to its owner.
            opened.close_container(host);
            log::debug!("mekanism: portable dashboard backing was refused: {error:?}");
            return Ok(None);
        }
    }
    Ok(Some(opened))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::PlayersHost;
    use mod_api::testing::FakeHost;

    // FakeHost publishes menu registry order process-wide. Each test declares different menus.
    static MENU_REGISTRY: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn selector_uses_the_clicked_hand_and_preserves_the_open_window_on_refusal() {
        // PacketItemButtonPress.java:42–59 and QIOFrequencySelectItemContainer.java:24–26.
        let _registry = MENU_REGISTRY
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut host = FakeHost::new();
        host.join(7, 1);
        let player = host.player(7).unwrap();
        let selector = host
            .registries
            .menu_type(ids::QIO_FREQUENCY_SELECT_ITEM, 0)
            .unwrap();
        let dashboard = crate::tests::held_item_key(&mut host, ids::PORTABLE_QIO_DASHBOARD);
        let teleporter = crate::tests::held_item_key(&mut host, ids::PORTABLE_TELEPORTER);
        let dropper = crate::tests::held_item_key(&mut host, "mekanism:gauge_dropper");
        host.players.get_mut(7).unwrap().selected_slot = 5;
        let open = |host: &mut FakeHost, hand| {
            open_held_item_window(
                host,
                player,
                hand,
                HeldItemWindow::QioFrequencySelect,
                |_, _, _| panic!("selector does not need a QIO viewer"),
            )
        };
        for (hand, slot, other) in [(Hand::Main, 5, -106), (Hand::Off, -106, 5)] {
            let slots = &mut host.players.get_mut(7).unwrap().slots;
            slots.insert(other, ItemStack::new(teleporter, 1).unwrap());
            slots.insert(slot, ItemStack::new(dashboard, 1).unwrap());
            let menu = open(&mut host, hand)
                .unwrap()
                .expect("the held dashboard opens its selector");
            let opened = host.menus.get(menu).unwrap();
            assert_eq!(opened.kind, selector);
            assert_eq!(opened.title, MekanismLang::QioFrequencySelect.translate());
            assert_eq!(opened.hand, Some(hand));
            assert_eq!(opened.extra, [2, u8::from(hand == Hand::Off)]);
            assert_eq!(opened.pos, None);
            for (key, count, owner) in [
                (dashboard, 2, None),
                (dropper, 1, None),
                (teleporter, 1, None),
                (dashboard, 1, Some(91)),
            ] {
                let mut stack = ItemStack::new(key, count).unwrap();
                if let Some(owner) = owner {
                    stack.set(&descriptors::OWNER, owner).unwrap();
                }
                host.players.get_mut(7).unwrap().slots.insert(slot, stack);
                assert!(open(&mut host, hand).unwrap().is_none());
                assert_eq!(host.menus.for_player(player).unwrap().menu, menu);
            }
        }
        // The selector requests no data slots. The host rejects a mismatched declaration,
        // whereas a held item that cannot provide this menu returned Ok(None) above.
        let previous = host.menus.for_player(player).unwrap().menu;
        host.registries
            .menu_type(ids::QIO_FREQUENCY_SELECT_ITEM, 1)
            .unwrap();
        host.players
            .get_mut(7)
            .unwrap()
            .slots
            .insert(5, ItemStack::of(dashboard));
        assert_eq!(
            open(&mut host, Hand::Main),
            Err(OpenMenuError::DataCountMismatch)
        );
        assert_eq!(host.menus.for_player(player).unwrap().menu, previous);
    }

    #[test]
    fn back_opens_the_held_provider_and_a_missing_dashboard_backing_keeps_it_open() {
        // PacketItemButtonPress.java:51–58: use the clicked item's own menu and hover name.
        let _registry = MENU_REGISTRY
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut host = FakeHost::new();
        host.join(3, 1);
        let player = host.player(3).unwrap();
        let teleporter_menu = host
            .registries
            .menu_type(ids::PORTABLE_TELEPORTER, 0)
            .unwrap();
        host.registries
            .menu_type(ids::PORTABLE_QIO_DASHBOARD, 0)
            .unwrap();
        let teleporter = crate::tests::held_item_key(&mut host, ids::PORTABLE_TELEPORTER);
        let dashboard = crate::tests::held_item_key(&mut host, ids::PORTABLE_QIO_DASHBOARD);
        host.players.get_mut(3).unwrap().selected_slot = 8;
        for (hand, slot) in [(Hand::Main, 8), (Hand::Off, -106)] {
            host.players
                .get_mut(3)
                .unwrap()
                .slots
                .insert(slot, ItemStack::new(teleporter, 1).unwrap());
            // FakeHost has no hover-name backend. Supply only that host read.
            let title = mod_api::Text::literal("Home");
            let menu = open_window(
                &mut host,
                player,
                hand,
                HeldItemWindow::Back,
                |_, _, _| panic!("a teleporter has no viewer"),
                |_, stack| {
                    assert_eq!(stack.item(), teleporter);
                    Ok(title.clone())
                },
            )
            .unwrap()
            .unwrap();
            let opened = host.menus.get(menu).unwrap();
            assert_eq!(opened.title, title);
            assert_eq!(opened.kind, teleporter_menu);
            assert_eq!(opened.hand, Some(hand));

            host.players
                .get_mut(3)
                .unwrap()
                .slots
                .insert(slot, ItemStack::new(dashboard, 1).unwrap());
            assert!(
                open_window(
                    &mut host,
                    player,
                    hand,
                    HeldItemWindow::Back,
                    |_, who, place| {
                        assert_eq!(who, player);
                        assert_eq!(place, &ItemPlace::PlayerSlot { player: 3, slot });
                        Some(PortableDashboardView {
                            bulk_data: vec![],
                            results: [mod_api::MenuSlotPlace::Mod {
                                provider: mod_api::MenuPlaceProvider::new("mekanism:test_result"),
                                key: 0,
                            }; 3],
                        })
                    },
                    |_, stack| {
                        assert_eq!(stack.item(), dashboard);
                        Ok(title.clone())
                    }
                )
                .unwrap()
                .is_none()
            );
            assert_eq!(host.menus.for_player(player).unwrap().menu, menu);
        }
    }
}
