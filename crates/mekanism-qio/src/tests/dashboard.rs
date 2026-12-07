// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Real-level fixture for the shared P-A devrun runner. The unit target also type-checks it.
#[cfg(test)]
use crate as mekanism_qio;
use mekanism_api::resource::{LargeResourceStack, TransferError};
use mekanism_menus::slot::PlayerInventory;
use mekanism_qio::crafting::{
    LevelCraftingRecipes, MAX_CRAFTING_WINDOWS, QioCraftingWindow, StoreHandle,
};
use mekanism_qio::menu::QioItemViewer;
use mod_api::{
    Hooks, Host, HostSide, HostTransaction, Identifier, ItemResource, ItemStack, PlayerRef,
    ServerHost, StatType, TransactionContext,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub struct Fixture(AtomicBool);

#[mod_api::sunrise_mod]
impl Hooks for Fixture {
    fn player_tick_post(&self, side: HostSide, event: &mut mod_api::PlayerTickPostEvent) {
        let HostSide::Server(host) = side else { return };
        let Some(path) = std::env::var_os("N34_RESULT") else {
            return;
        };
        let player = event.player;
        if player.container_menu(host).is_none() || self.0.swap(true, Ordering::Relaxed) {
            return;
        }
        check_dashboard(host, player);
        std::fs::write(path, "oak log gave four planks; aborted honey craft restored; committed honey craft returned one bottle").unwrap();
    }
}

// These single crafts have room for the remainder in the source grid.
struct NoPlayerSlots;
impl PlayerInventory for NoPlayerSlots {
    fn stack(&self, _: &dyn Host, _: usize) -> Option<ItemStack> {
        unreachable!()
    }
    fn set_stack(
        &self,
        _: &mut dyn ServerHost,
        _: &TransactionContext,
        _: usize,
        _: Option<ItemStack>,
    ) -> Result<(), TransferError> {
        unreachable!()
    }
}

fn check_dashboard(host: &mut dyn ServerHost, player: PlayerRef) {
    let menu = player.container_menu(host).unwrap();
    let recipes = Arc::new(LevelCraftingRecipes::new(player.level(host).unwrap()));
    let store = StoreHandle::empty();
    let windows = (0..MAX_CRAFTING_WINDOWS)
        .map(|index| {
            QioCraftingWindow::new(
                index as u8,
                store.clone(),
                recipes.clone(),
                [[0, 0]; 9],
                [0, 0],
            )
        })
        .collect();
    let viewer = QioItemViewer::new(store, windows, false);
    let window = viewer.window(2).unwrap();
    let take = |host: &mut dyn ServerHost| {
        viewer.take_crafting_result(
            host,
            player,
            Some(window.window_data()),
            &NoPlayerSlots,
            &[],
        )
    };
    let set_input = |host: &mut dyn ServerHost, id: &str| {
        let item = host.item_key(&Identifier::parse(id).unwrap()).unwrap();
        window
            .input_slot(7)
            .set_contents(
                LargeResourceStack::of(ItemResource::of(&ItemStack::of(item)), 1).unwrap(),
                None,
            )
            .unwrap();
        window.tick(host);
    };
    let item = |host: &dyn Host, stack: Option<ItemStack>| {
        stack.map(|s| (s.item().id(host).unwrap().to_owned(), s.count()))
    };
    let expect = |name: &str, n| Some((name.to_owned(), n));

    // Vanilla data/minecraft/recipe/oak_planks.json. QIOCraftingWindow.java:145–188,454–534.
    set_input(host, "minecraft:oak_log");
    assert_eq!(
        item(host, window.output_slot().base().as_item_stack()),
        expect("minecraft:oak_planks", 4)
    );
    assert!(take(host));
    let planks = menu.carried(host).unwrap().unwrap();
    assert_eq!(
        item(host, Some(planks.clone())),
        expect("minecraft:oak_planks", 4)
    );
    assert!(window.input_slot(7).is_empty());
    assert_eq!(
        player.has_discovered_recipe(host, "minecraft:oak_planks"),
        Some(true)
    );
    host.transaction(|host, tx| {
        assert_eq!(
            menu.cursor()
                .extract(host, tx, &ItemResource::of(&planks), 4)
                .unwrap(),
            4
        );
        Ok::<_, ()>(())
    })
    .unwrap();

    // Vanilla sugar_from_honey_bottle.json gives three sugar. QIOCraftingWindow.java:535–562
    // returns the container to its source cell, even when the recipe is offset in the window.
    set_input(host, "minecraft:honey_bottle");
    let recipe = "minecraft:sugar_from_honey_bottle";
    player.reset_recipes(host, &[recipe]);
    let before = player
        .stat(host, StatType::Crafted, "minecraft:sugar")
        .unwrap();
    let aborted = host.transaction(|host, _| {
        assert!(take(host));
        Err::<(), _>(())
    });
    assert!(matches!(
        aborted,
        Err(mod_api::TransactionError::Aborted(()))
    ));
    assert_eq!(menu.carried(host), Some(None));
    assert_eq!(
        item(host, window.input_slot(7).as_item_stack()),
        expect("minecraft:honey_bottle", 1)
    );
    assert_eq!(
        player.stat(host, StatType::Crafted, "minecraft:sugar"),
        Some(before)
    );
    assert_eq!(player.has_discovered_recipe(host, recipe), Some(false));

    assert!(take(host));
    assert!(
        !take(host),
        "a second click before the tick cannot repeat the craft"
    );
    assert_eq!(
        item(host, menu.carried(host).flatten()),
        expect("minecraft:sugar", 3)
    );
    assert_eq!(
        item(host, window.input_slot(7).as_item_stack()),
        expect("minecraft:glass_bottle", 1)
    );
    assert_eq!(
        window
            .input_slots()
            .iter()
            .filter(|slot| !slot.is_empty())
            .count(),
        1
    );
    assert_eq!(
        player.stat(host, StatType::Crafted, "minecraft:sugar"),
        Some(before + 3)
    );
    assert_eq!(player.has_discovered_recipe(host, recipe), Some(true));
}
