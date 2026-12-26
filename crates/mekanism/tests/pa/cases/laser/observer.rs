// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P79 PA observer for `laser-tractor-beam`, `laser-amplifier`, and `laser-beam-scenario`.
//!
//! The chain scenario charges only the source and supplies two loose item stacks.
//! Both processes check the server and client menus. Only the standalone tractor
//! case inserts directly into the collector.

use mekanism::laser_hits::{self, LaserKind};
use mekanism_api::AutomationType;
use mekanism_api::resource::{LargeResourceStack, ResourceContainer};
use mod_api::{
    ClientHost, ClientTickPostEvent, EntityRef, Hooks, Host, HostSide, HostTransaction, Identifier,
    ItemResource, ItemStack, LevelRef, LevelTickPostEvent, MenuRef, PlayerContainerOpenEvent,
    ServerHost,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const TRACTOR_SEEDS: &[(usize, &str, i32)] =
    &[(0, "minecraft:stone", 64), (1, "minecraft:iron_ingot", 6)];

#[derive(Default)]
struct State {
    seeded: bool,
    open: Option<(LevelRef, [i32; 3], MenuRef)>,
    pickups: Vec<EntityRef>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static SERVER_DONE: AtomicBool = AtomicBool::new(false);
static CLIENT_DONE: AtomicBool = AtomicBool::new(false);

fn marker_path(client: bool) -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("PA_RESULT")?);
    Some(if client {
        base.with_extension("client")
    } else {
        base
    })
}

fn write_marker(client: bool, value: &str) {
    let Some(path) = marker_path(client) else {
        return;
    };
    if let Err(err) = std::fs::write(&path, value) {
        eprintln!(
            "pa_observer(laser): failed writing {}: {err}",
            path.display()
        );
    }
}

#[derive(Default)]
pub struct LaserObserver;

#[mod_api::sunrise_mod]
impl Hooks for LaserObserver {
    fn player_container_open(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerOpenEvent<'_>,
    ) {
        let reopen = std::env::var("PA_REOPEN").is_ok();
        let Some(pos) = event.pos else {
            return;
        };
        let Some(level) = host.level(event.dimension) else {
            return;
        };
        let Some(entity) = host.block_entity(level, pos) else {
            return;
        };
        let Some(resident) = laser_hits::resident_of(host, entity) else {
            return;
        };

        let mut guard = STATE.lock().unwrap_or_else(|p| p.into_inner());
        let state = guard.get_or_insert_with(State::default);
        let scenario = std::env::var("PA_CASE").as_deref() == Ok("laser-beam-scenario");
        if scenario {
            let Some(menu) = event.menu else { return };
            if resident.kind() != LaserKind::TractorBeam {
                return;
            }
            state.open = Some((level, pos, menu));
        }

        if resident.kind() == LaserKind::TractorBeam {
            if !reopen && !state.seeded {
                // The chain must fill its own collector. Both fixtures include upgrade output.
                let seeded = host.transaction(|host, tx| -> Result<(), String> {
                    let direct_inputs = if scenario { &[][..] } else { TRACTOR_SEEDS };
                    for &(slot_idx, item_id, count) in direct_inputs {
                        let id = Identifier::parse(item_id).map_err(|e| e.to_string())?;
                        let key = host
                            .item_key(&id)
                            .ok_or_else(|| format!("missing item {item_id}"))?;
                        let stack = ItemStack::new(key, 1)
                            .ok_or_else(|| format!("empty stack for {item_id}"))?;
                        let res = ItemResource::of(&stack);
                        let moved = resident.tractor_slots()[slot_idx]
                            .insert(&res, count, host, tx, AutomationType::Internal)
                            .map_err(|e| format!("{e:?}"))?;
                        if moved != count {
                            return Err(format!("slot {slot_idx} accepted {moved} of {count}"));
                        }
                    }
                    if let Some(upgrades) = resident.upgrades() {
                        let id =
                            Identifier::parse("minecraft:iron_ingot").map_err(|e| e.to_string())?;
                        let key = host
                            .item_key(&id)
                            .ok_or_else(|| "missing minecraft:iron_ingot".to_owned())?;
                        let res = ItemResource::of(&ItemStack::of(key));
                        let stack = LargeResourceStack::of(res, 1)
                            .map_err(|e| format!("upgrade output stack: {e:?}"))?;
                        upgrades
                            .component()
                            .output_slot()
                            .base()
                            .set_contents(stack, Some((host, tx)))
                            .map_err(|e| format!("{e:?}"))?;
                    }
                    Ok(())
                });
                if let Err(err) = seeded {
                    eprintln!("pa_observer(laser): first-open seed failed: {err:?}");
                    return;
                }
                let _ = entity.set_changed(host);
                if scenario {
                    // Send a single 20 J pulse through both receptors. Keep the two
                    // drops at beam height across different block-entity tick orders.
                    let [x, y, z] = pos;
                    let source = host
                        .block_entity(level, [x - 6, y, z])
                        .and_then(|be| laser_hits::resident_of(host, be))
                        .expect("laser source");
                    assert_eq!(source.kind(), LaserKind::Laser);
                    for &(index, id, count) in TRACTOR_SEEDS {
                        let pickup = stack(host, id, count);
                        let drop = level
                            .spawn_item_with_motion(
                                host,
                                f64::from(x) + 1.5 + index as f64,
                                f64::from(y) + 0.48,
                                f64::from(z) + 0.5,
                                pickup,
                                [0.0, 0.06, 0.0],
                                32767,
                            )
                            .expect("spawn pickup")
                            .expect("pickup handle");
                        state.pickups.push(drop);
                    }
                    source.energy().set_energy(20, None).expect("charge laser");
                }
                state.seeded = true;
            }

            if scenario {
                return;
            }
            // Verify exact slot contents without duplication on both first open and reopen.
            let total: i32 = resident
                .tractor_slots()
                .iter()
                .map(|slot| slot.amount_as_int())
                .sum();
            let expected_total: i32 = TRACTOR_SEEDS.iter().map(|(_, _, n)| *n).sum();
            if total == expected_total && !SERVER_DONE.swap(true, Ordering::SeqCst) {
                write_marker(false, if reopen { "reopen" } else { "first open" });
            }
        } else if resident.kind() == LaserKind::Amplifier {
            if !reopen && !state.seeded {
                resident.edit_amplifier(|amp| {
                    let _ = amp.set_delay(5);
                    let _ = amp.set_min_threshold(1_000, 5_000_000);
                    let _ = amp.set_max_threshold(50_000, 5_000_000);
                });
                state.seeded = true;
            }
            let amp = resident.amplifier_state();
            if amp.delay() == 5
                && amp.min_threshold() == 1_000
                && amp.max_threshold() == 50_000
                && !SERVER_DONE.swap(true, Ordering::SeqCst)
            {
                write_marker(false, if reopen { "reopen" } else { "first open" });
            }
        }
    }

    fn level_tick_post(&self, side: HostSide<'_>, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else { return };
        if SERVER_DONE.load(Ordering::SeqCst) {
            return;
        }
        let guard = STATE.lock().unwrap_or_else(|p| p.into_inner());
        let Some(state) = guard.as_ref() else { return };
        let Some((level, [x, y, z], menu)) = state.open else {
            return;
        };
        if event.level != level || !tractor_matches(host, menu) {
            return;
        }
        let reopen = std::env::var("PA_REOPEN").is_ok();
        if !reopen
            && (!state.seeded
                || state.pickups.len() != 2
                || state
                    .pickups
                    .iter()
                    .any(|item| item.position(host).is_some()))
        {
            return;
        }
        for (offset, kind) in [
            (6, LaserKind::Laser),
            (3, LaserKind::Amplifier),
            (0, LaserKind::TractorBeam),
        ] {
            let Some(tile) = host
                .block_entity(level, [x - offset, y, z])
                .and_then(|be| laser_hits::resident_of(host, be))
            else {
                return;
            };
            if tile.kind() != kind || tile.energy().amount_as_long() != 0 {
                return;
            }
        }
        SERVER_DONE.store(true, Ordering::SeqCst);
        write_marker(false, if reopen { "reopen" } else { "first open" });
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        if !SERVER_DONE.load(Ordering::SeqCst) || CLIENT_DONE.load(Ordering::SeqCst) {
            return;
        }
        if std::env::var("PA_CASE").as_deref() == Ok("laser-beam-scenario") {
            let Some(menu) = host.local_player().and_then(|p| p.container_menu(host)) else {
                return;
            };
            if menu.kind(host).flatten().as_deref() != Some(laser_hits::TRACTOR_BEAM_ID)
                || !tractor_matches(host, menu)
            {
                return;
            }
        }
        CLIENT_DONE.store(true, Ordering::SeqCst);
        write_marker(true, "synced");
    }
}

fn stack(host: &dyn Host, id: &str, count: i32) -> ItemStack {
    let key = host
        .item_key(&Identifier::parse(id).unwrap())
        .expect("registered pickup");
    ItemStack::new(key, count as u32).expect("nonempty pickup")
}

fn tractor_matches(host: &dyn Host, menu: MenuRef) -> bool {
    (0..29).all(|slot| {
        let expected = match slot {
            1 => Some(stack(host, "minecraft:iron_ingot", 1)),
            2 | 3 => {
                let (_, id, count) = TRACTOR_SEEDS[slot - 2];
                Some(stack(host, id, count))
            }
            _ => None,
        };
        menu.slot(host, slot) == Some(expected)
    })
}
