// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P47 simple generators on the PA runner: all six simple generator menus, rotated `ITEMS`
//! capability projections, aborted-transaction rollback and sparse save round-trips.

use mekanism_generators_mod::registration::tiles;
use mod_api::{
    ClientHost, ClientTickPostEvent, Direction, Hooks, Host, HostSide, HostTransaction, ITEMS,
    Identifier, ItemPlace, ItemResource, ItemStack, LevelRef, LevelTickPostEvent, MenuRef,
    MenuSlotBacking, PlayerContainerOpenEvent, ResourceHandler, ServerHost, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

struct Plan {
    block: &'static str,
    width: usize,
    rows: &'static [(usize, &'static str, i32)],
}

static PLANS: [(&str, Plan); 6] = [
    (
        "generators-bio_generator",
        Plan {
            block: "mekanismgenerators:bio_generator",
            width: 2,
            rows: &[(0, "minecraft:stone", 1)],
        },
    ),
    (
        "generators-gas_burning_generator",
        Plan {
            block: "mekanismgenerators:gas_burning_generator",
            width: 2,
            rows: &[(1, "minecraft:iron_ingot", 2)],
        },
    ),
    (
        "generators-heat_generator",
        Plan {
            block: "mekanismgenerators:heat_generator",
            width: 2,
            rows: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
        },
    ),
    (
        "generators-solar_generator",
        Plan {
            block: "mekanismgenerators:solar_generator",
            width: 1,
            rows: &[(0, "minecraft:iron_ingot", 1)],
        },
    ),
    (
        "generators-advanced_solar_generator",
        Plan {
            block: "mekanismgenerators:advanced_solar_generator",
            width: 1,
            rows: &[(0, "minecraft:iron_ingot", 1)],
        },
    ),
    (
        "generators-wind_generator",
        Plan {
            block: "mekanismgenerators:wind_generator",
            width: 1,
            rows: &[(0, "minecraft:iron_ingot", 1)],
        },
    ),
];

fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    match PLANS.iter().find(|(case, _)| *case == name) {
        Some((_, plan)) => plan,
        None => panic!("{name} is not a simple generator PA case"),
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
    ItemStack::new(key, count).unwrap_or_else(|| panic!("{id:?} x {count}: an empty stack"))
}

struct Open {
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
}

#[derive(Default)]
pub struct Fixture {
    open: Mutex<Option<Open>>,
    seeded: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl Fixture {
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        (0..plan.width)
            .find(|&slot| menu.slot_backing(host, slot).is_none())
            .map(|slot| {
                format!(
                    "menu refused: {} slot {slot} has no place, so the opening has no live server state",
                    plan.block
                )
            })
    }

    fn seed(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) {
        let resolved: Vec<(usize, ItemResource, u32)> = plan
            .rows
            .iter()
            .map(|&(slot, id, count)| {
                let s = stack(host, id, count);
                (slot, ItemResource::of(&s), s.count())
            })
            .collect();
        host.transaction(|host, tx| -> Result<(), ()> {
            for (slot, resource, count) in &resolved {
                let inserted = ItemPlace::MenuSlot { menu, slot: *slot }
                    .insert(host, tx, resource, *count)
                    .unwrap_or_else(|error| panic!("{} seed slot {slot}: {error:?}", plan.block));
                assert_eq!(
                    inserted, *count,
                    "{}: seeded full stack into slot {slot}",
                    plan.block
                );
            }
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} first-open seed: {error:?}", plan.block));

        // Prove an aborted transaction leaves the generator's slots unchanged.
        let dirt = ItemResource::of(&stack(host, "minecraft:dirt", 1));
        let rollback = host.transaction(|host, tx| -> Result<(), ()> {
            let _inserted = ItemPlace::MenuSlot { menu, slot: 0 }
                .insert(host, tx, &dirt, 1)
                .unwrap_or_else(|error| panic!("{} abort probe: {error:?}", plan.block));
            Err(())
        });
        assert!(
            matches!(rollback, Err(TransactionError::Aborted(()))),
            "{}: abort probe must roll back: {rollback:?}",
            plan.block
        );
    }

    fn check_open(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        menu: MenuRef,
        plan: &Plan,
    ) {
        for slot in 0..plan.width {
            let backing = menu.slot_backing(host, slot);
            assert!(
                matches!(
                    backing,
                    Some(MenuSlotBacking::Place(_) | MenuSlotBacking::BlockEntity { .. })
                ),
                "{}: shipped menu slot {slot} is not backed: {backing:?}",
                plan.block
            );
            let expected = plan
                .rows
                .iter()
                .find(|&&(row, _, _)| row == slot)
                .map_or(0, |&(_, _, count)| count as u32);
            assert_eq!(
                ItemPlace::MenuSlot { menu, slot }.amount(host),
                expected,
                "{}: slot {slot} amount through shipped menu",
                plan.block
            );
        }

        // Verify rotated ITEMS capability exposes all slots unsided and one slot per face.
        let unsided = level
            .capability(host, &ITEMS, pos, None)
            .unwrap_or_else(|| panic!("{}: unsided ITEMS capability missing", plan.block));
        assert_eq!(
            unsided.size(host),
            plan.width,
            "{}: unsided ITEMS slot width",
            plan.block
        );
        for face in [
            Direction::North,
            Direction::South,
            Direction::East,
            Direction::West,
            Direction::Up,
            Direction::Down,
        ] {
            let sided = level
                .capability(host, &ITEMS, pos, Some(face))
                .unwrap_or_else(|| panic!("{}: ITEMS capability missing on {face:?}", plan.block));
            assert_eq!(
                sided.size(host),
                1,
                "{}: face {face:?} must project exactly one handler slot",
                plan.block
            );
        }
    }

    fn rows_match(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> bool {
        (0..plan.width).all(|slot| {
            let expected = plan
                .rows
                .iter()
                .find(|&&(row, _, _)| row == slot)
                .map(|&(_, id, count)| stack(&*host, id, count));
            menu.slot(host, slot).flatten() == expected
        })
    }

    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("the process marker");
    }
}

#[mod_api::sunrise_mod]
impl Hooks for Fixture {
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
        assert!(
            tiles::generator_of(host, entity).is_some(),
            "{} has a live GeneratorPart simulation",
            plan.block
        );
        if let Some(reason) = self.refused(host, menu, plan) {
            eprintln!("{}: {reason}", plan.block);
            self.mark(&reason);
            return;
        }
        if !reopen() {
            assert!(
                !self.seeded.swap(true, Ordering::Relaxed),
                "{} opened a second time in one process",
                plan.block
            );
            self.seed(host, menu, plan);
        }
        self.check_open(host, level, pos, menu, plan);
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
        if event.level != level {
            return;
        }
        if !self.rows_match(host, menu, plan) {
            return;
        }
        let entity = host
            .block_entity(level, pos)
            .unwrap_or_else(|| panic!("{} vanished at {pos:?}", plan.block));
        assert!(
            tiles::generator_of(host, entity).is_some(),
            "{} kept its live simulation",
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
        if menu.kind(host).flatten().as_deref() != Some(plan.block) {
            return;
        }
        for slot in 0..plan.width {
            let expected = plan
                .rows
                .iter()
                .find(|&&(row, _, _)| row == slot)
                .map(|&(_, id, count)| stack(&*host, id, count));
            if menu.slot(host, slot).flatten() != expected {
                return;
            }
        }
        let marker =
            PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(marker.with_extension("client"), b"synced").expect("the client marker");
        self.client_synced.store(true, Ordering::Relaxed);
    }
}
