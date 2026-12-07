// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::super::formation_tests::GridWorld;
use super::*;
use mekanism_multiblock::world::StructureWorld;
use mod_api::BlockPos;
use mod_api::prelude::PlayersHost;
use mod_api::testing::FakeHost;

fn player(host: &mut FakeHost, uuid: u128) -> PlayerRef {
    host.players.join(uuid, uuid as u32, host.level.level());
    host.player(uuid).unwrap()
}

fn declare(host: &mut FakeHost, tab: Tab, json: &str, slots: usize) -> mod_api::MenuKey {
    let layout: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(layout["slots"], slots);
    assert_eq!(
        layout["player_inventory"].as_bool().unwrap_or(true),
        matches!(tab, Tab::Boiler | Tab::Matrix)
    );
    assert_eq!(
        layout["player_equipment"].as_bool().unwrap_or(false),
        tab == Tab::Matrix
    );
    host.registries
        .menu_type(tab.id(), layout["data_slots"].as_u64().unwrap() as usize)
        .unwrap()
}

#[test]
fn casing_tabs_open_the_java_provider_with_its_declared_live_values() {
    use ClickedTileButton::*;
    use MultiblockBlock::*;
    let pos = [0, 0, 0];
    let mut boiler = GridWorld::formed_boiler();
    let mut matrix = GridWorld::formed_matrix();
    // PacketTileButtonPress.java:63–82, MekanismContainerTypes.java:160–168.
    // Ports/valves inherit the casing class. Interior and structural blocks do not.
    for button in [TabMain, TabStats] {
        for block in [
            Tank,
            EvaporationController,
            SpsCasing,
            StructuralGlass,
            SuperheatingElement,
        ] {
            assert!(Tab::select(block, button).is_none());
        }
    }
    for (grid, block, button, expected, slots, json) in [
        (
            &mut boiler,
            BoilerCasing,
            TabMain,
            Tab::Boiler,
            0,
            include_str!("../../../data/mekanism/sunrise/menu/thermoelectric_boiler.json"),
        ),
        (
            &mut matrix,
            InductionPort,
            TabMain,
            Tab::Matrix,
            2,
            include_str!("../../../data/mekanism/sunrise/menu/induction_matrix.json"),
        ),
    ] {
        let tab = Tab::select(block, button).unwrap();
        assert!(tab == expected);
        let kind = declare(&mut grid.host, expected, json, slots);
        let player = player(&mut grid.host, 46);
        let data = grid.data(from_array(pos), tab.kind()).unwrap();
        assert!(tab.open_formed(&mut grid.host, player, pos, &data, MenuReplace::InPlace));
        let opened = grid.host.menus.for_player(player).unwrap();
        assert_eq!(opened.kind, kind);
        assert_eq!(opened.pos, Some(pos));
        assert_eq!(
            ContainerTarget::read(&opened.extra).unwrap().0,
            ContainerTarget::Tile { pos }
        );
    }
    for (grid, block, expected, json) in [
        (
            &mut boiler,
            BoilerValve,
            Tab::BoilerStats,
            include_str!("../../../data/mekanism/sunrise/menu/boiler_stats.json"),
        ),
        (
            &mut matrix,
            InductionCasing,
            Tab::MatrixStats,
            include_str!("../../../data/mekanism/sunrise/menu/matrix_stats.json"),
        ),
    ] {
        let tab = Tab::select(block, TabStats).unwrap();
        assert!(tab == expected);
        let kind = declare(&mut grid.host, expected, json, 0);
        let player = grid.host.player(46).unwrap();
        let data = grid.data(from_array(pos), tab.kind()).unwrap();
        assert!(tab.open_formed(&mut grid.host, player, pos, &data, MenuReplace::InPlace));
        let opened = grid.host.menus.for_player(player).unwrap();
        assert_eq!(opened.kind, kind);
        if tab == Tab::MatrixStats {
            // Basic induction cell/provider defaults. Slot pairs are high word first.
            assert_eq!(
                &opened.data[14..],
                &[1, 3_705_032_704u32 as i32, 0, 256_000, 1, 1]
            );
        } else {
            // BoilerValidator.java:55–85,122–151: one heater, 17 water blocks, 18 steam.
            assert_eq!(&opened.data[20..23], &[1, 17, 18]);
        }
        let corner = grid.block_entity(from_array(pos)).unwrap();
        assert!(grid.casings.remove(corner, from_array(pos)));
        assert!(!tab.open_formed(&mut grid.host, player, pos, &data, MenuReplace::InPlace));
        assert_eq!(grid.host.menus.for_player(player).unwrap().kind, kind);
    }
}

#[test]
fn two_matrix_windows_share_the_real_slot_and_lose_access_on_split() {
    use mekanism_api::resource::LargeResourceStack;
    use mod_api::prelude::ItemsHost;
    use mod_api::{HostTransaction, Identifier};
    let mut grid = GridWorld::formed_matrix();
    let level = grid.host.level.level();
    let left = BlockPos::new(0, 1, 1);
    let right = BlockPos::new(3, 1, 1);
    let tab = Tab::Matrix;
    let data = grid.data(left, tab.kind()).unwrap();
    let stone = Identifier::parse("minecraft:stone").unwrap();
    crate::test_items::resolve(&mut grid.host);
    let resource =
        ItemResource::of(&ItemStack::new(grid.host.item_key(&stone).unwrap(), 1).unwrap());
    // MatrixMultiblockData.java:61–65: slot 0 is energyInputSlot and slot 1 is
    // energyOutputSlot. Seed the structure directly, as a restored multiblock cache does.
    data.lock().unwrap().base().inventory_slots[1]
        .set_contents(LargeResourceStack::of(resource.clone(), 1).unwrap(), None)
        .unwrap();
    LEVELS
        .lock()
        .unwrap()
        .insert(level, std::mem::take(&mut grid.casings));
    let mut key_pairs = Vec::new();
    for (pos, uuid) in [(left, 461), (right, 462)] {
        let player = player(&mut grid.host, uuid);
        let tile = grid.block_entity(pos).unwrap();
        let menu = player.container_menu(&grid.host).unwrap();
        let places = OPENINGS.lock().unwrap().install(
            uuid,
            Opening {
                level,
                pos: mekanism_multiblock::world::to_array(pos),
                tile,
                tab,
                data: data.clone(),
                menu,
                player,
                window: 1,
                first_key: None,
                last: Mutex::default(),
            },
        );
        let [
            MenuSlotPlace::Mod { key: input, .. },
            MenuSlotPlace::Mod { key: output, .. },
        ] = places[..]
        else {
            panic!("expected both matrix slots")
        };
        assert!(MatrixSlots.stack(&mut grid.host, input).is_none());
        assert_eq!(
            MatrixSlots.stack(&mut grid.host, output).unwrap().count(),
            1
        );
        key_pairs.push(output);
    }
    let rollback = grid.host.transaction(|host, tx| {
        assert_eq!(
            MatrixSlots
                .extract(host, tx, key_pairs[0], &resource, 1)
                .unwrap(),
            1
        );
        Err::<(), _>(())
    });
    assert!(rollback.is_err());
    assert!(MatrixSlots.stack(&mut grid.host, key_pairs[1]).is_some());
    grid.host
        .transaction(|host, tx| -> Result<_, ()> {
            assert_eq!(
                MatrixSlots
                    .extract(host, tx, key_pairs[1], &resource, 1)
                    .unwrap(),
                1
            );
            Ok(())
        })
        .unwrap();
    assert!(MatrixSlots.stack(&mut grid.host, key_pairs[0]).is_none());
    assert_eq!(
        data.lock().unwrap().base().inventory_slots[1].amount_as_long(),
        0
    );
    assert!(
        LEVELS
            .lock()
            .unwrap()
            .get_mut(&level)
            .unwrap()
            .remove(grid.block_entity(left).unwrap(), left)
    );
    assert!(
        key_pairs
            .into_iter()
            .all(|key| MatrixSlots::access(key).is_none())
    );
    LEVELS.lock().unwrap().remove(&level);
    let mut openings = OPENINGS.lock().unwrap();
    openings.remove(461);
    openings.remove(462);
}
