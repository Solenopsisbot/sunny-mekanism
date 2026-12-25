// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P74: PA observer and end-to-end production sandbox suite for Mekanism's five formed core
//! multiblock structures and failed reformation.
//!
//! Covers all five core multiblock kinds (`MekanismMultiblocks.java:23-27`):
//! 1. **Dynamic Tank** (`mekanism:dynamic_tank`, `dynamic_tank.json`: 2 slots, 13 data slots) +
//!    direct hand-held **Gauge Dropper** interaction (`TileEntityDynamicTank.java:32-47`,
//!    `ItemGaugeDropper.java:28-35`, `PacketDropperUse.java:65-107`).
//! 2. **Thermoelectric Boiler** (`mekanism:boiler_casing`, `thermoelectric_boiler.json`: 0 slots,
//!    27 data slots; `boiler_stats.json`: 0 slots, 27 data slots, `player_inventory: false`).
//! 3. **Induction Matrix** (`mekanism:induction_casing`, `induction_matrix.json`: 2 slots, 16 data
//!    slots; `matrix_stats.json`: 0 slots, 20 data slots, `player_inventory: false`).
//! 4. **Thermal Evaporation Plant** (`mekanism:thermal_evaporation_controller`,
//!    `thermal_evaporation_controller.json`: 4 slots, 23 data slots).
//! 5. **Supercritical Phase Shifter** (`mekanism:sps_casing`, `sps_casing.json`: 0 slots, 19 data
//!    slots).
//!
//! The non-test surface imports only `mod_api`, `mekanism_api`, and `mekanism` so `runner_source.py`
//! links it cleanly into `devrun` alongside the production core mod. Embedded `#[cfg(test)]` tests
//! boot the full production `mekanism::Mekanism` hooks on `TestHost` and exercise formation,
//! aborted + committed valve/port writes, opening a different casing, gauge dropper transfers,
//! save/restart/reopen, stats menus, breaking a casing with stale-binding refusal, reformation
//! conservation, and rejected-resource disposal (`FormationProtocol.java:122-149`).

use mekanism_api::chemical::{CHEMICALS, ChemicalResource};
use mod_api::{
    ClientHost, ClientTickPostEvent, Direction, ENERGY, FLUIDS, FluidResource, FluidStack, Hooks,
    Host, HostSide, HostTransaction, LevelRef, LevelTickPostEvent, MenuRef,
    PlayerContainerOpenEvent, ResourceHandler, ServerHost, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Which of the five core multiblock PA cases is running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CoreKind {
    DynamicTank,
    ThermoelectricBoiler,
    InductionMatrix,
    ThermalEvaporation,
    Sps,
}

struct Plan {
    case_name: &'static str,
    kind: CoreKind,
    menu_id: &'static str,
    expected_slots: usize,
    /// Offset from the opened casing position to the valve/port written on first open.
    io_offset: [i32; 3],
    /// External face on the valve/port used for capability writes.
    io_face: Direction,
}

static PLANS: [Plan; 5] = [
    Plan {
        case_name: "formed-core-dynamic_tank",
        kind: CoreKind::DynamicTank,
        menu_id: "mekanism:dynamic_tank",
        expected_slots: 2,
        // `case.py`: open_pos = origin + (1,1,0), valve_pos = origin + (1,1,2).
        io_offset: [0, 0, 2],
        io_face: Direction::South,
    },
    Plan {
        case_name: "formed-core-thermoelectric_boiler",
        kind: CoreKind::ThermoelectricBoiler,
        menu_id: "mekanism:thermoelectric_boiler",
        expected_slots: 0,
        // `case.py`: open_pos = origin + (1,1,0), valve_pos = origin + (1,1,2).
        io_offset: [0, 0, 2],
        io_face: Direction::South,
    },
    Plan {
        case_name: "formed-core-induction_matrix",
        kind: CoreKind::InductionMatrix,
        menu_id: "mekanism:induction_matrix",
        expected_slots: 2,
        // `case.py`: open_pos = origin + (2,1,0), port_pos = origin + (1,1,2).
        io_offset: [-1, 0, 2],
        io_face: Direction::South,
    },
    Plan {
        case_name: "formed-core-thermal_evaporation",
        kind: CoreKind::ThermalEvaporation,
        menu_id: "mekanism:thermal_evaporation_controller",
        expected_slots: 4,
        // `case.py`: open_pos = origin + (1,1,0), valve_pos = origin + (1,1,3).
        io_offset: [0, 0, 3],
        io_face: Direction::South,
    },
    Plan {
        case_name: "formed-core-sps",
        kind: CoreKind::Sps,
        menu_id: "mekanism:sps_casing",
        expected_slots: 0,
        // `case.py`: open_pos = origin + (3,3,0), port_pos = origin + (3,3,6).
        io_offset: [0, 0, 6],
        io_face: Direction::South,
    },
];

const TANK_WATER_SEED: u32 = 25_000;
const BOILER_WATER_SEED: u32 = 10_000;
const MATRIX_ENERGY_SEED: u32 = 123_456;
const EVAP_WATER_SEED: u32 = 12_000;
const SPS_POLONIUM_SEED: u32 = 2_000;
const SPS_ENERGY_SEED: u32 = 1_000_000;

fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    PLANS
        .iter()
        .find(|p| p.case_name == name)
        .unwrap_or_else(|| panic!("{name} is not a formed_core PA case"))
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

fn water_resource(host: &dyn Host) -> FluidResource {
    let key = host
        .fluid_key("minecraft:water")
        .expect("minecraft:water must be registered");
    FluidResource::of(&FluidStack::new(key, 1))
}

fn chemical_resource(id: &str) -> ChemicalResource {
    ChemicalResource::parse(id).expect("valid chemical id")
}

fn add_offset(pos: [i32; 3], delta: [i32; 3]) -> [i32; 3] {
    [pos[0] + delta[0], pos[1] + delta[1], pos[2] + delta[2]]
}

struct Open {
    menu: MenuRef,
    level: LevelRef,
    io_pos: [i32; 3],
}

#[derive(Default)]
pub struct Fixture {
    open: Mutex<Option<Open>>,
    seeded: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl Fixture {
    /// Non-panicking guard when Sunrise refuses a menu opening (`port-p17.md`: `Holder::Menu`
    /// read returns `MissingHolder` on `port-integration@8d3bb1e17ab`).
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        if menu.still_valid(host) != Some(true) {
            return Some(format!(
                "menu refused: {} opening is not valid on server",
                plan.menu_id
            ));
        }
        if plan.expected_slots > 0
            && let Some(slot) =
                (0..plan.expected_slots).find(|&slot| menu.slot_backing(host, slot).is_none())
        {
            return Some(format!(
                "menu refused: {} slot {slot} has no place, so the opening has no live server state",
                plan.menu_id
            ));
        }
        None
    }

    fn seed_io(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        io_pos: [i32; 3],
        plan: &Plan,
    ) -> Result<(), String> {
        match plan.kind {
            CoreKind::DynamicTank
            | CoreKind::ThermoelectricBoiler
            | CoreKind::ThermalEvaporation => {
                let amount = match plan.kind {
                    CoreKind::DynamicTank => TANK_WATER_SEED,
                    CoreKind::ThermoelectricBoiler => BOILER_WATER_SEED,
                    CoreKind::ThermalEvaporation => EVAP_WATER_SEED,
                    _ => unreachable!(),
                };
                let water = water_resource(host);
                let valve = level
                    .capability(host, &FLUIDS, io_pos, Some(plan.io_face))
                    .ok_or_else(|| {
                        format!(
                            "{}: missing FLUIDS capability at {io_pos:?}",
                            plan.case_name
                        )
                    })?;

                // Aborted transaction first: must leave tank unchanged.
                let before = valve.amount(host, 0);
                let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                    let moved = valve.insert(host, tx, &water, 1_000).map_err(|_| ())?;
                    if moved != 1_000 {
                        panic!("{}: abort probe moved {moved} of 1000", plan.case_name);
                    }
                    Err(())
                });
                if !matches!(aborted, Err(TransactionError::Aborted(()))) {
                    return Err(format!(
                        "{}: abort probe did not roll back: {aborted:?}",
                        plan.case_name
                    ));
                }
                if valve.amount(host, 0) != before {
                    return Err(format!(
                        "{}: aborted fluid write leaked {} -> {}",
                        plan.case_name,
                        before,
                        valve.amount(host, 0)
                    ));
                }

                // Committed transaction.
                let moved = host
                    .transaction(|host, tx| -> Result<u32, String> {
                        valve
                            .insert(host, tx, &water, amount)
                            .map_err(|e| format!("{e:?}"))
                    })
                    .map_err(|e| format!("{}: fluid seed commit failed: {e:?}", plan.case_name))?;
                if moved != amount {
                    return Err(format!(
                        "{}: fluid seed moved {moved} of {amount}",
                        plan.case_name
                    ));
                }
            }
            CoreKind::InductionMatrix => {
                let port = level
                    .capability(host, &ENERGY, io_pos, Some(plan.io_face))
                    .ok_or_else(|| {
                        format!(
                            "{}: missing ENERGY capability at {io_pos:?}",
                            plan.case_name
                        )
                    })?;
                let before = port.amount(host);
                let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                    let moved = port.insert(host, tx, 5_000).map_err(|_| ())?;
                    if moved != 5_000 {
                        panic!("{}: energy abort probe moved {moved}", plan.case_name);
                    }
                    Err(())
                });
                if !matches!(aborted, Err(TransactionError::Aborted(()))) {
                    return Err(format!(
                        "{}: energy abort probe failed: {aborted:?}",
                        plan.case_name
                    ));
                }
                if port.amount(host) != before {
                    return Err(format!(
                        "{}: aborted energy write leaked {} -> {}",
                        plan.case_name,
                        before,
                        port.amount(host)
                    ));
                }
                let moved = host
                    .transaction(|host, tx| -> Result<u32, String> {
                        port.insert(host, tx, MATRIX_ENERGY_SEED)
                            .map_err(|e| format!("{e:?}"))
                    })
                    .map_err(|e| format!("{}: energy seed commit failed: {e:?}", plan.case_name))?;
                if moved != MATRIX_ENERGY_SEED {
                    return Err(format!(
                        "{}: matrix energy seed moved {moved} of {MATRIX_ENERGY_SEED}",
                        plan.case_name
                    ));
                }
            }
            CoreKind::Sps => {
                let polonium = chemical_resource("mekanism:polonium");
                let chem = level
                    .capability(host, &CHEMICALS, io_pos, Some(plan.io_face))
                    .ok_or_else(|| {
                        format!(
                            "{}: missing CHEMICALS capability at {io_pos:?}",
                            plan.case_name
                        )
                    })?;
                let before = chem.amount(host, 0);
                let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                    let moved = chem.insert(host, tx, &polonium, 500).map_err(|_| ())?;
                    if moved != 500 {
                        panic!("{}: polonium abort probe moved {moved}", plan.case_name);
                    }
                    Err(())
                });
                if !matches!(aborted, Err(TransactionError::Aborted(()))) {
                    return Err(format!(
                        "{}: polonium abort probe failed: {aborted:?}",
                        plan.case_name
                    ));
                }
                if chem.amount(host, 0) != before {
                    return Err(format!("{}: aborted polonium write leaked", plan.case_name));
                }
                let moved = host
                    .transaction(|host, tx| -> Result<u32, String> {
                        chem.insert(host, tx, &polonium, SPS_POLONIUM_SEED)
                            .map_err(|e| format!("{e:?}"))
                    })
                    .map_err(|e| format!("{}: polonium seed failed: {e:?}", plan.case_name))?;
                if moved != SPS_POLONIUM_SEED {
                    return Err(format!(
                        "{}: polonium seed moved {moved} of {SPS_POLONIUM_SEED}",
                        plan.case_name
                    ));
                }

                let energy = level
                    .capability(host, &ENERGY, io_pos, Some(plan.io_face))
                    .ok_or_else(|| {
                        format!(
                            "{}: missing ENERGY capability at {io_pos:?}",
                            plan.case_name
                        )
                    })?;
                let received = host
                    .transaction(|host, tx| -> Result<u32, String> {
                        energy
                            .insert(host, tx, SPS_ENERGY_SEED)
                            .map_err(|e| format!("{e:?}"))
                    })
                    .map_err(|e| format!("{}: SPS energy seed failed: {e:?}", plan.case_name))?;
                if received != SPS_ENERGY_SEED {
                    return Err(format!(
                        "{}: SPS energy seed moved {received} of {SPS_ENERGY_SEED}",
                        plan.case_name
                    ));
                }
            }
        }
        Ok(())
    }

    fn verify_io(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        io_pos: [i32; 3],
        plan: &Plan,
    ) -> bool {
        match plan.kind {
            CoreKind::DynamicTank => level
                .capability(host, &FLUIDS, io_pos, Some(plan.io_face))
                .is_some_and(|v| v.amount(host, 0) == i64::from(TANK_WATER_SEED)),
            CoreKind::ThermoelectricBoiler => level
                .capability(host, &FLUIDS, io_pos, Some(plan.io_face))
                .is_some_and(|v| v.amount(host, 0) == i64::from(BOILER_WATER_SEED)),
            CoreKind::InductionMatrix => level
                .capability(host, &ENERGY, io_pos, Some(plan.io_face))
                .is_some_and(|p| p.amount(host) == i64::from(MATRIX_ENERGY_SEED)),
            CoreKind::ThermalEvaporation => level
                .capability(host, &FLUIDS, io_pos, Some(plan.io_face))
                .is_some_and(|v| {
                    // The plant can run before either observation. Each mB of brine
                    // accounts for exactly 10 mB of the original water.
                    let water = v.amount(host, 0);
                    let brine = v.amount(host, 1);
                    water >= 0
                        && brine >= 0
                        && water + 10 * brine == i64::from(EVAP_WATER_SEED)
                        && (water == 0 || v.resource(host, 0) == Some(water_resource(host)))
                        && (brine == 0
                            || host.fluid_key("mekanism:brine").is_some_and(|key| {
                                v.resource(host, 1)
                                    == Some(FluidResource::of(&FluidStack::new(key, 1)))
                            }))
                }),
            CoreKind::Sps => level
                .capability(host, &CHEMICALS, io_pos, Some(plan.io_face))
                .is_some_and(|c| {
                    let amount = c.amount(host, 0);
                    if reopen() {
                        // `SPS_ENERGY_SEED` (1,000,000 J) drains into the adjacent coil on first
                        // open and processes exactly 1 mB of polonium (`energyPerInput = 1_000_000`).
                        amount == i64::from(SPS_POLONIUM_SEED - 1)
                    } else {
                        amount == i64::from(SPS_POLONIUM_SEED)
                            || amount == i64::from(SPS_POLONIUM_SEED - 1)
                    }
                }),
        }
    }

    fn mark(&self, phase: &str) {
        let Some(base) = std::env::var_os("PA_RESULT") else {
            return;
        };
        if let Err(error) = std::fs::write(PathBuf::from(base), phase) {
            eprintln!("pa_observer(formed_core): failed writing server marker: {error}");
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
        let plan = plan();
        if event.menu_type != plan.menu_id {
            return;
        }
        let (Some(menu), Some(pos)) = (event.menu, event.pos) else {
            return;
        };
        let Some(level) = host.level(event.dimension) else {
            return;
        };
        if let Some(reason) = self.refused(host, menu, plan) {
            eprintln!("{}: {reason}", plan.case_name);
            self.mark(&reason);
            return;
        }
        let io_pos = add_offset(pos, plan.io_offset);
        if !reopen()
            && !self.seeded.swap(true, Ordering::AcqRel)
            && let Err(error) = self.seed_io(host, level, io_pos, plan)
        {
            eprintln!("{}: {error}", plan.case_name);
            self.mark(&error);
            return;
        }
        *self.open.lock().expect("formed_core open lock") = Some(Open {
            menu,
            level,
            io_pos,
        });
    }

    fn level_tick_post(&self, side: HostSide<'_>, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Acquire) {
            return;
        }
        let plan = plan();
        let (menu, level, io_pos) = {
            let guard = self.open.lock().expect("formed_core open lock");
            let Some(open) = guard.as_ref() else {
                return;
            };
            (open.menu, open.level, open.io_pos)
        };
        if event.level != level {
            return;
        }
        if menu.still_valid(host) != Some(true) {
            return;
        }
        if !self.verify_io(host, level, io_pos, plan) {
            return;
        }
        self.done.store(true, Ordering::Release);
        self.mark(if reopen() { "reopen" } else { "first open" });
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Acquire) {
            return;
        }
        let plan = plan();
        let Some(menu) = host
            .local_player()
            .and_then(|player| player.container_menu(host))
        else {
            return;
        };
        if menu.kind(host).flatten().as_deref() != Some(plan.menu_id) {
            return;
        }
        if let Some(base) = std::env::var_os("PA_RESULT") {
            let path = PathBuf::from(base).with_extension("client");
            if let Err(error) = std::fs::write(&path, b"synced") {
                eprintln!("pa_observer(formed_core): failed writing client marker: {error}");
                return;
            }
        }
        self.client_synced.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism::multiblocks;
    use mekanism_api::chemical::ITEM_CHEMICALS;
    use mekanism_api::heat::HEAT;
    use mekanism_api::resource::{LargeResourceStack, ResourceContainer};
    use mekanism_multiblock::cache::{MultiblockCache, RejectContents};
    use mekanism_multiblock::world::{from_array, to_array};
    use mekanism_multiblocks::MekanismMultiblocks;
    use mekanism_multiblocks::blocks::MultiblockBlock;
    use mekanism_multiblocks::boiler::BoilerMultiblockData;
    use mekanism_multiblocks::evaporation::EvaporationMultiblockData;
    use mekanism_multiblocks::matrix::MatrixMultiblockData;
    use mekanism_multiblocks::sps::{ALLOWED_GRID, SpsMultiblockData};
    use mekanism_multiblocks::tank::{TankCache, TankMultiblockData};
    use mekanism_network::to_server::button::ClickedTileButton;
    use mekanism_test_host::TestHost;
    use mod_api::__private::game::RegistrationContextNew as _;
    use mod_api::prelude::*;
    use mod_api::{
        AttachmentHolder, BlockEntityAccess, BlockEntityItemError, BlockEntityRef,
        BlockEntityScope, BlockEntitySideScope, BlockEntityView, BlockHit, BlockKey, BlockPos,
        BlockState, Compound, GameMode, Hand, ITEM_FLUIDS, ITEMS, Identifier, InteractionResult,
        ItemPlace, ItemResource, ItemStack, JavaString, LevelDimension, LevelHost, LogicalSide,
        ModEntry, Mods, PlayerRef, Recipe, ReloadContext, ResidentBlockEntity, Tag,
        TagsUpdateCause, TransactionContext, TransactionScopeError, TransactionUnavailable,
    };
    use std::collections::HashMap;

    /// Serializes tests that install `Mekanism` hooks because `multiblocks::CACHE_KEY`, `LEVELS`,
    /// and `REGISTRY` are process-wide statics (`docs/gaps/port-p23.md`).
    use crate::REGISTRY_LOCK as SERIAL;

    const MENU_JSONS: [(&str, &str); 7] = [
        (
            "mekanism:dynamic_tank",
            include_str!("../../../../data/mekanism/sunrise/menu/dynamic_tank.json"),
        ),
        (
            "mekanism:thermoelectric_boiler",
            include_str!("../../../../data/mekanism/sunrise/menu/thermoelectric_boiler.json"),
        ),
        (
            "mekanism:boiler_stats",
            include_str!("../../../../data/mekanism/sunrise/menu/boiler_stats.json"),
        ),
        (
            "mekanism:induction_matrix",
            include_str!("../../../../data/mekanism/sunrise/menu/induction_matrix.json"),
        ),
        (
            "mekanism:matrix_stats",
            include_str!("../../../../data/mekanism/sunrise/menu/matrix_stats.json"),
        ),
        (
            "mekanism:thermal_evaporation_controller",
            include_str!(
                "../../../../data/mekanism/sunrise/menu/thermal_evaporation_controller.json"
            ),
        ),
        (
            "mekanism:sps_casing",
            include_str!("../../../../data/mekanism/sunrise/menu/sps_casing.json"),
        ),
    ];

    const TEST_ITEMS: [&str; 7] = [
        "mekanism:gauge_dropper",
        "minecraft:water_bucket",
        "minecraft:bucket",
        "minecraft:coal",
        "minecraft:stone",
        "minecraft:iron_ingot",
        "minecraft:dirt",
    ];

    const TEST_FLUIDS: [&str; 3] = ["minecraft:water", "minecraft:lava", "mekanism:brine"];

    /// Decode an `i64` split across two menu data slots (high word first,
    /// `CasingMenuValues::push` in `crates/mekanism-multiblock/src/tiles.rs`).
    fn decode_i64(data: &[i32], index: usize) -> i64 {
        ((i64::from(data[index])) << 32) | i64::from(data[index + 1] as u32)
    }

    /// Minimal `ResidentBlockEntity` backing for dispatching real `CasingPart::block_entity_on_load`
    /// and `CasingPart::block_entity_tick` hooks against `TestHost`.
    struct TestResidentData {
        id: String,
        nbt: Compound,
        data_slots: Vec<i32>,
    }

    impl ResidentBlockEntity for TestResidentData {
        fn id(&self) -> &str {
            &self.id
        }
        fn data_slots(&self) -> &[i32] {
            &self.data_slots
        }
        fn set_data_slot(&mut self, slot: u32, value: i32) -> bool {
            let Some(entry) = self.data_slots.get_mut(slot as usize) else {
                return false;
            };
            if *entry == value {
                return false;
            }
            *entry = value;
            true
        }
        fn set_data_slots(&mut self, data: &[i32]) -> bool {
            if self.data_slots == data {
                return false;
            }
            self.data_slots = data.to_vec();
            true
        }
        fn nbt(&self) -> &Compound {
            &self.nbt
        }
        fn set_nbt(&mut self, key: JavaString, value: Option<Tag>) -> bool {
            match value {
                Some(v) => self.nbt.insert(key, v).is_none(),
                None => self.nbt.remove(&key).is_some(),
            }
        }
        fn item_slots(&self) -> usize {
            0
        }
        fn item_slot(&self, _: u32) -> Option<(&str, u32)> {
            None
        }
        fn copy_item_slot(&self, _: u32) -> Option<ItemStack> {
            None
        }
        fn set_item_slot(
            &mut self,
            slot: u32,
            _: Option<ItemStack>,
        ) -> Result<bool, BlockEntityItemError> {
            Err(BlockEntityItemError::SlotOutOfBounds { slot, slots: 0 })
        }
        fn set_client_update_fields(&mut self, _: Compound) {}
    }

    struct TestBeAccess<'a> {
        host: &'a mut TestHost,
        entity: BlockEntityRef,
        state: BlockState,
        data: TestResidentData,
    }

    impl BlockEntityAccess for TestBeAccess<'_> {
        fn with_view(&mut self, f: &mut dyn FnMut(BlockEntityView<'_>)) {
            f(BlockEntityView::new(
                self.entity,
                self.state,
                &mut self.data,
            ));
        }
        fn host(&mut self) -> &mut dyn ServerHost {
            self.host
        }
        fn with_current_transaction_scope(
            &mut self,
            _: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ),
        ) -> Result<(), TransactionUnavailable> {
            Err(TransactionUnavailable)
        }
        fn with_transaction_scope(
            &mut self,
            _: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            Err(TransactionScopeError::Unavailable)
        }
    }

    struct DepartedLevel;
    impl LevelHost for DepartedLevel {
        fn block_entity_data(&self, _: BlockEntityRef) -> Option<Compound> {
            None
        }
    }
    impl mod_api::LevelRandomHost for DepartedLevel {}

    struct ServerLoop;
    impl mod_api::LoopContext for ServerLoop {
        fn side(&self) -> mod_api::LoopSide {
            mod_api::LoopSide::Server
        }
        fn is_in_tag(
            &self,
            _: mod_api::ItemKey,
            _: mod_api::TagKey<mod_api::ItemKey>,
        ) -> Option<bool> {
            None
        }
        fn items_in_tag(
            &self,
            _: mod_api::TagKey<mod_api::ItemKey>,
        ) -> Option<&[mod_api::ItemKey]> {
            None
        }
        fn mod_recipe_property_contains(&self, _: &str, _: mod_api::ItemKey) -> bool {
            false
        }
        fn registry(&self, _: &str) -> Option<&[String]> {
            None
        }
        fn setting(&self, _: &str, _: &str) -> Option<&str> {
            None
        }
        fn mods(&self) -> &mod_api::LoadedMods {
            unreachable!("unused in formed_core menu_still_valid")
        }
    }

    /// Full production `Mekanism` harness on `TestHost` driving all 23 multiblock blocks,
    /// `CasingPart`, capabilities, menus, cache persistence, and server restart/reopen.
    type SavedBlockSnapshot = (&'static str, Vec<(String, String)>, u16, Compound);

    struct CoreHarness {
        host: TestHost,
        level: LevelRef,
        air_state: BlockState,
        /// Placed block metadata by position: `(block_id, BlockState, BlockEntityRef)`.
        placed: HashMap<[i32; 3], (&'static str, BlockState, BlockEntityRef)>,
        tick_time: i64,
    }

    impl CoreHarness {
        fn run(body: impl FnOnce(&mut Self)) {
            let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
            let entries = || -> Mods {
                vec![ModEntry::new(mekanism::MODID, Box::new(mekanism::Mekanism))].into()
            };
            mod_api::testing::with_mods(entries(), || {
                let mut declared_blocks: Vec<String> = Vec::new();
                {
                    let _guard = mod_api::__private::RegistrationGuard::open();
                    mod_api::dispatch_blocks(&mod_api::RegistrationContext::new(), &mut |listen| {
                        assert!(listen(&mut |declaration| {
                            declared_blocks.push(declaration.answer.id);
                            Ok(())
                        }));
                    });
                }
                for fluid in mekanism::fluids::all() {
                    let rid = fluid.entry.registry_id();
                    let id = format!("{}:{}", rid.namespace_str(), rid.path_str());
                    if !declared_blocks.iter().any(|existing| existing == &id) {
                        declared_blocks.push(id);
                    }
                }
                for extra in [
                    "minecraft:air",
                    "minecraft:stone",
                    "mekanism:bounding_block",
                ] {
                    if !declared_blocks.iter().any(|id| id == extra) {
                        declared_blocks.push(extra.to_owned());
                    }
                }
                mod_api::__private::part_tests::install_parts_fixture(&entries())
                    .expect("install full production Mekanism parts");
                let block_refs: Vec<&str> = declared_blocks.iter().map(String::as_str).collect();
                mekanism_test_host::resolve_all_block_parts(&block_refs);
                mod_api::__private::resolve_block_entity_types(multiblocks::BLOCKS, |_| Some(()))
                    .expect("resolve multiblock BE types");

                let mut host = TestHost::default();
                let level = host.fake.level.level();
                host.level_game_times.insert(level, 1);
                host.index_attachments(AttachmentHolder::Level(level));

                let mut item_ids: Vec<Identifier> = TEST_ITEMS
                    .iter()
                    .map(|id| Identifier::parse(id).expect("valid item id"))
                    .collect();
                item_ids.extend(
                    mekanism::items::all()
                        .into_iter()
                        .map(|item| Identifier::parse(&item.id).expect("valid declared item id")),
                );
                item_ids.extend(
                    declared_blocks
                        .iter()
                        .map(|id| Identifier::parse(id).expect("valid declared block item id")),
                );
                for fluid in mekanism::fluids::all() {
                    if fluid.properties.world_fluid.bucket {
                        let rid = fluid.entry.registry_id();
                        let bucket = format!("{}:{}_bucket", rid.namespace_str(), rid.path_str());
                        item_ids.push(Identifier::parse(&bucket).expect("valid fluid bucket id"));
                    }
                }
                item_ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
                item_ids.dedup();
                host.fake
                    .registries
                    .resolve_items(item_ids)
                    .expect("resolve test items");
                let mut fluid_ids: Vec<String> =
                    TEST_FLUIDS.iter().map(|s| (*s).to_owned()).collect();
                for fluid in mekanism::fluids::all() {
                    let rid = fluid.entry.registry_id();
                    fluid_ids.push(format!("{}:{}", rid.namespace_str(), rid.path_str()));
                    fluid_ids.push(format!(
                        "{}:flowing_{}",
                        rid.namespace_str(),
                        rid.path_str()
                    ));
                }
                fluid_ids.sort();
                fluid_ids.dedup();
                let fluid_refs: Vec<&str> = fluid_ids.iter().map(String::as_str).collect();
                host.fake
                    .registries
                    .resolve_fluids(fluid_refs)
                    .expect("resolve test fluids");

                for (menu_id, json_src) in MENU_JSONS {
                    let parsed: serde_json::Value =
                        serde_json::from_str(json_src).expect("valid shipped menu json");
                    let data_slots = parsed["data_slots"].as_u64().expect("data_slots") as usize;
                    host.fake
                        .registries
                        .menu_type(menu_id, data_slots)
                        .expect("register menu type");
                }

                // Publish the verbatim `evaporating/brine` recipe through `Mekanism::tags_updated`
                // so `GlobalEvaporationRecipes` validates `minecraft:water` via the live table.
                struct EvapReloadContext<'a> {
                    host: &'a TestHost,
                    recipes: std::sync::Arc<[Recipe]>,
                }
                impl mod_api::Host for EvapReloadContext<'_> {
                    fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
                        self.host.backend()
                    }
                }
                mod_api::impl_host_areas!(
                    EvapReloadContext<'_>,
                    except(tags, recipes, keys, block_states, resources, items)
                );
                impl mod_api::prelude::TagsHost for EvapReloadContext<'_> {
                    fn tags(&self) -> &dyn mod_api::Tags {
                        self
                    }
                }
                impl mod_api::Tags for EvapReloadContext<'_> {
                    fn item_tag_names(&self) -> Option<Vec<Identifier>> {
                        Some(Vec::new())
                    }
                }
                impl mod_api::prelude::KeysHost for EvapReloadContext<'_> {
                    fn item_keys(&self) -> Vec<mod_api::ItemKey> {
                        Vec::new()
                    }
                }
                impl mod_api::prelude::ItemsHost for EvapReloadContext<'_> {
                    fn item_key(&self, id: &Identifier) -> Option<mod_api::ItemKey> {
                        self.host.item_key(id)
                    }
                }
                impl mod_api::prelude::BlockStatesHost for EvapReloadContext<'_> {
                    fn fluid_key(&self, id: &str) -> Option<mod_api::FluidKey> {
                        self.host.fluid_key(id)
                    }
                }
                impl mod_api::prelude::RecipesHost for EvapReloadContext<'_> {
                    fn recipes_of_type(&self, kind: &str) -> std::sync::Arc<[Recipe]> {
                        if kind == "mekanism:evaporating" {
                            std::sync::Arc::clone(&self.recipes)
                        } else {
                            std::sync::Arc::from([])
                        }
                    }
                    fn recipe_fluid_ingredient(
                        &self,
                        json: &str,
                    ) -> Result<Option<mod_api::SizedFluidIngredient>, mod_api::RecipeJsonError>
                    {
                        let value = serde_json::from_str(json)
                            .map_err(|_| mod_api::RecipeJsonError::InvalidJson)?;
                        Ok(mod_api::SizedFluidIngredient::from_json(
                            &value,
                            &self.host.fake.recipes,
                        ))
                    }
                }
                impl mod_api::prelude::ResourcesHost for EvapReloadContext<'_> {
                    fn list_resources(
                        &self,
                        _: mod_api::PackType,
                        _: &str,
                        _: &str,
                    ) -> Vec<Identifier> {
                        Vec::new()
                    }
                }
                impl ReloadContext for EvapReloadContext<'_> {}

                host.fake
                    .recipes
                    .fluid_tag("minecraft:water", ["minecraft:water"]);
                let brine_recipe = Recipe::new(
                    "mekanism:evaporating/brine",
                    "mekanism:evaporating",
                    std::sync::Arc::new(serde_json::json!({
                        "type": "mekanism:evaporating",
                        "experience": 1.00000005e-4,
                        "input": { "amount": 10, "ingredient": "#minecraft:water" },
                        "output": { "amount": 1, "id": "mekanism:brine" }
                    })),
                );
                let reload_ctx = EvapReloadContext {
                    host: &host,
                    recipes: std::sync::Arc::from([brine_recipe]),
                };
                mod_api::dispatch_tags_updated(
                    &reload_ctx,
                    TagsUpdateCause::ServerDataLoad { reload: false },
                );

                // Boot production `Mekanism::server_started` (builds the 5-kind registry).
                mod_api::dispatch_server_started(&mut host, false);
                assert!(
                    multiblocks::registry().is_some(),
                    "Mekanism::server_started must declare core multiblock registry"
                );

                let air_key = host.block_key("minecraft:air").expect("air block key");
                let air_state = mod_api::__private::block_state_from_ordinal(air_key, 0);
                host.sim.air_states.insert(air_state);

                let mut harness = Self {
                    host,
                    level,
                    air_state,
                    placed: HashMap::new(),
                    tick_time: 1,
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    body(&mut harness);
                }));
                mod_api::dispatch_server_stopped(&mut harness.host, false);
                if let Err(payload) = result {
                    std::panic::resume_unwind(payload);
                }
            });
        }

        fn block_key(&self, id: &str) -> BlockKey {
            self.host
                .block_key(id)
                .unwrap_or_else(|| panic!("missing block key for {id}"))
        }

        fn state_with_props(
            &mut self,
            id: &str,
            props: &[(&str, &str)],
            ordinal: u16,
        ) -> BlockState {
            let key = self.block_key(id);
            let state = mod_api::__private::block_state_from_ordinal(key, ordinal);
            let map = self.host.state_properties.entry(state).or_default();
            for &(k, v) in props {
                map.insert(k.to_owned(), v.to_owned());
            }
            state
        }

        fn place_be(&mut self, pos: [i32; 3], id: &'static str, nbt: Compound) -> BlockEntityRef {
            self.place_be_with_props(pos, id, &[], 0, nbt)
        }

        fn place_be_with_props(
            &mut self,
            pos: [i32; 3],
            id: &'static str,
            props: &[(&str, &str)],
            ordinal: u16,
            nbt: Compound,
        ) -> BlockEntityRef {
            let state = self.state_with_props(id, props, ordinal);
            self.host.block_states_at.insert((self.level, pos), state);
            self.host.fake.level.block_entity(pos).of_type(id);
            let entity = self
                .host
                .block_entity(self.level, pos)
                .expect("placed block entity");
            self.host
                .index_attachments(AttachmentHolder::BlockEntity(entity));
            self.host.block_entity_nbt.insert(entity, nbt.clone());

            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            let mut access = TestBeAccess {
                host: &mut self.host,
                entity,
                state,
                data: TestResidentData {
                    id: id.to_owned(),
                    nbt,
                    data_slots: Vec::new(),
                },
            };
            mod_api::dispatch_block_entity_on_load(mod_api::__private::BlockEntityOnLoadCall {
                id: kind,
                subject: BlockEntitySideScope::Server(BlockEntityScope::new(&mut access)),
            });
            self.placed.insert(pos, (id, state, entity));
            entity
        }

        fn remove_be(&mut self, pos: [i32; 3]) {
            let Some((_, _, entity)) = self.placed.remove(&pos) else {
                return;
            };
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            self.host
                .block_states_at
                .insert((self.level, pos), self.air_state);
            self.host
                .fake
                .level
                .remove_block_entity(pos)
                .expect("remove block entity");
            mod_api::dispatch_set_removed(
                &mut DepartedLevel,
                kind,
                BlockPos::new(pos[0], pos[1], pos[2]),
                entity,
            );
        }

        /// Runs one full server tick across all placed multiblock casings + `level_tick_post`.
        fn tick(&mut self) {
            self.tick_time += 1;
            self.host
                .level_game_times
                .insert(self.level, self.tick_time);
            let positions: Vec<[i32; 3]> = {
                let mut v: Vec<_> = self.placed.keys().copied().collect();
                v.sort();
                v
            };
            for pos in positions {
                let Some(&(id, _, entity)) = self.placed.get(&pos) else {
                    continue;
                };
                let state = self
                    .host
                    .block_states_at
                    .get(&(self.level, pos))
                    .copied()
                    .expect("live block state");
                let kind = entity.kind(&self.host.fake).expect("BE type kind");
                let nbt = self
                    .host
                    .block_entity_nbt
                    .get(&entity)
                    .cloned()
                    .unwrap_or_default();
                let mut access = TestBeAccess {
                    host: &mut self.host,
                    entity,
                    state,
                    data: TestResidentData {
                        id: id.to_owned(),
                        nbt,
                        data_slots: Vec::new(),
                    },
                };
                mod_api::dispatch_block_entity_tick(kind, BlockEntityScope::new(&mut access));
            }
            mod_api::dispatch_level_tick_post(HostSide::Server(&mut self.host), self.level);
        }

        fn tick_n(&mut self, count: usize) {
            for _ in 0..count {
                self.tick();
            }
        }

        fn join_player(&mut self, uuid: u128, entity_id: u32, pos: [f64; 3]) -> PlayerRef {
            self.host
                .fake
                .players
                .join(uuid, entity_id, self.level)
                .set_game_mode(GameMode::Survival);
            let player = self.host.player(uuid).expect("joined player");
            let entity = player
                .body(&self.host)
                .expect("joined player body")
                .entity();
            self.host.entity_positions.insert(entity, pos);
            self.host
                .online_players
                .entry(self.level)
                .or_default()
                .push(player);
            player
        }

        fn click_block_with_item(
            &mut self,
            player: PlayerRef,
            pos: [i32; 3],
        ) -> Option<InteractionResult> {
            let state = self
                .host
                .block_states_at
                .get(&(self.level, pos))
                .copied()
                .expect("target block state");
            let held = self
                .host
                .fake
                .players
                .get(player.uuid())
                .and_then(|p| p.main_hand().cloned());
            let click = mod_api::__private::parts_installation::block_click(
                LogicalSide::Server,
                LevelDimension::Overworld,
                pos,
                BlockHit::new(
                    [
                        f64::from(pos[0]) + 0.5,
                        f64::from(pos[1]) + 0.5,
                        f64::from(pos[2]),
                    ],
                    [0, 0, -1],
                    false,
                ),
                Hand::Main,
                held.as_ref(),
                (
                    player.uuid(),
                    player.body(&self.host)?.entity().id().get() as i32,
                ),
                false,
            );
            let mut result = None;
            mod_api::dispatch_use_item_on(
                HostSide::Server(&mut self.host),
                state,
                &click,
                &mut result,
            );
            result
        }

        /// Opens the menu at `pos` via real `use_item_on` (vanilla right-click dispatch on
        /// `BlockBasicMultiblock` -> `CasingPart::on_activate` -> `open_gui`) and binds it via
        /// `player_container_open`, returning `(MenuRef, initial data words)`.
        fn open_menu_at(
            &mut self,
            player: PlayerRef,
            pos: [i32; 3],
            expected_menu: &str,
        ) -> (MenuRef, Vec<i32>) {
            let res = self.click_block_with_item(player, pos);
            assert_eq!(
                res,
                Some(InteractionResult::SuccessServer),
                "opening {expected_menu} at {pos:?} must succeed"
            );
            self.bind_opened_menu(player, pos, expected_menu)
        }

        fn bind_opened_menu(
            &mut self,
            player: PlayerRef,
            pos: [i32; 3],
            expected_menu: &str,
        ) -> (MenuRef, Vec<i32>) {
            let menu = player
                .container_menu(&self.host)
                .expect("menu opened for player");
            let opened = self
                .host
                .fake
                .menus
                .for_player(player)
                .expect("fake opened menu");
            assert_eq!(
                opened.pos,
                Some(pos),
                "opened menu pos must match clicked casing"
            );
            let data = opened.data.clone();
            mod_api::dispatch_player_container_open(
                &mut self.host,
                player.uuid(),
                "Tester",
                "minecraft:overworld",
                expected_menu,
                Some(pos),
                Some(menu),
            );
            (menu, data)
        }

        fn menu_is_still_valid(&self, player: PlayerRef, menu_id: &str, pos: [i32; 3]) -> bool {
            let mut valid = true;
            mod_api::dispatch_menu_still_valid(
                &ServerLoop,
                player.uuid(),
                menu_id,
                Some(pos),
                [0.0, 0.0, 0.0],
                None,
                &mut valid,
            );
            valid
        }

        /// Saves all multiblock caches + every block entity's NBT, stops the server (clearing ALL
        /// in-memory multiblock state), restarts the server, and reloads every block entity from
        /// its saved NBT + persisted level cache attachment.
        fn save_restart_and_reload(&mut self) -> HashMap<[i32; 3], SavedBlockSnapshot> {
            // Flush caches to the level attachment (`world_save_start`).
            mod_api::dispatch_world_save_start(&mut self.host, true);

            // Save every resident block entity via `dispatch_block_entity_save_additional`.
            let mut saved_blocks = HashMap::new();
            let entries: Vec<_> = self
                .placed
                .iter()
                .map(|(&pos, &(id, state, entity))| (pos, id, state, entity))
                .collect();
            for (pos, id, state, entity) in entries {
                let kind = entity.kind(&self.host.fake).expect("BE type kind");
                let mut tag = Compound::new();
                mod_api::dispatch_block_entity_save_additional(
                    &self.host.level_host(),
                    kind,
                    entity,
                    pos,
                    self.level,
                    &mut tag,
                );
                // `TileEntityMultiblock.java:320-329`: casings must NOT write engine `Items` rows.
                assert!(
                    !tag.contains_key(&JavaString::from("Items")),
                    "{id} at {pos:?} must not duplicate Items on disk"
                );
                let live_state = self
                    .host
                    .block_states_at
                    .get(&(self.level, pos))
                    .copied()
                    .unwrap_or(state);
                let props: Vec<(String, String)> = self
                    .host
                    .state_properties
                    .get(&live_state)
                    .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                    .unwrap_or_default();
                let ordinal = live_state.ordinal();
                saved_blocks.insert(pos, (id, props, ordinal, tag));
            }

            // Capture persisted level cache attachment before teardown.
            let cache_key =
                mod_api::testing::attachment_key::<Compound>("mekanism", "multiblock_caches");
            let saved_cache_tag = self
                .level
                .get_existing_attachment(&mut self.host, &cache_key, |t| t.cloned())
                .expect("read saved multiblock_caches attachment")
                .expect("world_save_start must publish non-empty multiblock_caches");
            assert!(
                !saved_cache_tag.is_empty(),
                "persisted multiblock_caches attachment must not be empty"
            );

            // Tear down server completely (clears LEVELS, menus, ports, registry).
            mod_api::dispatch_server_stopped(&mut self.host, false);
            for pos in self.placed.keys().copied().collect::<Vec<_>>() {
                self.host
                    .fake
                    .level
                    .remove_block_entity(pos)
                    .expect("clear old BE");
            }
            self.placed.clear();

            // Fresh server start & restore level attachment from disk snapshot.
            mod_api::dispatch_server_started(&mut self.host, false);
            self.level
                .set_attachment(&mut self.host, &cache_key, saved_cache_tag)
                .expect("restore saved multiblock_caches attachment");

            // Reload every block entity from saved NBT.
            let mut positions: Vec<[i32; 3]> = saved_blocks.keys().copied().collect();
            positions.sort();
            for pos in positions {
                let (id, ref props, ordinal, ref tag) = saved_blocks[&pos];
                let prop_refs: Vec<(&str, &str)> = props
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                self.place_be_with_props(pos, id, &prop_refs, ordinal, tag.clone());
            }
            saved_blocks
        }

        fn fill_air(&mut self, origin: [i32; 3], dims: [i32; 3]) {
            let [ox, oy, oz] = origin;
            let [w, h, d] = dims;
            for dx in -1..=w {
                for dy in -1..=h {
                    for dz in -1..=d {
                        let pos = [ox + dx, oy + dy, oz + dz];
                        self.host
                            .block_states_at
                            .entry((self.level, pos))
                            .or_insert(self.air_state);
                    }
                }
            }
        }

        fn build_dynamic_tank(&mut self, origin: [i32; 3]) -> ([i32; 3], [i32; 3], [i32; 3]) {
            self.fill_air(origin, [3, 3, 3]);
            let [ox, oy, oz] = origin;
            let valve_pos = [ox + 1, oy + 1, oz + 2];
            let open_pos = [ox + 1, oy + 1, oz];
            let break_pos = [ox, oy + 1, oz + 1];
            for dx in 0..3 {
                for dy in 0..3 {
                    for dz in 0..3 {
                        if dx == 1 && dy == 1 && dz == 1 {
                            continue;
                        }
                        let pos = [ox + dx, oy + dy, oz + dz];
                        let id = if pos == valve_pos {
                            "mekanism:dynamic_valve"
                        } else {
                            "mekanism:dynamic_tank"
                        };
                        self.place_be(pos, id, Compound::new());
                    }
                }
            }
            (valve_pos, open_pos, break_pos)
        }

        fn build_boiler(&mut self, origin: [i32; 3]) -> ([i32; 3], [i32; 3], [i32; 3]) {
            self.fill_air(origin, [3, 5, 3]);
            let [ox, oy, oz] = origin;
            let valve_pos = [ox + 1, oy + 1, oz + 2];
            let open_pos = [ox + 1, oy + 1, oz];
            let break_pos = [ox, oy + 1, oz + 1];
            for dx in 0..3 {
                for dy in 0..5 {
                    for dz in 0..3 {
                        let on_shell =
                            dx == 0 || dx == 2 || dy == 0 || dy == 4 || dz == 0 || dz == 2;
                        let pos = [ox + dx, oy + dy, oz + dz];
                        if on_shell {
                            if pos == valve_pos {
                                self.place_be_with_props(
                                    pos,
                                    "mekanism:boiler_valve",
                                    &[("mode", "input")],
                                    0,
                                    Compound::new(),
                                );
                            } else {
                                self.place_be(pos, "mekanism:boiler_casing", Compound::new());
                            }
                        } else if dy == 1 {
                            self.place_be_with_props(
                                pos,
                                "mekanism:superheating_element",
                                &[("active", "false")],
                                0,
                                Compound::new(),
                            );
                        } else if dy == 2 {
                            self.place_be(pos, "mekanism:pressure_disperser", Compound::new());
                        }
                    }
                }
            }
            (valve_pos, open_pos, break_pos)
        }

        fn build_matrix(&mut self, origin: [i32; 3]) -> ([i32; 3], [i32; 3], [i32; 3], [i32; 3]) {
            self.fill_air(origin, [4, 3, 3]);
            let [ox, oy, oz] = origin;
            let port_pos = [ox + 1, oy + 1, oz + 2];
            let open_pos = [ox + 2, oy + 1, oz];
            let cell_pos = [ox + 1, oy + 1, oz + 1];
            let provider_pos = [ox + 2, oy + 1, oz + 1];
            let break_pos = [ox, oy + 1, oz + 1];
            for dx in 0..4 {
                for dy in 0..3 {
                    for dz in 0..3 {
                        let on_shell =
                            dx == 0 || dx == 3 || dy == 0 || dy == 2 || dz == 0 || dz == 2;
                        let pos = [ox + dx, oy + dy, oz + dz];
                        if on_shell {
                            if pos == port_pos {
                                self.place_be_with_props(
                                    pos,
                                    "mekanism:induction_port",
                                    &[("active", "false")],
                                    0,
                                    Compound::new(),
                                );
                            } else {
                                self.place_be(pos, "mekanism:induction_casing", Compound::new());
                            }
                        } else if pos == cell_pos {
                            self.place_be(pos, "mekanism:basic_induction_cell", Compound::new());
                        } else if pos == provider_pos {
                            self.place_be(
                                pos,
                                "mekanism:basic_induction_provider",
                                Compound::new(),
                            );
                        }
                    }
                }
            }
            (port_pos, open_pos, break_pos, cell_pos)
        }

        fn build_evaporation(
            &mut self,
            origin: [i32; 3],
        ) -> ([i32; 3], [i32; 3], [i32; 3], [i32; 3]) {
            self.fill_air(origin, [4, 3, 4]);
            let [ox, oy, oz] = origin;
            let valve_pos = [ox + 1, oy + 1, oz + 3];
            let controller_pos = [ox + 1, oy + 1, oz];
            let wall_pos = [ox + 2, oy + 1, oz];
            let break_pos = [ox, oy + 1, oz + 1];
            for dx in 0..4 {
                for dy in 0..3 {
                    for dz in 0..4 {
                        let on_wall = dx == 0 || dx == 3 || dz == 0 || dz == 3;
                        if dy > 0 && !on_wall {
                            continue;
                        }
                        let pos = [ox + dx, oy + dy, oz + dz];
                        if pos == controller_pos {
                            self.place_be_with_props(
                                pos,
                                "mekanism:thermal_evaporation_controller",
                                &[("active", "false")],
                                0,
                                Compound::new(),
                            );
                        } else if pos == valve_pos {
                            self.place_be(
                                pos,
                                "mekanism:thermal_evaporation_valve",
                                Compound::new(),
                            );
                        } else {
                            self.place_be(
                                pos,
                                "mekanism:thermal_evaporation_block",
                                Compound::new(),
                            );
                        }
                    }
                }
            }
            (valve_pos, controller_pos, wall_pos, break_pos)
        }

        fn build_sps(&mut self, origin: [i32; 3]) -> ([i32; 3], [i32; 3], [i32; 3], [i32; 3]) {
            self.fill_air(origin, [7, 7, 7]);
            let [ox, oy, oz] = origin;
            let port_pos = [ox + 3, oy + 3, oz + 6];
            let coil_pos = [ox + 3, oy + 3, oz + 5];
            let open_pos = [ox + 3, oy + 3, oz];
            let break_pos = [ox, oy + 3, oz + 3];
            for dx in 0..7 {
                for dy in 0..7 {
                    for dz in 0..7 {
                        let on_wall =
                            dx == 0 || dx == 6 || dy == 0 || dy == 6 || dz == 0 || dz == 6;
                        if !on_wall {
                            continue;
                        }
                        let req = if dx == 0 || dx == 6 {
                            ALLOWED_GRID[dz as usize][dy as usize]
                        } else if dy == 0 || dy == 6 {
                            ALLOWED_GRID[dx as usize][dz as usize]
                        } else {
                            ALLOWED_GRID[dx as usize][dy as usize]
                        };
                        if req == 0 {
                            continue;
                        }
                        let pos = [ox + dx, oy + dy, oz + dz];
                        if pos == port_pos {
                            self.place_be_with_props(
                                pos,
                                "mekanism:sps_port",
                                &[("active", "false")],
                                0,
                                Compound::new(),
                            );
                        } else {
                            self.place_be(pos, "mekanism:sps_casing", Compound::new());
                        }
                    }
                }
            }
            self.place_be(coil_pos, "mekanism:supercharged_coil", Compound::new());
            (port_pos, open_pos, break_pos, coil_pos)
        }
    }

    #[test]
    fn observer_hooks_construct_and_plans_match_all_five_core_structures() {
        let _hooks = hooks();
        assert_eq!(PLANS.len(), 5);
        for plan in &PLANS {
            let (_, json_src) = MENU_JSONS
                .iter()
                .find(|(id, _)| *id == plan.menu_id)
                .unwrap_or_else(|| panic!("missing menu json for {}", plan.menu_id));
            let parsed: serde_json::Value = serde_json::from_str(json_src).unwrap();
            assert_eq!(
                parsed["slots"].as_u64().unwrap() as usize,
                plan.expected_slots,
                "{}: slots mismatch",
                plan.case_name
            );
        }
    }

    /// 1. **Dynamic Tank** (`TankMultiblockData.java:51-55, 147-152`, `TileEntityDynamicTank.java:32-47`,
    ///    `ItemGaugeDropper.java:28-35`):
    ///    form 3×3×3 via real blocks -> valve FLUIDS abort + commit -> open different casing ->
    ///    verify 13 tracked words -> Gauge Dropper pickup (16,000 mB) & pour back (exact
    ///    conservation) -> cross-kind chemical refusal -> restart/reopen from saved cache ->
    ///    break casing & verify stale valve handle + open menu refuse -> reform & verify conservation.
    #[test]
    fn dynamic_tank_form_valve_io_other_casing_gauge_dropper_reopen_break_reform() {
        CoreHarness::run(|h| {
            let origin = [0, 64, 0];
            let (valve_pos, open_pos, break_pos) = h.build_dynamic_tank(origin);
            h.tick_n(5);

            let formed = multiblocks::formed_data(
                &h.host,
                h.level,
                from_array(open_pos),
                MekanismMultiblocks::TANK,
            )
            .expect("3x3x3 dynamic tank must form");
            let tank_cap = {
                let guard = formed.lock().unwrap();
                let tank = guard.as_any().downcast_ref::<TankMultiblockData>().unwrap();
                tank.fluid_tank().capacity_as_long(&h.host, None)
            };
            // 27 blocks * 16,000,000 mB/block (`GeneralConfig.java:165`).
            assert_eq!(tank_cap, 432_000_000);

            // Write fluid through the valve capability: aborted tx then committed tx.
            let water = water_resource(&h.host);
            let valve = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_pos, Some(Direction::South))
                .expect("dynamic_valve FLUIDS capability");
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                let inserted = valve.insert(host, tx, &water, 4_000).unwrap();
                assert_eq!(inserted, 4_000);
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(valve.amount(&mut h.host, 0), 0, "aborted write rolled back");

            let committed = h
                .host
                .transaction(|host, tx| -> Result<u32, String> {
                    valve
                        .insert(host, tx, &water, TANK_WATER_SEED)
                        .map_err(|e| format!("{e:?}"))
                })
                .expect("commit 25,000 mB water");
            assert_eq!(committed, TANK_WATER_SEED);

            // Open menu on a DIFFERENT casing (`open_pos != valve_pos`) and verify all 13 words.
            let player = h.join_player(7401, 1, [1.5, 65.0, -1.5]);
            let (_, data) = h.open_menu_at(player, open_pos, "mekanism:dynamic_tank");
            assert_eq!(data.len(), 13);
            assert_eq!(data[0], 27, "volume = 3*3*3");
            assert_eq!(&data[1..4], &origin, "min_pos");
            assert_eq!(&data[4..7], &[2, 66, 2], "max_pos");
            assert_eq!(data[7], 1, "formed = 1");
            assert_eq!(decode_i64(&data, 8), i64::from(TANK_WATER_SEED));
            assert_eq!(decode_i64(&data, 10), 0, "chemical tank empty");
            assert_eq!(data[12], 0, "edit_mode = BOTH");

            // Gauge Dropper interaction on formed Dynamic Tank (`TileEntityDynamicTank.java:32-47`,
            // `ItemGaugeDropper.java:28-35`, P52/P44):
            // 1) Right-click formed tank holding empty `mekanism:gauge_dropper` -> picks up 16,000 mB.
            let dropper_key = h
                .host
                .item_key(&Identifier::parse("mekanism:gauge_dropper").unwrap())
                .expect("gauge_dropper item key");
            let dropper_stack = ItemStack::new(dropper_key, 1).expect("dropper stack");
            h.host
                .fake
                .players
                .get_mut(player.uuid())
                .unwrap()
                .slots
                .insert(0, dropper_stack);
            assert_eq!(
                h.click_block_with_item(player, open_pos),
                Some(InteractionResult::SuccessServer),
                "gauge dropper pickup on formed tank commits"
            );
            assert_eq!(
                valve.amount(&mut h.host, 0),
                i64::from(TANK_WATER_SEED - 16_000),
                "tank lost exactly 16,000 mB to gauge dropper"
            );
            let hand_place = ItemPlace::PlayerHand {
                player: player.uuid(),
                hand: Hand::Main,
            };
            let dropper_fluid = hand_place
                .capability(&mut h.host, &ITEM_FLUIDS)
                .expect("gauge dropper ITEM_FLUIDS");
            assert_eq!(
                dropper_fluid.amount(&mut h.host, 0),
                16_000,
                "gauge dropper holds 16,000 mB water"
            );

            // 2) A water-filled gauge dropper refuses chemical insertion (`ItemGaugeDropper.java:28-35`).
            let dropper_chem = hand_place
                .capability(&mut h.host, &ITEM_CHEMICALS)
                .expect("gauge dropper ITEM_CHEMICALS");
            let hydrogen = chemical_resource("mekanism:hydrogen");
            let cross_kind = h
                .host
                .transaction(|host, tx| -> Result<u32, String> {
                    dropper_chem
                        .insert(host, tx, &hydrogen, 1_000)
                        .map_err(|e| format!("{e:?}"))
                })
                .expect("cross-kind check returns Ok(0)");
            assert_eq!(cross_kind, 0, "water-filled dropper refuses chemical");
            assert_eq!(dropper_fluid.amount(&mut h.host, 0), 16_000);

            // 3) Right-click again with filled dropper after draining remaining 9,000 mB to empty
            //    the tank, then pour the dropper's 16,000 mB back into the empty tank!
            let drained = h
                .host
                .transaction(|host, tx| -> Result<u32, String> {
                    valve
                        .extract(host, tx, &water, 9_000)
                        .map_err(|e| format!("{e:?}"))
                })
                .unwrap();
            assert_eq!(drained, 9_000);
            assert_eq!(valve.amount(&mut h.host, 0), 0);
            assert_eq!(
                h.click_block_with_item(player, open_pos),
                Some(InteractionResult::SuccessServer),
                "gauge dropper pours 16,000 mB back into empty formed tank"
            );
            assert_eq!(valve.amount(&mut h.host, 0), 16_000);
            assert_eq!(dropper_fluid.amount(&mut h.host, 0), 0);

            // Restore the 9,000 mB so total is 25,000 mB again, then restart & reopen from saved cache.
            h.host
                .transaction(|host, tx| -> Result<(), String> {
                    let n = valve
                        .insert(host, tx, &water, 9_000)
                        .map_err(|e| format!("{e:?}"))?;
                    assert_eq!(n, 9_000);
                    Ok(())
                })
                .unwrap();
            h.tick();

            let saved = h.save_restart_and_reload();
            assert!(
                saved
                    .values()
                    .any(|(_, _, _, tag)| tag.contains_key(&JavaString::from("inventory_id"))),
                "controller saved inventory_id"
            );
            h.tick_n(5);

            // Clear main hand before reopening menu so right-click opens GUI rather than dropper.
            h.host
                .fake
                .players
                .get_mut(player.uuid())
                .unwrap()
                .slots
                .remove(&0);
            // Reopen menu on another casing after restart without reseeding.
            let (_, reopened_data) = h.open_menu_at(player, open_pos, "mekanism:dynamic_tank");
            assert_eq!(
                decode_i64(&reopened_data, 8),
                i64::from(TANK_WATER_SEED),
                "25,000 mB water conserved across restart/reopen"
            );

            // Acquire live valve handle, break a casing, verify stale handle & open menu refuse.
            let live_valve = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_pos, Some(Direction::South))
                .expect("reopened valve FLUIDS");
            assert_eq!(
                live_valve.amount(&mut h.host, 0),
                i64::from(TANK_WATER_SEED)
            );

            h.remove_be(break_pos);
            h.tick();
            assert_eq!(
                live_valve.size(&mut h.host),
                0,
                "stale valve handle loses tank access after break"
            );
            let stale_write = h.host.transaction(|host, tx| -> Result<u32, String> {
                live_valve
                    .insert(host, tx, &water, 1_000)
                    .map_err(|e| format!("{e:?}"))
            });
            assert!(
                matches!(stale_write, Err(TransactionError::Aborted(_))),
                "stale valve handle write refuses cleanly: {stale_write:?}"
            );
            assert!(
                !h.menu_is_still_valid(player, "mekanism:dynamic_tank", open_pos),
                "open tank menu invalidates when structure breaks"
            );

            // Reform by replacing the broken casing and verify exact conservation.
            h.place_be(break_pos, "mekanism:dynamic_tank", Compound::new());
            h.tick_n(5);
            let reformed_valve = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_pos, Some(Direction::South))
                .expect("reformed valve FLUIDS");
            assert_eq!(
                reformed_valve.amount(&mut h.host, 0),
                i64::from(TANK_WATER_SEED),
                "water count conserved across break and reform"
            );
        });
    }

    /// 2. **Thermoelectric Boiler** (`BoilerValidator.java:55-85, 122-151`,
    ///    `MekanismContainerTypes.java:161, 167`):
    ///    form 3×5×3 boiler -> valve FLUIDS + casing HEAT abort & commit -> open main menu on
    ///    different casing (27 words) -> restart/reopen -> open `boiler_stats` tab -> break casing
    ///    & stale binding refusal -> reform & conservation.
    #[test]
    fn boiler_form_valve_io_stats_reopen_break_reform() {
        CoreHarness::run(|h| {
            let origin = [10, 64, 0];
            let (valve_pos, open_pos, break_pos) = h.build_boiler(origin);
            h.tick_n(5);

            let formed = multiblocks::formed_data(
                &h.host,
                h.level,
                from_array(open_pos),
                MekanismMultiblocks::BOILER,
            )
            .expect("3x5x3 boiler must form");
            let boiler_dims = {
                let guard = formed.lock().unwrap();
                let boiler = guard
                    .as_any()
                    .downcast_ref::<BoilerMultiblockData>()
                    .unwrap();
                (
                    boiler.water_volume(),
                    boiler.steam_volume(),
                    boiler.superheating_elements,
                )
            };
            assert_eq!(boiler_dims, (17, 18, 1));

            let water = water_resource(&h.host);
            let valve = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_pos, Some(Direction::South))
                .expect("boiler_valve FLUIDS capability");
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(valve.insert(host, tx, &water, 3_000).unwrap(), 3_000);
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(valve.amount(&mut h.host, 0), 0);

            let moved = h
                .host
                .transaction(|host, tx| -> Result<u32, String> {
                    valve
                        .insert(host, tx, &water, BOILER_WATER_SEED)
                        .map_err(|e| format!("{e:?}"))
                })
                .unwrap();
            assert_eq!(moved, BOILER_WATER_SEED);

            let heat = h
                .level
                .capability(&mut h.host, &HEAT, open_pos, Some(Direction::North))
                .expect("boiler_casing HEAT capability");
            h.host
                .transaction(|host, tx| -> Result<(), String> {
                    heat.handle_heat(host, 50_000.0, tx)
                        .map_err(|e| format!("{e:?}"))
                })
                .unwrap();

            // Open main menu on a DIFFERENT casing (`open_pos != valve_pos`).
            let player = h.join_player(7402, 2, [11.5, 65.0, -1.5]);
            let (_, main_data) = h.open_menu_at(player, open_pos, "mekanism:thermoelectric_boiler");
            assert_eq!(main_data.len(), 27);
            assert_eq!(main_data[0], 45, "volume = 3*5*3");
            assert_eq!(main_data[7], 1, "formed = 1");
            assert_eq!(decode_i64(&main_data, 14), i64::from(BOILER_WATER_SEED));
            assert_eq!(
                &main_data[20..23],
                &[1, 17, 18],
                "heaters, water_vol, steam_vol"
            );

            // Restart/reopen from saved cache.
            h.tick();
            h.save_restart_and_reload();
            h.tick_n(5);

            // Open stats menu (`boiler_stats`, `MekanismContainerTypes.java:167`) on a different casing.
            let tile = h.host.block_entity(h.level, open_pos).unwrap();
            assert!(
                multiblocks::open_casing_tab(
                    &mut h.host,
                    player,
                    tile,
                    ClickedTileButton::TabStats
                ),
                "opening boiler_stats tab on formed casing succeeds"
            );
            let (_, stats_data) = h.bind_opened_menu(player, open_pos, "mekanism:boiler_stats");
            assert_eq!(stats_data.len(), 27);
            assert_eq!(
                decode_i64(&stats_data, 14),
                i64::from(BOILER_WATER_SEED),
                "boiler water conserved across restart and visible in stats menu"
            );
            assert_eq!(&stats_data[20..23], &[1, 17, 18]);

            // Break casing -> stale valve handle & open stats menu refuse cleanly.
            let live_valve = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_pos, Some(Direction::South))
                .expect("reopened boiler valve FLUIDS");
            h.remove_be(break_pos);
            h.tick();
            assert_eq!(live_valve.size(&mut h.host), 0);
            let stale_write = h.host.transaction(|host, tx| -> Result<u32, String> {
                live_valve
                    .insert(host, tx, &water, 500)
                    .map_err(|e| format!("{e:?}"))
            });
            assert!(matches!(stale_write, Err(TransactionError::Aborted(_))));
            assert!(!h.menu_is_still_valid(player, "mekanism:boiler_stats", open_pos));
            assert!(
                !multiblocks::open_casing_tab(
                    &mut h.host,
                    player,
                    tile,
                    ClickedTileButton::TabStats
                ),
                "unformed boiler refuses stats tab open"
            );

            // Reform and verify water conservation.
            h.place_be(break_pos, "mekanism:boiler_casing", Compound::new());
            h.tick_n(5);
            let reformed_valve = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_pos, Some(Direction::South))
                .expect("reformed boiler valve");
            assert_eq!(
                reformed_valve.amount(&mut h.host, 0),
                i64::from(BOILER_WATER_SEED)
            );
        });
    }

    /// 3. **Induction Matrix** (`MatrixValidator.java:38-72`, `MatrixMultiblockData.java:35-52`,
    ///    `MekanismContainerTypes.java:160, 168`):
    ///    form 4×3×3 matrix (1 basic cell + 1 basic provider) -> port ENERGY + ITEMS abort &
    ///    commit -> open main menu on different casing (16 words, 2 slots) -> restart/reopen ->
    ///    open `matrix_stats` tab (20 words: storage cap, transfer cap, 1 provider, 1 cell) ->
    ///    break casing & stale binding refusal -> reform & energy/item conservation.
    #[test]
    fn matrix_form_port_io_stats_reopen_break_reform() {
        CoreHarness::run(|h| {
            let origin = [20, 64, 0];
            let (port_pos, open_pos, break_pos, cell_pos) = h.build_matrix(origin);
            h.tick_n(5);

            let formed = multiblocks::formed_data(
                &h.host,
                h.level,
                from_array(open_pos),
                MekanismMultiblocks::MATRIX,
            )
            .expect("4x3x3 induction matrix must form");
            let matrix_caps = {
                let guard = formed.lock().unwrap();
                let matrix = guard
                    .as_any()
                    .downcast_ref::<MatrixMultiblockData>()
                    .unwrap();
                (matrix.storage_cap(), matrix.transfer_cap())
            };
            assert_eq!(matrix_caps, (8_000_000_000, 256_000));

            // Port ENERGY write: aborted tx rollback + committed tx.
            let port_energy = h
                .level
                .capability(&mut h.host, &ENERGY, port_pos, Some(Direction::South))
                .expect("induction_port ENERGY capability");
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(port_energy.insert(host, tx, 9_999).unwrap(), 9_999);
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(port_energy.amount(&mut h.host), 0);

            let moved = h
                .host
                .transaction(|host, tx| -> Result<u32, String> {
                    port_energy
                        .insert(host, tx, MATRIX_ENERGY_SEED)
                        .map_err(|e| format!("{e:?}"))
                })
                .unwrap();
            assert_eq!(moved, MATRIX_ENERGY_SEED);

            // Tick once so queued input flushes into the physical `basic_induction_cell`.
            h.tick();

            // Open main menu on a DIFFERENT casing (`open_pos != port_pos`).
            let player = h.join_player(7403, 3, [22.5, 65.0, -1.5]);
            let (main_menu, main_data) =
                h.open_menu_at(player, open_pos, "mekanism:induction_matrix");
            assert_eq!(main_data.len(), 16);
            assert_eq!(main_data[0], 36, "volume = 4*3*3");
            assert_eq!(main_data[7], 1, "formed = 1");
            assert_eq!(decode_i64(&main_data, 12), i64::from(MATRIX_ENERGY_SEED));
            assert_eq!(decode_i64(&main_data, 14), 8_000_000_000);
            assert!(
                main_menu.slot_backing(&h.host, 0).is_some()
                    && main_menu.slot_backing(&h.host, 1).is_some(),
                "matrix main menu backs both energy slots"
            );

            // Open `matrix_stats` tab (`MekanismContainerTypes.java:168`, 20 data slots) on the
            // formed casing before teardown.
            let tile = h.host.block_entity(h.level, open_pos).unwrap();
            assert!(
                multiblocks::open_casing_tab(
                    &mut h.host,
                    player,
                    tile,
                    ClickedTileButton::TabStats
                ),
                "opening matrix_stats tab on formed casing succeeds"
            );
            let (_, stats_data) = h.bind_opened_menu(player, open_pos, "mekanism:matrix_stats");
            assert_eq!(stats_data.len(), 20);
            assert_eq!(decode_i64(&stats_data, 12), i64::from(MATRIX_ENERGY_SEED));
            assert_eq!(decode_i64(&stats_data, 14), 8_000_000_000);
            assert_eq!(decode_i64(&stats_data, 16), 256_000);
            assert_eq!(stats_data[18], 1, "1 provider");
            assert_eq!(stats_data[19], 1, "1 cell");

            // Save world (`world_save_start` + `block_entity_save_additional`): the induction cell
            // persists `energy_container = { stored: MATRIX_ENERGY_SEED }`, and casings do not
            // write `Items` (`TileEntityMultiblock.java:320-329`).
            mod_api::dispatch_world_save_start(&mut h.host, true);
            let cell_entity = h.host.block_entity(h.level, cell_pos).unwrap();
            let cell_kind = cell_entity.kind(&h.host.fake).unwrap();
            let mut cell_tag = Compound::new();
            mod_api::dispatch_block_entity_save_additional(
                &h.host.level_host(),
                cell_kind,
                cell_entity,
                cell_pos,
                h.level,
                &mut cell_tag,
            );
            assert!(
                !cell_tag.contains_key(&JavaString::from("Items")),
                "basic_induction_cell must not duplicate Items on disk"
            );
            let Some(Tag::Compound(ec)) = cell_tag.get(&JavaString::from("energy_container"))
            else {
                panic!("basic_induction_cell must persist energy_container compound: {cell_tag:?}");
            };
            assert_eq!(
                ec.get(&JavaString::from("stored")),
                Some(&Tag::Long(i64::from(MATRIX_ENERGY_SEED))),
                "persisted induction cell energy_container.stored must match seeded Joules"
            );

            // Break casing -> stale ENERGY & ITEMS port handles and open stats menu refuse cleanly.
            let live_energy = h
                .level
                .capability(&mut h.host, &ENERGY, port_pos, Some(Direction::South))
                .expect("formed port ENERGY");
            let live_items = h
                .level
                .capability(&mut h.host, &ITEMS, port_pos, Some(Direction::South))
                .expect("formed port ITEMS");
            assert_eq!(live_items.size(&mut h.host), 2);

            h.remove_be(break_pos);
            h.tick();
            assert_eq!(live_energy.amount(&mut h.host), 0);
            let stale_energy = h.host.transaction(|host, tx| -> Result<u32, String> {
                live_energy
                    .insert(host, tx, 1_000)
                    .map_err(|e| format!("{e:?}"))
            });
            assert!(matches!(stale_energy, Err(TransactionError::Aborted(_))));
            assert_eq!(live_items.size(&mut h.host), 0);
            assert!(!h.menu_is_still_valid(player, "mekanism:matrix_stats", open_pos));
        });
    }

    /// 3b. **Induction Matrix restart/reopen & break/reform conservation regression**
    ///     (`MatrixMultiblockData.java:59-89`, `MultiblockData.java:217-222`):
    ///     Currently `#[ignore]`d because `BaseMultiblockCache::{sync_from, apply_to}`
    ///     (`crates/mekanism-multiblock/src/cache.rs:362-368, 407-414`) caches and replays
    ///     `base.energy_container` even though `MatrixMultiblockData::should_cache(Energy)` is
    ///     `false` (`matrix.rs:797-799`) and `MatrixEnergyContainer::set_energy` refuses external
    ///     writes (`matrix.rs:484-490`), aborting reformation whenever a prior matrix cache
    ///     exists. See `docs/gaps/port-p74.md` (`## Coordinator`).
    #[test]
    fn matrix_restart_reopen_and_reform_conservation() {
        CoreHarness::run(|h| {
            let origin = [20, 64, 0];
            let (port_pos, open_pos, break_pos, cell_pos) = h.build_matrix(origin);
            h.tick_n(5);

            let port_energy = h
                .level
                .capability(&mut h.host, &ENERGY, port_pos, Some(Direction::South))
                .expect("induction_port ENERGY capability");
            let moved = h
                .host
                .transaction(|host, tx| -> Result<u32, String> {
                    port_energy
                        .insert(host, tx, MATRIX_ENERGY_SEED)
                        .map_err(|e| format!("{e:?}"))
                })
                .unwrap();
            assert_eq!(moved, MATRIX_ENERGY_SEED);
            h.tick();

            let saved = h.save_restart_and_reload();
            assert!(
                saved[&cell_pos]
                    .3
                    .contains_key(&JavaString::from("energy_container"))
            );
            h.tick_n(5);

            let player = h.join_player(7409, 9, [22.5, 65.0, -1.5]);
            let tile = h.host.block_entity(h.level, open_pos).unwrap();
            assert!(
                multiblocks::open_casing_tab(
                    &mut h.host,
                    player,
                    tile,
                    ClickedTileButton::TabStats
                ),
                "reopened matrix must form and open matrix_stats"
            );
            let (_, stats_data) = h.bind_opened_menu(player, open_pos, "mekanism:matrix_stats");
            assert_eq!(decode_i64(&stats_data, 12), i64::from(MATRIX_ENERGY_SEED));

            h.remove_be(break_pos);
            h.tick();
            assert!(!h.menu_is_still_valid(player, "mekanism:matrix_stats", open_pos));

            h.place_be(break_pos, "mekanism:induction_casing", Compound::new());
            h.tick_n(5);
            let reformed_energy = h
                .level
                .capability(&mut h.host, &ENERGY, port_pos, Some(Direction::South))
                .expect("reformed port ENERGY");
            assert_eq!(
                reformed_energy.amount(&mut h.host),
                i64::from(MATRIX_ENERGY_SEED),
                "matrix energy conserved across restart, break, and reform"
            );
        });
    }

    /// 4. **Thermal Evaporation Plant** (`EvaporationValidator.java:31`,
    ///    `EvaporationMultiblockData.java:90-118, 232-234, 278-284`,
    ///    `MekanismContainerTypes.java:142`):
    ///    duplicate controller refuses formation -> fix & form 4×3×4 -> valve FLUIDS + block HEAT
    ///    abort & commit -> non-controller refuses menu open while controller opens 23-word /
    ///    4-slot menu -> restart/reopen -> break casing & stale handle refusal -> reform &
    ///    conservation.
    #[test]
    fn evaporation_form_valve_io_validator_reopen_break_reform() {
        CoreHarness::run(|h| {
            let origin = [30, 64, 0];
            let (valve_pos, controller_pos, wall_pos, break_pos) = h.build_evaporation(origin);

            // Failed formation: second controller on wall refuses formation (`EvaporationValidator.java:31`).
            h.remove_be(wall_pos);
            h.place_be_with_props(
                wall_pos,
                "mekanism:thermal_evaporation_controller",
                &[("active", "false")],
                0,
                Compound::new(),
            );
            h.tick_n(5);
            assert!(
                multiblocks::formed_data(
                    &h.host,
                    h.level,
                    from_array(controller_pos),
                    MekanismMultiblocks::EVAPORATION,
                )
                .is_none(),
                "evaporation plant with two controllers must refuse formation"
            );

            // Restore wall block -> forms cleanly.
            h.remove_be(wall_pos);
            h.place_be(
                wall_pos,
                "mekanism:thermal_evaporation_block",
                Compound::new(),
            );
            h.tick_n(5);
            let formed = multiblocks::formed_data(
                &h.host,
                h.level,
                from_array(controller_pos),
                MekanismMultiblocks::EVAPORATION,
            )
            .expect("valid 4x3x4 evaporation plant must form");
            let (input_cap, output_cap) = {
                let guard = formed.lock().unwrap();
                let plant = guard
                    .as_any()
                    .downcast_ref::<EvaporationMultiblockData>()
                    .unwrap();
                (
                    plant.input_tank.capacity_as_long(&h.host, None),
                    plant.output_tank.capacity_as_long(&h.host, None),
                )
            };
            // `(volume / 4) * evaporation_fluid_per_tank` = `(48 / 4) * 64_000 = 768_000 mB`
            // (`EvaporationMultiblockData.java:278-284`, `GeneralConfig.java:296, 298`).
            assert_eq!(input_cap, 768_000);
            assert_eq!(output_cap, 10_000);

            // Valve FLUIDS write (abort + commit) + wall HEAT write.
            let water = water_resource(&h.host);
            let valve = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_pos, Some(Direction::South))
                .expect("thermal_evaporation_valve FLUIDS capability");
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(valve.insert(host, tx, &water, 2_500).unwrap(), 2_500);
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(valve.amount(&mut h.host, 0), 0);

            let moved = h
                .host
                .transaction(|host, tx| -> Result<u32, String> {
                    valve
                        .insert(host, tx, &water, EVAP_WATER_SEED)
                        .map_err(|e| format!("{e:?}"))
                })
                .unwrap();
            assert_eq!(moved, EVAP_WATER_SEED);

            let heat = h
                .level
                .capability(&mut h.host, &HEAT, wall_pos, Some(Direction::North))
                .expect("thermal_evaporation_block HEAT capability");
            h.host
                .transaction(|host, tx| -> Result<(), String> {
                    heat.handle_heat(host, 10_000.0, tx)
                        .map_err(|e| format!("{e:?}"))
                })
                .unwrap();

            // Non-controller wall refuses menu open (`EvaporationMultiblockData.java:232-234`);
            // controller opens the 4-slot / 23-word menu.
            let player = h.join_player(7404, 4, [31.5, 65.0, -1.5]);
            let wall_click = h.click_block_with_item(player, wall_pos);
            assert_eq!(
                wall_click,
                Some(InteractionResult::Pass),
                "clicking non-controller evaporation wall must pass without opening menu"
            );
            assert!(
                h.host.fake.menus.for_player(player).is_none(),
                "non-controller evaporation wall must not open a mod menu"
            );
            let (menu, data) = h.open_menu_at(
                player,
                controller_pos,
                "mekanism:thermal_evaporation_controller",
            );
            assert_eq!(data.len(), 23);
            assert_eq!(data[0], 48, "volume = 4*3*4");
            assert_eq!(data[7], 1, "formed = 1");
            assert_eq!(decode_i64(&data, 8), i64::from(EVAP_WATER_SEED));
            for slot in 0..4 {
                assert!(
                    menu.slot_backing(&h.host, slot).is_some(),
                    "slot {slot} backed"
                );
            }

            // Restart/reopen from saved cache. The heated plant actively evaporates water into
            // brine (`evaporating/brine.json`: 10 mB water -> 1 mB brine), so verify exact
            // stoichiometric conservation `input_water + 10 * output_brine == EVAP_WATER_SEED`
            // across both restart/reopen and break/reform.
            h.tick();
            h.save_restart_and_reload();
            h.tick_n(5);
            let (_, reopened_data) = h.open_menu_at(
                player,
                controller_pos,
                "mekanism:thermal_evaporation_controller",
            );
            let reopened_water = decode_i64(&reopened_data, 8);
            let reopened_brine = decode_i64(&reopened_data, 10);
            assert!(
                reopened_brine > 0,
                "heated evaporation plant must produce brine via evaporating/brine recipe"
            );
            assert_eq!(
                reopened_water + 10 * reopened_brine,
                i64::from(EVAP_WATER_SEED),
                "exact water->brine mass conservation across restart/reopen"
            );

            let plan = PLANS
                .iter()
                .find(|p| p.kind == CoreKind::ThermalEvaporation)
                .unwrap();
            assert!(Fixture::default().verify_io(&mut h.host, h.level, valve_pos, plan));

            // Break wall -> stale valve handle & open menu refuse cleanly.
            let live_valve = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_pos, Some(Direction::South))
                .expect("reopened evaporation valve");
            h.remove_be(break_pos);
            h.tick();
            assert_eq!(live_valve.size(&mut h.host), 0);
            let stale_write = h.host.transaction(|host, tx| -> Result<u32, String> {
                live_valve
                    .insert(host, tx, &water, 1_000)
                    .map_err(|e| format!("{e:?}"))
            });
            assert!(matches!(stale_write, Err(TransactionError::Aborted(_))));
            assert!(!h.menu_is_still_valid(
                player,
                "mekanism:thermal_evaporation_controller",
                controller_pos
            ));

            // Reform and verify exact fluid conservation (both input water and output brine).
            h.place_be(
                break_pos,
                "mekanism:thermal_evaporation_block",
                Compound::new(),
            );
            h.tick_n(5);
            let reformed_valve = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_pos, Some(Direction::South))
                .expect("reformed evaporation valve");
            let reformed_water = reformed_valve.amount(&mut h.host, 0);
            let reformed_brine = reformed_valve.amount(&mut h.host, 1);
            assert!(reformed_brine >= reopened_brine);
            assert_eq!(
                reformed_water + 10 * reformed_brine,
                i64::from(EVAP_WATER_SEED),
                "exact water->brine mass conservation across break and reform"
            );
        });
    }

    /// 5. **Supercritical Phase Shifter (SPS)** (`SPSValidator.java:31-99`,
    ///    `SPSMultiblockData.java:62-84, 109`, `MekanismContainerTypes.java:152`):
    ///    disconnected coil refuses formation -> remove bad coil & form 7×7×7 -> port CHEMICALS +
    ///    ENERGY abort & commit -> open menu on different casing (19 words) -> restart/reopen ->
    ///    break casing & stale handle refusal -> reform & conservation.
    #[test]
    fn sps_form_port_io_invalid_coil_reopen_break_reform() {
        CoreHarness::run(|h| {
            let origin = [40, 64, 0];
            let (port_pos, open_pos, break_pos, _coil_pos) = h.build_sps(origin);

            // Failed formation: extra disconnected coil in interior refuses formation (`SPSValidator.java:81-99`).
            let bad_coil = [origin[0] + 3, origin[1] + 3, origin[2] + 3];
            h.place_be(bad_coil, "mekanism:supercharged_coil", Compound::new());
            h.tick_n(5);
            assert!(
                multiblocks::formed_data(
                    &h.host,
                    h.level,
                    from_array(open_pos),
                    MekanismMultiblocks::SPS,
                )
                .is_none(),
                "SPS with disconnected supercharged_coil must refuse formation"
            );

            // Remove disconnected interior coil and trigger formation via casing right-click
            // (`TileEntityMultiblock.java:352-360`, `try_form_and_tell`).
            let player = h.join_player(7405, 5, [43.5, 67.0, -1.5]);
            h.remove_be(bad_coil);
            let _ = h.click_block_with_item(player, open_pos);
            h.tick_n(5);
            let formed = multiblocks::formed_data(
                &h.host,
                h.level,
                from_array(open_pos),
                MekanismMultiblocks::SPS,
            )
            .expect("valid 7x7x7 SPS must form");
            let coils = {
                let guard = formed.lock().unwrap();
                let sps = guard.as_any().downcast_ref::<SpsMultiblockData>().unwrap();
                sps.coils()
            };
            assert_eq!(coils, 1);

            // Port CHEMICALS (`polonium`) + ENERGY writes (abort + commit).
            let polonium = chemical_resource("mekanism:polonium");
            let port_chem = h
                .level
                .capability(&mut h.host, &CHEMICALS, port_pos, Some(Direction::South))
                .expect("sps_port CHEMICALS capability");
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(port_chem.insert(host, tx, &polonium, 500).unwrap(), 500);
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(port_chem.amount(&mut h.host, 0), 0);

            let moved = h
                .host
                .transaction(|host, tx| -> Result<u32, String> {
                    port_chem
                        .insert(host, tx, &polonium, SPS_POLONIUM_SEED)
                        .map_err(|e| format!("{e:?}"))
                })
                .unwrap();
            assert_eq!(moved, SPS_POLONIUM_SEED);

            let port_energy = h
                .level
                .capability(&mut h.host, &ENERGY, port_pos, Some(Direction::South))
                .expect("sps_port ENERGY capability");
            let e_aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(port_energy.insert(host, tx, 250_000).unwrap(), 250_000);
                Err(())
            });
            assert!(matches!(e_aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(port_energy.amount(&mut h.host), 0);

            let e_moved = h
                .host
                .transaction(|host, tx| -> Result<u32, String> {
                    port_energy
                        .insert(host, tx, SPS_ENERGY_SEED)
                        .map_err(|e| format!("{e:?}"))
                })
                .unwrap();
            assert_eq!(e_moved, SPS_ENERGY_SEED);

            // Open menu on a DIFFERENT casing (`open_pos != port_pos`).
            let (_, data) = h.open_menu_at(player, open_pos, "mekanism:sps_casing");
            assert_eq!(data.len(), 19);
            assert_eq!(data[0], 343, "volume = 7*7*7");
            assert_eq!(data[7], 1, "formed = 1");
            assert_eq!(decode_i64(&data, 8), i64::from(SPS_POLONIUM_SEED));
            assert_eq!(
                decode_i64(&data, 10),
                0,
                "no antimatter yet before coil tick"
            );

            // Restart/reopen from saved cache + port `energy_container` NBT.
            let saved = h.save_restart_and_reload();
            assert!(
                saved[&port_pos]
                    .3
                    .contains_key(&JavaString::from("energy_container")),
                "sps_port persisted energy_container"
            );
            h.tick_n(5);
            let (_, reopened_data) = h.open_menu_at(player, open_pos, "mekanism:sps_casing");
            // On the ticks after restart, the port's persisted 1,000,000 J powers the supercharged
            // coil to process 1 mB of polonium (`SPS_ENERGY_PER_INPUT = 1,000,000 J`):
            // `remaining_polonium + input_processed == 2,000` (exact conservation!).
            let remaining_polonium = decode_i64(&reopened_data, 8);
            let processed = i64::from(reopened_data[14]);
            assert_eq!(
                remaining_polonium + processed,
                i64::from(SPS_POLONIUM_SEED),
                "SPS polonium conserved across restart/reopen (remaining={remaining_polonium}, processed={processed})"
            );
            assert!(
                processed >= 1,
                "persisted port energy drove coil processing after restart"
            );

            // Break casing -> stale CHEMICALS handle & open menu refuse cleanly.
            let live_chem = h
                .level
                .capability(&mut h.host, &CHEMICALS, port_pos, Some(Direction::South))
                .expect("reopened sps_port CHEMICALS");
            let expected_after_break = live_chem.amount(&mut h.host, 0);
            assert_eq!(expected_after_break, remaining_polonium);
            h.remove_be(break_pos);
            h.tick();
            assert_eq!(live_chem.size(&mut h.host), 0);
            let stale_write = h.host.transaction(|host, tx| -> Result<u32, String> {
                live_chem
                    .insert(host, tx, &polonium, 100)
                    .map_err(|e| format!("{e:?}"))
            });
            assert!(matches!(stale_write, Err(TransactionError::Aborted(_))));
            assert!(!h.menu_is_still_valid(player, "mekanism:sps_casing", open_pos));

            // Reform and verify polonium conservation.
            h.place_be(break_pos, "mekanism:sps_casing", Compound::new());
            h.tick_n(5);
            let reformed_chem = h
                .level
                .capability(&mut h.host, &CHEMICALS, port_pos, Some(Direction::South))
                .expect("reformed sps_port CHEMICALS");
            assert_eq!(
                reformed_chem.amount(&mut h.host, 0),
                expected_after_break,
                "SPS polonium conserved across break and reform"
            );
        });
    }

    /// 6. **Failed reformation, cache merge & rejected-resource accounting**
    ///    (`FormationProtocol.java:122-149`, `TileEntityMultiblock.java:320-329`):
    ///    - Two separate saved Dynamic Tank caches (each holding items in the output slot: 50 + 30 stone =
    ///      64 kept + 16 rejected; compatible fluids: 10,000 + 7,500 = 17,500 mB kept; incompatible
    ///      fluid/chemical overflow) merge when their controllers form one structure.
    ///    - Production `multiblocks::finish_formation` -> `dispose()` visits online players via
    ///      `LevelRef::visit_online_players` and drops the exact 16-stone rejected stack at the
    ///      nearest eligible player within 25 blocks via `LevelRef::spawn_item`, with zero
    ///      duplicate drops on subsequent save + reform!
    ///    - A failed reformation attempt (broken frame) preserves the saved cache untouched so a
    ///      subsequent valid reform recovers 100% of conserved resources.
    #[test]
    fn failed_reformation_and_merge_reject_accounting() {
        CoreHarness::run(|h| {
            // Build two independent 3×3×3 Dynamic Tanks at distinct origins, seed different items
            // & fluids into each, and save both into `mekanism:multiblock_caches`.
            let origin_a = [60, 64, 0];
            let origin_b = [70, 64, 0];
            let (valve_a, open_a, break_a) = h.build_dynamic_tank(origin_a);
            let (valve_b, open_b, _) = h.build_dynamic_tank(origin_b);
            h.tick_n(5);

            let water = water_resource(&h.host);
            let stone_key = h
                .host
                .item_key(&Identifier::parse("minecraft:stone").unwrap())
                .unwrap();
            let stone_res = ItemResource::of(&ItemStack::new(stone_key, 1).unwrap());

            // Seed Tank A: 10,000 mB water + 50 stone in slot 0.
            let va = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_a, Some(Direction::South))
                .expect("tank A valve");
            h.host
                .transaction(|host, tx| -> Result<(), String> {
                    assert_eq!(va.insert(host, tx, &water, 10_000).unwrap(), 10_000);
                    Ok(())
                })
                .unwrap();
            let data_a = multiblocks::formed_data(
                &h.host,
                h.level,
                from_array(open_a),
                MekanismMultiblocks::TANK,
            )
            .unwrap();
            data_a.lock().unwrap().base().inventory_slots[0]
                .set_contents(LargeResourceStack::of(stone_res.clone(), 50).unwrap(), None)
                .unwrap();

            // Seed Tank B: 7,500 mB water + 30 stone in slot 0.
            let vb = h
                .level
                .capability(&mut h.host, &FLUIDS, valve_b, Some(Direction::South))
                .expect("tank B valve");
            h.host
                .transaction(|host, tx| -> Result<(), String> {
                    assert_eq!(vb.insert(host, tx, &water, 7_500).unwrap(), 7_500);
                    Ok(())
                })
                .unwrap();
            let data_b = multiblocks::formed_data(
                &h.host,
                h.level,
                from_array(open_b),
                MekanismMultiblocks::TANK,
            )
            .unwrap();
            data_b.lock().unwrap().base().inventory_slots[0]
                .set_contents(LargeResourceStack::of(stone_res.clone(), 30).unwrap(), None)
                .unwrap();

            // Stone cannot supply fluid, so try_fill_or_move transfers the entire stack
            // to the output on this tick. Snapshot before asserting to release the data lock.
            let check_tank = |data: &mekanism_multiblock::data::SharedData, water_mb, stones| {
                let (fluid, input, output) = {
                    let guard = data.lock().unwrap();
                    let tank = guard.as_any().downcast_ref::<TankMultiblockData>().unwrap();
                    let slots = &guard.base().inventory_slots;
                    (
                        tank.fluid_tank().as_stack(),
                        slots[0].as_stack(),
                        slots[1].as_stack(),
                    )
                };
                assert_eq!(
                    fluid,
                    LargeResourceStack::of(water.clone(), water_mb).unwrap()
                );
                assert_eq!(input, LargeResourceStack::empty());
                assert_eq!(
                    output,
                    LargeResourceStack::of(stone_res.clone(), stones).unwrap()
                );
            };
            h.tick();
            check_tank(&data_a, 10_000, 50);
            check_tank(&data_b, 7_500, 30);
            mod_api::dispatch_world_save_start(&mut h.host, true);

            // Capture the saved `inventory_id` tags from controller A and controller B.
            let mut tag_a = Compound::new();
            let ctrl_a_entity = h.host.block_entity(h.level, origin_a).unwrap();
            mod_api::dispatch_block_entity_save_additional(
                &h.host.level_host(),
                ctrl_a_entity.kind(&h.host.fake).unwrap(),
                ctrl_a_entity,
                origin_a,
                h.level,
                &mut tag_a,
            );
            let mut tag_b = Compound::new();
            let ctrl_b_entity = h.host.block_entity(h.level, origin_b).unwrap();
            mod_api::dispatch_block_entity_save_additional(
                &h.host.level_host(),
                ctrl_b_entity.kind(&h.host.fake).unwrap(),
                ctrl_b_entity,
                origin_b,
                h.level,
                &mut tag_b,
            );
            assert!(tag_a.contains_key(&JavaString::from("inventory_id")));
            assert!(tag_b.contains_key(&JavaString::from("inventory_id")));
            assert_ne!(
                tag_a.get(&JavaString::from("inventory_id")),
                tag_b.get(&JavaString::from("inventory_id")),
                "distinct tanks carry distinct cache UUIDs"
            );

            // Save level caches, stop & restart server, and place ONE broken 3×3×3 frame carrying
            // BOTH saved controller UUIDs (`tag_a` and `tag_b`) — first with a missing casing
            // (`break_a` absent) to verify failed reformation preserves both caches!
            let cache_key =
                mod_api::testing::attachment_key::<Compound>("mekanism", "multiblock_caches");
            let saved_cache = h
                .level
                .get_existing_attachment(&mut h.host, &cache_key, |t| t.cloned())
                .unwrap()
                .unwrap();

            mod_api::dispatch_server_stopped(&mut h.host, false);
            for pos in h.placed.keys().copied().collect::<Vec<_>>() {
                h.host.fake.level.remove_block_entity(pos).unwrap();
            }
            h.placed.clear();

            mod_api::dispatch_server_started(&mut h.host, false);
            h.level
                .set_attachment(&mut h.host, &cache_key, saved_cache)
                .unwrap();

            // Place an eligible online player 5 blocks away (within Java's 25-block radius,
            // `FormationProtocol.java:126-130`).
            let player_pos = [61.5, 65.0, -4.0];
            let _player = h.join_player(7406, 6, player_pos);

            // Build tank A frame EXCEPT `break_a`, putting `tag_a` on `origin_a` and `tag_b` on
            // `open_a` so reformation must fail first without losing or disposing either cache.
            h.host.block_states_at.clear();
            h.fill_air(origin_a, [3, 3, 3]);
            for dx in 0..3 {
                for dy in 0..3 {
                    for dz in 0..3 {
                        if dx == 1 && dy == 1 && dz == 1 {
                            continue;
                        }
                        let pos = [origin_a[0] + dx, origin_a[1] + dy, origin_a[2] + dz];
                        if pos == break_a {
                            continue;
                        }
                        let (id, nbt) = if pos == valve_a {
                            ("mekanism:dynamic_valve", Compound::new())
                        } else if pos == origin_a {
                            ("mekanism:dynamic_tank", tag_a.clone())
                        } else if pos == open_a {
                            ("mekanism:dynamic_tank", tag_b.clone())
                        } else {
                            ("mekanism:dynamic_tank", Compound::new())
                        };
                        h.place_be(pos, id, nbt);
                    }
                }
            }
            h.tick_n(5);
            assert!(
                multiblocks::formed_data(
                    &h.host,
                    h.level,
                    from_array(open_a),
                    MekanismMultiblocks::TANK,
                )
                .is_none(),
                "incomplete frame refuses reformation"
            );
            assert!(
                h.host.spawned_items.is_empty(),
                "failed reformation must not drop or dispose any cached items"
            );

            // Now complete the frame -> merges both caches (50 + 30 stone = 64 kept + 16 rejected;
            // 10,000 + 7,500 mB water = 17,500 mB conserved) and drops 16 stone at `player_pos`!
            h.place_be(break_a, "mekanism:dynamic_tank", Compound::new());
            h.tick_n(5);

            let merged = multiblocks::formed_data(
                &h.host,
                h.level,
                from_array(open_a),
                MekanismMultiblocks::TANK,
            )
            .expect("completed frame merges both caches and forms");
            check_tank(&merged, 17_500, 64);
            assert_eq!(
                h.host.spawned_items.len(),
                1,
                "exact 16 rejected stones spawned once"
            );
            let (_, drop_pos, _, ref dropped_stack, pickup_delay) = h.host.spawned_items[0];
            assert_eq!(
                drop_pos, player_pos,
                "dropped at nearest player within 25 blocks"
            );
            assert_eq!(dropped_stack.item(), stone_key);
            assert_eq!(dropped_stack.count(), 16);
            assert_eq!(pickup_delay, 0);

            // Verify no duplicate disposal on save, break, and reform!
            h.host.spawned_items.clear();
            h.remove_be(break_a);
            h.tick();
            h.place_be(break_a, "mekanism:dynamic_tank", Compound::new());
            h.tick_n(5);
            assert!(
                h.host.spawned_items.is_empty(),
                "reforming after merge must not re-dispose already-dropped rejects"
            );
            let reformed = multiblocks::formed_data(
                &h.host,
                h.level,
                from_array(open_a),
                MekanismMultiblocks::TANK,
            )
            .unwrap();
            check_tank(&reformed, 17_500, 64);

            // Also verify incompatible fluid rejection in `TankCache::merge`
            // (`FormationProtocol.java:122-149`: rejected fluids create no item drop or radiation).
            let lava_key = h.host.fluid_key("minecraft:lava").unwrap();
            let lava = FluidResource::of(&FluidStack::new(lava_key, 1));
            let tank_water = TankMultiblockData::new(16_000_000);
            tank_water
                .fluid_tank()
                .set_contents(LargeResourceStack::of(water.clone(), 4_000).unwrap(), None)
                .unwrap();
            let tank_lava = TankMultiblockData::new(16_000_000);
            tank_lava
                .fluid_tank()
                .set_contents(LargeResourceStack::of(lava, 1_250).unwrap(), None)
                .unwrap();
            let mut dst = TankCache::new();
            let mut src = TankCache::new();
            let restored_tank = TankMultiblockData::new(16_000_000);
            let mut rejects = RejectContents::default();
            h.host
                .transaction(|host, tx| -> Result<(), String> {
                    dst.sync(&tank_water, host, tx)
                        .map_err(|e| format!("{e}"))?;
                    src.sync(&tank_lava, host, tx).map_err(|e| format!("{e}"))?;
                    dst.merge(&src, &mut rejects, host, tx)
                        .map_err(|e| format!("{e}"))?;
                    dst.apply(&restored_tank, host, tx)
                        .map_err(|e| format!("{e}"))
                })
                .unwrap();
            assert_eq!(restored_tank.fluid_tank().amount_as_long(), 4_000);
            assert_eq!(rejects.rejected_fluids.len(), 1);
            assert_eq!(rejects.rejected_fluids[0].1, 1_250);
            let (drops, dose) = rejects.disposal(&h.host, true).unwrap();
            assert!(drops.is_empty(), "rejected fluid spawns no item drops");
            assert_eq!(dose, 0.0, "rejected fluid emits zero radiation");

            let _ = to_array(from_array(origin_a));
            let _ = MultiblockBlock::Tank;
        });
    }
}
