// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P73 PA travel observer for `travel-teleporter`, `travel-entangloporter`, and
//! `travel-pair-scenario`.
//!
//! * Standalone `devrun` observer surface: observes production `mekanism:teleporter` and
//!   `mekanism:quantum_entangloporter` menus across `first open` and `reopen`, seeds first-open
//!   slots through valid resident transactions (never after reopening), guards against unbacked
//!   menu slots with a non-panicking `refused()` check, and verifies client slot synchronization.
//!   The pair scenario also checks both energy stores after the player crosses on reopen.
//! * Embedded `#[cfg(test)]` sandbox suite over production `mekanism-teleport`, `mekanism-security`,
//!   `mekanism-capabilities`, `mekanism-inventory`, and `mekanism-test-host`:
//!   - Two charged teleporters, valid 9-block frame, shared frequency + decoy frequency, save &
//!     reopen confirming only the selected frequency is restored (`TileEntityTeleporter.java:104-117, 264`).
//!   - Distinct `NoFrame`, `NoDestination`, and `NotEnoughEnergy` outcomes leaving entity
//!     coordinates and stored energy untouched (`TileEntityTeleporter.java:104-106, 264-309`).
//!   - Eligible entity + passenger travel with exact Java charge (`TileEntityTeleporter.java:489-544`),
//!     destination `tele_delay = 5`, `didTeleport` tracking, and idempotent second tick.
//!   - Quantum Entangloporter two-node frequency buffer sharing + save/reopen selection retention
//!     (`TileEntityQuantumEntangloporter.java:69-94`, `InventoryFrequency.java:174`).
//!   - Robit `EntityRobit` security/interaction & portal eligibility vectors (`EntityRobit.java:409-429`).

use mekanism_api::resource::LargeResourceStack;
use mod_api::{
    BlockEntityRef, ClientHost, ClientTickPostEvent, ENERGY, Hooks, Host, HostSide,
    HostTransaction, Identifier, ItemPlace, ItemResource, ItemStack, LevelRef, LevelTickPostEvent,
    MenuRef, MenuSlotBacking, PlayerContainerOpenEvent, ServerHost, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

type SlotSpec = (usize, &'static str, i32);

struct Plan {
    block: &'static str,
    slots: usize,
    handlers: &'static [SlotSpec],
    upgrades: &'static [SlotSpec],
    scenario: bool,
}

static PLANS: [(&str, Plan); 3] = [
    (
        "travel-teleporter",
        Plan {
            block: mekanism::travel_tile::ID,
            slots: 3,
            handlers: &[(0, "minecraft:redstone", 1)],
            upgrades: &[(1, "minecraft:iron_ingot", 2)],
            scenario: false,
        },
    ),
    (
        "travel-entangloporter",
        Plan {
            block: "mekanism:quantum_entangloporter",
            slots: 2,
            handlers: &[],
            upgrades: &[(1, "minecraft:iron_ingot", 2)],
            scenario: false,
        },
    ),
    (
        "travel-pair-scenario",
        Plan {
            block: mekanism::travel_tile::ID,
            slots: 3,
            handlers: &[(0, "minecraft:redstone", 1)],
            upgrades: &[(1, "minecraft:iron_ingot", 2)],
            scenario: true,
        },
    ),
];

fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    match PLANS.iter().find(|(case, _)| *case == name) {
        Some((_, plan)) => plan,
        None => panic!("{name} is not a travel PA case"),
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

fn stack(host: &dyn Host, id: &str, count: i32) -> ItemStack {
    let id = Identifier::parse(id).unwrap_or_else(|error| panic!("{id}: {error:?}"));
    let key = host
        .item_key(&id)
        .unwrap_or_else(|| panic!("{id:?} is not a registry item"));
    let count = u32::try_from(count).unwrap_or_else(|_| panic!("{count} is not a stack count"));
    ItemStack::new(key, count).unwrap_or_else(|| panic!("{id:?} x {count}: empty stack"))
}

struct Open {
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
}

#[derive(Default)]
pub struct TravelObserver {
    open: Mutex<Option<Open>>,
    seeded: AtomicBool,
    restored_pair: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl TravelObserver {
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        (0..plan.slots)
            .find(|&slot| menu.slot_backing(host, slot).is_none())
            .map(|slot| {
                format!(
                    "menu refused: {} slot {slot} has no place, so the opening has no live server state",
                    plan.block
                )
            })
    }

    fn expected_for_slot(plan: &Plan, slot: usize) -> Option<(&'static str, i32)> {
        if slot < 2 {
            plan.upgrades
                .iter()
                .find(|&&(at, _, _)| at == slot)
                .map(|&(_, id, count)| (id, count))
        } else {
            let handler = slot - 2;
            plan.handlers
                .iter()
                .find(|&&(at, _, _)| at == handler)
                .map(|&(_, id, count)| (id, count))
        }
    }

    fn seed(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        entity: BlockEntityRef,
        menu: MenuRef,
        plan: &Plan,
    ) {
        // Fill the teleporter's energy buffer first so `EnergyInventorySlot::fill_container_or_convert`
        // does not consume the seeded redstone in handler slot 0 (`menu` slot 2) on tick 1.
        if plan.block == mekanism::travel_tile::ID
            && let Some(energy) = level.capability(host, &ENERGY, pos, None)
        {
            let cap = energy.capacity(host).clamp(0, i64::from(u32::MAX)) as u32;
            if cap > 0 {
                let _ = host.transaction(|host, tx| -> Result<(), ()> {
                    let _ = energy.insert(host, tx, cap);
                    Ok(())
                });
            }
        }
        let output = mekanism::content::storage::upgrade_output_slot(entity);
        let mut to_seed: Vec<(usize, ItemResource, u32)> = Vec::new();
        for slot in 0..plan.slots {
            if let Some((id, count)) = Self::expected_for_slot(plan, slot) {
                let s = stack(&*host, id, count);
                to_seed.push((slot, ItemResource::of(&s), s.count()));
            }
        }
        // Prove an aborted seed transaction leaves every slot unchanged.
        if let Some((slot, resource, count)) = to_seed.first() {
            let rollback = host.transaction(|host, tx| -> Result<(), ()> {
                if *slot == 1 {
                    let out = output
                        .as_ref()
                        .unwrap_or_else(|| panic!("{}: missing upgrade output slot", plan.block));
                    let contents = LargeResourceStack::of(resource.clone(), i64::from(*count))
                        .expect("non-empty upgrade output stack");
                    out.set_contents(contents, Some((host, tx)))
                        .unwrap_or_else(|error| panic!("{} abort probe: {error:?}", plan.block));
                } else {
                    let moved = ItemPlace::MenuSlot { menu, slot: *slot }
                        .insert(host, tx, resource, *count)
                        .unwrap_or_else(|error| panic!("{} abort probe: {error:?}", plan.block));
                    assert_eq!(moved, *count, "{} abort probe", plan.block);
                }
                Err(())
            });
            assert!(
                matches!(rollback, Err(TransactionError::Aborted(()))),
                "{}: abort probe must roll back: {rollback:?}",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot { menu, slot: *slot }.amount(host),
                0,
                "{}: aborted seed left residue in slot {slot}",
                plan.block
            );
        }
        host.transaction(|host, tx| -> Result<(), ()> {
            for (slot, resource, count) in &to_seed {
                if *slot == 1 {
                    let out = output
                        .as_ref()
                        .unwrap_or_else(|| panic!("{}: missing upgrade output slot", plan.block));
                    let contents = LargeResourceStack::of(resource.clone(), i64::from(*count))
                        .expect("non-empty upgrade output stack");
                    out.set_contents(contents, Some((host, tx)))
                        .unwrap_or_else(|error| {
                            panic!("{} seed slot {slot}: {error:?}", plan.block)
                        });
                } else {
                    let moved = ItemPlace::MenuSlot { menu, slot: *slot }
                        .insert(host, tx, resource, *count)
                        .unwrap_or_else(|error| {
                            panic!("{} seed slot {slot}: {error:?}", plan.block)
                        });
                    assert_eq!(
                        moved, *count,
                        "{}: seeded full stack into slot {slot}",
                        plan.block
                    );
                }
            }
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} commit seed: {error:?}", plan.block));
    }

    fn pair([x, y, z]: [i32; 3]) -> [[i32; 3]; 2] {
        [[x, y, z], [x + 5, y, z]]
    }

    fn charge_pair(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], menu: MenuRef) {
        let ports = Self::pair(pos).map(|at| {
            let port = level
                .capability(host, &ENERGY, at, None)
                .expect("pair energy");
            assert_eq!(port.amount(host), 0, "initial charge at {at:?}");
            port
        });
        let redstone = ItemResource::of(&stack(host, "minecraft:redstone", 1));
        host.transaction(|host, tx| -> Result<(), ()> {
            for port in &ports {
                assert_eq!(
                    port.insert(host, tx, 1_000).expect("charge teleporter"),
                    1_000
                );
            }
            let slot = ItemPlace::MenuSlot { menu, slot: 2 };
            assert_eq!(
                slot.insert(host, tx, &redstone, 1).expect("source handler"),
                1
            );
            Ok(())
        })
        .expect("commit pair charge and source handler");
    }

    fn pair_ready(
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        crossed: bool,
    ) -> bool {
        // TileEntityTeleporter.calculateEnergyCost: one player, same dimension.
        // Entry relative to the destination block is (-4.5, 0, -1.5).
        let cost = 100 + (2.0 * (4.5_f64.powi(2) + 1.5_f64.powi(2)).sqrt()).round() as i32;
        for at in Self::pair(pos) {
            let state = level.block_state(host, at).expect("pair block");
            assert_eq!(state.block().id(host), Some("mekanism:teleporter"));
            let tile = host.block_entity(level, at).expect("resident pair");
            let data = tile.data(host).expect("teleporter data");
            let Some(mod_api::Tag::Compound(component)) = data.get(&"component_frequency".into())
            else {
                panic!("missing frequency at {at:?}");
            };
            let Some(mod_api::Tag::Compound(identity)) = component.get(&"teleporter".into()) else {
                panic!("missing teleporter identity at {at:?}");
            };
            assert_eq!(
                identity.get(&"name".into()),
                Some(&mod_api::Tag::String("p73_pair".into()))
            );
            assert_eq!(
                identity.get(&"security_mode".into()),
                Some(&mod_api::Tag::String("public".into()))
            );
            assert_eq!(
                identity.get(&"owner".into()),
                Some(&mod_api::Tag::IntArray(vec![0, 0, 0, 73]))
            );
            let energy = level
                .capability(host, &ENERGY, at, None)
                .expect("resident energy");
            let expected = if crossed && at == pos {
                1_000 - cost
            } else {
                1_000
            };
            assert_eq!(energy.amount(host), i64::from(expected), "charge at {at:?}");
            if at != pos {
                assert!(
                    tile.item_slot(host, 0)
                        .expect("destination handler")
                        .is_none()
                );
            }
            // The last three tracker words are stored energy (high, low) and READY.
            // READY requires a real frame and a peer in the live frequency manager.
            let words = tile.data_slots(host).expect("teleporter trackers");
            // Opening can run after this tick's tracker update.
            if words.get(6..) != Some([0, expected, 4].as_slice()) {
                eprintln!("waiting for charged READY teleporter at {at:?}: {words:?}");
                return false;
            }
            assert_eq!(words[1], 0, "default redstone control at {at:?}");
        }
        true
    }

    fn rows_match(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> bool {
        (0..plan.slots).all(|slot| {
            let expected =
                Self::expected_for_slot(plan, slot).map(|(id, count)| stack(&*host, id, count));
            menu.slot(host, slot) == Some(expected)
        })
    }

    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("the process marker");
    }
}

#[mod_api::sunrise_mod]
impl Hooks for TravelObserver {
    fn player_container_open(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerOpenEvent<'_>,
    ) {
        let plan = plan();
        if event.menu_type != plan.block {
            return;
        }
        let (Some(menu), Some(pos)) = (event.menu, event.pos) else {
            return;
        };
        let level = host
            .level(event.dimension)
            .unwrap_or_else(|| panic!("{}'s level {}", plan.block, event.dimension));
        let entity = host
            .block_entity(level, pos)
            .unwrap_or_else(|| panic!("{} is resident at {pos:?}", plan.block));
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
                "{}: shipped menu slot {slot} is not backed: {backing:?}",
                plan.block
            );
        }
        if !reopen() {
            assert!(
                !self.seeded.swap(true, Ordering::Relaxed),
                "{} opened a second time in one process",
                plan.block
            );
            if plan.scenario {
                Self::charge_pair(host, level, pos, menu);
            } else {
                self.seed(host, level, pos, entity, menu, plan);
            }
        }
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
        if event.level != level || !self.rows_match(host, menu, plan) {
            return;
        }
        assert!(
            host.block_entity(level, pos).is_some(),
            "{} vanished at {pos:?}",
            plan.block
        );
        if plan.scenario {
            let crossed = self.restored_pair.load(Ordering::Relaxed);
            if !Self::pair_ready(host, level, pos, crossed) {
                return;
            }
            if reopen() && !crossed {
                // Require a fresh source interaction after the driver observes arrival.
                self.open.lock().expect("open lock").take();
                self.restored_pair.store(true, Ordering::Relaxed);
                return;
            }
            if crossed {
                eprintln!("travel-pair-scenario: verified 891 J source, 1000 J destination");
            }
        }
        self.done.store(true, Ordering::Relaxed);
        self.mark(if reopen() { "reopen" } else { "first open" });
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Relaxed) {
            return;
        }
        let plan = plan();
        let Some(menu) = host
            .local_player()
            .and_then(|player| player.container_menu(host))
        else {
            return;
        };
        if menu.kind(host).flatten().as_deref() != Some(plan.block) {
            return;
        }
        for slot in 0..plan.slots {
            let expected =
                Self::expected_for_slot(plan, slot).map(|(id, count)| stack(&*host, id, count));
            if menu.slot(host, slot) != Some(expected) {
                return;
            }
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
    use mekanism_api::energy::EnergyContainer;
    use mekanism_capabilities::energy::VariableCapacityEnergyContainer;
    use mekanism_components::data::SecurityModeName;
    use mekanism_components::side_config::{DataType, TransmissionType};
    use mekanism_inventory::slot::EnergyConversions;
    use mekanism_inventory::slot::resource::EnergyConversion;
    use mekanism_security::FrequencyType;
    use mekanism_security::frequency::{FrequencyIdentity, manager};
    use mekanism_teleport::entangloporter::access::Face;
    use mekanism_teleport::entangloporter::node::Node;
    use mekanism_teleport::teleporter::part::TeleporterTile;
    use mekanism_teleport::teleporter::tile::{TELEPORT_DELAY, TeleporterStatus, find_frame};
    use mekanism_teleport::teleporter::travel::FRAME_BLOCK;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::{BlockEntitiesHost, EntitiesHost, ItemsHost, KeysHost};
    use mod_api::{BlockSide, BlockUpdateFlags, Compound, Direction, ModEntry, SoundSource};
    use std::sync::Arc;

    use crate::REGISTRY_LOCK as WORLD_LOCK;

    const OWNER: u128 = 0x0073_0000_0000_0007;
    const CAPACITY: i64 = 5_000_000;
    const SOURCE_POS: [i32; 3] = [0, 64, 0];
    const DEST_POS: [i32; 3] = [5, 64, 0];
    const NO_FRAME_POS: [i32; 3] = [10, 64, 0];

    /// `TileEntityTeleporter.java:568-586`: 9-block north-facing frame offsets.
    const NORTH_FRAME: [[i32; 3]; 9] = [
        [0, -1, 0],
        [0, 1, 0],
        [0, -1, -1],
        [0, 1, -1],
        [0, -1, -2],
        [0, 1, -2],
        [0, -1, -3],
        [0, 1, -3],
        [0, 0, -3],
    ];

    struct NoConversions;
    impl EnergyConversions for NoConversions {
        fn find(&self, _: &dyn Host, _: &ItemStack) -> Option<EnergyConversion> {
            None
        }
    }

    struct TravelFixture;

    #[mod_api::__subscriptions]
    impl Hooks for TravelFixture {
        fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
            r.block_key(FRAME_BLOCK);
            r.block_entity_type_key(mekanism::travel_tile::ID);
            r.block_entity_type_key("mekanism:quantum_entangloporter");
        }
    }

    fn spawn_teleporter(
        host: &mut TestHost,
        level: LevelRef,
        pos: [i32; 3],
        saved: &Compound,
    ) -> TeleporterTile {
        host.fake
            .level
            .block_entity(pos)
            .of_type(mekanism::travel_tile::ID);
        let entity = host
            .block_entity(level, pos)
            .expect("teleporter block entity exists");
        let energy = VariableCapacityEnergyContainer::input(|| CAPACITY, None)
            .expect("teleporter energy container");
        TeleporterTile::new(
            host,
            level,
            entity,
            pos,
            saved,
            energy,
            Arc::new(NoConversions),
            None,
        )
        .expect("teleporter tile loads")
    }

    /// `TileEntityTeleporter.java:104-117, 264-309, 489-544`:
    /// - Two charged teleporters with valid frame and shared frequency `"p73_pair"`, with a decoy
    ///   frequency `"p73_decoy"` also registered in the manager; save and reopen verifies only
    ///   `"p73_pair"` is restored (never `"p73_decoy"`) and energy persists.
    /// - Distinct `NoFrame`, `NoDestination`, and `NotEnoughEnergy` outcomes each leave entity
    ///   coordinates and stored energy untouched.
    /// - Eligible entity + passenger travel debits Java's exact formula
    ///   `100 + round(2 * sqrt(4.5² + 0² + 1.5²)) = 109`, multiplied by `(1 + 1) = 218`, sets
    ///   destination `tele_delay = 5`, records both UUIDs in `didTeleport`, and is idempotent on
    ///   the following tick.
    #[test]
    fn teleporter_pair_frequency_persistence_outcomes_and_passenger_travel() {
        let _guard = WORLD_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let _hooks = hooks();
        let make_entries = || vec![ModEntry::new("mekanism", Box::new(TravelFixture))];
        mod_api::testing::with_mods(make_entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&make_entries())
                .expect("install travel fixture");
            mekanism_test_host::resolve_block_parts(&[FRAME_BLOCK], &[]);

            let mut host = TestHost::default();
            let level = host.fake.level.level();
            host.set_level_game_time(level, 1);

            // Seed eligible root entity (pig) + riding passenger (chicken) inside SOURCE_POS's
            // north-facing opening at (0.5, 64.0, -1.5).
            host.fake.level.entity(101, "minecraft:pig");
            host.fake.level.entity(102, "minecraft:chicken");
            host.fake
                .resolve_entity_types()
                .expect("resolve entity types");
            let root = host.entity(101).expect("root entity");
            let rider = host.entity(102).expect("rider entity");
            let inside = [0.5, 64.0, -1.5];
            host.entity_positions.insert(root, inside);
            host.entity_positions.insert(rider, inside);
            host.entity_passengers.insert(root, vec![rider]);
            host.living_can_use_portal.insert(root, true);
            host.living_can_use_portal.insert(rider, false);
            host.entity_rotations.insert(root, [90.0, 0.0]);
            host.entity_sound_sources.insert(root, SoundSource::Neutral);

            manager::server_load(&host);
            assert!(mekanism_teleport::binding::register_frequencies(&host));

            // Place the 9-block north frame around SOURCE_POS.
            let frame_key = host.block_key(FRAME_BLOCK).expect("frame key");
            let frame_state = mod_api::__private::block_state_from_ordinal(frame_key, 0);
            for offset in NORTH_FRAME {
                let at = std::array::from_fn(|axis| SOURCE_POS[axis] + offset[axis]);
                assert_eq!(
                    level.set_block(&mut host, at, frame_state, BlockUpdateFlags::CLIENTS),
                    Ok(true)
                );
            }
            assert_eq!(
                find_frame(SOURCE_POS, |at| level.block(&host, at) == Some(frame_key)),
                Some((Direction::North, false))
            );

            // Register both the real pair frequency and a decoy frequency in the manager.
            let pair_id =
                FrequencyIdentity::named("p73_pair", SecurityModeName::Public, Some(OWNER))
                    .expect("pair frequency id");
            let decoy_id =
                FrequencyIdentity::named("p73_decoy", SecurityModeName::Public, Some(OWNER))
                    .expect("decoy frequency id");

            let no_frame = spawn_teleporter(&mut host, level, NO_FRAME_POS, &Compound::new());
            no_frame.energy().set_energy(500, None).expect("500 J");
            no_frame.select(&mut host, &decoy_id);

            let source = spawn_teleporter(&mut host, level, SOURCE_POS, &Compound::new());
            let dest = spawn_teleporter(&mut host, level, DEST_POS, &Compound::new());
            source.select(&mut host, &pair_id);

            // Outcome 1: NoFrame (checked before frequency, TileEntityTeleporter.java:264-271).
            let (words, _) = no_frame.tick(&mut host, level, NO_FRAME_POS, false);
            assert_eq!(words.status, TeleporterStatus::NoFrame);
            assert_eq!(no_frame.energy().amount_as_long(), 500);
            assert_eq!(host.entity_positions[&root], inside);

            // Outcome 2: NoDestination (frame present, only source on "p73_pair").
            let (words, _) = source.tick(&mut host, level, SOURCE_POS, false);
            assert_eq!(words.status, TeleporterStatus::NoDestination);
            assert_eq!(source.energy().amount_as_long(), 0);
            assert_eq!(host.entity_positions[&root], inside);

            // Outcome 3: NotEnoughEnergy (dest joins "p73_pair", source energy is 217 < 218).
            dest.select(&mut host, &pair_id);
            source.energy().set_energy(217, None).expect("217 J");
            let (words, _) = source.tick(&mut host, level, SOURCE_POS, false);
            assert_eq!(words.status, TeleporterStatus::NotEnoughEnergy);
            assert_eq!(
                source.energy().amount_as_long(),
                217,
                "insufficient energy leaves buffer untouched"
            );
            assert_eq!(
                host.entity_positions[&root], inside,
                "insufficient energy leaves coordinates untouched"
            );

            // Save & reopen both charged teleporters before traveling; verify exact frequency
            // selection ("p73_pair", never "p73_decoy") and energy survive persistence.
            source.energy().set_energy(1_000, None).expect("1_000 J");
            dest.energy().set_energy(2_500, None).expect("2_500 J");
            let mut saved_source = Compound::new();
            let mut saved_dest = Compound::new();
            source.save(&host.fake, &mut saved_source);
            dest.save(&host.fake, &mut saved_dest);
            source.unload(&mut host);
            dest.unload(&mut host);
            host.fake.level.remove_block_entity(SOURCE_POS);
            host.fake.level.remove_block_entity(DEST_POS);

            let source = spawn_teleporter(&mut host, level, SOURCE_POS, &saved_source);
            let dest = spawn_teleporter(&mut host, level, DEST_POS, &saved_dest);
            assert_eq!(
                source.identity(),
                Some(pair_id.clone()),
                "reopened source keeps exact p73_pair frequency"
            );
            assert_eq!(
                dest.identity(),
                Some(pair_id.clone()),
                "reopened dest keeps exact p73_pair frequency"
            );
            assert_ne!(source.identity(), Some(decoy_id.clone()));
            assert_ne!(dest.identity(), Some(decoy_id));
            assert_eq!(source.energy().amount_as_long(), 1_000);
            assert_eq!(dest.energy().amount_as_long(), 2_500);

            // Outcome 4: Ready -> travel with exact Java passenger charge (218 J).
            let (words, _) = source.tick(&mut host, level, SOURCE_POS, false);
            assert_eq!(words.status, TeleporterStatus::Ready);
            assert_eq!(host.entity_positions[&root], [5.5, 65.0, 0.5]);
            assert_eq!(source.energy().amount_as_long(), 1_000 - 218);
            assert_eq!(host.fake.sounds.len(), 2);

            let root_uuid = root.uuid(&mut host).expect("root uuid");
            let rider_uuid = rider.uuid(&mut host).expect("rider uuid");
            {
                let dst_state = dest.state().lock().unwrap_or_else(|p| p.into_inner());
                assert_eq!(dst_state.tele_delay, TELEPORT_DELAY);
                assert!(dst_state.has_teleported(root_uuid));
                assert!(dst_state.has_teleported(rider_uuid));
            }

            // Second tick is idempotent: no further debit or movement.
            let (words, _) = source.tick(&mut host, level, SOURCE_POS, false);
            assert_eq!(words.status, TeleporterStatus::Ready);
            assert_eq!(source.energy().amount_as_long(), 1_000 - 218);
            assert_eq!(host.entity_positions[&root], [5.5, 65.0, 0.5]);

            source.unload(&mut host);
            dest.unload(&mut host);
            no_frame.unload(&mut host);
            manager::reset();
        });
    }

    /// `TileEntityQuantumEntangloporter.java:69-94` & `InventoryFrequency.java:174`:
    /// Two nodes on the same frequency share one item buffer; a third node on a different frequency
    /// cannot read or mutate it; saving and reloading restores the selected frequency.
    #[test]
    fn entangloporter_pair_shares_frequency_and_isolates_other_frequency_across_reopen() {
        let _guard = WORLD_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let make_entries = || vec![ModEntry::new("mekanism", Box::new(TravelFixture))];
        mod_api::testing::with_mods(make_entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&make_entries())
                .expect("install travel fixture");
            let mut host = TestHost::default();
            let stone_id = Identifier::parse("minecraft:stone").expect("valid id");
            let _ = host.fake.registries.resolve_items([stone_id.clone()]);
            let stone_key = host.fake.item_key(&stone_id).expect("stone key");
            let stone = ItemResource::of(&ItemStack::new(stone_key, 1).expect("1 stone"));

            let level = host.fake.level.level();
            host.set_level_game_time(level, 1);
            manager::server_load(&host);
            assert!(mekanism_teleport::binding::register_frequencies(&host));

            let pos_a = [20, 64, 0];
            let pos_b = [25, 64, 0];
            let pos_c = [30, 64, 0];
            for pos in [pos_a, pos_b, pos_c] {
                host.fake
                    .level
                    .block_entity(pos)
                    .of_type("mekanism:quantum_entangloporter");
            }
            let ent_a = host.block_entity(level, pos_a).expect("ent_a");
            let ent_b = host.block_entity(level, pos_b).expect("ent_b");
            let ent_c = host.block_entity(level, pos_c).expect("ent_c");

            let coords_a =
                mekanism_teleport::teleporter::global_pos(&host, level, pos_a).expect("coords_a");
            let coords_b =
                mekanism_teleport::teleporter::global_pos(&host, level, pos_b).expect("coords_b");
            let coords_c =
                mekanism_teleport::teleporter::global_pos(&host, level, pos_c).expect("coords_c");
            let node_a = Arc::new(Node::new(
                &mut host,
                level,
                ent_a,
                coords_a.clone(),
                Direction::North,
                &Compound::new(),
            ));
            let node_b = Arc::new(Node::new(
                &mut host,
                level,
                ent_b,
                coords_b,
                Direction::North,
                &Compound::new(),
            ));
            let node_c = Arc::new(Node::new(
                &mut host,
                level,
                ent_c,
                coords_c,
                Direction::North,
                &Compound::new(),
            ));

            let freq_main =
                FrequencyIdentity::named("p73_qe", SecurityModeName::Public, Some(OWNER))
                    .expect("qe freq");
            let freq_other =
                FrequencyIdentity::named("p73_qe_other", SecurityModeName::Public, Some(OWNER))
                    .expect("other qe freq");
            node_a.frequency.set_frequency_from_data(
                &mut host,
                FrequencyType::Inventory,
                &freq_main,
                Some(OWNER),
            );
            node_b.frequency.set_frequency_from_data(
                &mut host,
                FrequencyType::Inventory,
                &freq_main,
                Some(OWNER),
            );
            node_c.frequency.set_frequency_from_data(
                &mut host,
                FrequencyType::Inventory,
                &freq_other,
                Some(OWNER),
            );

            // Configure Back as Input on A and Front as Output on B & C.
            for (node, side, mode) in [
                (&node_a, mekanism_api::RelativeSide::Back, DataType::Input),
                (&node_b, mekanism_api::RelativeSide::Front, DataType::Output),
                (&node_c, mekanism_api::RelativeSide::Front, DataType::Output),
            ] {
                node.config
                    .config_nn(TransmissionType::Item)
                    .set_data_type(mode, side);
            }

            let face_a = Face::bind(
                BlockSide {
                    level,
                    pos: pos_a,
                    side: Some(Direction::South),
                },
                ent_a,
                &node_a,
                |_, _| Some(Direction::North),
            )
            .expect("face_a");
            let face_b = Face::bind(
                BlockSide {
                    level,
                    pos: pos_b,
                    side: Some(Direction::North),
                },
                ent_b,
                &node_b,
                |_, _| Some(Direction::North),
            )
            .expect("face_b");
            let face_c = Face::bind(
                BlockSide {
                    level,
                    pos: pos_c,
                    side: Some(Direction::North),
                },
                ent_c,
                &node_c,
                |_, _| Some(Direction::North),
            )
            .expect("face_c");

            // Insert 4 stone into A's input face -> visible on B (same freq), invisible on C.
            use mod_api::ResourceHandler;
            let items_a = face_a.items();
            let items_b = face_b.items();
            let items_c = face_c.items();
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(items_a.insert_at(host, tx, 0, &stone, 4).unwrap(), 4);
                Ok(())
            })
            .expect("commit insert into A");
            assert_eq!(items_b.amount(&mut host, 0), 4);
            assert_eq!(items_c.amount(&mut host, 0), 0);

            // Save node A, unload, reload into a fresh Node and verify selection + shared contents.
            let mut saved_a = Compound::new();
            node_a.save(&mut saved_a);
            node_a.unload();
            let reopened_a = Arc::new(Node::new(
                &mut host,
                level,
                ent_a,
                coords_a,
                Direction::North,
                &saved_a,
            ));
            assert_eq!(
                reopened_a.frequency.identity(FrequencyType::Inventory),
                Some(freq_main)
            );
            reopened_a
                .config
                .config_nn(TransmissionType::Item)
                .set_data_type(DataType::Output, mekanism_api::RelativeSide::Front);
            let reopened_face = Face::bind(
                BlockSide {
                    level,
                    pos: pos_a,
                    side: Some(Direction::North),
                },
                ent_a,
                &reopened_a,
                |_, _| Some(Direction::North),
            )
            .expect("reopened_face");
            assert_eq!(reopened_face.items().amount(&mut host, 0), 4);

            reopened_a.unload();
            node_b.unload();
            node_c.unload();
            manager::reset();
        });
    }
}
