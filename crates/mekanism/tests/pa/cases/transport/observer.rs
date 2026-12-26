// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P73 PA transport observer for `transport-sorter` and `transport-routing-scenario`.
//!
//! * Standalone `devrun` observer surface: observes production `mekanism:logistical_sorter` menus
//!   across `first open` and `reopen`, seeds upgrade output slot 1 on first open (never on reopen),
//!   guards against unbacked menu slots with a non-panicking `refused()` check, and verifies client
//!   slot synchronization independently.
//! * Routing opens the sorter and drives its GUI payloads. The server reads the three chest
//!   handlers while the client checks the two destination windows independently on both runs.
//! * Embedded `#[cfg(test)]` sandbox suite over production `mekanism-transporter`,
//!   `mekanism-transmitter-blocks`, `mekanism-content`, `mekanism-tile`, `mekanism`, and
//!   `mekanism-test-host`:
//!   - Exact Java `TransporterTier` pull/speed table (`TransporterTier.java:32-35`) and sorter
//!     10-tick cooldown / 4-tick active pulse (`TileEntityLogisticalSorter.java:116-156`).
//!   - Filter priority preceding default auto-eject, coloured strict-input acceptors via
//!     `AcceptorProbe`, and round-robin alternation with persisted `rr_target`.
//!   - Mid-transit save (`write_transit`) + level reset (`forget_level`) + reload (`read_transit`)
//!     delivering the in-flight stack **exactly once** without duplication or loss.

use mekanism_api::resource::LargeResourceStack;
use mod_api::{
    BlockEntityRef, ClientHost, ClientTickPostEvent, Hooks, Host, HostSide, HostTransaction,
    Identifier, ItemPlace, ItemResource, ItemStack, LevelRef, LevelTickPostEvent, MenuRef,
    MenuSlotBacking, PlayerContainerOpenEvent, ServerHost, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

struct Plan {
    block: &'static str,
    slots: usize,
    upgrades: &'static [(usize, &'static str, i32)],
    scenario: bool,
}

static PLANS: [(&str, Plan); 2] = [
    (
        "transport-sorter",
        Plan {
            block: mekanism::sorter::ID,
            slots: 3,
            upgrades: &[(1, "minecraft:iron_ingot", 1)],
            scenario: false,
        },
    ),
    (
        "transport-routing-scenario",
        Plan {
            block: mekanism::sorter::ID,
            slots: 3,
            upgrades: &[(1, "minecraft:iron_ingot", 1)],
            scenario: true,
        },
    ),
];

fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    match PLANS.iter().find(|(case, _)| *case == name) {
        Some((_, plan)) => plan,
        None => panic!("{name} is not a transport PA case"),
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

// PacketGuiInteract encodes the wrapped interaction ordinal as a u32.
#[derive(mod_api::Wire)]
struct SorterButton {
    interaction: u32,
    pos: mod_api::BlockPos,
    extra: i32,
}

fn chest_matches(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], count: i64) -> bool {
    let Some(items) = level.capability(host, &mod_api::ITEMS, pos, None) else {
        return false;
    };
    items.size(host) == 27
        && items.amount(host, 0) == count
        && (count == 0
            || items.resource(host, 0)
                == Some(ItemResource::of(&stack(host, "minecraft:stone", 1))))
        && (1..27).all(|slot| items.amount(host, slot) == 0)
}

fn route_matches(host: &mut dyn ServerHost, level: LevelRef, [x, y, z]: [i32; 3]) -> bool {
    let Some(sorter) = host.block_entity(level, [x, y, z]) else {
        return false;
    };
    // Four base trackers, then auto-eject, round robin, single item and colour.
    sorter
        .data_slots(host)
        .is_some_and(|data| data.get(4..7) == Some(&[1, 1, 1]))
        && chest_matches(host, level, [x - 1, y, z], 0)
        && chest_matches(host, level, [x + 3, y, z], 2)
        && chest_matches(host, level, [x + 2, y, z + 1], 2)
}

struct Open {
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
}

#[derive(Default)]
pub struct TransportObserver {
    open: Mutex<Option<Open>>,
    seeded: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
    client_sorter: AtomicBool,
    first_chest: Mutex<Option<MenuRef>>,
}

impl TransportObserver {
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        (0..2)
            .find(|&slot| menu.slot_backing(host, slot).is_none())
            .map(|slot| {
                format!(
                    "menu refused: {} upgrade slot {slot} has no place, so the opening has no live server state",
                    plan.block
                )
            })
    }

    fn seed(&self, host: &mut dyn ServerHost, entity: BlockEntityRef, menu: MenuRef, plan: &Plan) {
        let output = mekanism::content::storage::upgrade_output_slot(entity)
            .unwrap_or_else(|| panic!("{}: missing upgrade output slot", plan.block));
        let resolved: Vec<(usize, ItemResource, u32)> = plan
            .upgrades
            .iter()
            .map(|&(slot, id, count)| {
                let s = stack(&*host, id, count);
                (slot, ItemResource::of(&s), s.count())
            })
            .collect();
        if let Some((slot, resource, count)) = resolved.first() {
            let rollback = host.transaction(|host, tx| -> Result<(), ()> {
                if *slot == 1 {
                    let contents = LargeResourceStack::of(resource.clone(), i64::from(*count))
                        .expect("non-empty upgrade output stack");
                    output
                        .set_contents(contents, Some((host, tx)))
                        .unwrap_or_else(|error| panic!("{} abort probe: {error:?}", plan.block));
                } else {
                    let _ = ItemPlace::MenuSlot { menu, slot: *slot }
                        .insert(host, tx, resource, *count)
                        .unwrap_or_else(|error| panic!("{} abort probe: {error:?}", plan.block));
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
                "{}: abort probe left residue in slot {slot}",
                plan.block
            );
        }
        host.transaction(|host, tx| -> Result<(), ()> {
            for (slot, resource, count) in &resolved {
                if *slot == 1 {
                    let contents = LargeResourceStack::of(resource.clone(), i64::from(*count))
                        .expect("non-empty upgrade output stack");
                    output
                        .set_contents(contents, Some((host, tx)))
                        .unwrap_or_else(|error| {
                            panic!("{} seed slot {slot}: {error:?}", plan.block)
                        });
                } else {
                    let moved = ItemPlace::MenuSlot { menu, slot: *slot }
                        .insert(host, tx, resource, *count)
                        .unwrap_or_else(|error| {
                            panic!("{} seed slot {slot}: {error:?}", plan.block)
                        });
                    assert_eq!(moved, *count, "{} seed slot {slot}", plan.block);
                }
            }
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} commit seed: {error:?}", plan.block));
    }

    fn rows_match(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> bool {
        (0..2).all(|slot| {
            let expected = plan
                .upgrades
                .iter()
                .find(|&&(at, _, _)| at == slot)
                .map(|&(_, id, count)| stack(&*host, id, count));
            menu.slot(host, slot) == Some(expected)
        })
    }

    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("the process marker");
    }
}

#[mod_api::sunrise_mod]
impl Hooks for TransportObserver {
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
        for slot in 0..2 {
            let backing = menu.slot_backing(host, slot);
            assert!(
                matches!(backing, Some(MenuSlotBacking::Place(_))),
                "{}: upgrade slot {slot} is not a place: {backing:?}",
                plan.block
            );
        }
        assert!(plan.slots >= 2);
        if !reopen() {
            assert!(
                !self.seeded.swap(true, Ordering::Relaxed),
                "{} opened a second time in one process",
                plan.block
            );
            self.seed(host, entity, menu, plan);
            if plan.scenario {
                let [x, y, z] = pos;
                let source = [x - 1, y, z];
                for at in [source, [x + 3, y, z], [x + 2, y, z + 1]] {
                    assert!(
                        chest_matches(host, level, at, 0),
                        "expected empty chest at {at:?}"
                    );
                }
                let stone = ItemResource::of(&stack(host, "minecraft:stone", 1));
                let input = ItemPlace::BlockEntity {
                    level,
                    pos: source,
                    side: None,
                    slot: 0,
                };
                host.transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(input.insert(host, tx, &stone, 4).expect("seed source"), 4);
                    Ok(())
                })
                .expect("commit routing input");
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
        if event.level != level
            || !self.rows_match(host, menu, plan)
            || (plan.scenario && !route_matches(host, level, pos))
        {
            return;
        }
        assert!(
            host.block_entity(level, pos).is_some(),
            "{} vanished at {pos:?}",
            plan.block
        );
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
        let kind = menu.kind(host).flatten();
        if plan.scenario && self.client_sorter.load(Ordering::Relaxed) {
            if kind.as_deref() != Some("minecraft:generic_9x3")
                || menu.slot(host, 0) != Some(Some(stack(host, "minecraft:stone", 2)))
                || !(1..27).all(|slot| menu.slot(host, slot) == Some(None))
            {
                return;
            }
            let mut first = self.first_chest.lock().expect("client chest");
            if *first.get_or_insert(menu) == menu {
                return;
            }
        } else {
            if kind.as_deref() != Some(plan.block) {
                return;
            }
            for slot in 0..2 {
                let expected = plan
                    .upgrades
                    .iter()
                    .find(|&&(at, _, _)| at == slot)
                    .map(|&(_, id, count)| stack(&*host, id, count));
                if menu.slot(host, slot) != Some(expected) {
                    return;
                }
            }
            if plan.scenario {
                let Some([x, y, z]) = host.screen_pos() else {
                    return;
                };
                if !reopen() {
                    // Configure round robin and single-item before enabling auto-eject.
                    for interaction in [43, 44, 13] {
                        let button = SorterButton {
                            interaction,
                            pos: mod_api::BlockPos::new(x, y, z),
                            extra: 0,
                        };
                        let bytes =
                            mod_api::encode_payload(&button, 64).expect("encode sorter button");
                        host.send_payload_to_server(
                            &mod_api::PayloadId("mekanism:gui_interact".into()),
                            mod_api::PayloadBytes(bytes),
                        )
                        .expect("send sorter button");
                    }
                }
                self.client_sorter.store(true, Ordering::Relaxed);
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
    use mekanism_api::RelativeSide;
    use mekanism_api::text::EnumColor;
    use mekanism_api::tier::BaseTier;
    use mekanism_components::side_config::TransmissionType;
    use mekanism_content::SorterItemStackFilter;
    use mekanism_content::filter::FilterKind;
    use mekanism_content::filter::sorter::SorterFilter;
    use mekanism_test_host::TestHost;
    use mekanism_tile::TileFacts;
    use mekanism_tile::component::host::{ComponentHost, DetachedHost};
    use mekanism_tile::component::{TileComponentConfig, TileComponentEjector};
    use mekanism_tile::gui_interaction::{self, TileInteraction};
    use mekanism_tile::state::SharedState;
    use mekanism_transmitter_blocks::logistical::{
        self, AcceptorHandlers, forget_level, is_idle, read_transit, set_handlers, tick_sorter,
        write_transit,
    };
    use mekanism_transmitter_blocks::networks::{LevelNets, with_level_networks};
    use mekanism_transmitter_blocks::{TransmitterState, TransmitterType};
    use mekanism_transmitters::side_bit;
    use mekanism_transporter::sorter::{Sorter, SorterConnections};
    use mod_api::prelude::{BlockEntitiesHost, ItemsHost};
    use mod_api::{BlockPos, Capability, Compound, Direction, ITEMS, ResourceHandler};
    use std::collections::HashMap;
    use std::sync::Arc;

    use crate::REGISTRY_LOCK as TRANSPORT_LOCK;

    /// Polls live level `ITEMS` capability per side (matches `mekanism-transmitter-blocks` tests).
    struct DirectHandlers {
        level: LevelRef,
        kept: HashMap<([i32; 3], usize), Capability<dyn ResourceHandler<ItemResource>>>,
    }

    impl DirectHandlers {
        fn new(level: LevelRef) -> Box<Self> {
            Box::new(Self {
                level,
                kept: HashMap::new(),
            })
        }
    }

    impl AcceptorHandlers for DirectHandlers {
        fn connected<'a>(
            &'a mut self,
            host: &mut dyn ServerHost,
            pos: [i32; 3],
            side: usize,
        ) -> Option<&'a dyn ResourceHandler<ItemResource>> {
            let at = mekanism_transmitters::neighbour(pos, side);
            let face = Some(Direction::ALL[side].opposite());
            match self.level.capability(host, &ITEMS, at, face) {
                Some(handler) => {
                    self.kept.insert((pos, side), handler);
                }
                None => {
                    self.kept.remove(&(pos, side));
                    return None;
                }
            }
            self.kept
                .get(&(pos, side))
                .map(|handler| &**handler as &dyn ResourceHandler<ItemResource>)
        }

        fn forget(&mut self, pos: [i32; 3]) {
            self.kept.retain(|(at, _), _| *at != pos);
        }
    }

    fn packed(pos: [i32; 3]) -> i64 {
        BlockPos::new(pos[0], pos[1], pos[2]).pack()
    }

    fn resolve_items(host: &mut TestHost) -> (ItemResource, ItemResource) {
        let ids: Vec<Identifier> = ["minecraft:iron_ingot", "minecraft:stone"]
            .into_iter()
            .map(|id| Identifier::parse(id).expect("valid item id"))
            .collect();
        let _ = host.fake.registries.resolve_items(ids);
        let iron_key = host
            .fake
            .item_key(&Identifier::parse("minecraft:iron_ingot").unwrap())
            .expect("iron_ingot");
        let stone_key = host
            .fake
            .item_key(&Identifier::parse("minecraft:stone").unwrap())
            .expect("stone");
        (
            ItemResource::of(&ItemStack::new(iron_key, 1).unwrap()),
            ItemResource::of(&ItemStack::new(stone_key, 1).unwrap()),
        )
    }

    fn chest_with(host: &mut TestHost, at: [i32; 3], stacks: &[(&ItemResource, u32)], limit: u32) {
        host.fake.level.set_block(at, "minecraft:chest");
        let be = host.fake.level.block_entity(at);
        be.with_items(stacks.len().max(2));
        let inv = be.items.as_mut().expect("chest items");
        inv.limit = limit;
        for (idx, &(res, amt)) in stacks.iter().enumerate() {
            inv.slots[idx] = res.to_stack(amt);
        }
    }

    fn chest_count(host: &TestHost, at: [i32; 3], item_id: &str) -> u32 {
        host.fake
            .level
            .block_entity_at(at)
            .and_then(|be| be.items.as_ref())
            .map_or(0, |inv| inv.count(item_id))
    }

    fn link_pipes(nets: &mut LevelNets, a: [i32; 3], a_side: usize, b: [i32; 3], b_side: usize) {
        for (pos, side) in [(a, a_side), (b, b_side)] {
            let links = nets.nets.cell(pos).expect("cell").links();
            nets.nets.set_links(pos, links | side_bit(side));
        }
    }

    fn add_acceptor(nets: &mut LevelNets, pos: [i32; 3], side: usize) {
        let bits = nets.nets.cell(pos).expect("cell").acceptors();
        nets.nets.set_acceptors(pos, bits | side_bit(side));
    }

    fn install_strict_colour_acceptor(
        host: &TestHost,
        level: LevelRef,
        pos: [i32; 3],
        acceptor_face: Direction,
        colour: EnumColor,
    ) {
        let entity = host
            .block_entity(level, pos)
            .expect("acceptor block entity");
        let comp_host: Arc<dyn ComponentHost> = Arc::new(DetachedHost::facing(Direction::North));
        let types = [TransmissionType::Item];
        let config = Arc::new(TileComponentConfig::new(Arc::clone(&comp_host), &types));
        let ejector = Arc::new(
            TileComponentEjector::new(Arc::clone(&comp_host)).set_output_data(&config, &types),
        );
        ejector.set_strict_input(true);
        let rel = RelativeSide::from_directions(Direction::North, acceptor_face);
        ejector.set_input_color(rel, Some(colour));
        let tile = TileInteraction::new(
            comp_host,
            TileFacts::default(),
            SharedState::empty(),
            config,
            ejector,
        );
        gui_interaction::install(entity, Arc::new(tile));
    }

    /// `TransporterTier.java:32-35` & `TileEntityLogisticalSorter.java:116-156`:
    /// Verifies exact Java pull amounts, transporter speeds, and sorter 10-tick cooldown / 4-tick
    /// active signal.
    #[test]
    fn java_transporter_tier_speeds_and_sorter_tick_delays() {
        let _hooks = hooks();
        for (tier, expected_pull, expected_speed) in [
            (BaseTier::Basic, 1_i64, 5_i32),
            (BaseTier::Advanced, 16, 10),
            (BaseTier::Elite, 32, 20),
            (BaseTier::Ultimate, 64, 50),
        ] {
            let state = TransmitterState::new(TransmitterType::LogisticalTransporter, tier);
            let stats = state.stats();
            assert_eq!(stats.pull_rate, expected_pull, "{tier:?} pull amount");
            assert_eq!(stats.speed, expected_speed, "{tier:?} speed");
        }

        // `TileEntityLogisticalSorter.java:116-156`: delayTicks resets to 10; setActive(false)
        // fires on the tick where delayTicks drops to 6 (4 ticks after transfer).
        let mut host = TestHost::default();
        let (_, stone) = resolve_items(&mut host);
        let level = host.fake.level.level();
        chest_with(&mut host, [-10, 64, 0], &[(&stone, 2)], 64);
        chest_with(&mut host, [-8, 64, 0], &[], 64);
        let mut connections = SorterConnections::new(level, [-9, 64, 0], Direction::East);
        let mut sorter = Sorter::new(Box::new(|| {}));
        sorter.auto_eject = true;
        sorter.single_item = true;
        assert!(sorter.advance(true), "initial delay 0 is ready");
        assert_eq!(
            sorter
                .transfer(&mut host, &mut connections, None)
                .expect("transfer succeeds")
                .moved,
            1
        );
        assert!(sorter.active(), "active immediately after transfer");
        for tick in 1..10 {
            assert!(!sorter.advance(true), "tick {tick} still cooling down");
            assert_eq!(
                sorter.active(),
                tick < 4,
                "active signal clears when delay reaches 6 (tick 4)"
            );
        }
        assert!(sorter.advance(true), "tick 10 is ready again");
    }

    /// `TileEntityLogisticalSorter.java:118-171`, `InventoryNetwork.java:81-89`,
    /// `LogisticalTransporterBase.java:406-424`:
    /// - Sorts iron (Red filter, priority 0) and stone (Blue filter, priority 1) from a back chest
    ///   through a Logistical Sorter + 3-pipe Logistical Transporter graph to two strict-input
    ///   coloured destination chests (`dest_red`, `dest_blue`).
    /// - Mid-transit save (`write_transit`), full level teardown (`forget_level`), reload
    ///   (`read_transit`), and continued ticking delivers the in-flight stack **exactly once**
    ///   without duplication or loss.
    #[test]
    fn sorter_coloured_acceptors_filter_priority_and_mid_transit_save_reload() {
        let _guard = TRANSPORT_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        mekanism::transport_probe::install();

        let mut host = TestHost::default();
        let (iron, stone) = resolve_items(&mut host);
        let level = host.fake.level.level();
        forget_level(level);
        mekanism_transmitter_blocks::networks::forget_level(level);

        // Layout (all y = 64, facing East):
        //   back(-1,64,0) -> sorter(0,64,0) -> p1(1,64,0) -> p2(2,64,0) -> p3(3,64,0)
        //   dest_red(4,64,0) on p3's East face (strict input = Red on West face)
        //   dest_blue(3,64,1) on p3's South face (strict input = DarkBlue on North face)
        let back = [-1, 64, 0];
        let sorter_pos = [0, 64, 0];
        let p1 = [1, 64, 0];
        let p2 = [2, 64, 0];
        let p3 = [3, 64, 0];
        let dest_red = [4, 64, 0];
        let dest_blue = [3, 64, 1];

        chest_with(&mut host, back, &[(&stone, 6), (&iron, 5)], 64);
        chest_with(&mut host, dest_red, &[], 64);
        chest_with(&mut host, dest_blue, &[], 64);

        install_strict_colour_acceptor(&host, level, dest_red, Direction::West, EnumColor::Red);
        install_strict_colour_acceptor(
            &host,
            level,
            dest_blue,
            Direction::North,
            EnumColor::DarkBlue,
        );

        set_handlers(
            level,
            DirectHandlers::new(level),
            DirectHandlers::new(level),
        );
        // Advanced transporter: speed = 10/tick (10 ticks per block, 5 ticks to cross 50%).
        with_level_networks(level, |nets| {
            for pos in [p1, p2, p3] {
                nets.join(
                    pos,
                    TransmitterState::new(
                        TransmitterType::LogisticalTransporter,
                        BaseTier::Advanced,
                    ),
                    None,
                );
            }
            link_pipes(
                nets,
                p1,
                Direction::East as usize,
                p2,
                Direction::West as usize,
            );
            link_pipes(
                nets,
                p2,
                Direction::East as usize,
                p3,
                Direction::West as usize,
            );
            add_acceptor(nets, p3, Direction::East as usize);
            add_acceptor(nets, p3, Direction::South as usize);
            for pos in [p1, p2, p3] {
                let _ = nets
                    .nets
                    .with_cell_mut(pos, |cell| cell.take_force_update());
            }
            nets.nets.tick(&mut host);
        })
        .expect("network initialized");

        // Configure Sorter: filter 0 = iron -> Red, filter 1 = stone -> DarkBlue, single_item = false.
        let mut sorter = Sorter::new(Box::new(|| {}));
        let red_filter = SorterItemStackFilter::with(
            SorterFilter::with(true, false, false, 1, 64, Some(EnumColor::Red)),
            Some(iron.clone()),
            false,
        );
        let blue_filter = SorterItemStackFilter::with(
            SorterFilter::with(true, false, false, 1, 64, Some(EnumColor::DarkBlue)),
            Some(stone.clone()),
            false,
        );
        assert!(
            sorter
                .lock_filters()
                .add_filter(FilterKind::SorterItemStack(red_filter))
        );
        assert!(
            sorter
                .lock_filters()
                .add_filter(FilterKind::SorterItemStack(blue_filter))
        );
        sorter.auto_eject = false;

        let mut connections = SorterConnections::new(level, sorter_pos, Direction::East);

        // First sorter transfer must obey filter priority 0 (iron -> Red) even though stone is in
        // back slot 0 ahead of iron in slot 1!
        let moved = tick_sorter(&mut host, &mut sorter, &mut connections, true)
            .expect("sorter tick succeeds");
        assert_eq!(
            moved, 5,
            "all 5 iron ingots ejected by priority-0 Red filter"
        );
        assert_eq!(chest_count(&host, back, "minecraft:iron_ingot"), 0);
        assert_eq!(chest_count(&host, back, "minecraft:stone"), 6);
        assert!(!is_idle(level, p1), "iron stack is in flight inside p1");

        // Advance 8 ticks (at speed 10/tick -> crosses into p2, mid-transit!).
        for _ in 0..8 {
            with_level_networks(level, |nets| {
                for pos in [p1, p2, p3] {
                    nets.tick_tile(&mut host, pos);
                }
            })
            .expect("tick pipes");
        }
        assert_eq!(
            chest_count(&host, dest_red, "minecraft:iron_ingot"),
            0,
            "not arrived yet; still mid-transit"
        );
        assert!(
            !is_idle(level, p1) || !is_idle(level, p2) || !is_idle(level, p3),
            "stack must still be mid-transit across the line"
        );

        // Save every pipe's mid-transit NBT (`write_transit`), wipe level transit state, and reload.
        let mut saved_pipes: HashMap<[i32; 3], Compound> = HashMap::new();
        let mut non_empty_saves = 0usize;
        for pos in [p1, p2, p3] {
            let mut tag = Compound::new();
            write_transit(level, pos, &mut tag);
            if tag.contains_key(&mod_api::JavaString::from(
                mekanism_api::serialization_constants::ITEMS,
            )) {
                non_empty_saves += 1;
            }
            saved_pipes.insert(pos, tag);
        }
        assert_eq!(
            non_empty_saves, 1,
            "exactly one pipe owns the mid-transit stack on disk"
        );

        // Simulate restart: wipe both transporter runtime and network registry, rebuild graph, load
        // saved `ITEMS` back via `read_transit`.
        forget_level(level);
        mekanism_transmitter_blocks::networks::forget_level(level);
        set_handlers(
            level,
            DirectHandlers::new(level),
            DirectHandlers::new(level),
        );
        with_level_networks(level, |nets| {
            for pos in [p1, p2, p3] {
                nets.join(
                    pos,
                    TransmitterState::new(
                        TransmitterType::LogisticalTransporter,
                        BaseTier::Advanced,
                    ),
                    None,
                );
            }
            link_pipes(
                nets,
                p1,
                Direction::East as usize,
                p2,
                Direction::West as usize,
            );
            link_pipes(
                nets,
                p2,
                Direction::East as usize,
                p3,
                Direction::West as usize,
            );
            add_acceptor(nets, p3, Direction::East as usize);
            add_acceptor(nets, p3, Direction::South as usize);
            for pos in [p1, p2, p3] {
                let _ = nets
                    .nets
                    .with_cell_mut(pos, |cell| cell.take_force_update());
            }
            nets.nets.tick(&mut host);
        })
        .expect("rebuilt graph after restart");

        for pos in [p1, p2, p3] {
            read_transit(level, pos, &saved_pipes[&pos]);
        }

        // Resume ticking until delivered; must land in `dest_red` (strict Red) exactly once!
        for _ in 0..40 {
            with_level_networks(level, |nets| {
                for pos in [p1, p2, p3] {
                    nets.tick_tile(&mut host, pos);
                }
            })
            .expect("post-reload tick");
        }
        assert_eq!(
            chest_count(&host, dest_red, "minecraft:iron_ingot"),
            5,
            "red iron stack delivered exactly once after mid-transit reload"
        );
        assert_eq!(
            chest_count(&host, dest_blue, "minecraft:iron_ingot"),
            0,
            "blue acceptor refused red stack"
        );
        for pos in [p1, p2, p3] {
            assert!(is_idle(level, pos), "no residual stack left in {pos:?}");
            let mut post_save = Compound::new();
            write_transit(level, pos, &mut post_save);
            assert!(
                !post_save.contains_key(&mod_api::JavaString::from(
                    mekanism_api::serialization_constants::ITEMS,
                )),
                "post-delivery save has no items list"
            );
        }

        // Next sorter transfer (after cooldown): 9 cooldown ticks + tick_sorter on tick 10 routes
        // priority-1 Blue filter's 6 stone -> dest_blue.
        for _ in 0..9 {
            assert!(!sorter.advance(true));
        }
        let moved_stone = tick_sorter(&mut host, &mut sorter, &mut connections, true)
            .expect("second sorter transfer");
        assert_eq!(moved_stone, 6);
        for _ in 0..50 {
            with_level_networks(level, |nets| {
                for pos in [p1, p2, p3] {
                    nets.tick_tile(&mut host, pos);
                }
            })
            .expect("blue delivery ticks");
        }
        assert_eq!(
            chest_count(&host, dest_blue, "minecraft:stone"),
            6,
            "blue stone stack delivered to strict-Blue acceptor"
        );
        assert_eq!(
            chest_count(&host, dest_red, "minecraft:stone"),
            0,
            "red acceptor refused blue stack"
        );
        assert_eq!(chest_count(&host, back, "minecraft:stone"), 0);

        for pos in [dest_red, dest_blue] {
            if let Some(entity) = host.block_entity(level, pos) {
                gui_interaction::remove(entity);
            }
        }
        forget_level(level);
        mekanism_transmitter_blocks::networks::forget_level(level);
    }

    /// `TileEntityLogisticalSorter.java:162-171`: round-robin alternates between two acceptors and
    /// persists `rr_target` across `Sorter::save` / `Sorter::load`.
    #[test]
    fn sorter_round_robin_alternates_and_persists_target_across_save_reload() {
        let _guard = TRANSPORT_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut host = TestHost::default();
        let (_, stone) = resolve_items(&mut host);
        let level = host.fake.level.level();
        forget_level(level);
        mekanism_transmitter_blocks::networks::forget_level(level);

        let back = [19, 64, 0];
        let sorter_pos = [20, 64, 0];
        let pipe = [21, 64, 0];
        let east = [22, 64, 0];
        let south = [21, 64, 1];

        chest_with(&mut host, back, &[(&stone, 4)], 64);
        chest_with(&mut host, east, &[], 64);
        chest_with(&mut host, south, &[], 64);

        set_handlers(
            level,
            DirectHandlers::new(level),
            DirectHandlers::new(level),
        );
        with_level_networks(level, |nets| {
            nets.join(
                pipe,
                TransmitterState::new(TransmitterType::LogisticalTransporter, BaseTier::Ultimate),
                None,
            );
            add_acceptor(nets, pipe, Direction::East as usize);
            add_acceptor(nets, pipe, Direction::South as usize);
            nets.nets.tick(&mut host);
        })
        .expect("rr network ready");

        let mut sorter = Sorter::new(Box::new(|| {}));
        sorter.auto_eject = true;
        sorter.single_item = true;
        sorter.toggle_round_robin();
        let mut connections = SorterConnections::new(level, sorter_pos, Direction::East);

        // Transfer 1 -> first destination; save sorter and reload into a fresh Sorter.
        assert_eq!(
            tick_sorter(&mut host, &mut sorter, &mut connections, true).expect("rr 1"),
            1
        );
        let (_, updates_1) = logistical::take_sync(level, pipe);
        let first_dest = updates_1[0].1.dest().expect("first rr dest");
        assert!(
            first_dest == packed(east) || first_dest == packed(south),
            "first destination is one of east/south"
        );

        let mut saved = Compound::new();
        sorter.save(&host.fake, &mut saved);
        let mut reloaded = Sorter::new(Box::new(|| {}));
        reloaded.load(&host.fake, &saved);
        assert!(reloaded.round_robin());
        assert_eq!(
            reloaded.round_robin_target().map(|t| t.pos),
            sorter.round_robin_target().map(|t| t.pos),
            "rr_target survives save/reload"
        );

        // Transfer 2 on reloaded sorter must pick the OTHER destination!
        assert_eq!(
            tick_sorter(&mut host, &mut reloaded, &mut connections, true).expect("rr 2"),
            1
        );
        let (_, updates_2) = logistical::take_sync(level, pipe);
        let second_dest = updates_2[0].1.dest().expect("second rr dest");
        assert_ne!(
            second_dest, first_dest,
            "reloaded round-robin must alternate to the other destination"
        );
        assert!(second_dest == packed(east) || second_dest == packed(south));

        forget_level(level);
        mekanism_transmitter_blocks::networks::forget_level(level);
    }
}
