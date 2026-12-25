// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Unit tests for package B1 (`mekanism-capabilities`) verified against Mekanism 10.8 behaviour
//! and Sunrise's [`FakeHost`] transaction journal.

use crate::TransmissionType;
use crate::capabilities::{
    CHEMICAL_CAP, CHEMICALS, CapabilityCache, ENERGY, ENERGY_CAP, FLUID_CAP, GenericTankSpec, HEAT,
    ITEM_CAP, ITEMS, OffsetCapability, OffsetCapabilityExt, SideConfigCapabilityGate,
};
use crate::energy::{
    BasicEnergyContainer, DigitalMinerTile, DimensionalStabilizerTile,
    ElectroSeparatorEnergyContainer, ElectrolyticSeparatorTile, EnergyAttribute,
    EnergyCubeEnergyContainer, EnergyCubeTierSpec, EnergyCubeTile, MachineEnergyAttribute,
    MachineEnergyContainer, MachineEnergyTile, MinerEnergyContainer, MultiTickProcessing,
    ResistiveHeaterEnergyContainer, StabilizerEnergyContainer, UpgradeAwareTile, UpgradeMaxLookup,
    VariableCapacityEnergyContainer, always_true, calculate_miner_energy_per_tick, internal_only,
    manual_only, not_external,
};
use crate::holder::container::{
    BasicContainerHolder, ContainerHolder, FluidSlotInfo, MekContainerHelper, OverridingHolder,
    ProxiedContainerHolder, QeContainerHolder, ReadOnlyHolder, fluid_slot_parser,
    radioactive_input_tank_predicate,
};
use crate::holder::single::{
    BasicSingleHolder, EnergySlotInfo, OverridingSingleHolder, ProxiedSingleContainerHolder,
    QeEnergyHolder, QeSingleContainerHolder, SingleConfigHolder, SingleContainerHolder,
    energy_slot_parser,
};
use crate::holder::{
    BasicHolder, EntangloporterTile, Holder, HolderError, SideConfigComponent, SideConfigInfo,
    SideConfiguration, SlotInfo,
};
use crate::merged::{CurrentType, MergedTank};
use crate::proxy::{
    AutomatedEnergyHandler, AutomatedResourceHandler, BelowContainerCache, ProxyConfigurable,
    ProxyEnergyHandler, ProxyHeatHandler, ProxyResourceHandler, SidedConfigurable,
};
use crate::resolver::{
    BasicCapabilityResolver, BasicSidedCapabilityResolver, CapabilityHandlerManagerTrait,
    CapabilityResolver, EnergyHandlerManager, HeatHandlerManager, ResourceHandlerManager,
};
use mekanism_api::capabilities::{CONFIGURABLE, Configurable};
use mekanism_api::chemical::{
    AlwaysAllowAttributeValidator, BasicChemicalTank, ChemicalResource, ChemicalTank,
    ids as chem_ids,
};
use mekanism_api::datamaps::chemical::attribute::{ChemicalRadioactivity, set_radiation_enabled};
use mekanism_api::energy::{EnergyContainer, EnergyHandlerAdapter};
use mekanism_api::fluid::FluidTank;
use mekanism_api::heat::{
    AMBIENT_TEMP, DEFAULT_HEAT_CAPACITY, DEFAULT_INVERSE_CONDUCTION, HeatCapacitor, HeatError,
    HeatHandler,
};
use mekanism_api::resource::{
    BasicResourceContainer, LargeResourceStack, MekanismResourceHandler, ResourceContainer,
    ResourceContainerUnwrap,
};
use mekanism_api::tier::BaseTier;
use mekanism_api::transaction::internal_bypass_rate_limit;
use mekanism_api::{AutomationType, RelativeSide, registries, serialization_constants};
use mekanism_config::MekanismConfig;
use mekanism_test_host::TestHost;
use mod_api::prelude::PlayersHost;
use mod_api::testing::FakeHost;
use mod_api::{
    Compound, Direction, EnergyHandler, FluidIdentity, FluidResource, FluidStack, Host,
    HostTransaction, InteractionResult, InvalidTransactionContext, JavaString, LevelRef, PlayerRef,
    ResourceHandler, ServerHost, SnapshotJournal, Tag, TransactionContext, TransactionError,
};
use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Test doubles for machine-side traits (C3 will implement these on TileEntityMekanism)
// ---------------------------------------------------------------------------

struct FakeMachineTile {
    attr: EnergyAttribute,
    ticks_required: Option<AtomicI32>,
    ops_per_tick: AtomicI32,
    speed_upgrades: AtomicU32,
    energy_upgrades: AtomicU32,
    supports_speed: bool,
    supports_energy: bool,
    exponential_speed: bool,
    // ElectroSeparator
    making_hydrogen: AtomicBool,
    baseline_max_ops: i32,
    // DigitalMiner
    level_height: Option<i32>,
    silk_touch: AtomicBool,
    radius: AtomicI32,
    min_y: AtomicI32,
    max_y: AtomicI32,
    // DimensionalStabilizer
    chunks_loaded: AtomicI32,
}

impl FakeMachineTile {
    fn new(usage: i32, base_ticks: i32) -> Self {
        Self {
            attr: EnergyAttribute::constant(usage, base_ticks),
            ticks_required: None,
            ops_per_tick: AtomicI32::new(1),
            speed_upgrades: AtomicU32::new(0),
            energy_upgrades: AtomicU32::new(0),
            supports_speed: true,
            supports_energy: true,
            exponential_speed: false,
            making_hydrogen: AtomicBool::new(false),
            baseline_max_ops: 8,
            level_height: Some(384),
            silk_touch: AtomicBool::new(false),
            radius: AtomicI32::new(10),
            min_y: AtomicI32::new(0),
            max_y: AtomicI32::new(60),
            chunks_loaded: AtomicI32::new(1),
        }
    }
}

impl MultiTickProcessing for FakeMachineTile {
    fn ticks_required(&self) -> i32 {
        self.ticks_required.as_ref().map_or_else(
            || self.attr.base_ticks_required(),
            |t| t.load(Ordering::Relaxed),
        )
    }

    fn operations_per_tick(&self) -> i32 {
        self.ops_per_tick.load(Ordering::Relaxed)
    }
}

impl UpgradeAwareTile for FakeMachineTile {
    fn supports_upgrade(&self, upgrade_id: &str) -> bool {
        match upgrade_id {
            mekanism_api::upgrade::ids::SPEED => self.supports_speed,
            mekanism_api::upgrade::ids::ENERGY => self.supports_energy,
            _ => false,
        }
    }

    fn installed_upgrades(&self, upgrade_id: &str) -> u32 {
        match upgrade_id {
            mekanism_api::upgrade::ids::SPEED => self.speed_upgrades.load(Ordering::Relaxed),
            mekanism_api::upgrade::ids::ENERGY => self.energy_upgrades.load(Ordering::Relaxed),
            _ => 0,
        }
    }

    fn upgrade_info_is_exponential(&self, upgrade_id: &str) -> bool {
        upgrade_id == mekanism_api::upgrade::ids::SPEED && self.exponential_speed
    }
}

impl MachineEnergyTile for FakeMachineTile {
    fn energy_attribute(&self) -> &dyn MachineEnergyAttribute {
        &self.attr
    }

    fn multi_tick_processing(&self) -> Option<&dyn MultiTickProcessing> {
        self.ticks_required
            .is_some()
            .then_some(self as &dyn MultiTickProcessing)
    }
}

impl ElectrolyticSeparatorTile for FakeMachineTile {
    fn is_making_hydrogen(&self) -> bool {
        self.making_hydrogen.load(Ordering::Relaxed)
    }

    fn baseline_max_operations(&self) -> i32 {
        self.baseline_max_ops
    }
}

impl DigitalMinerTile for FakeMachineTile {
    fn level_height(&self) -> Option<i32> {
        self.level_height
    }
    fn silk_touch(&self) -> bool {
        self.silk_touch.load(Ordering::Relaxed)
    }
    fn radius(&self) -> i32 {
        self.radius.load(Ordering::Relaxed)
    }
    fn min_y(&self) -> i32 {
        self.min_y.load(Ordering::Relaxed)
    }
    fn max_y(&self) -> i32 {
        self.max_y.load(Ordering::Relaxed)
    }
}

impl DimensionalStabilizerTile for FakeMachineTile {
    fn chunks_loaded(&self) -> i32 {
        self.chunks_loaded.load(Ordering::Relaxed)
    }
}

struct FakeEnergyCube {
    tier: BaseTier,
    tick: Arc<AtomicI64>,
}

impl EnergyCubeTile for FakeEnergyCube {
    fn tier(&self) -> BaseTier {
        self.tier
    }

    fn game_time(&self) -> i64 {
        self.tick.load(Ordering::Relaxed)
    }
}

#[derive(Clone)]
struct FakeFluidTank(Arc<BasicResourceContainer<FluidResource>>);

impl FakeFluidTank {
    fn new(capacity: i64) -> Self {
        Self(
            BasicResourceContainer::new(
                capacity,
                |_, _| true,
                |_, _| true,
                |_, _| true,
                None,
                None,
                None,
            )
            .unwrap(),
        )
    }
}

impl ResourceContainer<FluidResource> for FakeFluidTank {
    fn as_stack(&self) -> LargeResourceStack<FluidResource> {
        self.0.as_stack()
    }
    fn insert(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, mekanism_api::resource::TransferError> {
        self.0.insert(resource, amount, host, tx, automation_type)
    }
    fn extract(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, mekanism_api::resource::TransferError> {
        self.0.extract(resource, amount, host, tx, automation_type)
    }
    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&FluidResource>) -> i64 {
        self.0.capacity_as_long(host, resource)
    }
    fn is_valid(&self, host: &dyn Host, resource: &FluidResource) -> bool {
        self.0.is_valid(host, resource)
    }
    fn set_contents(
        &self,
        contents: LargeResourceStack<FluidResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.0.set_contents(contents, tx)
    }
}

impl FluidTank for FakeFluidTank {}

struct FakeHeatState {
    heat: Mutex<f64>,
    capacity: f64,
    inv_conduction: f64,
}

#[derive(Clone)]
struct FakeHeatCapacitor(Arc<FakeHeatState>);

impl FakeHeatCapacitor {
    fn new(temp: f64, capacity: f64, inv_conduction: f64) -> Self {
        Self(Arc::new(FakeHeatState {
            heat: Mutex::new(temp * capacity),
            capacity,
            inv_conduction,
        }))
    }
}

impl SnapshotJournal for FakeHeatState {
    type Snapshot = f64;
    fn create_snapshot(&self) -> f64 {
        *self.heat.lock().unwrap()
    }
    fn revert_to_snapshot(&self, snapshot: f64) {
        *self.heat.lock().unwrap() = snapshot;
    }
}

impl HeatHandler for FakeHeatCapacitor {
    fn temperature(&self, _host: &mut dyn ServerHost) -> f64 {
        *self.0.heat.lock().unwrap() / self.0.capacity
    }
    fn inverse_conduction(&self, _host: &mut dyn ServerHost) -> f64 {
        self.0.inv_conduction
    }
    fn heat_capacity(&self, _host: &mut dyn ServerHost) -> f64 {
        self.0.capacity
    }
    fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        transfer: f64,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.0.update_snapshots(host, tx)?;
        *self.0.heat.lock().unwrap() += transfer;
        Ok(())
    }
}

impl HeatCapacitor for FakeHeatCapacitor {
    fn inverse_insulation(&self, _host: &mut dyn ServerHost) -> f64 {
        0.0
    }
    fn heat(&self, _host: &mut dyn ServerHost) -> f64 {
        *self.0.heat.lock().unwrap()
    }
    fn set_heat(
        &self,
        heat: f64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), HeatError> {
        if let Some((host, tx)) = tx {
            self.0.update_snapshots(host, tx)?;
        }
        *self.0.heat.lock().unwrap() = heat;
        Ok(())
    }
    fn set_heat_capacity(
        &self,
        _new_capacity: f64,
        _tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), HeatError> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Energy Container Tests
// ---------------------------------------------------------------------------

#[test]
fn basic_energy_container_transactions_rate_limits_and_clamping() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_listener = Arc::clone(&hits);
    let tick = Arc::new(AtomicI64::new(1));
    let tick_reader = Arc::clone(&tick);

    let container = BasicEnergyContainer::with_rate_limiters(
        5_000_000_000, // > u32::MAX: reads are i64 (#7674), so the whole Java long comes through
        not_external,
        always_true,
        Some(Box::new(internal_bypass_rate_limit(
            move || tick_reader.load(Ordering::Relaxed),
            || 500,
        ))),
        None,
        Some(Arc::new(move || {
            hits_listener.fetch_add(1, Ordering::Relaxed);
        })),
    )
    .unwrap();

    assert!(internal_only(AutomationType::Internal));
    assert!(!internal_only(AutomationType::External));
    assert!(manual_only(AutomationType::Manual));
    assert!(!manual_only(AutomationType::Internal));
    assert!(not_external(AutomationType::Manual));
    assert!(!not_external(AutomationType::External));

    let mut host = FakeHost::new();

    // Aborted transaction rolls back both stored energy and rate limit, and does NOT fire listener.
    let res: Result<(), TransactionError<&str>> = host.transaction(|host, tx| {
        let added = container
            .insert_energy(1_000, host, tx, AutomationType::External)
            .unwrap();
        assert_eq!(added, 500);
        assert_eq!(container.amount_as_long(), 500);
        Err("abort")
    });
    assert!(res.is_err());
    assert_eq!(container.amount_as_long(), 0);
    assert_eq!(hits.load(Ordering::Relaxed), 0);

    // Committed transaction persists writes and fires listener once at root commit.
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            container
                .insert_energy(1_000, host, tx, AutomationType::External)
                .unwrap(),
            500
        );
        // External rate limit exhausted this tick.
        assert_eq!(
            container
                .insert_energy(100, host, tx, AutomationType::External)
                .unwrap(),
            0
        );
        // Internal bypasses rate limit.
        assert_eq!(
            container
                .insert_energy(700, host, tx, AutomationType::Internal)
                .unwrap(),
            700
        );
        // External extract blocked by not_external.
        assert_eq!(
            container
                .extract_energy(100, host, tx, AutomationType::External)
                .unwrap(),
            0
        );
        // Internal extract succeeds.
        assert_eq!(
            container
                .extract_energy(200, host, tx, AutomationType::Internal)
                .unwrap(),
            200
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(container.amount_as_long(), 1_000);
    assert_eq!(hits.load(Ordering::Relaxed), 1);

    // Reads through EnergyHandlerAdapter are the container's own long values, past u32::MAX
    // (`BasicEnergyContainer.getEnergy`/`getMaxEnergy`, `BasicEnergyContainer.java:55-62`).
    container.set_energy(4_500_000_000, None).unwrap();
    let adapter = EnergyHandlerAdapter::external(container.clone());
    assert_eq!(adapter.amount(&mut host), 4_500_000_000);
    assert_eq!(adapter.capacity(&mut host), 5_000_000_000);
}

#[test]
fn variable_capacity_energy_container_tracks_dynamic_limit() {
    let cap = Arc::new(AtomicI64::new(1_000));
    let cap_reader = Arc::clone(&cap);
    let container =
        VariableCapacityEnergyContainer::create(move || cap_reader.load(Ordering::Relaxed), None)
            .unwrap();

    let mut host = FakeHost::new();
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            container
                .insert_energy(1_500, host, tx, AutomationType::External)
                .unwrap(),
            1_000
        );
        Ok(())
    })
    .unwrap();

    // Grow capacity dynamically -> more energy fits.
    cap.store(2_500, Ordering::Relaxed);
    assert_eq!(container.capacity_as_long(), 2_500);
    assert_eq!(container.needed_as_long(), 1_500);
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            container
                .insert_energy(1_000, host, tx, AutomationType::External)
                .unwrap(),
            1_000
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(container.amount_as_long(), 2_000);
}

#[test]
fn energy_cube_tiers_internal_rate_limit_and_creative_simulation() {
    let cfg = MekanismConfig::new();
    let tick = Arc::new(AtomicI64::new(10));

    // Basic Energy Cube: 5,000 J capacity, 500 J/t internal rate limit (Mekanism TierConfig).
    let basic_tile = Arc::new(FakeEnergyCube {
        tier: BaseTier::Basic,
        tick: Arc::clone(&tick),
    });
    let basic_spec = EnergyCubeTierSpec::new(
        BaseTier::Basic,
        cfg.tiers.energy_cube(BaseTier::Basic).clone(),
    );
    let basic = EnergyCubeEnergyContainer::with_tier_spec(basic_tile, basic_spec, None).unwrap();
    assert_eq!(basic.capacity_as_long(), 5_000);
    assert!(!basic.is_creative());

    let mut host = FakeHost::new();
    host.transaction(|host, tx| -> Result<(), ()> {
        // Internal insert is rate-limited to 500 J/t.
        assert_eq!(
            basic
                .insert_energy(2_000, host, tx, AutomationType::Internal)
                .unwrap(),
            500
        );
        // External insert is NOT rate-limited (only internal rate is limited).
        assert_eq!(
            basic
                .insert_energy(2_000, host, tx, AutomationType::External)
                .unwrap(),
            2_000
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(basic.amount_as_long(), 2_500);

    // Creative Energy Cube: nested simulation aborts so stored stays unchanged!
    let creative_tile = Arc::new(FakeEnergyCube {
        tier: BaseTier::Creative,
        tick: Arc::clone(&tick),
    });
    let creative_spec = EnergyCubeTierSpec::new(
        BaseTier::Creative,
        cfg.tiers.energy_cube(BaseTier::Creative).clone(),
    );
    let creative =
        EnergyCubeEnergyContainer::with_tier_spec(creative_tile, creative_spec, None).unwrap();
    assert!(creative.is_creative());
    assert_eq!(creative.capacity_as_long(), i64::MAX);

    // Empty creative cube acts as infinite sink (returns accepted, stays 0).
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            creative
                .insert_energy(10_000, host, tx, AutomationType::External)
                .unwrap(),
            10_000
        );
        assert_eq!(
            creative
                .extract_energy(10_000, host, tx, AutomationType::External)
                .unwrap(),
            0
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(creative.amount_as_long(), 0);

    // Filled creative cube acts as infinite source (returns extracted, stays i64::MAX).
    creative.set_energy(i64::MAX, None).unwrap();
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            creative
                .extract_energy(50_000, host, tx, AutomationType::External)
                .unwrap(),
            50_000
        );
        assert_eq!(
            creative
                .insert_energy(50_000, host, tx, AutomationType::External)
                .unwrap(),
            0
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(creative.amount_as_long(), i64::MAX);
}

#[test]
fn machine_energy_container_upgrade_formulas_match_mekanism() {
    // Enrichment Chamber defaults: 5 J/t, 200 base ticks (UsageConfig.enrichmentChamber = 5).
    let tile = Arc::new(FakeMachineTile::new(5, 200));
    let container = MachineEnergyContainer::input(Arc::clone(&tile), None).unwrap();
    assert_eq!(container.energy_per_tick(), 5);
    assert_eq!(container.capacity_as_long(), 1_000); // 5 * 200

    // 4/8 speed, 0/8 energy, maxUpgradeMultiplier = 10 -> ceil(5 * 10^(2*0.5 - 0)) = 50 J/t.
    tile.speed_upgrades.store(4, Ordering::Relaxed);
    container.update_energy_with_multiplier(UpgradeMaxLookup::DEFAULT_MEKANISM, 10);
    assert_eq!(container.energy_per_tick(), 50);
    assert_eq!(container.capacity_as_long(), 10_000);

    // 8/8 speed, 8/8 energy -> ceil(5 * 10^(2 - 1)) = 50 J/t.
    tile.speed_upgrades.store(8, Ordering::Relaxed);
    tile.energy_upgrades.store(8, Ordering::Relaxed);
    container.update_energy_with_multiplier(UpgradeMaxLookup::DEFAULT_MEKANISM, 10);
    assert_eq!(container.energy_per_tick(), 50);

    // 0/8 speed, 8/8 energy -> ceil(5 * 10^(-1)) = ceil(0.5) = 1 J/t, capacity = 200 J.
    container.set_energy(5_000, None).unwrap();
    tile.speed_upgrades.store(0, Ordering::Relaxed);
    container.update_energy_with_multiplier(UpgradeMaxLookup::DEFAULT_MEKANISM, 10);
    assert_eq!(container.energy_per_tick(), 1);
    assert_eq!(container.capacity_as_long(), 200);
    // Stored energy clamped down to new capacity!
    assert_eq!(container.amount_as_long(), 200);

    // Exponential speed machine (e.g. Electrolytic Separator / Pump-like) with 2 speed upgrades:
    // base=5, speed=2/8=0.25, energy=0 -> ceil(5 * 10^0.5) = ceil(15.811388) = 16;
    // exponential: 16 + 16 * 2 = 48.
    let mut exp_tile = FakeMachineTile::new(5, 200);
    exp_tile.exponential_speed = true;
    exp_tile.speed_upgrades.store(2, Ordering::Relaxed);
    let exp_tile = Arc::new(exp_tile);
    let exp_container = MachineEnergyContainer::input(Arc::clone(&exp_tile), None).unwrap();
    exp_container.update_energy_with_multiplier(UpgradeMaxLookup::DEFAULT_MEKANISM, 10);
    assert_eq!(exp_container.energy_per_tick(), 48);

    // Multi-tick machine with operations_per_tick > 1 multiplies buffer.
    let mut mt_tile = FakeMachineTile::new(10, 20);
    mt_tile.ticks_required = Some(AtomicI32::new(2)); // < STORAGE_MULTIPLIER(4), so multiplier=4
    mt_tile.ops_per_tick.store(3, Ordering::Relaxed);
    let mt_tile = Arc::new(mt_tile);
    let mt_container = MachineEnergyContainer::input(Arc::clone(&mt_tile), None).unwrap();
    // multiplier = max(2, 4) * 3 = 12 -> capacity = 10 * 12 = 120.
    assert_eq!(mt_container.calculate_buffer_multiplier(), 12);
    assert_eq!(mt_container.capacity_as_long(), 120);
}

#[test]
fn specialized_machine_energy_containers_match_mekanism_formulas() {
    // 1. ElectroSeparatorEnergyContainer
    let sep_tile = Arc::new(FakeMachineTile::new(20, 4));
    sep_tile.speed_upgrades.store(4, Ordering::Relaxed);
    let sep = ElectroSeparatorEnergyContainer::create(Arc::clone(&sep_tile), |base, _| base, None)
        .unwrap();
    // Not making hydrogen -> upgrades apply: ceil(20 * 10^1) = 200, buffer mult = 4.
    sep.update_energy_with_multiplier(UpgradeMaxLookup::DEFAULT_MEKANISM, 10);
    assert_eq!(sep.energy_per_tick(), 200);
    assert_eq!(sep.capacity_as_long(), 800);
    // Making hydrogen -> upgrades ignored for ept, buffer mult *= baseline_max_ops (8).
    sep_tile.making_hydrogen.store(true, Ordering::Relaxed);
    sep.update_energy_with_multiplier(UpgradeMaxLookup::DEFAULT_MEKANISM, 10);
    assert_eq!(sep.energy_per_tick(), 20);
    assert_eq!(sep.calculate_buffer_multiplier(), 32);
    assert_eq!(sep.capacity_as_long(), 640);

    // 2. MinerEnergyContainer
    // Default radius=10, height_range=60 (0..60), no silk touch -> multiplier 1.0.
    assert_eq!(
        calculate_miner_energy_per_tick(40, Some(384), false, 10, 0, 60, 12, 32),
        40
    );
    // Silk touch (12x) -> 480.
    assert_eq!(
        calculate_miner_energy_per_tick(40, Some(384), true, 10, 0, 60, 12, 32),
        480
    );
    // Max radius (32) -> radiusCost = 1.0 -> 2x -> 80.
    assert_eq!(
        calculate_miner_energy_per_tick(40, Some(384), false, 32, 0, 60, 12, 32),
        80
    );
    // Max radius (32) + full height (minY=0, maxY=383 in 384-tall world) -> 2 * 2 = 4x -> 160.
    assert_eq!(
        calculate_miner_energy_per_tick(40, Some(384), false, 32, 0, 383, 12, 32),
        160
    );
    // None level falls back to 255 -> heightRange = 255 - 60 = 195; maxY-minY = 255 -> heightCost = 1.0 -> 2x.
    assert_eq!(
        calculate_miner_energy_per_tick(40, None, false, 10, 0, 255, 12, 32),
        80
    );
    let miner_tile = Arc::new(FakeMachineTile::new(40, 80));
    miner_tile.silk_touch.store(true, Ordering::Relaxed);
    let miner =
        MinerEnergyContainer::with_config(Arc::clone(&miner_tile), || 12, || 32, None).unwrap();
    miner.update_energy_with_multiplier(UpgradeMaxLookup::DEFAULT_MEKANISM, 10);
    assert_eq!(miner.energy_per_tick(), 480);

    // 3. ResistiveHeaterEnergyContainer
    let heater_tile = Arc::new(FakeMachineTile::new(100, 4));
    let heater = ResistiveHeaterEnergyContainer::create(Arc::clone(&heater_tile), None).unwrap();
    assert!(heater.adjustable_rates());
    heater.update_energy_usage(250);
    assert_eq!(heater.energy_per_tick(), 250);
    assert_eq!(heater.capacity_as_long(), 1_000);
    heater.set_energy(800, None).unwrap();

    let mut tag = Compound::new();
    heater.serialize_tag(&mut tag);
    assert_eq!(
        tag.get(&JavaString::from(serialization_constants::ENERGY_USAGE)),
        Some(&Tag::Int(250))
    );
    assert_eq!(
        tag.get(&JavaString::from(serialization_constants::STORED)),
        Some(&Tag::Long(800))
    );
    let heater2 = ResistiveHeaterEnergyContainer::create(Arc::clone(&heater_tile), None).unwrap();
    heater2.deserialize_tag(&tag);
    assert_eq!(heater2.energy_per_tick(), 250);
    assert_eq!(heater2.capacity_as_long(), 1_000);
    assert_eq!(heater2.amount_as_long(), 800);

    // 4. StabilizerEnergyContainer
    // UsageConfig.dimensionalStabilizer = 15, base_ticks = 4 -> base_multiplier = 4
    // maxEnergyPerTick = 15 * 5 * 5 = 375.
    let stab_tile = Arc::new(FakeMachineTile::new(15, 4));
    stab_tile.chunks_loaded.store(3, Ordering::Relaxed);
    let stab = StabilizerEnergyContainer::create(Arc::clone(&stab_tile), None).unwrap();
    // 0/8 energy upgrades: base_mult(4) * 375 * 10^(-1) = 150.
    stab.update_energy_with_multiplier(UpgradeMaxLookup::DEFAULT_MEKANISM, 10);
    assert_eq!(stab.energy_per_tick(), 45); // 15 * 3 chunks, unaffected by upgrades
    assert_eq!(stab.capacity_as_long(), 150);
    // 8/8 energy upgrades: base_mult(4) * 375 * 10^(0) = 1500.
    stab_tile.energy_upgrades.store(8, Ordering::Relaxed);
    stab.update_energy_with_multiplier(UpgradeMaxLookup::DEFAULT_MEKANISM, 10);
    assert_eq!(stab.energy_per_tick(), 45);
    assert_eq!(stab.capacity_as_long(), 1_500);
}

// ---------------------------------------------------------------------------
// Holder, Side Resolution & ConfigHolder Tests
// ---------------------------------------------------------------------------

struct FakeConfigInfo {
    slots: Mutex<HashMap<RelativeSide, Arc<dyn SlotInfo>>>,
}

impl FakeConfigInfo {
    fn new() -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
        }
    }

    fn set(&self, side: RelativeSide, info: Option<Arc<dyn SlotInfo>>) {
        let mut map = self.slots.lock().unwrap();
        match info {
            Some(i) => {
                map.insert(side, i);
            }
            None => {
                map.remove(&side);
            }
        }
    }
}

impl SideConfigInfo for FakeConfigInfo {
    fn slot_info(&self, side: RelativeSide) -> Option<Arc<dyn SlotInfo>> {
        self.slots.lock().unwrap().get(&side).cloned()
    }
}

/// Config-change listener registered by [`FakeSideConfigComponent`].
type ConfigChangeListener = Arc<dyn Fn(Direction) + Send + Sync>;

struct FakeSideConfigComponent {
    configs: HashMap<TransmissionType, Arc<FakeConfigInfo>>,
    listeners: Mutex<HashMap<TransmissionType, Vec<ConfigChangeListener>>>,
    disabled_sides: Mutex<HashMap<(&'static str, Option<Direction>), bool>>,
}

impl FakeSideConfigComponent {
    fn new(configs: HashMap<TransmissionType, Arc<FakeConfigInfo>>) -> Self {
        Self {
            configs,
            listeners: Mutex::new(HashMap::new()),
            disabled_sides: Mutex::new(HashMap::new()),
        }
    }

    fn notify_change(&self, transmission: TransmissionType, dir: Direction) {
        let list = self
            .listeners
            .lock()
            .unwrap()
            .get(&transmission)
            .cloned()
            .unwrap_or_default();
        for l in list {
            l(dir);
        }
    }
}

impl SideConfigComponent for FakeSideConfigComponent {
    fn config(&self, transmission_type: TransmissionType) -> Option<Arc<dyn SideConfigInfo>> {
        self.configs
            .get(&transmission_type)
            .map(|c| Arc::clone(c) as Arc<dyn SideConfigInfo>)
    }

    fn add_config_change_listener(
        &self,
        transmission_type: TransmissionType,
        listener: Arc<dyn Fn(Direction) + Send + Sync>,
    ) {
        self.listeners
            .lock()
            .unwrap()
            .entry(transmission_type)
            .or_default()
            .push(listener);
    }

    fn is_capability_disabled(&self, capability_name: &str, side: Option<Direction>) -> bool {
        self.disabled_sides
            .lock()
            .unwrap()
            .iter()
            .any(|(&(cap, s), &disabled)| disabled && cap == capability_name && s == side)
    }
}

struct FakeSideConfigurableTile {
    facing: Mutex<Direction>,
    config: Option<Arc<FakeSideConfigComponent>>,
    has_freq: AtomicBool,
    freq: Mutex<Option<Arc<FakeInventoryFreq>>>,
    client_side: AtomicBool,
}

struct FakeInventoryFreq {
    energy: Arc<dyn EnergyContainer>,
    fluids: Vec<Arc<dyn FluidTank>>,
}

impl SideConfiguration for FakeSideConfigurableTile {
    fn facing(&self) -> Direction {
        *self.facing.lock().unwrap()
    }

    fn config_component(&self) -> Option<Arc<dyn SideConfigComponent>> {
        self.config
            .as_ref()
            .map(|c| Arc::clone(c) as Arc<dyn SideConfigComponent>)
    }
}

impl EntangloporterTile for FakeSideConfigurableTile {
    type Frequency = FakeInventoryFreq;

    fn has_frequency(&self) -> bool {
        self.has_freq.load(Ordering::Relaxed)
    }

    fn frequency(&self) -> Option<Arc<Self::Frequency>> {
        self.freq.lock().unwrap().clone()
    }

    fn is_client_side(&self) -> bool {
        self.client_side.load(Ordering::Relaxed)
    }
}

#[test]
fn basic_overriding_readonly_and_config_holders_resolve_sides_accurately() {
    // 1. BasicHolder + BasicContainerHolder + MekContainerHelper
    let facing = Arc::new(Mutex::new(Direction::North));
    let f1 = Arc::clone(&facing);
    let base = BasicHolder::new(
        Arc::new(move || *f1.lock().unwrap()),
        Some(Arc::new(|rel| rel == RelativeSide::Top)),
        Some(Arc::new(|rel| rel == RelativeSide::Bottom)),
    );
    assert!(!base.can_insert(None));
    assert!(base.can_insert(Some(Direction::Up)));
    assert!(!base.can_insert(Some(Direction::Down)));
    assert!(base.can_extract(Some(Direction::Down)));
    assert!(!base.can_extract(Some(Direction::Up)));

    let f2 = Arc::clone(&facing);
    let mut helper = MekContainerHelper::<u32>::for_side(Arc::new(move || *f2.lock().unwrap()));
    helper
        .add_container_on_sides(1, &[RelativeSide::Front])
        .unwrap();
    helper
        .add_container_on_sides(2, &[RelativeSide::Back])
        .unwrap();
    let holder = helper.build().unwrap();
    assert_eq!(helper.add_container(3), Err(HolderError::AlreadyBuilt));
    assert_eq!(holder.containers(None), vec![1, 2]);
    assert_eq!(holder.containers(Some(Direction::North)), vec![1]);
    assert_eq!(holder.containers(Some(Direction::South)), vec![2]);
    assert!(holder.containers(Some(Direction::East)).is_empty());

    // Rotating the block to East shifts Front -> East, Back -> West.
    *facing.lock().unwrap() = Direction::East;
    assert_eq!(holder.containers(Some(Direction::East)), vec![1]);
    assert_eq!(holder.containers(Some(Direction::West)), vec![2]);

    // 2. OverridingHolder + OverridingSingleHolder reject no-op transformers.
    let f3 = Arc::clone(&facing);
    let mut ov = OverridingHolder::<u32>::new(Arc::new(move || *f3.lock().unwrap()), None, None);
    assert_eq!(
        ov.add_container_with_override(10, |_, _| None),
        Err(HolderError::NoSideOverrides)
    );
    ov.add_container_with_override(10, |&v, side| (side == RelativeSide::Top).then_some(v + 90))
        .unwrap();
    assert_eq!(ov.containers(Some(Direction::Up)), vec![100]);
    assert_eq!(ov.containers(Some(Direction::Down)), vec![10, 10]);

    let f4 = Arc::clone(&facing);
    assert!(
        OverridingSingleHolder::new(5u32, Arc::new(move || *f4.lock().unwrap()), |_, _| None)
            .is_err()
    );
    let f5 = Arc::clone(&facing);
    let ov_single =
        OverridingSingleHolder::new(5u32, Arc::new(move || *f5.lock().unwrap()), |&v, side| {
            (side == RelativeSide::Front).then_some(v * 2)
        })
        .unwrap();
    assert_eq!(ov_single.container(None), Some(5));
    assert_eq!(ov_single.container(Some(Direction::East)), Some(10)); // facing East -> Front = East
    assert_eq!(ov_single.container(Some(Direction::North)), Some(5));

    // 3. ReadOnlyHolder
    let mut ro = ReadOnlyHolder::new();
    ro.add_container(42u32);
    assert!(!ro.can_insert(Some(Direction::Up)));
    assert!(!ro.can_extract(Some(Direction::Up)));
    assert_eq!(ro.containers(None), vec![42]);
    assert!(ro.containers(Some(Direction::Up)).is_empty());

    // 4. SingleConfigHolder caching, listener eviction & rotation invalidation
    let energy = BasicEnergyContainer::create(10_000, always_true, always_true, None).unwrap();
    let energy_dyn: Arc<dyn EnergyContainer> = Arc::new(energy.clone());
    let energy_cfg_info = Arc::new(FakeConfigInfo::new());
    energy_cfg_info.set(
        RelativeSide::Front,
        Some(Arc::new(EnergySlotInfo {
            can_input: true,
            can_output: false,
            container: Some(Arc::clone(&energy_dyn)),
        })),
    );
    let mut map = HashMap::new();
    map.insert(TransmissionType::Energy, Arc::clone(&energy_cfg_info));
    let comp = Arc::new(FakeSideConfigComponent::new(map));
    let tile = Arc::new(FakeSideConfigurableTile {
        facing: Mutex::new(Direction::North),
        config: Some(Arc::clone(&comp)),
        has_freq: AtomicBool::new(false),
        freq: Mutex::new(None),
        client_side: AtomicBool::new(false),
    });

    let cfg_holder = SingleConfigHolder::energy(Arc::clone(&energy_dyn), tile.clone());
    assert!(cfg_holder.can_insert(Some(Direction::North)));
    assert!(!cfg_holder.can_extract(Some(Direction::North)));
    assert!(cfg_holder.container(Some(Direction::North)).is_some());
    assert!(cfg_holder.container(Some(Direction::South)).is_none());
    // Unsided gives the container, but can_insert/can_extract return false.
    assert!(cfg_holder.container(None).is_some());
    assert!(!cfg_holder.can_insert(None));

    // Change Front side to output-only and fire listener for North -> cache evicts cleanly.
    energy_cfg_info.set(
        RelativeSide::Front,
        Some(Arc::new(EnergySlotInfo {
            can_input: false,
            can_output: true,
            container: Some(Arc::clone(&energy_dyn)),
        })),
    );
    comp.notify_change(TransmissionType::Energy, Direction::North);
    assert!(!cfg_holder.can_insert(Some(Direction::North)));
    assert!(cfg_holder.can_extract(Some(Direction::North)));

    // Rotate tile to South -> Front is now South; North becomes disabled without listener call.
    *tile.facing.lock().unwrap() = Direction::South;
    assert!(cfg_holder.can_extract(Some(Direction::South)));
    assert!(cfg_holder.container(Some(Direction::North)).is_none());

    // 5. Quantum Entangloporter holders (QeContainerHolder, QeSingleContainerHolder, QeEnergyHolder)
    let freq_energy: Arc<dyn EnergyContainer> =
        Arc::new(BasicEnergyContainer::create(75_000, always_true, always_true, None).unwrap());
    let freq_fluid: Arc<dyn FluidTank> = Arc::new(FakeFluidTank::new(16_000));
    let qe_cfg = MekanismConfig::new();
    let qe_energy = QeEnergyHolder::with_buffer_config(
        Arc::clone(&tile),
        qe_cfg.general.entangloporter_energy_buffer.clone(),
        |f| Some(Arc::clone(&f.energy)),
    );
    let qe_fluids = QeContainerHolder::new(
        Arc::clone(&tile),
        TransmissionType::Fluid,
        fluid_slot_parser,
        |f| f.fluids.clone(),
    );
    // No frequency on server -> None / empty.
    assert!(qe_energy.container(None).is_none());
    assert!(qe_fluids.containers(None).is_empty());

    // On client with no frequency -> QeEnergyHolder returns lazy client fallback container!
    tile.client_side.store(true, Ordering::Relaxed);
    let client_fallback = qe_energy.container(None).unwrap();
    assert_eq!(client_fallback.capacity_as_long(), 75_000);
    tile.client_side.store(false, Ordering::Relaxed);

    // Bind frequency -> server resolves real frequency containers.
    *tile.freq.lock().unwrap() = Some(Arc::new(FakeInventoryFreq {
        energy: Arc::clone(&freq_energy),
        fluids: vec![Arc::clone(&freq_fluid)],
    }));
    tile.has_freq.store(true, Ordering::Relaxed);
    assert!(qe_energy.container(None).is_some());
    assert_eq!(qe_fluids.containers(None).len(), 1);

    // Silence unused imports by exercising BasicContainerHolder & Proxied holders explicitly.
    let p_single = ProxiedSingleContainerHolder::new(|_| true, |_| false, |_| Some(7u32));
    assert!(p_single.can_insert(Some(Direction::Up)));
    assert!(!p_single.can_extract(Some(Direction::Up)));
    assert_eq!(p_single.container(Some(Direction::Up)), Some(7));

    let p_multi = ProxiedContainerHolder::new(|_| false, |_| true, |_| vec![1u32, 2]);
    assert_eq!(p_multi.containers(None), vec![1, 2]);

    let qe_single = QeSingleContainerHolder::new(
        Arc::clone(&tile),
        TransmissionType::Energy,
        energy_slot_parser,
        |f| Some(Arc::clone(&f.energy)),
    );
    assert!(qe_single.container(None).is_some());

    let mut basic_c = BasicContainerHolder::new(Arc::new(|| Direction::North), None, None);
    basic_c.add_container(99u32, &[]);
    assert_eq!(basic_c.containers(Some(Direction::West)), vec![99]);

    let fluid_slot_info = FluidSlotInfo {
        can_input: true,
        can_output: true,
        tanks: vec![freq_fluid],
    };
    assert_eq!(fluid_slot_parser(&fluid_slot_info).len(), 1);
}

#[test]
fn radioactive_input_tank_predicate_checks_radiation_datamap_and_output_empty() {
    let mut host = TestHost::default();
    host.fake.data_maps.set(
        registries::keys::CHEMICAL,
        ChemicalRadioactivity::ID,
        &[(
            chem_ids::PLUTONIUM,
            ChemicalRadioactivity::new(0.02).unwrap().to_tag(),
        )],
    );
    let plut = ChemicalResource::parse(chem_ids::PLUTONIUM).unwrap();
    let h2 = ChemicalResource::parse(chem_ids::HYDROGEN).unwrap();

    let out_tank: Arc<dyn ChemicalTank> = Arc::new(
        BasicChemicalTank::create_full(
            1_000,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            None,
        )
        .unwrap(),
    );
    let out_ref = Arc::clone(&out_tank);
    let pred = radioactive_input_tank_predicate(move || Arc::clone(&out_ref));

    set_radiation_enabled(true);
    // Non-external always allowed.
    assert!(pred(&host, &h2, AutomationType::Internal));
    // External allowed only when output empty + radiation enabled + radioactive.
    assert!(pred(&host, &plut, AutomationType::External));
    assert!(!pred(&host, &h2, AutomationType::External));

    // When output tank is non-empty, external extraction of radioactive input is blocked.
    out_tank
        .set_contents(LargeResourceStack::of(h2.clone(), 10).unwrap(), None)
        .unwrap();
    assert!(!pred(&host, &plut, AutomationType::External));
}

// ---------------------------------------------------------------------------
// Proxy, Resolver, CapabilityCache & OffsetCapability Tests
// ---------------------------------------------------------------------------

#[test]
fn proxies_enforce_side_readonly_and_resolvers_track_energy_transactionally() {
    let energy: Arc<dyn EnergyContainer> =
        Arc::new(BasicEnergyContainer::create(10_000, always_true, always_true, None).unwrap());
    let holder: Arc<dyn SingleContainerHolder<Arc<dyn EnergyContainer>>> =
        Arc::new(BasicSingleHolder::new(
            Arc::clone(&energy),
            Arc::new(|| Direction::North),
            Some(Arc::new(|rel| rel == RelativeSide::Front)),
            Some(Arc::new(|rel| rel == RelativeSide::Back)),
            Some(&[RelativeSide::Front, RelativeSide::Back]),
        ));

    let tick = Arc::new(AtomicI64::new(1));
    let tick_reader = Arc::clone(&tick);
    let manager = Arc::new(EnergyHandlerManager::new(holder, move || {
        tick_reader.load(Ordering::Relaxed)
    }));

    // Side East is not in supported_sides -> manager declines.
    assert!(!manager.has_capability(ENERGY.name, Some(Direction::East)));
    assert!(manager.resolve(Some(Direction::East)).is_none());

    // Front (North) allows insert only; Back (South) allows extract only; None is read-only.
    let north = manager.resolve(Some(Direction::North)).unwrap();
    let south = manager.resolve(Some(Direction::South)).unwrap();
    let unsided = manager.resolve(None).unwrap();

    let mut host = FakeHost::new();

    // Unsided read-only refuses both insert and extract.
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(unsided.insert(host, tx, 500).unwrap(), 0);
        assert_eq!(unsided.extract(host, tx, 500).unwrap(), 0);
        Ok(())
    })
    .unwrap();

    // Aborted insert rolls back both energy container AND LastEnergyTracker.
    let _: Result<(), TransactionError<&str>> = host.transaction(|host, tx| {
        assert_eq!(north.insert(host, tx, 1_000).unwrap(), 1_000);
        assert_eq!(
            manager.last_energy_tracker().current_energy_received(),
            1_000
        );
        Err("rollback")
    });
    assert_eq!(energy.amount_as_long(), 0);
    assert_eq!(manager.last_energy_tracker().current_energy_received(), 0);

    // Committed insert updates energy & tracker; North cannot extract; South extracts.
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(north.insert(host, tx, 1_200).unwrap(), 1_200);
        assert_eq!(north.extract(host, tx, 100).unwrap(), 0);
        assert_eq!(south.insert(host, tx, 100).unwrap(), 0);
        assert_eq!(south.extract(host, tx, 400).unwrap(), 400);
        Ok(())
    })
    .unwrap();
    assert_eq!(energy.amount_as_long(), 800);
    assert_eq!(unsided.amount(&mut host), 800);
    assert_eq!(unsided.capacity(&mut host), 10_000);

    // Advance tick -> LastEnergyTracker rotates 1200 into last_energy_received.
    tick.store(2, Ordering::Relaxed);
    manager.last_energy_tracker().check_tick_changed();
    assert_eq!(manager.last_energy_tracker().last_energy_received(), 1_200);
}

#[test]
fn proxy_heat_resource_configurable_and_automated_handlers() {
    let mut host = FakeHost::new();

    // 1. ProxyHeatHandler + HeatHandlerManager
    let cap = FakeHeatCapacitor::new(350.0, 2.0, 5.0);
    let cap_dyn: Arc<dyn HeatCapacitor> = Arc::new(cap.clone());
    let heat_holder: Arc<dyn SingleContainerHolder<Arc<dyn HeatCapacitor>>> =
        Arc::new(BasicSingleHolder::new(
            cap_dyn,
            Arc::new(|| Direction::North),
            Some(Arc::new(|rel| rel == RelativeSide::Top)),
            Some(Arc::new(|rel| rel == RelativeSide::Bottom)),
            Some(&[RelativeSide::Top, RelativeSide::Bottom]),
        ));
    let heat_mgr = HeatHandlerManager::new(heat_holder);
    let up_heat = heat_mgr.resolve(Some(Direction::Up)).unwrap();
    let down_heat = heat_mgr.resolve(Some(Direction::Down)).unwrap();
    let unsided_heat = heat_mgr.resolve(None).unwrap();

    assert!((up_heat.temperature(&mut host) - 350.0).abs() < 1e-9);
    assert!((up_heat.inverse_conduction(&mut host) - 5.0).abs() < 1e-9);
    assert!((up_heat.heat_capacity(&mut host) - 2.0).abs() < 1e-9);

    // Up allows positive heat transfer (insert), blocks negative (extract); Down vice versa; None read-only.
    host.transaction(|host, tx| -> Result<(), ()> {
        up_heat.handle_heat(host, 20.0, tx).unwrap();
        up_heat.handle_heat(host, -10.0, tx).unwrap(); // ignored
        down_heat.handle_heat(host, 10.0, tx).unwrap(); // ignored
        down_heat.handle_heat(host, -6.0, tx).unwrap();
        unsided_heat.handle_heat(host, 100.0, tx).unwrap(); // ignored
        Ok(())
    })
    .unwrap();
    // 700 + 20 - 6 = 714 -> temp = 357.0 K.
    assert!((up_heat.temperature(&mut host) - 357.0).abs() < 1e-9);

    // Missing capacitor falls back to HeatAPI defaults.
    let empty_heat = ProxyHeatHandler::new(
        Some(Direction::East),
        Arc::new(ProxiedSingleContainerHolder::new(
            |_| true,
            |_| true,
            |_| None,
        )),
    );
    assert_eq!(empty_heat.temperature(&mut host), AMBIENT_TEMP);
    assert_eq!(
        empty_heat.inverse_conduction(&mut host),
        DEFAULT_INVERSE_CONDUCTION
    );
    assert_eq!(empty_heat.heat_capacity(&mut host), DEFAULT_HEAT_CAPACITY);

    // 2. ProxyResourceHandler + ResourceHandlerManager + AutomatedResourceHandler
    let water = FluidResource::of(&FluidStack {
        fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
        amount: 1,
        components: None,
    });
    let t0 = FakeFluidTank::new(1_000);
    let t1 = FakeFluidTank::new(1_000);
    t1.set_contents(LargeResourceStack::of(water.clone(), 400).unwrap(), None)
        .unwrap();

    let mut helper = MekContainerHelper::<FakeFluidTank>::for_side(Arc::new(|| Direction::North));
    helper.add_container(t0.clone()).unwrap();
    helper.add_container(t1.clone()).unwrap();
    let fluid_holder = helper.build().unwrap();
    let fluid_mgr = ResourceHandlerManager::fluids(fluid_holder);
    assert_eq!(fluid_mgr.containers(None).len(), 2);

    let north_fluid = fluid_mgr.resolve(Some(Direction::North)).unwrap();
    // Two-pass insert fills occupied t1 (+600 -> 1000) before empty t0 (+200).
    host.transaction(|host, tx| -> Result<(), ()> {
        let moved = north_fluid.insert(host, tx, &water, 800).unwrap();
        assert_eq!(moved, 800);
        Ok(())
    })
    .unwrap();
    assert_eq!(t1.amount_as_long(), 1_000);
    assert_eq!(t0.amount_as_long(), 200);

    // AutomatedEnergyHandler & AutomatedResourceHandler pass AutomationType::Manual.
    let manual_energy =
        BasicEnergyContainer::create(1_000, manual_only, manual_only, None).unwrap();
    let auto_e = AutomatedEnergyHandler::manual(manual_energy.clone());
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(auto_e.insert(host, tx, 250).unwrap(), 250);
        assert_eq!(auto_e.extract(host, tx, 100).unwrap(), 100);
        Ok(())
    })
    .unwrap();
    assert_eq!(manual_energy.amount_as_long(), 150);

    struct SliceFluidHandler(Vec<FakeFluidTank>);
    impl MekanismResourceHandler<FluidResource> for SliceFluidHandler {
        type Container = FakeFluidTank;
        fn containers(&self) -> &[Self::Container] {
            &self.0
        }
    }
    let auto_r = AutomatedResourceHandler::manual(SliceFluidHandler(vec![t0.clone()]));
    assert_eq!(auto_r.amount(&mut host, 0), 200);

    // 3. ProxyConfigurable
    struct DummyCfg(Mutex<Vec<Direction>>);
    impl SidedConfigurable for DummyCfg {
        fn on_sneak_right_click_side(
            &self,
            _host: &mut dyn ServerHost,
            _level: LevelRef,
            _player: PlayerRef,
            side: Direction,
        ) -> InteractionResult {
            self.0.lock().unwrap().push(side);
            InteractionResult::Success
        }
        fn on_right_click_side(
            &self,
            _host: &mut dyn ServerHost,
            _level: LevelRef,
            _player: PlayerRef,
            _side: Direction,
        ) -> InteractionResult {
            InteractionResult::Pass
        }
    }
    let cfg_target = Arc::new(DummyCfg(Mutex::new(Vec::new())));
    let proxy_unsided =
        ProxyConfigurable::new(None, Arc::clone(&cfg_target) as Arc<dyn SidedConfigurable>);
    let proxy_west = ProxyConfigurable::new(
        Some(Direction::West),
        Arc::clone(&cfg_target) as Arc<dyn SidedConfigurable>,
    );
    let level = host.level.level();
    host.join(1, 1);
    let player = host.player(1).expect("player 1 joined above");
    assert_eq!(
        proxy_unsided.on_sneak_right_click(&mut host, level, player),
        InteractionResult::Pass
    );
    assert_eq!(
        proxy_west.on_sneak_right_click(&mut host, level, player),
        InteractionResult::Success
    );
    assert_eq!(*cfg_target.0.lock().unwrap(), vec![Direction::West]);

    // ProxyEnergyHandler & ProxyResourceHandler direct check
    let direct_proxy = ProxyEnergyHandler::new(
        Some(Direction::Up),
        Arc::new(BasicSingleHolder::with_predicates(
            Arc::new(manual_energy) as Arc<dyn EnergyContainer>,
            Arc::new(|| Direction::North),
            None,
            None,
        )),
    );
    assert_eq!(direct_proxy.amount_as_long(), 150);
    let direct_r = ProxyResourceHandler::new(
        None,
        Arc::new(ReadOnlyHolder::new()) as Arc<dyn ContainerHolder<FakeFluidTank>>,
    );
    assert_eq!(direct_r.size(&mut host), 0);
}

#[test]
fn capability_cache_persistent_resolver_offset_and_multitype() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c1 = Arc::clone(&calls);
    let energy = BasicEnergyContainer::create(5_000, always_true, always_true, None).unwrap();
    let e1 = energy.clone();

    // Persistent resolver survives invalidate_all without re-invoking supplier.
    let persistent = Arc::new(BasicCapabilityResolver::persistent(
        &ENERGY,
        move || {
            c1.fetch_add(1, Ordering::Relaxed);
            Arc::new(EnergyHandlerAdapter::external(e1.clone()))
        },
        |arc| Box::new(EnergyHandlerAdapter::external(arc.inner().clone())),
    ));

    let mut cache = CapabilityCache::new();
    cache.add_capability_resolver(persistent);
    assert!(cache.resolve(&ENERGY, Some(Direction::Up)).is_some());
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    cache.invalidate_all();
    assert!(cache.resolve(&ENERGY, Some(Direction::Up)).is_some());
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    // SideConfigCapabilityGate disables a single side.
    struct DisableNorthGate;
    impl SideConfigCapabilityGate for DisableNorthGate {
        fn is_capability_disabled(&self, capability_name: &str, side: Option<Direction>) -> bool {
            capability_name == ENERGY.name && side == Some(Direction::North)
        }
    }
    cache.add_config_component(Arc::new(DisableNorthGate));
    assert!(!cache.has_capability(&ENERGY, Some(Direction::North)));
    assert!(cache.resolve(&ENERGY, Some(Direction::North)).is_none());
    assert!(cache.has_capability(&ENERGY, Some(Direction::South)));

    // BasicSidedCapabilityResolver caches per-side until invalidated.
    let created = Arc::new(AtomicUsize::new(0));
    let cr = Arc::clone(&created);
    let sided = BasicSidedCapabilityResolver::new(
        (),
        &CONFIGURABLE,
        move |side, ()| {
            cr.fetch_add(1, Ordering::Relaxed);
            struct Dummy(Option<Direction>);
            impl Configurable for Dummy {
                fn on_sneak_right_click(
                    &self,
                    _: &mut dyn ServerHost,
                    _: LevelRef,
                    _: PlayerRef,
                ) -> InteractionResult {
                    if self.0.is_some() {
                        InteractionResult::Success
                    } else {
                        InteractionResult::Pass
                    }
                }
                fn on_right_click(
                    &self,
                    _: &mut dyn ServerHost,
                    _: LevelRef,
                    _: PlayerRef,
                ) -> InteractionResult {
                    InteractionResult::Pass
                }
            }
            Arc::new(Dummy(side))
        },
        |arc| {
            struct Wrap<X>(Arc<X>);
            impl<X: Configurable> Configurable for Wrap<X> {
                fn on_sneak_right_click(
                    &self,
                    h: &mut dyn ServerHost,
                    l: LevelRef,
                    p: PlayerRef,
                ) -> InteractionResult {
                    self.0.on_sneak_right_click(h, l, p)
                }
                fn on_right_click(
                    &self,
                    h: &mut dyn ServerHost,
                    l: LevelRef,
                    p: PlayerRef,
                ) -> InteractionResult {
                    self.0.on_right_click(h, l, p)
                }
            }
            Box::new(Wrap(arc))
        },
    );
    let _ = sided.resolve_arc(Some(Direction::Up));
    let _ = sided.resolve_arc(Some(Direction::Up));
    assert_eq!(created.load(Ordering::Relaxed), 1);
    sided.invalidate(CONFIGURABLE.name, Some(Direction::Up));
    let _ = sided.resolve_arc(Some(Direction::Up));
    assert_eq!(created.load(Ordering::Relaxed), 2);

    // OffsetCapability respects disabled offsets.
    struct TestOffset(BasicEnergyContainer);
    impl OffsetCapability for TestOffset {
        fn is_offset_capability_disabled(
            &self,
            capability_name: &str,
            side: Option<Direction>,
            offset: [i32; 3],
        ) -> bool {
            capability_name == ENERGY.name && offset == [0, 1, 0] && side == Some(Direction::Up)
        }
        fn get_offset_capability_if_enabled_erased(
            &self,
            capability_name: &str,
            _side: Option<Direction>,
            _offset: [i32; 3],
        ) -> Option<Box<dyn Any>> {
            if capability_name == ENERGY.name {
                let handler: Box<dyn EnergyHandler> =
                    Box::new(EnergyHandlerAdapter::external(self.0.clone()));
                Some(Box::new(handler))
            } else {
                None
            }
        }
    }
    let offset = TestOffset(energy.clone());
    assert!(
        offset
            .get_offset_capability(&ENERGY, Some(Direction::Up), [0, 1, 0])
            .is_none()
    );
    assert!(
        offset
            .get_offset_capability(&ENERGY, Some(Direction::South), [0, 1, 0])
            .is_some()
    );

    // MultiTypeCapability & TransmissionType & BelowContainerCache & GenericTankSpec checks.
    assert!(ENERGY_CAP.is_block(&ENERGY));
    assert!(!ENERGY_CAP.is_block(&ITEMS));
    assert!(FLUID_CAP.is_block(&crate::FLUIDS));
    assert!(ITEM_CAP.is_block(&ITEMS));
    assert!(CHEMICAL_CAP.is_block(&CHEMICALS));

    assert_eq!(TransmissionType::ALL.len(), 5);
    assert_eq!(TransmissionType::by_id(-1), TransmissionType::Heat);
    assert_eq!(
        TransmissionType::from_serialized_name("chemicals"),
        Some(TransmissionType::Chemical)
    );
    assert_eq!(TransmissionType::Heat.block_capability_name(), HEAT.name);

    let host = FakeHost::new();
    let below = BelowContainerCache::new(&crate::FLUIDS, host.level.level(), [4, 65, -2]);
    assert_eq!(below.below_pos(), [4, 64, -2]);

    let _spec =
        GenericTankSpec::<ChemicalResource>::create_fill_only(|| 1_000, || 16_000, |_, _| true);
}

// ---------------------------------------------------------------------------
// MergedTank Tests
// ---------------------------------------------------------------------------

#[test]
fn merged_tank_enforces_mutual_exclusion_and_roundtrips_update_tag() {
    let fluid_raw: Arc<dyn FluidTank> = Arc::new(FakeFluidTank::new(10_000));
    let chem_raw: Arc<dyn ChemicalTank> = Arc::new(
        BasicChemicalTank::create_full(
            10_000,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            None,
        )
        .unwrap(),
    );
    let merged = MergedTank::create(fluid_raw, chem_raw);
    assert_eq!(merged.current_type(), CurrentType::Empty);
    assert!(merged.fluid_tank().merged_tank().is_some());
    assert!(merged.chemical_tank().merged_tank().is_some());
    assert_eq!(merged.fluid_tank().innermost().amount_as_long(), 0);
    assert_eq!(merged.chemical_tank().innermost().amount_as_long(), 0);

    let water = FluidResource::of(&FluidStack {
        fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
        amount: 1,
        components: None,
    });
    let hydrogen = ChemicalResource::parse(chem_ids::HYDROGEN).unwrap();

    let mut host = FakeHost::new();

    // Insert fluid -> chemical insert blocked while fluid is present.
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            merged
                .fluid_tank()
                .insert(&water, 1_500, host, tx, AutomationType::External)
                .unwrap(),
            1_500
        );
        assert_eq!(
            merged
                .chemical_tank()
                .insert(&hydrogen, 500, host, tx, AutomationType::External)
                .unwrap(),
            0
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(merged.current_type(), CurrentType::Fluid);

    // Empty fluid -> chemical insert now succeeds, and fluid insert is blocked.
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            merged
                .fluid_tank()
                .extract(&water, 1_500, host, tx, AutomationType::External)
                .unwrap(),
            1_500
        );
        assert_eq!(
            merged
                .chemical_tank()
                .insert(&hydrogen, 2_000, host, tx, AutomationType::External)
                .unwrap(),
            2_000
        );
        assert_eq!(
            merged
                .fluid_tank()
                .insert(&water, 500, host, tx, AutomationType::External)
                .unwrap(),
            0
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(merged.current_type(), CurrentType::Chemical);

    // Update-tag serialization round-trip.
    let mut tag = Compound::new();
    merged.add_to_update_tag(&host, &mut tag);
    assert!(
        tag.get(&JavaString::from(serialization_constants::FLUID))
            .is_none()
    );
    assert!(
        tag.get(&JavaString::from(serialization_constants::CHEMICAL))
            .is_some()
    );

    let merged2 = MergedTank::create(
        Arc::new(FakeFluidTank::new(10_000)),
        Arc::new(
            BasicChemicalTank::create_full(
                10_000,
                |_, _| true,
                |_, _| true,
                |_, _| true,
                None,
                None,
                Some(Arc::new(AlwaysAllowAttributeValidator)),
                None,
            )
            .unwrap(),
        ),
    );
    merged2.read_from_update_tag(&host, &tag);
    assert_eq!(merged2.current_type(), CurrentType::Chemical);
    assert_eq!(merged2.chemical_tank().amount_as_long(), 2_000);
}

#[test]
fn item_capability_lookup_stays_in_the_requested_level() {
    let mut host = FakeHost::new();
    let pos = [4, 64, -2];
    host.level.block_entity(pos).with_items(1);
    let level = host.level.level();
    let other = LevelRef::new(level.epoch(), mod_api::DimensionKey::NETHER);
    assert!(
        ITEM_CAP
            .block_capability_if_loaded(&mut host, level, pos, None)
            .is_some()
    );
    assert!(
        ITEM_CAP
            .block_capability_if_loaded(&mut host, other, pos, None)
            .is_none()
    );
}
