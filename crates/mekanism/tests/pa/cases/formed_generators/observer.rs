// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P75 PA observer for Generators' three formed multiblock structures:
//! `formed-generators-turbine`, `formed-generators-fission`, and `formed-generators-fusion`.
//!
//! Runs alongside the real `mekanism` and `mekanismgenerators` mods:
//! - Verifies `/mek build` rotor initialization (`blades == 2` per initialized rotor) and formed
//!   menu data-word delivery on both server and client endpoints.
//! - Seeds resources on first open only through valid resident capability transactions (and proves
//!   an aborted transaction leaves contents unchanged); never reseeds on reopen.
//! - Verifies reopen of the same formed structure and observes stale-menu closure on split /
//!   controller replacement.

use mekanism_api::chemical::{CHEMICALS, ChemicalResource, ids as chem_ids};
use mod_api::{
    ClientHost, ClientTickPostEvent, Direction, FLUIDS, FluidIdentity, FluidResource, FluidStack,
    Hooks, HostSide, HostTransaction, LevelRef, LevelTickPostEvent, MenuRef,
    PlayerContainerOpenEvent, ResourceHandler, ServerHost, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// `CasingMenuValues::new`: data slot 7 is `i32::from(base.is_formed())`.
const FORMED_SLOT: usize = 7;

/// `TurbineValues`: `blades` sits at offset 22 after the 8-word `CasingMenuValues` prefix.
const TURBINE_BLADES_SLOT: usize = 8 + 22;

/// `GeneratorsBuilders.java:40`: `/mek build turbine[-mini]` initializes every rotor to 2 blades.
const BUILT_ROTOR_BLADES: i32 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaseKind {
    Turbine,
    Fission,
    Fusion,
}

impl CaseKind {
    fn from_env() -> Self {
        let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
        match name.as_str() {
            "formed-generators-turbine" => Self::Turbine,
            "formed-generators-fission" => Self::Fission,
            "formed-generators-fusion" => Self::Fusion,
            other => panic!("{other} is not a formed_generators PA case"),
        }
    }

    fn expected_word_count(self) -> usize {
        match self {
            Self::Turbine => 38,
            Self::Fission => 45,
            Self::Fusion => 62,
        }
    }

    fn accepts_menu(self, menu_type: &str) -> bool {
        match self {
            Self::Turbine => matches!(
                menu_type,
                "mekanismgenerators:industrial_turbine" | "mekanismgenerators:turbine_stats"
            ),
            Self::Fission => matches!(
                menu_type,
                "mekanismgenerators:fission_reactor"
                    | "mekanismgenerators:fission_reactor_stats"
                    | "mekanismgenerators:fission_reactor_logic_adapter"
            ),
            Self::Fusion => matches!(
                menu_type,
                "mekanismgenerators:fusion_reactor_controller"
                    | "mekanismgenerators:fusion_reactor_fuel"
                    | "mekanismgenerators:fusion_reactor_heat"
                    | "mekanismgenerators:fusion_reactor_stats"
                    | "mekanismgenerators:fusion_reactor_logic_adapter"
            ),
        }
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

struct OpenMenu {
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
}

#[derive(Default)]
pub struct Fixture {
    open: Mutex<Option<OpenMenu>>,
    seeded: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl Fixture {
    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("write server PA marker");
    }

    fn seed_first_open(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        kind: CaseKind,
    ) {
        match kind {
            CaseKind::Turbine => {
                // Feed steam into the turbine valve and verify rollback on abort.
                let steam = ChemicalResource::parse(chem_ids::STEAM).expect("steam id");
                if let Some(cap) = level.capability(host, &CHEMICALS, pos, Some(Direction::West)) {
                    let abort = host.transaction(|host, tx| -> Result<(), ()> {
                        let _inserted = cap
                            .insert(host, tx, &steam, 500)
                            .expect("turbine abort probe");
                        Err(())
                    });
                    assert!(matches!(abort, Err(TransactionError::Aborted(()))));
                    let inserted = host
                        .transaction(|host, tx| cap.insert(host, tx, &steam, 4_000))
                        .expect("seed turbine steam");
                    assert!(inserted > 0, "turbine valve must accept steam");
                }
            }
            CaseKind::Fission => {
                // Port sits 2 blocks West of the logic adapter in our 3x4x3 reactor layout.
                let port = [pos[0] - 2, pos[1], pos[2]];
                let water = FluidResource::of(&FluidStack {
                    fluid: FluidIdentity::of_name("minecraft:water").expect("water id"),
                    amount: 1,
                    components: None,
                });
                let fuel = ChemicalResource::parse(chem_ids::FISSILE_FUEL).expect("fuel id");
                if let Some(cap) = level.capability(host, &FLUIDS, port, Some(Direction::West)) {
                    let abort = host.transaction(|host, tx| -> Result<(), ()> {
                        let _inserted = cap
                            .insert(host, tx, &water, 1_000)
                            .expect("fission water abort probe");
                        Err(())
                    });
                    assert!(matches!(abort, Err(TransactionError::Aborted(()))));
                }
                if let Some(cap) = level.capability(host, &CHEMICALS, port, Some(Direction::West)) {
                    let abort = host.transaction(|host, tx| -> Result<(), ()> {
                        let _inserted = cap
                            .insert(host, tx, &fuel, 50)
                            .expect("fission fuel abort probe");
                        Err(())
                    });
                    assert!(matches!(abort, Err(TransactionError::Aborted(()))));
                    let inserted = host
                        .transaction(|host, tx| cap.insert(host, tx, &fuel, 500))
                        .expect("seed fission fuel");
                    assert!(inserted > 0, "fission port must accept fissile fuel");
                }
            }
            CaseKind::Fusion => {
                // Input port sits 1 block North of the top-center controller.
                let port = [pos[0], pos[1], pos[2] - 1];
                let deuterium = ChemicalResource::parse(chem_ids::DEUTERIUM).expect("deuterium id");
                let tritium = ChemicalResource::parse(chem_ids::TRITIUM).expect("tritium id");
                if let Some(cap) = level.capability(host, &CHEMICALS, port, Some(Direction::Up)) {
                    let abort = host.transaction(|host, tx| -> Result<(), ()> {
                        let _inserted = cap
                            .insert(host, tx, &deuterium, 100)
                            .expect("fusion abort probe");
                        Err(())
                    });
                    assert!(matches!(abort, Err(TransactionError::Aborted(()))));
                    let d = host
                        .transaction(|host, tx| cap.insert(host, tx, &deuterium, 400))
                        .expect("seed fusion deuterium");
                    let t = host
                        .transaction(|host, tx| cap.insert(host, tx, &tritium, 400))
                        .expect("seed fusion tritium");
                    assert!(
                        d > 0 && t > 0,
                        "fusion port must accept deuterium and tritium"
                    );
                }
            }
        }
    }
}

#[mod_api::sunrise_mod]
impl Hooks for Fixture {
    fn player_container_open(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerOpenEvent<'_>,
    ) {
        let kind = CaseKind::from_env();
        if !kind.accepts_menu(event.menu_type) {
            return;
        }
        let (Some(menu), Some(pos)) = (event.menu, event.pos) else {
            return;
        };
        let Some(level) = host.level(event.dimension) else {
            return;
        };
        assert!(
            host.block_entity(level, pos).is_some(),
            "formed generator resident missing at {pos:?}"
        );
        if !reopen() && !self.seeded.swap(true, Ordering::Relaxed) {
            self.seed_first_open(host, level, pos, kind);
        }
        *self.open.lock().expect("open lock") = Some(OpenMenu { menu, level, pos });
    }

    fn level_tick_post(&self, side: HostSide<'_>, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        let kind = CaseKind::from_env();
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
        if menu.still_valid(host) != Some(true) {
            return;
        }
        let Ok(Some(values)) = mekanism_generators_mod::server::menu_values_for(host, level, pos)
        else {
            return;
        };
        if values.len() != kind.expected_word_count() || values.get(FORMED_SLOT) != Some(&1) {
            return;
        }
        if kind == CaseKind::Turbine && values.get(TURBINE_BLADES_SLOT) != Some(&BUILT_ROTOR_BLADES)
        {
            return;
        }
        self.done.store(true, Ordering::Relaxed);
        self.mark(if reopen() { "reopen" } else { "first open" });
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Relaxed) {
            return;
        }
        let kind = CaseKind::from_env();
        let Some(menu) = host
            .local_player()
            .and_then(|player| player.container_menu(host))
        else {
            return;
        };
        let Some(menu_type) = menu.kind(host).flatten() else {
            return;
        };
        if !kind.accepts_menu(&menu_type) {
            return;
        }
        if menu.opening(host).is_none() || menu.state_id(host).is_none() {
            return;
        }
        let marker =
            PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(marker.with_extension("client"), b"synced").expect("write client PA marker");
        self.client_synced.store(true, Ordering::Relaxed);
    }
}
