// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The industrial turbine (`common/content/turbine`).
//!
//! A turbine is a hollow cuboid of turbine casings whose inside is a column of turbine rotors
//! under one rotational complex, a horizontal plane of pressure dispersers around it at the
//! complex's height, a set of electromagnetic coils above the complex, and saturating condensers
//! anywhere above it. Steam arrives through a valve; each tick it is taken out of the steam tank,
//! turned into energy by the coils, and partly condensed back into water that the vents push out.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TurbineMultiblockData` | [`TurbineMultiblockData`] |
//! | `TurbineChemicalTank` | [`TurbineChemicalTank`] |
//! | `TurbineValidator` | [`crate::validator::TurbineRules`] |
//! | `MultiblockCache` (no subclass) | [`BaseMultiblockCache`](mekanism_multiblock::cache::BaseMultiblockCache) |
//! | `MekanismGeneratorsMultiblocks.TURBINE`'s factories | [`TurbineKind`] |
//!
//! # The numbers
//!
//! Everything here is Mekanism's, taken from `TurbineMultiblockData`, `TurbineValidator` and
//! `GeneratorsConfig`'s `server.turbine` section:
//!
//! - `MAX_BLADES` 28 and `MAX_BASE` 17 (the base must be odd, so at most 17 of the framework's 18);
//! - a rotor spins only from `minFlowRateForSpin = 0.1 + blades · 0.015` of the maximum flow
//!   (10 % plus 1.5 % per blade);
//! - `getMaxFlowRate = min(lowerVolume · dispersers · disperserChemicalFlow, vents ·
//!   ventChemicalFlow)` where `dispersers = (length − 2) · (width − 2) − 1`;
//! - the steam tank holds `lowerVolume · chemicalPerTank` (64 000 mB per block);
//! - a tick takes `min(stored, maxFlowRate) · (stored / capacity)` out of the tank and calls that
//!   share of the maximum flow the flow ratio;
//! - energy is `min(coils, MAX_BLADES / bladesPerCoil) · energyPerCoil` (7 coils × 143 = 1001 J/t)
//!   times the flow ratio;
//! - the water condensed is `min(flow, condensers · condenserRate)`;
//! - the energy buffer is `volume · energyCapacityPerVolume` (100 J per block of volume).
//!
//! # Order of a tick
//!
//! Java's `tick` is: read and reset the steam that came in, take the steam out and put energy in
//! and water out inside one transaction, push the vent tank's water to the vents, push the energy
//! to the valves, then update the rotation and the gauge. The transaction is committed only when
//! the condensed water found room, so a turbine whose vents are full consumes no steam at all.

use crate::blocks::TurbineBlocks;
use crate::contents::FormState;
use mekanism_api::AutomationType;
use mekanism_api::chemical::{
    ChemicalAttributeValidator, ChemicalResource, ChemicalResourceCodec, ChemicalTank, ids,
};
use mekanism_api::datamaps::chemical::attribute::ChemicalAttribute;
use mekanism_api::energy::{EnergyContainer, EnergyHandler};
use mekanism_api::fluid::FluidTank;
use mekanism_api::math::{clamp_to_int, multiply_clamped_i32};
use mekanism_api::resource::{LargeResourceStack, ResourceContainer, ResourceTagCodec};
use mekanism_api::serialization_constants;
use mekanism_capabilities::energy::VariableCapacityEnergyContainer;
use mekanism_containers::chemical::VariableCapacityChemicalTank;
use mekanism_containers::fluid::VariableCapacityFluidTank;
use mekanism_generators::GeneratorsConfig;
use mekanism_helpers::transaction::SimpleLongJournal;
use mekanism_multiblock::cache::{BaseMultiblockCache, MultiblockCache};
use mekanism_multiblock::data::{MultiblockBase, MultiblockData, SharedData};
use mekanism_multiblock::manager::MultiblockKind;
use mekanism_multiblock::validator::{CuboidStructureValidator, StructureValidator};
use mekanism_multiblock::world::{MultiblockType, StructureWorld};
use mekanism_multiblocks::output::{Output, OutputPredicate, Outputs};
use mekanism_util::mekanism::{get_scale_of_resource, scale_changed};
use mod_api::{
    BlockPos, Compound, Direction, FluidIdentity, FluidResource, FluidStack, Host, JavaString,
    LevelRef, ResourceHandler, ServerHost, Tag, TransactionContext,
};
use std::any::Any;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

/// `TurbineValidator.MAX_BLADES`: the most blades a rotor column can hold.
pub const MAX_BLADES: i32 = 28;

/// `TurbineValidator.MAX_SIZE`: the framework's largest side, which bounds the turbine's height
/// and its two horizontal sizes.
pub const MAX_SIZE: i32 = mekanism_multiblock::validator::MAX_SIZE;

/// `TurbineValidator.MAX_BASE`: `MAX_SIZE % 2 == 0 ? MAX_SIZE - 1 : MAX_SIZE`, because a turbine's
/// base must be odd so it has a middle column.
pub const MAX_BASE: i32 = MAX_SIZE - 1;

/// `TurbineMultiblockData.MIN_FLOW_ROTATION_RATIO`: the share of the maximum flow a rotor needs
/// before it turns at all.
pub const MIN_FLOW_ROTATION_RATIO: f64 = 0.1;

/// `TurbineMultiblockData.EXTRA_RATIO_PER_BLADE`: each blade lowers that share by 1.5 %.
pub const EXTRA_RATIO_PER_BLADE: f64 = 0.015;

/// `TurbineMultiblockData.FLOW_RATIO_UPDATE_THRESHOLD`: how much the rotation must change before
/// the client is told.
pub const FLOW_RATIO_UPDATE_THRESHOLD: f32 = 0.001;

/// `FluidType.BUCKET_VOLUME`: the vent tank's capacity before the structure is formed.
pub const BUCKET_VOLUME: i64 = 1000;

/// `TurbineMultiblockData.setBlades`: the share of the maximum flow at which `blades` blades start
/// to spin.
pub fn min_flow_rate_for_spin(blades: i32) -> f64 {
    MIN_FLOW_ROTATION_RATIO + f64::from(blades) * EXTRA_RATIO_PER_BLADE
}

/// `TurbineMultiblockData.getDispersers`: the dispersers the complex's plane holds,
/// `(length − 2) · (width − 2) − 1`.
///
/// The plane is the whole inside of the turbine at the complex's height, minus the complex itself.
pub fn dispersers(length: i32, width: i32) -> i32 {
    (length - 2) * (width - 2) - 1
}

/// `TurbineMultiblockData.getMaxFlowRateDouble`: the steam the turbine can pass in a tick, the
/// smaller of what its dispersers can spread and what its vents can exhaust.
pub fn max_flow_rate(
    lower_volume: i32,
    dispersers: i32,
    vents: i32,
    config: &GeneratorsConfig,
) -> f64 {
    let rate = f64::from(lower_volume)
        * (f64::from(dispersers) * config.turbine_disperser_chemical_flow.get());
    rate.min(f64::from(vents) * config.turbine_vent_chemical_flow.get())
}

/// `TurbineMultiblockData.getUsableCoils`: the coils that blades feed,
/// `min(coils, MAX_BLADES / bladesPerCoil)`.
pub fn usable_coils(coils: i32, blades_per_coil: i32) -> i32 {
    if blades_per_coil <= 0 {
        return 0;
    }
    coils.min(MAX_BLADES / blades_per_coil)
}

/// `TurbineMultiblockData.getMaxProduction`: what the usable coils make at full flow, in joules
/// per tick.
pub fn max_production(usable_coils: i32, energy_per_coil: i32) -> i32 {
    multiply_clamped_i32(usable_coils, energy_per_coil)
}

/// `TurbineMultiblockData.getProductionRate`: what the client is told the turbine makes,
/// `clampToInt(maxProduction · clientFlowRatio)`.
pub fn production_rate(max_production: i32, client_flow_ratio: f32) -> i32 {
    clamp_to_int(f64::from(max_production) * f64::from(client_flow_ratio))
}

/// `TurbineMultiblockData.getMaxWaterOutput`: the water the condensers can make per tick.
pub fn max_water_output(condensers: i32, condenser_rate: i32) -> i32 {
    condensers * condenser_rate
}

/// `TurbineMultiblockData.getSteamCapacity`: `lowerVolume · chemicalPerTank`.
pub fn steam_capacity(lower_volume: i64, chemical_per_tank: i64) -> i64 {
    lower_volume * chemical_per_tank
}

/// The turbine's energy buffer (`setVolume`'s `energyCapacity = volume · energyCapacityPerVolume`).
pub fn energy_capacity(volume: i32, energy_capacity_per_volume: i64) -> i64 {
    i64::from(volume) * energy_capacity_per_volume
}

/// `tick`'s flow: the steam a turbine moves in a tick and the share of its maximum that is.
///
/// `mbToProcess = min(stored, maxFlowRate) · (stored / capacity)`, and the ratio is
/// `mbToProcess / maxFlowRate`. Java answers `None` when less than a millibucket would move.
pub fn flow_for(stored: i64, capacity: i64, max_flow_rate: f64) -> Option<(i32, f64)> {
    if stored <= 0 || capacity <= 0 || max_flow_rate <= 0.0 {
        return None;
    }
    let steam_filled_ratio = stored as f64 / capacity as f64;
    let mb_to_process = (stored as f64).min(max_flow_rate) * steam_filled_ratio;
    if mb_to_process < 1.0 {
        return None;
    }
    Some((clamp_to_int(mb_to_process), mb_to_process / max_flow_rate))
}

/// Whether the rotor turns at `flow_ratio` (`flowRatio > minFlowRateForSpin`).
pub fn spins(flow_ratio: f64, min_flow_rate_for_spin: f64) -> bool {
    flow_ratio > min_flow_rate_for_spin
}

/// The rotation the client is told (`newRotation = flowRatio > minFlowRateForSpin ? flowRatio : 0`).
pub fn client_rotation(flow_ratio: f64, min_flow_rate_for_spin: f64) -> f32 {
    if spins(flow_ratio, min_flow_rate_for_spin) {
        flow_ratio as f32
    } else {
        0.0
    }
}

/// Whether `resource` is `mekanism:steam` (`chemical -> chemical.is(ChemicalIds.STEAM)`).
pub fn is_steam(_host: &dyn Host, resource: &ChemicalResource) -> bool {
    resource.id().as_str() == ids::STEAM
}

/// The water a vent pushes out (`Fluids.WATER`).
pub fn water(_amount: i32) -> Option<FluidResource> {
    let fluid = FluidIdentity::of_name("minecraft:water")?;
    Some(FluidResource::of(&FluidStack {
        fluid,
        // FluidResource.of(Fluids.WATER) has identity only.
        amount: 1,
        components: None,
    }))
}

/// Whether `resource` is water (`fluid -> fluid.is(FluidTags.WATER)`).
///
/// Checks the bound `#minecraft:water` fluid tag when available, falling back to the canonical
/// `minecraft:water` fluid id when the host has no bound tag table (as in unit tests).
pub fn is_water(host: &dyn Host, resource: &FluidResource) -> bool {
    match resource.fluid() {
        FluidIdentity::Resolved(key) => {
            let water_tag =
                mod_api::Identifier::parse("minecraft:water").expect("valid water tag id");
            if let Some(tag) = host.tags().key(&water_tag)
                && let Some(in_tag) = host.tags().fluid_in_tag(*key, tag.typed())
            {
                return in_tag;
            }
            key.id(host).is_some_and(|id| id == "minecraft:water")
        }
        FluidIdentity::Unresolved(unresolved) => unresolved.id().as_str() == "minecraft:water",
        _ => false,
    }
}

/// `SteamInput.getSteamInputAndReset`: the steam that came in since the last tick, and zero.
pub fn take_steam_input(journal: &SimpleLongJournal) -> i64 {
    let steam = journal.get();
    journal.set(0);
    steam
}

/// A valve or a vent's place on the structure (`TurbineMultiblockData.VentData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VentData {
    /// The vent's position.
    pub location: BlockPos,
    /// The face of the structure the vent sits on, which is where the water leaves.
    pub side: Direction,
}

/// How the steam tank decides whether a chemical's attributes let it in
/// (`ChemicalAttributeValidator.DEFAULT.process`).
///
/// Mekanism's default validator reads the chemical's attributes from the `mekanism:chemical` data
/// maps, and Sunrise's test `FakeHost` does not answer data-map reads yet
/// (sunrise-org/sunrise#7729). The answer is therefore a lookup the edge installs: the mod passes
/// [`default_attributes`], which asks the host exactly as Java does, and a test passes
/// [`no_attributes`], because the carried data has no attributes on steam or water.
pub type AttributeLookup = Arc<dyn Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync>;

/// The lookup `ChemicalAttributeValidator.DEFAULT.process` makes: every attribute the chemical
/// carries must be one that does not need validation, read from the host's data maps.
pub fn default_attributes() -> AttributeLookup {
    Arc::new(|host, chemical| {
        mekanism_api::chemical::DefaultAttributeValidator.process(host, chemical)
    })
}

/// A lookup that accepts every chemical, for a host that does not answer data-map reads yet
/// (sunrise-org/sunrise#7729). The carried data gives steam and water no attributes, so this is
/// what the data maps answer for them.
pub fn no_attributes() -> AttributeLookup {
    Arc::new(|_, _| true)
}

/// The tank's attribute validator: Java passes no validator and gets the default, whose `process`
/// is the data-map read the lookup above stands in for.
struct TankAttributeValidator(AttributeLookup);

impl ChemicalAttributeValidator for TankAttributeValidator {
    /// Nothing but `process` is asked of the default validator on this path.
    fn validate(&self, attribute: &dyn ChemicalAttribute) -> bool {
        !attribute.needs_validation()
    }

    fn process(&self, host: &dyn Host, resource: &ChemicalResource) -> bool {
        (self.0)(host, resource)
    }
}

/// The turbine's steam tank (`TurbineChemicalTank`): the framework's variable-capacity tank, which
/// journals what it takes in so the menu can show the last tick's input rate.
///
/// Java subclasses `VariableCapacityChemicalTank` to add that journal; Rust cannot subclass, so
/// this wraps one and delegates. The predicates are Java's:
/// `VariableCapacityChemicalTank(multiblock::getSteamCapacity, multiblock.notExternalFormedBiPred(),
/// multiblock.formedBiPred(), chemical -> chemical.is(STEAM), …)`.
pub struct TurbineChemicalTank {
    inner: VariableCapacityChemicalTank,
    form: FormState,
    steam_input: Arc<SimpleLongJournal>,
}

impl TurbineChemicalTank {
    /// A steam tank of `capacity`, gated on `form` and journalling into `steam_input`.
    pub fn new(
        form: &FormState,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        steam_input: Arc<SimpleLongJournal>,
        attributes: AttributeLookup,
    ) -> Self {
        let extract_form = form.handle();
        let insert_form = form.handle();
        let inner = VariableCapacityChemicalTank::create_full(
            capacity,
            move |_, automation: AutomationType| {
                !automation.is_external() && extract_form.is_formed()
            },
            move |_, _| insert_form.is_formed(),
            is_steam,
            None,
            None,
            Some(Arc::new(TankAttributeValidator(attributes))),
            None,
        );
        Self {
            inner,
            form: form.clone(),
            steam_input,
        }
    }

    /// The steam that came in last tick (`getSteamInput`).
    pub fn steam_input(&self) -> i64 {
        self.steam_input.get()
    }

    /// The underlying tank, for a caller that only wants the standard behaviour.
    pub fn inner(&self) -> &VariableCapacityChemicalTank {
        &self.inner
    }
}

impl ResourceContainer<ChemicalResource> for TurbineChemicalTank {
    fn as_stack(&self) -> LargeResourceStack<ChemicalResource> {
        self.inner.as_stack()
    }

    /// `insert`: the framework's insertion, plus the journal when the structure is formed.
    fn insert(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, mekanism_api::resource::TransferError> {
        let inserted = self
            .inner
            .insert(resource, amount, host, tx, automation_type)?;
        if inserted > 0 && self.form.get() {
            // `multiblock.steamInputJournal.addSteam(inserted, transaction)`, journalled so an
            // aborted transaction forgets it.
            self.steam_input
                .add_transactional(i64::from(inserted), host, tx)?;
        }
        Ok(inserted)
    }

    fn extract(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, mekanism_api::resource::TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ChemicalResource>) -> i64 {
        self.inner.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &ChemicalResource) -> bool {
        self.inner.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &ChemicalResource,
        automation_type: AutomationType,
    ) -> bool {
        self.inner
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<ChemicalResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), mod_api::InvalidTransactionContext> {
        self.inner.set_contents(contents, tx)
    }
}

impl ChemicalTank for TurbineChemicalTank {
    fn attribute_validator(&self) -> &dyn ChemicalAttributeValidator {
        self.inner.attribute_validator()
    }
}

/// The turbine's own fields on top of the framework's (`TurbineMultiblockData`'s non-tank state).
pub struct TurbineMultiblockData {
    base: MultiblockBase,
    form: FormState,
    /// The steam (`chemicalTank`), which journals what it took in.
    pub chemical_tank: Arc<TurbineChemicalTank>,
    /// The water the condensers make (`ventTank`).
    pub vent_tank: Arc<VariableCapacityFluidTank>,
    /// The energy the valves push out (`energyContainer`).
    pub energy_container: Arc<mekanism_capabilities::energy::BasicEnergyContainer>,
    /// The energy buffer `volume · energyCapacityPerVolume` (`energyCapacity`), read by the
    /// container so formation and the client both change it.
    energy_capacity: Arc<AtomicI64>,
    /// Blades on the rotor column (`blades`).
    blades: i32,
    /// The share of the maximum flow at which the rotor turns (`minFlowRateForSpin`).
    pub min_flow_rate_for_spin: f64,
    /// Vents on the structure (`vents`).
    pub vents: i32,
    /// Where the vents are and which face they sit on (`ventData`).
    vent_data: Vec<VentData>,
    /// Coils connected to the complex (`coils`).
    pub coils: i32,
    /// Condensers above the complex (`condensers`).
    condensers: Arc<AtomicI32>,
    /// The rotor column's volume, which the steam capacity follows (`lowerVolume`).
    lower_volume: Arc<AtomicI64>,
    /// The rotational complex (`complex`).
    pub complex: Option<BlockPos>,
    /// The steam that came in last tick (`lastSteamInput`).
    pub last_steam_input: i64,
    /// The journal the steam tank writes and the tick empties (`steamInputJournal`).
    pub steam_input: Arc<SimpleLongJournal>,
    /// The steam the last tick moved (`clientFlow`).
    pub client_flow: i32,
    /// The share of the maximum flow the rotor turned at (`clientFlowRatio`).
    pub client_flow_ratio: f32,
    /// The steam gauge's last scale (`prevSteamScale`).
    pub prev_steam_scale: f32,
    /// The comparator level the last tick computed.
    redstone: i32,
    /// The last game tick on which the host-side production tick ran for this formed structure.
    last_host_tick: Option<i64>,
    /// `MekanismGeneratorsConfig.generators`: the module's live settings, whose `turbine` section
    /// this data reads at each use, as Java's `MekanismGeneratorsConfig.generators.*` does.
    config: Arc<GeneratorsConfig>,
}

impl TurbineMultiblockData {
    /// A turbine with no structure yet (`new TurbineMultiblockData(tile)`).
    ///
    /// Every capacity is 0 until the structure's volumes are set, as Java's are. The chemical
    /// attribute answer comes from the host's data maps ([`default_attributes`]).
    pub fn new(config: Arc<GeneratorsConfig>) -> Self {
        Self::with_attributes(config, default_attributes())
    }

    /// A turbine whose steam tank decides attributes through `attributes`
    /// ([`AttributeLookup`]).
    pub fn with_attributes(config: Arc<GeneratorsConfig>, attributes: AttributeLookup) -> Self {
        let form = FormState::new();
        let steam_input = SimpleLongJournal::zero();
        let lower_volume = Arc::new(AtomicI64::new(0));
        let condensers = Arc::new(AtomicI32::new(0));
        let energy_capacity = Arc::new(AtomicI64::new(0));

        let steam_volume = Arc::clone(&lower_volume);
        let steam_config = Arc::clone(&config);
        let chemical_tank = Arc::new(TurbineChemicalTank::new(
            &form,
            move || {
                steam_capacity(
                    steam_volume.load(Ordering::Relaxed),
                    steam_config.turbine_chemical_per_tank.get(),
                )
            },
            Arc::clone(&steam_input),
            attributes,
        ));

        // `VariableCapacityFluidTank.output(this, () -> isFormed() ? condensers * condenserRate :
        // FluidType.BUCKET_VOLUME, fluid -> fluid.is(WATER), this)`.
        let vent_form = form.clone();
        let vent_condensers = Arc::clone(&condensers);
        let vent_config = Arc::clone(&config);
        let vent_tank = Arc::new(VariableCapacityFluidTank::output_for_multiblock(
            form.handle(),
            move || {
                if vent_form.get() {
                    i64::from(vent_condensers.load(Ordering::Relaxed))
                        * i64::from(vent_config.condenser_rate.get())
                } else {
                    BUCKET_VOLUME
                }
            },
            is_water,
            None,
        ));

        // `VariableCapacityEnergyContainer.create(this::getEnergyCapacity, _ -> isFormed(),
        // automationType -> automationType.isInternal() && isFormed(), this)`.
        let energy_form_extract = form.clone();
        let energy_form_insert = form.clone();
        let energy_cap = Arc::clone(&energy_capacity);
        let energy_container = Arc::new(
            VariableCapacityEnergyContainer::create_with_predicates(
                move || energy_cap.load(Ordering::Relaxed),
                move |_| energy_form_extract.get(),
                move |automation: AutomationType| {
                    automation.is_internal() && energy_form_insert.get()
                },
                None,
            )
            .expect("the turbine's energy capacity starts at 0 and only grows"),
        );

        let mut base = MultiblockBase::new();
        base.chemical_tanks
            .push(Arc::clone(&chemical_tank) as Arc<dyn ChemicalTank>);
        base.fluid_tanks
            .push(Arc::clone(&vent_tank) as Arc<dyn FluidTank>);
        base.energy_container = Some(Arc::clone(&energy_container) as Arc<dyn EnergyContainer>);
        Self {
            base,
            form,
            chemical_tank,
            vent_tank,
            energy_container,
            energy_capacity,
            blades: 0,
            min_flow_rate_for_spin: MIN_FLOW_ROTATION_RATIO,
            vents: 0,
            vent_data: Vec::new(),
            coils: 0,
            condensers,
            lower_volume,
            complex: None,
            last_steam_input: 0,
            steam_input,
            client_flow: 0,
            client_flow_ratio: 0.0,
            prev_steam_scale: 0.0,
            redstone: 0,
            last_host_tick: None,
            config,
        }
    }

    /// Keeps the tanks' and energy container's formed gate aligned with `base.is_formed()`.
    pub fn sync_form(&self) {
        self.form.sync(self.base.is_formed());
    }

    /// Claims the host-side production tick for game tick `now`, returning `false` if another
    /// casing/valve/vent already ticked this formed turbine on the same tick.
    pub fn claim_host_tick(&mut self, now: i64) -> bool {
        if self.last_host_tick == Some(now) {
            return false;
        }
        self.last_host_tick = Some(now);
        true
    }

    /// The module's live settings (`MekanismGeneratorsConfig.generators`).
    pub fn config(&self) -> &GeneratorsConfig {
        &self.config
    }

    /// The blades on the rotor column (`blades()`).
    pub const fn blades(&self) -> i32 {
        self.blades
    }

    /// Sets the blades, which is what the flow ratio needed to spin follows (`setBlades`).
    ///
    /// # Panics
    /// Java throws `IllegalArgumentException` for a negative count; so does this.
    pub fn set_blades(&mut self, value: i32) {
        assert!(value >= 0, "value must be positive: {value}");
        self.blades = value;
        self.min_flow_rate_for_spin = min_flow_rate_for_spin(value);
    }

    /// The condensers above the complex (`condensers`).
    pub fn condensers(&self) -> i32 {
        self.condensers.load(Ordering::Relaxed)
    }

    /// Sets the condenser count, which the vent tank's capacity follows.
    pub fn set_condensers(&mut self, condensers: i32) {
        self.condensers.store(condensers, Ordering::Relaxed);
    }

    /// The rotor column's volume (`lowerVolume`).
    pub fn lower_volume(&self) -> i64 {
        self.lower_volume.load(Ordering::Relaxed)
    }

    /// Sets the rotor column's volume (`lowerVolume`), which the steam capacity follows.
    pub fn set_lower_volume(&mut self, lower_volume: i64) {
        self.lower_volume.store(lower_volume, Ordering::Relaxed);
    }

    /// Where the vents are (`ventData`).
    pub fn vent_data(&self) -> &[VentData] {
        &self.vent_data
    }

    /// Takes the vents formation found (`updateVentData`).
    pub fn update_vent_data(&mut self, vents: Vec<VentData>) {
        self.vents = vents.len() as i32;
        self.vent_data = vents;
    }

    /// The dispersers on the complex's plane (`getDispersers`).
    pub fn dispersers(&self) -> i32 {
        dispersers(self.base.length(), self.base.width())
    }

    /// The steam the turbine can move in a tick (`getMaxFlowRateDouble`).
    pub fn max_flow_rate(&self) -> f64 {
        max_flow_rate(
            self.lower_volume() as i32,
            self.dispersers(),
            self.vents,
            &self.config,
        )
    }

    /// The steam the turbine can move in a tick as an integer (`getMaxFlowRate`).
    pub fn max_flow_rate_int(&self) -> i32 {
        clamp_to_int(self.max_flow_rate())
    }

    /// The steam tank's capacity (`getSteamCapacity`).
    pub fn steam_capacity(&self) -> i64 {
        steam_capacity(
            self.lower_volume(),
            self.config.turbine_chemical_per_tank.get(),
        )
    }

    /// The coils the blades feed (`getUsableCoils`).
    pub fn usable_coils(&self) -> i32 {
        usable_coils(self.coils, self.config.turbine_blades_per_coil.get())
    }

    /// What the coils make at full flow (`getMaxProduction`).
    pub fn max_production(&self) -> i32 {
        max_production(
            self.usable_coils(),
            self.config.turbine_energy_per_coil.get(),
        )
    }

    /// What the client is told the turbine makes (`getProductionRate`).
    pub fn production_rate(&self) -> i32 {
        production_rate(self.max_production(), self.client_flow_ratio)
    }

    /// The water the condensers can make per tick (`getMaxWaterOutput`).
    pub fn max_water_output(&self) -> i32 {
        max_water_output(self.condensers(), self.config.condenser_rate.get())
    }

    /// The turbine's energy buffer (`getEnergyCapacity`).
    pub fn energy_capacity(&self) -> i64 {
        self.energy_capacity.load(Ordering::Relaxed)
    }

    /// Sets the energy buffer, which the formation and the client's update tag do
    /// (`setVolume`'s `energyCapacity = volume * energyCapacityPerVolume`).
    pub fn update_energy_capacity(&mut self, volume: i32) {
        self.energy_capacity.store(
            energy_capacity(volume, self.config.turbine_energy_capacity_per_volume.get()),
            Ordering::Relaxed,
        );
    }

    /// Rebuilds the two output lists from the structure's valves and vents (`updateEjectors`).
    ///
    /// Java caches each valve's cache in its tile and adds it to the list; a ported cache is not
    /// `Clone` and the multiblock's data cannot hold one, so the casing tile owns the lists and
    /// rebuilds them here (`PORTING.md` §2).
    pub fn update_ejectors(
        &self,
        level: LevelRef,
        energy: &mut Outputs<dyn EnergyHandler>,
        fluid: &mut Outputs<dyn ResourceHandler<FluidResource>>,
    ) {
        energy.clear();
        fluid.clear();
        for (pos, valve) in mekanism_multiblock::data::valves_of(&self.base) {
            let [dx, dy, dz] = valve.side.normal();
            let at = [pos.x + dx, pos.y + dy, pos.z + dz];
            energy.push(Output::new(
                energy_cache(level, at, Some(valve.side.opposite())),
                OutputPredicate::Always,
            ));
        }
        for vent in &self.vent_data {
            let [dx, dy, dz] = vent.side.normal();
            let at = [
                vent.location.x + dx,
                vent.location.y + dy,
                vent.location.z + dz,
            ];
            fluid.push(Output::new(
                fluid_cache(level, at, Some(vent.side.opposite())),
                OutputPredicate::Always,
            ));
        }
    }
}

/// `Capabilities.ENERGY.createCache(level, pos, side)`: the valve's neighbour's energy handler.
fn energy_cache(
    level: LevelRef,
    at: [i32; 3],
    side: Option<Direction>,
) -> mod_api::BlockCapabilityCache<dyn EnergyHandler> {
    mekanism_capabilities::capabilities::ENERGY_CAP.create_cache(level, at, side)
}

/// `Capabilities.FLUID.createCache(level, pos, side)`: the vent's neighbour's fluid handler.
fn fluid_cache(
    level: LevelRef,
    at: [i32; 3],
    side: Option<Direction>,
) -> mod_api::BlockCapabilityCache<dyn mod_api::ResourceHandler<FluidResource>> {
    mekanism_capabilities::capabilities::FLUID_CAP.create_cache(level, at, side)
}

impl TurbineMultiblockData {
    /// One tick of the turbine, from the tile that has the host (`TurbineMultiblockData.tick`).
    ///
    /// The order is Java's: the steam that arrived, the steam out and the energy and water in, the
    /// vent tank to the vents, the energy to the valves, the rotation and the steam gauge. Returns
    /// whether the client must be told.
    ///
    /// The steam step is one transaction, committed only when the condensed water found room in
    /// the vent tank: a turbine whose vents are full takes no steam and makes no energy this tick,
    /// which is what Java's `Transaction.openRoot()` plus its conditional `commit` gives it.
    pub fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        energy: &mut Outputs<dyn EnergyHandler>,
        fluid: &mut Outputs<dyn ResourceHandler<FluidResource>>,
    ) -> bool {
        self.form.sync(self.base.is_formed());
        if !self.base.is_formed() {
            return false;
        }
        self.last_steam_input = take_steam_input(&self.steam_input);

        let stored = self.chemical_tank.amount_as_long();
        let mut flow = 0;
        let mut flow_ratio = 0.0;
        if stored > 0 {
            let capacity = self
                .chemical_tank
                .capacity_as_long(host, self.chemical_tank.resource().as_ref());
            if let Some((wanted, ratio)) = flow_for(stored, capacity, self.max_flow_rate()) {
                flow = wanted;
                let water_output = self.max_water_output();
                let min_ratio = self.min_flow_rate_for_spin;
                let production = self.max_production();
                let tank = Arc::clone(&self.chemical_tank);
                let vent = Arc::clone(&self.vent_tank);
                let container = Arc::clone(&self.energy_container);
                let mut flow_after = flow;
                let mut ratio_after = 0.0;
                let transfer = mekanism_generators::generator::conditional_transfer(
                    host,
                    |host, tx| -> Result<_, Box<dyn std::error::Error + Send + Sync>> {
                        let Some(steam) = tank.resource() else {
                            // Nothing stored after all: nothing flowed.
                            flow_after = 0;
                            return Ok(None);
                        };
                        let extracted =
                            tank.extract(&steam, flow, host, tx, AutomationType::Internal)?;
                        if extracted != flow {
                            // We were unable to actually have anything flow, so mark that as the case.
                            flow_after = 0;
                            return Ok(None);
                        }
                        ratio_after = ratio;
                        if ratio >= min_ratio {
                            let produced = clamp_to_int(f64::from(production) * ratio);
                            if produced > 0 {
                                // Insert energy allowing any excess to be discharged.
                                container.insert_energy(
                                    produced,
                                    host,
                                    tx,
                                    AutomationType::Internal,
                                )?;
                            }
                        }
                        let water_produced = flow.min(water_output);
                        if water_produced <= 0 {
                            return Ok(Some(()));
                        }
                        let Some(resource) = water(water_produced) else {
                            return Err("Water resource unavailable".into());
                        };
                        let inserted = vent.insert(
                            &resource,
                            water_produced,
                            host,
                            tx,
                            AutomationType::Internal,
                        )?;
                        Ok((inserted == water_produced).then_some(()))
                    },
                );
                if let Err(error) = transfer {
                    log::error!("Turbine transfer failed: {error:?}");
                    flow_after = 0;
                    ratio_after = 0.0;
                }
                flow = flow_after;
                flow_ratio = ratio_after;
            }
        }
        self.client_flow = flow;
        if !fluid.is_empty()
            && !self.vent_tank.is_empty()
            && let Err(error) = fluid.emit_resource(host, tx, &*self.vent_tank, None)
        {
            log::error!("Turbine fluid output failed: {error}");
        }
        // `EnergyUtils.emit(energyOutputTargets, energyContainer, null)`.
        if let Err(error) = energy.emit_energy_from(host, tx, &*self.energy_container) {
            log::error!("Turbine energy output failed: {error}");
        }

        // Only update the rotation if it is enough for spinning, else reset to 0.
        let new_rotation = client_rotation(flow_ratio, self.min_flow_rate_for_spin);
        let mut needs_packet = false;
        if (new_rotation - self.client_flow_ratio).abs() > FLOW_RATIO_UPDATE_THRESHOLD {
            self.client_flow_ratio = new_rotation;
            needs_packet = true;
        }
        let scale = get_scale_of_resource(self.prev_steam_scale, host, &*self.chemical_tank);
        if scale_changed(scale, self.prev_steam_scale) {
            needs_packet = true;
            self.prev_steam_scale = scale;
        }
        self.redstone = mekanism_components::ChemicalContainerType::redstone_signal_from_container(
            host,
            &*self.chemical_tank,
        );
        needs_packet
    }

    /// Writes the turbine's share of the update tag that needs no host (`writeUpdateTag`'s
    /// `SCALE`, `VOLUME`, `LOWER_VOLUME`, `COMPLEX` and `FLOW_RATIO`).
    pub fn write_contents_update_tag(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::SCALE),
            Tag::Float(self.prev_steam_scale.to_bits()),
        );
        tag.insert(
            JavaString::from(serialization_constants::VOLUME),
            Tag::Int(self.base.volume()),
        );
        tag.insert(
            JavaString::from(serialization_constants::LOWER_VOLUME),
            Tag::Int(self.lower_volume() as i32),
        );
        if let Some(complex) = self.complex {
            tag.insert(
                JavaString::from(serialization_constants::COMPLEX),
                mekanism_multiblock::data::block_pos_tag(complex),
            );
        }
        tag.insert(
            JavaString::from(serialization_constants::FLOW_RATIO),
            Tag::Float(self.client_flow_ratio.to_bits()),
        );
    }

    /// Reads [`write_contents_update_tag`](Self::write_contents_update_tag)'s half
    /// (`readUpdateTag`'s `SCALE`, `VOLUME`, `LOWER_VOLUME`, `COMPLEX` and `FLOW_RATIO`).
    pub fn read_contents_update_tag(&mut self, tag: &Compound) {
        self.prev_steam_scale = match tag.get(&JavaString::from(serialization_constants::SCALE)) {
            Some(Tag::Float(bits)) => f32::from_bits(*bits),
            _ => 0.0,
        };
        let volume = match tag.get(&JavaString::from(serialization_constants::VOLUME)) {
            Some(Tag::Int(volume)) => *volume,
            _ => 0,
        };
        self.update_energy_capacity(volume);
        let lower_volume = match tag.get(&JavaString::from(serialization_constants::LOWER_VOLUME)) {
            Some(Tag::Int(lower)) => i64::from(*lower),
            _ => 0,
        };
        self.set_lower_volume(lower_volume);
        self.complex = tag
            .get(&JavaString::from(serialization_constants::COMPLEX))
            .and_then(mekanism_multiblock::data::read_block_pos);
        self.client_flow_ratio =
            match tag.get(&JavaString::from(serialization_constants::FLOW_RATIO)) {
                Some(Tag::Float(bits)) => f32::from_bits(*bits),
                _ => 0.0,
            };
    }

    /// Writes the two tanks, which need a host to name a resource (`writeUpdateTag`'s `CHEMICAL`
    /// and `FLUID`).
    pub fn write_tanks_update_tag(&self, host: &dyn Host, tag: &mut Compound) {
        chemical_resource_codec().store_non_empty(
            host,
            tag,
            serialization_constants::CHEMICAL,
            &self.chemical_tank.as_stack(),
        );
        mekanism_api::fluid::FluidResourceCodec.store_non_empty(
            host,
            tag,
            serialization_constants::FLUID,
            &self.vent_tank.as_stack(),
        );
    }

    /// Reads the two tanks (`readUpdateTag`'s `CHEMICAL` and `FLUID`).
    pub fn read_tanks_update_tag(
        &mut self,
        host: &dyn Host,
        tag: &Compound,
    ) -> Result<(), mod_api::InvalidTransactionContext> {
        let chemical =
            chemical_resource_codec().read_or_empty(host, tag, serialization_constants::CHEMICAL);
        self.chemical_tank.set_contents(chemical, None)?;
        let fluid = mekanism_api::fluid::FluidResourceCodec.read_or_empty(
            host,
            tag,
            serialization_constants::FLUID,
        );
        self.vent_tank.set_contents(fluid, None)?;
        Ok(())
    }
}

/// The steam tank's NBT codec (`LargeResourceStack.CHEMICAL_HELPER`).
fn chemical_resource_codec() -> ChemicalResourceCodec {
    ChemicalResourceCodec
}

impl MultiblockData for TurbineMultiblockData {
    fn base(&self) -> &MultiblockBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MultiblockBase {
        &mut self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn tick(&mut self) -> bool {
        self.form.sync(self.base.is_formed());
        self.base_mut().valves.tick()
    }

    /// `setVolume`'s override: the energy buffer follows the volume.
    ///
    /// Java reaches this through `MultiblockData.setShape` calling the virtual `setVolume`; the
    /// framework's `set_shape` writes the volume field directly, so the turbines does the same work
    /// here, which formation and the client both reach (`PORTING.md` §2).
    fn on_created(&mut self) {
        // Formation applies cached contents and clamps before `set_formed_force(true)` runs on the
        // structure; set `form` here so `vent_tank` uses its formed condenser capacity instead of
        // `BUCKET_VOLUME` during clamping.
        self.form.set(true);
        self.update_energy_capacity(self.base.volume());
    }

    /// `getMultiblockRedstoneLevel`: how full the steam tank is.
    fn redstone_level(&self) -> i32 {
        self.redstone
    }

    fn write_update_tag(&self, tag: &mut Compound) {
        self.base.write_update_tag(tag);
        self.write_contents_update_tag(tag);
    }

    /// The framework's half, then the turbine's host-free values (`readUpdateTag`).
    fn read_update_tag(&mut self, tag: &Compound) {
        self.base.read_update_tag(tag);
        self.read_contents_update_tag(tag);
    }
}

/// What a formation walk reads of a turbine rotor (`TileEntityTurbineRotor.getHousedBlades`).
///
/// The blades live on the rotor block entity, which a library crate cannot reach, so the walk asks
/// this seam — the same shape package E9 uses for the matrix's cells.
pub trait RotorBlades: Send + Sync {
    /// How many blades the rotor at `pos` holds, `None` when there is no rotor there.
    fn housed_blades(&self, world: &dyn StructureWorld, pos: BlockPos) -> Option<i32>;
}

/// `MekanismGeneratorsMultiblocks.TURBINE`'s three factories.
pub struct TurbineKind {
    blocks: TurbineBlocks,
    config: Arc<GeneratorsConfig>,
    rotors: Arc<dyn RotorBlades>,
}

impl TurbineKind {
    /// The type's factories over `blocks`, `config` and the rotor seam.
    pub fn new(
        blocks: TurbineBlocks,
        config: Arc<GeneratorsConfig>,
        rotors: Arc<dyn RotorBlades>,
    ) -> Self {
        Self {
            blocks,
            config,
            rotors,
        }
    }

    /// The block table the rules walk.
    pub const fn blocks(&self) -> TurbineBlocks {
        self.blocks
    }

    /// The module's live settings.
    pub fn config(&self) -> &GeneratorsConfig {
        &self.config
    }
}

impl MultiblockKind for TurbineKind {
    fn multiblock_type(&self) -> MultiblockType {
        crate::TURBINE
    }

    fn create_data(&self) -> SharedData {
        mekanism_multiblock::data::shared(TurbineMultiblockData::new(Arc::clone(&self.config)))
    }

    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        // `MekanismGeneratorsMultiblocks.TURBINE` registers `MultiblockCache::new`.
        Arc::new(Mutex::new(BaseMultiblockCache::with_default_prefabs()))
    }

    fn create_validator(&self) -> Box<dyn StructureValidator> {
        Box::new(CuboidStructureValidator::new(
            crate::validator::TurbineRules::new(
                self.blocks,
                Arc::clone(&self.config),
                Arc::clone(&self.rotors),
            ),
        ))
    }
}
