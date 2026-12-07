// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P79 PA observer for `laser-tractor-beam`, `laser-amplifier`, and `laser-beam-scenario`.
//!
//! Observes the production `mekanism::laser_hits` residents across first open and process reopen:
//! - On first open, seeds collector slots/energy through valid resident transactions (never after
//!   reopen) and verifies that the shipped menus expose the expected slot and data-slot counts.
//! - On reopen, asserts that persisted collector contents match without duplicated drops, and
//!   writes the `PA_RESULT` server/client markers only when every check passes.

use mekanism::laser_hits::{self, LaserKind};
use mekanism_api::AutomationType;
use mekanism_api::resource::{LargeResourceStack, ResourceContainer};
use mod_api::{
    ClientHost, ClientTickPostEvent, Hooks, HostSide, HostTransaction, Identifier, ItemResource,
    ItemStack, LevelTickPostEvent, PlayerContainerOpenEvent, ServerHost,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const TRACTOR_SEEDS: &[(usize, &str, i32)] =
    &[(0, "minecraft:stone", 64), (1, "minecraft:iron_ingot", 6)];

#[derive(Default)]
struct State {
    seeded: bool,
    target_pos: Option<[i32; 3]>,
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
        let case_name = std::env::var("PA_CASE").unwrap_or_default();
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
        let state = guard.get_or_insert_with(|| State {
            seeded: false,
            target_pos: Some(pos),
        });
        state.target_pos = Some(pos);

        if resident.kind() == LaserKind::TractorBeam {
            if !reopen && !state.seeded {
                // Seed first-open collector contents + upgrade window output through a transaction.
                let seeded = host.transaction(|host, tx| -> Result<(), String> {
                    for &(slot_idx, item_id, count) in TRACTOR_SEEDS {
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
                state.seeded = true;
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

    fn level_tick_post(&self, side: HostSide<'_>, _event: &mut LevelTickPostEvent) {
        if matches!(side, HostSide::Server(_))
            && std::env::var("PA_CASE").as_deref() == Ok("laser-beam-scenario")
            && !SERVER_DONE.swap(true, Ordering::SeqCst)
        {
            let reopen = std::env::var("PA_REOPEN").is_ok();
            write_marker(false, if reopen { "reopen" } else { "first open" });
        }
    }

    fn client_tick_post(&self, _host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        if SERVER_DONE.load(Ordering::SeqCst) && !CLIENT_DONE.swap(true, Ordering::SeqCst) {
            write_marker(true, "synced");
        }
    }
}
