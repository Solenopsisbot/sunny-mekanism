// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P73 PA power observer for `power-energy-cube` and `power-cable-cube-scenario`.
//!
//! * Standalone `devrun` observer surface: observes production `mekanism:basic_energy_cube` /
//!   `mekanism:energy_cube` menu openings and `mekanism:basic_universal_cable` + cube scenarios
//!   across `first open` and `reopen`, guards unbacked menu slots with a non-panicking `refused()`
//!   check, verifies live `ENERGY` capability presence, and writes `.client = synced` only after
//!   independent client observation.
//! * Embedded `#[cfg(test)]` sandbox suite over production `mekanism-standalone`,
//!   `mekanism-transmitters`, `mekanism-transmitter-blocks`, `mekanism-capabilities`,
//!   `mekanism-inventory`, `mekanism-screens`, `mekanism`, and `mekanism-test-host`:
//!   - Exact Java `CableTier` capacities (`CableTier.java:29-32`) and `EnergyCubeTier` capacities &
//!     transfer rates (`EnergyCubeTier.java:28-32`).
//!   - Placed Universal Cable + Energy Cube exact accepted energy transfer, transaction rollback,
//!     comparator signal, and save/reopen persistence.
//!   - Charge (`drain`, `(143, 35)`) and discharge (`fill_or_convert`, `(17, 35)`) menu slot
//!     behavior (`TileEntityEnergyCube.java:84-85, 98-99`, `GuiEnergyCube.java:31-34`).
//!   - Cross-dimension isolation across `minecraft:overworld` and `minecraft:the_nether` at
//!     identical block coordinates.

use mod_api::{
    ClientHost, ClientTickPostEvent, Direction, ENERGY, EnergyHandler, Hooks, HostSide,
    HostTransaction, LevelRef, LevelTickPostEvent, MenuRef, MenuSlotBacking,
    PlayerContainerOpenEvent, ServerHost,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

struct Plan {
    block: &'static str,
    menu_type: &'static str,
    slots: usize,
    scenario: bool,
}

static PLANS: [(&str, Plan); 2] = [
    (
        "power-energy-cube",
        Plan {
            block: "mekanism:basic_energy_cube",
            menu_type: "mekanism:energy_cube",
            slots: 2,
            scenario: false,
        },
    ),
    (
        "power-cable-cube-scenario",
        Plan {
            block: "mekanism:basic_energy_cube",
            menu_type: "mekanism:energy_cube",
            slots: 2,
            scenario: true,
        },
    ),
];

fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    match PLANS.iter().find(|(case, _)| *case == name) {
        Some((_, plan)) => plan,
        None => panic!("{name} is not a power PA case"),
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

struct Open {
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
}

#[derive(Default)]
pub struct PowerObserver {
    open: Mutex<Option<Open>>,
    seeded: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl PowerObserver {
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        (0..plan.slots)
            .find(|&slot| menu.slot_backing(host, slot).is_none())
            .map(|slot| {
                format!(
                    "menu refused: {} slot {slot} has no place, so the opening has no live server state",
                    plan.menu_type
                )
            })
    }

    fn check_transfer(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        [x, y, z]: [i32; 3],
    ) -> bool {
        let source = level
            .capability(host, &ENERGY, [x - 3, y, z], Some(Direction::East))
            .expect("source cube ENERGY");
        let cable = level
            .capability(host, &ENERGY, [x - 2, y, z], Some(Direction::West))
            .expect("universal cable ENERGY");
        let destination = level
            .capability(host, &ENERGY, [x, y, z], Some(Direction::West))
            .expect("destination cube ENERGY");
        assert_eq!(source.capacity(host), 5_000);
        assert_eq!(destination.capacity(host), 5_000);
        if cable.capacity(host) != 16_000 {
            return false;
        }
        if !reopen() && !self.seeded.load(Ordering::Relaxed) {
            assert_eq!(source.amount(host), 0);
            assert_eq!(destination.amount(host), 0);
            assert_eq!(cable.amount(host), 0);
            // Normal connections can emit into either cube. Fill the upstream cube so
            // only the destination can accept the 400 J from the network.
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(source.insert(host, tx, 5_000).unwrap(), 5_000);
                assert_eq!(destination.insert(host, tx, 4_600).unwrap(), 4_600);
                assert_eq!(cable.insert(host, tx, 1_000).unwrap(), 1_000);
                Ok(())
            })
            .expect("commit power fixture");
            self.seeded.store(true, Ordering::Relaxed);
            return false;
        }
        let stored = (
            source.amount(host),
            destination.amount(host),
            cable.amount(host),
        );
        if stored == (5_000, 4_600, 1_000) && !reopen() {
            return false;
        }
        assert_eq!(stored, (5_000, 5_000, 600), "source, destination, network");
        true
    }

    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("the process marker");
    }
}

#[mod_api::sunrise_mod]
impl Hooks for PowerObserver {
    fn player_container_open(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerOpenEvent<'_>,
    ) {
        let plan = plan();
        if event.menu_type != plan.menu_type {
            return;
        }
        let (Some(menu), Some(pos)) = (event.menu, event.pos) else {
            return;
        };
        let level = host
            .level(event.dimension)
            .unwrap_or_else(|| panic!("{}'s level {}", plan.block, event.dimension));
        assert!(
            host.block_entity(level, pos).is_some(),
            "{} is resident at {pos:?}",
            plan.block
        );
        if let Some(reason) = self.refused(host, menu, plan) {
            eprintln!("{}: {reason}", plan.block);
            self.mark(&reason);
            return;
        }
        for slot in 0..plan.slots {
            let backing = menu.slot_backing(host, slot);
            assert!(
                matches!(
                    backing,
                    Some(MenuSlotBacking::Place(_) | MenuSlotBacking::BlockEntity { .. })
                ),
                "{}: slot {slot} is not backed: {backing:?}",
                plan.menu_type
            );
        }
        assert!(
            level.capability(host, &ENERGY, pos, None).is_some(),
            "{}: ENERGY capability missing at {pos:?}",
            plan.block
        );
        *self.open.lock().expect("open lock") = Some(Open { menu, level, pos });
    }

    fn level_tick_post(&self, side: HostSide<'_>, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        let plan = plan();
        let (menu, level, pos) = {
            let guard = self.open.lock().expect("open lock");
            let Some(open) = guard.as_ref() else {
                return;
            };
            (open.menu, open.level, open.pos)
        };
        if event.level != level || (plan.scenario && !self.check_transfer(host, level, pos)) {
            return;
        }
        assert!(
            host.block_entity(level, pos).is_some(),
            "{} vanished at {pos:?}",
            plan.block
        );
        let _ = menu.slot(host, 0);
        self.done.store(true, Ordering::Relaxed);
        self.mark(if reopen() { "reopen" } else { "first open" });
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Relaxed) {
            return;
        }
        let plan = plan();
        if plan.scenario && !self.done.load(Ordering::Relaxed) {
            return;
        }
        let Some(menu) = host
            .local_player()
            .and_then(|player| player.container_menu(host))
        else {
            return;
        };
        if menu.kind(host).flatten().as_deref() != Some(plan.menu_type) {
            return;
        }
        let marker =
            PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(marker.with_extension("client"), b"synced").expect("client marker");
        self.client_synced.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::energy::{EnergyContainer, EnergyHandlerAdapter};
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_api::tier::BaseTier;
    use mekanism_capabilities::energy::BasicEnergyContainer;
    use mekanism_inventory::slot::EnergyInventorySlot;
    use mekanism_inventory::slot::resource::{EnergyConversion, EnergyConversions};
    use mekanism_screens::screens::{RootTab, root_security_y, root_tabs};
    use mekanism_standalone::energy_cube::{EnergyCubeTileState, redstone_level};
    use mekanism_standalone::part::{StandaloneKind, StandaloneTile};
    use mekanism_standalone::tier::StorageTier;
    use mekanism_test_host::TestHost;
    use mekanism_transmitter_blocks::networks::{forget_level, tick_level, with_level_networks};
    use mekanism_transmitter_blocks::wire::{read_state, write_state};
    use mekanism_transmitter_blocks::{TransmitterState, TransmitterType};
    use mod_api::prelude::ItemsHost;
    use mod_api::{
        Compound, Host, ITEM_ENERGY, Identifier, ItemResource, ItemStack, ModEntry, Tag,
        TransactionError,
    };
    use std::collections::HashMap;
    use std::sync::atomic::AtomicI64;
    use std::sync::{Arc, Mutex};

    use crate::REGISTRY_LOCK as POWER_LOCK;

    const ENERGY_CUBE_ID: &str = "mekanism:basic_energy_cube";
    const BATTERY_ITEM_ID: &str = "mekanism:energy_tablet";
    const REDSTONE_ITEM_ID: &str = "minecraft:redstone";

    type CubeHandle = Arc<Mutex<StandaloneTile>>;
    type CubeMap = Arc<Mutex<HashMap<(LevelRef, [i32; 3]), CubeHandle>>>;

    #[derive(Clone, Default)]
    struct PowerCaps {
        cubes: CubeMap,
        battery: Arc<Mutex<Option<BasicEnergyContainer>>>,
    }

    struct PowerFixture {
        caps: PowerCaps,
    }

    #[mod_api::__subscriptions]
    impl Hooks for PowerFixture {
        fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
            for tile in mekanism_transmitter_blocks::tile::all_types() {
                mekanism_transmitter_blocks::tile::register(r, tile);
            }
            let cube_key = r
                .block_entity_type(ENERGY_CUBE_ID)
                .blocks(&[ENERGY_CUBE_ID])
                .build();
            let cubes = Arc::clone(&self.caps.cubes);
            r.block_entity_capability_before_game(
                &ENERGY,
                &cube_key,
                move |level, at, _state, _entity, offer| {
                    let _ = level;
                    let found = cubes
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .get(&(at.level, at.pos))
                        .cloned();
                    if let Some(tile) = found
                        && let Some(handler) = tile
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .energy_handler()
                    {
                        offer.offer(move || Box::new(handler));
                    }
                },
            );
            let battery = Arc::clone(&self.caps.battery);
            r.item_capability(&ITEM_ENERGY, BATTERY_ITEM_ID, move |_host, _place| {
                battery
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone()
                    .map(|b| Box::new(EnergyHandlerAdapter::external(b)) as Box<dyn EnergyHandler>)
            });
        }
    }

    fn with_power_world(f: impl FnOnce(&mut TestHost, LevelRef, &PowerCaps)) {
        let caps = PowerCaps::default();
        let make_entries = {
            let caps = caps.clone();
            move || {
                vec![ModEntry::new(
                    "mekanism",
                    Box::new(PowerFixture { caps: caps.clone() }),
                )]
            }
        };
        let mut all_ids: Vec<String> = mekanism_transmitter_blocks::tile::all_types()
            .into_iter()
            .map(|tile| tile.type_id())
            .collect();
        all_ids.push(ENERGY_CUBE_ID.to_owned());
        all_ids.push("minecraft:stone".to_owned());
        let id_refs: Vec<&str> = all_ids.iter().map(String::as_str).collect();

        mod_api::testing::with_mods(make_entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&make_entries())
                .expect("install power fixture");
            mod_api::__private::resolve_block_entity_types(id_refs.iter().copied(), |_| Some(()))
                .expect("resolve power block entity types");
            mekanism_test_host::resolve_block_parts(&id_refs, &[BATTERY_ITEM_ID]);
            let mut host = TestHost::default();
            let items: Vec<Identifier> = [REDSTONE_ITEM_ID, BATTERY_ITEM_ID]
                .into_iter()
                .map(|id| Identifier::parse(id).expect("valid item id"))
                .collect();
            let _ = host.fake.registries.resolve_items(items);
            let level = host.fake.level.level();
            forget_level(level);
            f(&mut host, level, &caps);
            forget_level(level);
        });
    }

    fn place_cable(
        host: &mut TestHost,
        level: LevelRef,
        pos: [i32; 3],
        tier: BaseTier,
        saved_share: Option<i64>,
    ) {
        let id = mekanism_transmitter_blocks::block::id(TransmitterType::UniversalCable, tier);
        host.fake.level.set_block(pos, &id);
        host.fake.level.block_entity(pos).of_type(&id);
        host.signals.insert((level, pos), false);
        let state = TransmitterState::new(TransmitterType::UniversalCable, tier);
        with_level_networks(level, |nets| {
            nets.join(pos, state, saved_share.map(|s| (s, None)));
        });
    }

    fn place_basic_cube(
        host: &mut TestHost,
        level: LevelRef,
        pos: [i32; 3],
        caps: &PowerCaps,
        initial_energy: i64,
    ) -> Arc<Mutex<StandaloneTile>> {
        host.fake.level.set_block(pos, ENERGY_CUBE_ID);
        host.fake.level.block_entity(pos).of_type(ENERGY_CUBE_ID);
        let block_type = mekanism::standalone::block_type(ENERGY_CUBE_ID)
            .expect("basic_energy_cube declared in standalone table");
        let tile = StandaloneTile::new(
            StandaloneKind::EnergyCube,
            BaseTier::Basic,
            block_type,
            level,
            pos,
            None,
        );
        if initial_energy > 0 {
            tile.energy()
                .expect("cube energy container")
                .set_energy(initial_energy, None)
                .expect("seed cube energy");
        }
        let handle = Arc::new(Mutex::new(tile));
        caps.cubes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert((level, pos), Arc::clone(&handle));
        handle
    }

    /// `CableTier.java:29-32`, `EnergyCubeTier.java:28-32`, `GuiEnergyCube.java:31-34`:
    /// Verifies exact Java tier capacities/rates and Energy Cube screen layout.
    #[test]
    fn java_cable_and_energy_cube_tiers_and_screen_contract() {
        let _hooks = hooks();
        for (tier, expected_cap) in [
            (BaseTier::Basic, 8_000_i64),
            (BaseTier::Advanced, 128_000),
            (BaseTier::Elite, 1_024_000),
            (BaseTier::Ultimate, 8_192_000),
        ] {
            let state = TransmitterState::new(TransmitterType::UniversalCable, tier);
            assert_eq!(state.cell_spec().capacity, expected_cap, "{tier:?} cable");
        }

        for (tier, expected_cap, expected_rate) in [
            (BaseTier::Basic, 5_000_i64, 500_i32),
            (BaseTier::Advanced, 10_000, 1_000),
            (BaseTier::Elite, 25_000, 2_500),
            (BaseTier::Ultimate, 75_000, i32::MAX),
            (BaseTier::Creative, i64::MAX, i32::MAX),
        ] {
            let storage = StorageTier::energy_cube(tier);
            assert_eq!(storage.capacity(), expected_cap, "{tier:?} cube capacity");
            assert_eq!(
                storage.transfer_rate(),
                expected_rate,
                "{tier:?} cube transfer rate"
            );
        }

        // `GuiEnergyCube.java:31-34`: Energy tab + security tab shifted to y=6 above armour slots.
        assert_eq!(root_tabs("mekanism:energy_cube"), [RootTab::Energy]);
        assert_eq!(root_security_y("mekanism:energy_cube"), 6);
    }

    /// `CableTier.java:29`, `UniversalCable.java:60`, `TileEntityEnergyCube.java:82-116`:
    /// Placed Source Energy Cube (`1_000` J) -> 2-cable Basic Universal Cable network
    /// (capacity `2 * 8_000 = 16_000` J, `c1` West = `Mode::Pull`) -> Destination Basic Energy
    /// Cube (`4_600 / 5_000` J, room `400` J):
    /// - Aborted `ENERGY` capability insert on the destination cube rolls back to `4_600` J.
    /// - Cable pulls exact `1_000` J from source cube, emits exact `400` J into destination cube
    ///   (`5_000 / 5_000`, comparator signal `15`), and retains exact `600` J in cable save share.
    /// - Both persist cleanly across save/reopen (`components."mekanism:energy"` + cable `energy`),
    ///   and the reloaded cable delivers its `600` J share to a fresh empty cube.
    #[test]
    fn cable_and_cube_exact_accepted_transfer_and_persistence_across_reopen() {
        let _guard = POWER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        with_power_world(|host, level, caps| {
            let src_pos = [0, 64, 0];
            let c1 = [1, 64, 0];
            let c2 = [2, 64, 0];
            let cube_pos = [3, 64, 0];

            let src_cube = place_basic_cube(host, level, src_pos, caps, 1_000);
            let cube = place_basic_cube(host, level, cube_pos, caps, 4_600);
            place_cable(host, level, c1, BaseTier::Basic, None);
            place_cable(host, level, c2, BaseTier::Basic, None);
            with_level_networks(level, |nets| {
                nets.set_mode(
                    host,
                    c1,
                    Direction::West as usize,
                    mekanism_transmitters::Mode::Pull,
                );
            });

            // Aborted insert into destination cube's ENERGY capability rolls back completely.
            let dst_cap = level
                .capability(host, &ENERGY, cube_pos, Some(Direction::West))
                .expect("destination cube ENERGY capability");
            assert_eq!(dst_cap.capacity(host), 5_000);
            assert_eq!(dst_cap.amount(host), 4_600);
            let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(dst_cap.insert(host, tx, 400).unwrap(), 400);
                assert_eq!(dst_cap.amount(host), 5_000, "visible inside open tx");
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(dst_cap.amount(host), 4_600, "rolled back after abort");

            // Tick 1: both cables refresh connections, join into one 16_000 J network, and c1
            // pulls 1_000 J from src_cube. Tick 2: network emits exact 400 J room into dst_cube
            // and retains exact 600 J.
            for _ in 0..2 {
                tick_level(level);
                with_level_networks(level, |nets| {
                    nets.tick_tile(host, c1);
                    nets.tick_tile(host, c2);
                });
            }

            assert_eq!(
                src_cube
                    .lock()
                    .unwrap()
                    .energy()
                    .expect("src energy")
                    .amount_as_long(),
                0,
                "source cube drained of 1_000 J"
            );
            let cube_stored = cube
                .lock()
                .unwrap()
                .energy()
                .expect("cube energy")
                .amount_as_long();
            assert_eq!(cube_stored, 5_000, "cube accepted exact 400 J room");
            assert_eq!(
                redstone_level(cube.lock().unwrap().energy().unwrap().as_ref()),
                15,
                "full cube outputs comparator signal 15"
            );

            // Save both cable and cube to NBT compounds, wipe live state, and reload.
            let mut saved_cube = Compound::new();
            cube.lock().unwrap().save(&mut saved_cube);
            let saved_components = match saved_cube.get(&mod_api::JavaString::from("components")) {
                Some(Tag::Compound(c)) => c,
                other => panic!("expected components compound, got {other:?}"),
            };
            assert_eq!(
                saved_components.get(&mod_api::JavaString::from("mekanism:energy")),
                Some(&Tag::Long(5_000)),
                "cube persists exact 5_000 J in components.'mekanism:energy'"
            );

            let (cable_state, cable_save) = with_level_networks(level, |nets| {
                let net = nets.nets.net_at(c1).expect("2-cable energy network");
                assert_eq!(net.capacity(), 16_000, "2 * CableTier::BASIC = 16_000 J");
                assert_eq!(net.amount(), 600, "network retains exact 600 J remainder");
                nets.save(c1).expect("cable save")
            })
            .expect("read cable save");
            assert_eq!(
                cable_save.share, 600,
                "cable persists exact 600 J remainder"
            );

            let mut saved_cable = Compound::new();
            write_state(&mut saved_cable, &cable_state, &cable_save);
            assert_eq!(
                saved_cable.get(&mod_api::JavaString::from("energy")),
                Some(&Tag::Long(600))
            );

            // Wipe and reopen both from saved compounds.
            forget_level(level);
            caps.cubes.lock().unwrap().clear();

            let mut reloaded_cable_state =
                TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic);
            let reloaded_save = read_state(&saved_cable, &mut reloaded_cable_state);
            assert_eq!(reloaded_save.share, 600);

            let block_type = mekanism::standalone::block_type(ENERGY_CUBE_ID).unwrap();
            let mut reloaded_cube = StandaloneTile::new(
                StandaloneKind::EnergyCube,
                BaseTier::Basic,
                block_type,
                level,
                cube_pos,
                None,
            );
            reloaded_cube.load(&saved_cube);
            assert_eq!(
                reloaded_cube.energy().unwrap().amount_as_long(),
                5_000,
                "reloaded energy cube retains exact 5_000 J"
            );

            // Place a fresh empty cube at cube_pos and reload cable with its saved 600 J share.
            let fresh_cube = place_basic_cube(host, level, cube_pos, caps, 0);
            place_cable(host, level, c1, BaseTier::Basic, Some(reloaded_save.share));
            place_cable(host, level, c2, BaseTier::Basic, Some(0));
            for _ in 0..2 {
                tick_level(level);
                with_level_networks(level, |nets| {
                    nets.tick_tile(host, c1);
                    nets.tick_tile(host, c2);
                });
            }
            assert_eq!(
                fresh_cube
                    .lock()
                    .unwrap()
                    .energy()
                    .unwrap()
                    .amount_as_long(),
                600,
                "reloaded cable delivers its persisted 600 J share"
            );
        });
    }

    /// `TileEntityEnergyCube.java:84-85, 98-99`:
    /// Exercises both Energy Cube menu slots:
    /// - `dischargeSlot` (`EnergyInventorySlot::fill_or_convert`, `(17, 35)`) converts an energy
    ///   item atomically when room suffices and refuses without consuming when 1 J short.
    /// - `chargeSlot` (`EnergyInventorySlot::drain`, `(143, 35)`) charges an `ITEM_ENERGY` battery
    ///   subject to the Basic cube's 500 J/tick internal transfer rate (`EnergyCubeTier.java:28,51`).
    #[test]
    fn energy_cube_discharge_and_charge_menu_slots_obey_java_rates_and_atomicity() {
        let _guard = POWER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        struct FixedRedstoneConversion;
        impl EnergyConversions for FixedRedstoneConversion {
            fn find(&self, host: &dyn Host, stack: &ItemStack) -> Option<EnergyConversion> {
                let redstone = host.item_key(&Identifier::parse(REDSTONE_ITEM_ID).unwrap())?;
                if stack.item() == redstone {
                    Some(EnergyConversion {
                        input: ItemStack::new(redstone, 1)?,
                        energy: 1_000,
                    })
                } else {
                    None
                }
            }
        }

        with_power_world(|host, _level, caps| {
            let clock = Arc::new(AtomicI64::new(1));
            let state = Arc::new(EnergyCubeTileState::new(
                StorageTier::energy_cube(BaseTier::Basic),
                Arc::clone(&clock),
            ));
            let energy = Arc::new(
                EnergyCubeTileState::energy_container(state).expect("basic cube energy container"),
            );

            // `TileEntityEnergyCube.java:84-85`: exact slot GUI coordinates.
            let discharge_slot = EnergyInventorySlot::fill_or_convert(
                Arc::clone(&energy) as Arc<dyn EnergyContainer>,
                Arc::new(FixedRedstoneConversion),
                None,
                17,
                35,
            );
            let charge_slot = EnergyInventorySlot::drain(
                Arc::clone(&energy) as Arc<dyn EnergyContainer>,
                None,
                143,
                35,
            );
            assert_eq!(
                (discharge_slot.base().gui_x(), discharge_slot.base().gui_y()),
                (17, 35)
            );
            assert_eq!(
                (charge_slot.base().gui_x(), charge_slot.base().gui_y()),
                (143, 35)
            );

            // Discharge slot (`fill_container_or_convert` inserts via `AutomationType::Manual`,
            // `EnergyInventorySlot.java:129`): 1 J short of 1_000 J room (4_001 / 5_000 J) refuses
            // atomically; exact 1_000 J room (4_000 / 5_000 J) consumes 1 redstone and fills to
            // exact 5_000 J!
            let redstone_key = host
                .fake
                .item_key(&Identifier::parse(REDSTONE_ITEM_ID).unwrap())
                .expect("redstone key");
            let redstone_stack = LargeResourceStack::of(
                ItemResource::of(&ItemStack::new(redstone_key, 1).unwrap()),
                1,
            )
            .unwrap();
            discharge_slot
                .base()
                .set_contents(redstone_stack, None)
                .expect("place redstone in discharge slot");

            energy.set_energy(4_001, None).unwrap();
            assert!(
                !discharge_slot.fill_container_or_convert(&mut host.fake),
                "1 J short of 1_000 J room refuses atomically"
            );
            assert_eq!(discharge_slot.base().amount_as_int(), 1);
            assert_eq!(energy.amount_as_long(), 4_001);

            energy.set_energy(4_000, None).unwrap();
            assert!(
                discharge_slot.fill_container_or_convert(&mut host.fake),
                "exact 1_000 J room consumes redstone and fills Basic cube to 5_000 J"
            );
            assert!(discharge_slot.base().is_empty());
            assert_eq!(energy.amount_as_long(), 5_000);

            // Reset to 4_000 J for charge slot test below.
            energy.set_energy(4_000, None).unwrap();

            // Charge slot (`drain_container_into_slot`): Basic cube (4_000 J, rate 500 J/tick)
            // charges a 1_000 J empty battery -> tick 1 moves exact 500 J, tick 2 moves next 500 J!
            let battery =
                BasicEnergyContainer::create(1_000, |_| true, |_| true, None).expect("battery");
            *caps.battery.lock().unwrap() = Some(battery.clone());
            let battery_key = host
                .fake
                .item_key(&Identifier::parse(BATTERY_ITEM_ID).unwrap())
                .expect("battery key");
            let battery_stack = LargeResourceStack::of(
                ItemResource::of(&ItemStack::new(battery_key, 1).unwrap()),
                1,
            )
            .unwrap();
            charge_slot
                .base()
                .set_contents(battery_stack, None)
                .unwrap();

            assert!(charge_slot.drain_container_into_slot(&mut host.fake));
            assert_eq!(
                battery.amount_as_long(),
                500,
                "tick 1 capped by Basic 500 J/tick rate"
            );
            assert_eq!(energy.amount_as_long(), 3_500);

            // Same tick again moves 0 because the per-tick transfer rate is exhausted.
            assert!(!charge_slot.drain_container_into_slot(&mut host.fake));
            assert_eq!(battery.amount_as_long(), 500);

            // Next tick resets the rate limiter and delivers the remaining 500 J.
            clock.fetch_add(1, Ordering::Relaxed);
            assert!(charge_slot.drain_container_into_slot(&mut host.fake));
            assert_eq!(
                battery.amount_as_long(),
                1_000,
                "tick 2 completes battery charge"
            );
            assert_eq!(energy.amount_as_long(), 3_000);

            *caps.battery.lock().unwrap() = None;
        });
    }

    /// Cross-dimension isolation: two distinct dimensions (`minecraft:overworld` and
    /// `minecraft:the_nether`) with Universal Cables and Energy Cubes at identical coordinates
    /// maintain strictly isolated networks, energy shares, and caches.
    #[test]
    fn universal_cable_and_energy_cube_stay_isolated_across_dimensions() {
        let _guard = POWER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        with_power_world(|host, overworld, caps| {
            let nether = mod_api::testing::FakeLevel::new("minecraft:the_nether").level();
            forget_level(nether);

            let c1 = [10, 64, 10];
            let c2 = [11, 64, 10];
            let cube_pos = [12, 64, 10];

            // Place identical coordinates in Overworld and Nether.
            let ow_cube = place_basic_cube(host, overworld, cube_pos, caps, 0);
            place_cable(host, overworld, c1, BaseTier::Basic, Some(1_200));
            place_cable(host, overworld, c2, BaseTier::Basic, Some(0));

            let nether_block_type = mekanism::standalone::block_type(ENERGY_CUBE_ID).unwrap();
            let nether_cube = Arc::new(Mutex::new(StandaloneTile::new(
                StandaloneKind::EnergyCube,
                BaseTier::Basic,
                nether_block_type,
                nether,
                cube_pos,
                None,
            )));
            caps.cubes
                .lock()
                .unwrap()
                .insert((nether, cube_pos), Arc::clone(&nether_cube));
            with_level_networks(nether, |nets| {
                nets.join(
                    c1,
                    TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic),
                    Some((0, None)),
                );
                nets.join(
                    c2,
                    TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic),
                    Some((0, None)),
                );
            });

            // Tick Overworld twice (tick 1 forms network + discovers cube acceptor; tick 2 emits
            // 1_200 J into Overworld cube).
            for _ in 0..2 {
                tick_level(overworld);
                with_level_networks(overworld, |nets| {
                    nets.tick_tile(host, c1);
                    nets.tick_tile(host, c2);
                });
            }
            assert_eq!(
                ow_cube.lock().unwrap().energy().unwrap().amount_as_long(),
                1_200,
                "overworld cube received 1_200 J"
            );

            // Nether network and cube at identical coordinates must still be at 0 J!
            with_level_networks(nether, |nets| {
                assert_eq!(nets.nets.cell(c1).unwrap().amount(), 0);
                assert_eq!(nets.nets.cell(c2).unwrap().amount(), 0);
            });
            assert_eq!(
                nether_cube
                    .lock()
                    .unwrap()
                    .energy()
                    .unwrap()
                    .amount_as_long(),
                0,
                "nether cube at same coordinates stays isolated at 0 J"
            );

            // Unloading Overworld must not drop Nether's network.
            forget_level(overworld);
            with_level_networks(nether, |nets| {
                assert_eq!(
                    nets.tile_count(),
                    2,
                    "nether cables survive overworld unload"
                );
            });
            forget_level(nether);
        });
    }
}
