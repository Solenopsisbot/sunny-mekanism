// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's server lifecycle: the three multiblock types it declares (`MekanismGeneratorsMultiblocks.register`).
//!
//! Java registers the turbine, the fission reactor and the fusion reactor on the mod bus at
//! construction, into a static `MekanismMultiblockRegistry` the level's managers read. Sunrise's
//! registry is a value, not a static ([`mekanism_multiblock::manager::MultiblockRegistry`]), so the
//! mod builds it once per server and a level's `LevelMultiblocks::end_of_tick` walks it.
//!
//! | Type | Kind | Its three factories |
//! |---|---|---|
//! | `mekanismgenerators:industrial_turbine` | [`mekanism_generators_turbine::TurbineKind`] | F1b's data, cache and validator |
//! | `mekanismgenerators:fission_reactor` | [`mekanism_generators_fission::FissionKind`] | F2a's, over the core mod's radiation package |
//! | `mekanismgenerators:fusion_reactor` | [`mekanism_generators_fusion::FusionKind`] | F2b's, reading the chemical attributes from the host's data maps |
//!
//! # What each kind takes from this crate
//!
//! The block keys ([`resolve_blocks`], asked in `Hooks::register` where a key may be requested),
//! the config ([`crate::config::LiveConfig::generators`], which the turbine and the fission
//! reactor read themselves) and, for fission, the radiation package the core mod registered.
//!
//! # Gaps
//!
//! - **The fission reactor's meltdown** hands out radiation through B4's package, which the core
//!   registers; a server that has it is the one that explodes and doses.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, RwLock};

use crate::LOG_TAG;
use mekanism_generators::{ids, multiblocks};
use mekanism_generators_fission::blocks::{FissionBlock, FissionBlocks};
use mekanism_generators_fission::kind::FissionKind;
use mekanism_generators_fusion::blocks::{FusionBlock, FusionBlocks};
use mekanism_generators_fusion::data::{ReactionStarter, default_attributes};
use mekanism_generators_fusion::kind::FusionKind;
use mekanism_generators_turbine::MekanismGeneratorsTurbine;
use mekanism_generators_turbine::blocks::{TurbineBlock, TurbineBlocks};
#[path = "casings.rs"]
pub(crate) mod casings;

#[cfg(test)]
pub(crate) static RUNTIME_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub use mekanism::multiblocks::formed_data;
#[path = "rotor.rs"]
pub mod rotor;
use mekanism_multiblock::manager::{MultiblockKind, MultiblockRegistry};
use mod_api::{ComponentId, Registrar};

/// The module's block keys, as `Hooks::register` asked for them.
///
/// A key is requested once, where registry keys may be requested; the kinds are built later, at
/// `server_started`, from a table that is already resolved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GeneratorBlocks {
    /// The turbine blocks, including the core mod's pressure disperser.
    pub turbine: TurbineBlocks,
    /// The fission reactor's five.
    pub fission: FissionBlocks,
    /// The fusion reactor's five.
    pub fusion: FusionBlocks,
}

impl GeneratorBlocks {
    /// The keys of every block this mod declares for the three multiblocks, asked from `registrar`.
    ///
    /// A key names its block's canonical id; this mod declared all seventeen in `Hooks::blocks`, so
    /// nothing here is a forward reference.
    pub fn resolve(registrar: &mut dyn Registrar) -> Self {
        let mut turbine = TurbineBlocks::new();
        for block in TurbineBlock::ALL {
            let (namespace, path) = block.id();
            turbine.set(block, registrar.block_key(&format!("{namespace}:{path}")));
        }
        let mut fission = FissionBlocks::new();
        for block in FissionBlock::ALL {
            fission.set(block, registrar.block_key(&ids::block_id(block.path())));
        }
        let mut fusion = FusionBlocks::new();
        for block in FusionBlock::ALL {
            fusion.set(block, registrar.block_key(&ids::block_id(block.path())));
        }
        Self {
            turbine,
            fission,
            fusion,
        }
    }
}

/// The keys [`resolve_blocks`] asked for, once.
static BLOCKS: LazyLock<RwLock<Option<GeneratorBlocks>>> = LazyLock::new(|| RwLock::new(None));

/// The multiblock registry the running server's levels walk, once [`server_started`] built it.
static REGISTRY: LazyLock<RwLock<Option<Arc<MultiblockRegistry>>>> =
    LazyLock::new(|| RwLock::new(None));

/// Asks for the three multiblocks' block keys (`Hooks::register`'s half of
/// `MekanismGeneratorsMultiblocks.register`).
pub fn resolve_blocks(registrar: &mut dyn Registrar) {
    *BLOCKS.write().unwrap_or_else(|poison| poison.into_inner()) =
        Some(GeneratorBlocks::resolve(registrar));
}

/// The module's block keys, once [`resolve_blocks`] ran.
pub fn blocks() -> Option<GeneratorBlocks> {
    *BLOCKS.read().unwrap_or_else(|poison| poison.into_inner())
}

/// `MekanismGeneratorsMultiblocks.register`: the turbine's, fission's and fusion's kinds.
pub fn build_registry(
    blocks: GeneratorBlocks,
    config: &crate::config::LiveConfig,
) -> MultiblockRegistry {
    let mut registry = MultiblockRegistry::new();

    MekanismGeneratorsTurbine::register(
        &mut registry,
        blocks.turbine,
        Arc::clone(&config.generators),
        Arc::new(rotor::InstalledRotors),
    );

    // F2a: the fission reactor, over the core mod's radiation package (`IRadiationManager.INSTANCE`
    // and the level's `MELTDOWN_DATA`); `None` is a mod without package B4, where a meltdown has
    // nothing to explode and no dose to hand out.
    let radiation = mekanism::registration::radiation_package()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone();
    let fission: Arc<dyn MultiblockKind> = Arc::new(FissionKind::new(
        blocks.fission,
        Arc::clone(&config.generators),
        radiation,
    ));
    registry.register(fission);

    // F2b: the fusion reactor. Its tanks validate chemical attributes through the host's data maps
    // (`ChemicalAttributeValidator.DEFAULT.process`), and its ignition test is the Hohlraum's
    // `mekanismgenerators:reaction_starter` marker.
    let fusion = FusionKind::new(blocks.fusion, Arc::clone(&config.generators))
        .with_attributes(default_attributes())
        .with_reaction_starter(reaction_starter());
    let fusion: Arc<dyn MultiblockKind> = Arc::new(fusion);
    registry.register(fusion);

    registry
}

/// The fusion reactor's Hohlraum test (`FusionReactorMultiblockData`'s
/// `itemType.has(GeneratorsDataComponents.REACTION_STARTER)`).
///
/// A stack carries the marker when its component patch has it; the default this mod puts on the
/// Hohlraum's item is [`crate::registration::reaction_starter_tag`].
pub fn reaction_starter() -> ReactionStarter {
    let marker = ComponentId::new(&ids::id(
        mekanism_generators::components::REACTION_STARTER_COMPONENT,
    ));
    Arc::new(move |host, item| {
        marker
            .as_ref()
            .is_some_and(|id| item.value(host, id).is_some())
    })
}

/// The server opened its worlds: declare the module's three multiblock types
/// (`MekanismGeneratorsMultiblocks.register`).
pub fn server_started() {
    let Some(blocks) = blocks() else {
        log::error!("{LOG_TAG} no block keys: the three multiblocks are not declared");
        return;
    };
    let Some(config) = crate::config::live() else {
        log::error!("{LOG_TAG} no live config: the three multiblocks are not declared");
        return;
    };
    let registry = build_registry(blocks, &config);
    mekanism::multiblocks::add_module_kinds(&registry);
    log::info!(
        "{LOG_TAG} Declared {} multiblock types: {}",
        registry.kinds().len(),
        multiblocks::TYPES
            .iter()
            .map(|kind| kind.name)
            .collect::<Vec<_>>()
            .join(", ")
    );
    *REGISTRY
        .write()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(Arc::new(registry));
}

/// The server shut down: drop the declarations with the levels they served.
pub fn server_stopped() {
    clear_fission_runtime();
    clear_fusion_runtime();
    mekanism_generators::block_types::clear_adapter_signals();
    *REGISTRY
        .write()
        .unwrap_or_else(|poison| poison.into_inner()) = None;
}

/// The running server's multiblock registry, once [`server_started`] built it.
pub fn registry() -> Option<Arc<MultiblockRegistry>> {
    REGISTRY
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

use mekanism_api::{
    CONFIGURABLE, Configurable,
    chemical::CHEMICALS,
    energy::EnergyContainer,
    heat::{HEAT, HeatHandler},
    lasers::LASER_RECEPTOR,
    resource::ResourceContainer,
    text::LangEntry,
};
use mekanism_generators::{
    lang::GeneratorsLang,
    menus::{self as pages, MenuDecl},
    multiblocks::{FissionValues, FusionValues, TurbineValues},
    network::{
        self, ClickedGeneratorsTileButton, GeneratorsGuiInteract, GeneratorsTileButtonPress,
        GuiEffect, TileKind, TilePane,
    },
};
use mekanism_generators_fission::{
    FISSION_REACTOR, FissionReactorMultiblockData,
    blocks::FissionPortMode,
    cache::FissionReactorCache,
    output::{
        FissionDataLookup, FissionPortChemicalHandler, FissionPortConfigurable,
        FissionPortFluidHandler, FissionPortOutputs, FissionPortState,
    },
    tiles::{FissionCasingTile, FissionLogicAdapterTile, FissionReactorLogic, RedstoneStatus},
};
use mekanism_generators_fusion::{
    MekanismGeneratorsMultiblocks,
    data::{FusionReactorMultiblockData, LiveHohlraum},
    tile::{
        FusionController, FusionPortChemicalHandler, FusionPortConfigurable,
        FusionPortEnergyHandler, FusionPortFluidHandler, FusionPortHeatHandler, FusionPortOutputs,
        FusionPortState, FusionReactorLogic, LaserFocusMatrix, LaserFocusMatrixReceptor,
        LiveFusionLookup, LogicAdapter, PortMode,
    },
};
use mekanism_generators_turbine::turbine::TurbineMultiblockData;
use mekanism_multiblock::{
    MultiblockData, MultiblockType,
    data::{SharedData, valves_of},
    tiles::CasingMenuValues,
    world::{from_array, to_array},
};
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockEntityRef, BlockPos, BlockState, Direction, ENERGY,
    FLUIDS, Host, HostSide, HostTransaction, IPayloadContext, InteractionResult, LevelHost,
    LevelRef, LevelWriteHost, MenuRef, MenuReplace, ModMenuOpen, NeighbourUpdate, PlayerRef,
    ServerHost, TransactionContext,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Casing {
    Turbine,
    Fission,
    FissionAdapter,
    FusionController,
    FusionAdapter,
    FusionBlock,
}

impl Casing {
    fn at(keys: GeneratorBlocks, state: mod_api::BlockState) -> Option<Self> {
        match keys.fission.block_of(state) {
            Some(FissionBlock::FissionReactorCasing | FissionBlock::FissionReactorPort) => {
                return Some(Self::Fission);
            }
            Some(FissionBlock::FissionReactorLogicAdapter) => return Some(Self::FissionAdapter),
            _ => {}
        }
        if let Some(block) = keys.fusion.block_of(state) {
            return Some(match block {
                FusionBlock::LogicAdapter => Self::FusionAdapter,
                FusionBlock::Controller => Self::FusionController,
                _ => Self::FusionBlock,
            });
        }
        matches!(
            keys.turbine.block_of(state),
            Some(TurbineBlock::Casing | TurbineBlock::Vent | TurbineBlock::Valve)
        )
        .then_some(Self::Turbine)
    }

    fn kind(self) -> MultiblockType {
        match self {
            Self::Fission | Self::FissionAdapter => mekanism_generators_fission::FISSION_REACTOR,
            Self::FusionController | Self::FusionAdapter | Self::FusionBlock => {
                mekanism_generators_fusion::MekanismGeneratorsMultiblocks::FUSION_REACTOR
            }
            Self::Turbine => mekanism_generators_turbine::TURBINE,
        }
    }

    fn interaction(self) -> TileKind {
        match self {
            Self::Fission => TileKind::FissionReactorCasing,
            Self::FissionAdapter => TileKind::FissionReactorLogicAdapter,
            Self::FusionAdapter => TileKind::FusionReactorLogicAdapter,
            Self::FusionController | Self::FusionBlock => TileKind::FusionReactorBlock,
            Self::Turbine => TileKind::Other,
        }
    }

    fn main(self) -> Option<&'static MenuDecl> {
        Some(match self {
            Self::Fission => &pages::FISSION_REACTOR,
            Self::FissionAdapter => &pages::FISSION_REACTOR_LOGIC_ADAPTER,
            Self::FusionController => &pages::FUSION_REACTOR_CONTROLLER,
            Self::FusionAdapter => &pages::FUSION_REACTOR_LOGIC_ADAPTER,
            Self::Turbine => &pages::INDUSTRIAL_TURBINE,
            Self::FusionBlock => return None,
        })
    }

    fn tab(self, button: ClickedGeneratorsTileButton) -> Option<&'static MenuDecl> {
        button.menu(match self {
            Self::Fission | Self::FissionAdapter => TilePane::FissionReactorCasing,
            Self::FusionController => TilePane::FusionReactorController,
            Self::Turbine => TilePane::TurbineCasing,
            _ => return None,
        })
    }

    fn accepts(self, page: &MenuDecl) -> bool {
        self.main() == Some(page)
            || ClickedGeneratorsTileButton::ALL
                .iter()
                .any(|b| self.tab(*b) == Some(page))
    }
}

#[derive(Clone)]
struct Resident {
    level: LevelRef,
    pos: BlockPos,
    tile: BlockEntityRef,
    casing: Casing,
    data: SharedData,
}

impl Resident {
    fn resolve(host: &dyn Host, level: LevelRef, pos: BlockPos) -> Option<Self> {
        let tile = host.block_entity(level, to_array(pos))?;
        let casing = Casing::at(blocks()?, level.block_state(host, to_array(pos))?)?;
        let data = formed_data(host, level, pos, casing.kind())?;
        Some(Self {
            level,
            pos,
            tile,
            casing,
            data,
        })
    }

    fn current(&self, host: &dyn Host, player: PlayerRef) -> bool {
        player.level(host) == Some(self.level)
            && Self::resolve(host, self.level, self.pos).is_some_and(|r| {
                r.tile == self.tile && r.casing == self.casing && Arc::ptr_eq(&r.data, &self.data)
            })
    }

    fn values(&self, host: &mut dyn ServerHost) -> Result<Option<Vec<i32>>, String> {
        let data = self.data.lock().expect("generator multiblock lock");
        if !data.base().is_formed() {
            return Ok(None);
        }
        let mut values = CasingMenuValues::new(data.base());
        if let Some(r) = data.as_any().downcast_ref::<FusionReactorMultiblockData>() {
            let logic = if self.casing == Casing::FusionAdapter {
                self.logic(host)?
            } else {
                None
            };
            let cooled = if self.casing == Casing::FusionAdapter {
                mod_api::read_state(host, self.tile, &keys()?.cooled, |v| {
                    v.copied().unwrap_or(false)
                })
                .map_err(|e| format!("fusion cooling state: {e:?}"))?
            } else {
                false
            };
            let adapter = LogicAdapter::restore((
                logic
                    .as_deref()
                    .and_then(FusionReactorLogic::from_name)
                    .unwrap_or(FusionReactorLogic::Disabled),
                cooled,
            ));
            FusionValues {
                rate: r.injection_rate(),
                mode: adapter.logic.id(),
                active_cooled: adapter.active_cooled,
                outputting: adapter.check_mode(r),
                burning: r.is_burning(),
                plasma: r.last_plasma_temperature(),
                case: r.last_case_temperature(),
                transfer_loss: r.last_transfer_loss,
                environment_loss: r.last_environment_loss,
                stored: r.energy_container.amount_as_long(),
                capacity: r.energy_container.capacity_as_long(),
                generating: r.passive_generation(false, true),
                water: r.water_tank.amount_as_long(),
                max_water: r.max_water(),
                steam: r.steam_tank.amount_as_long(),
                max_steam: r.max_steam(),
                deuterium: r.deuterium_tank.amount_as_long(),
                tritium: r.tritium_tank.amount_as_long(),
                fuel: r.fuel_tank.amount_as_long(),
                fuel_capacity: r.config().fusion_fuel_capacity.get(),
                passive_min: r.min_injection_rate(false),
                passive_ignition: r.ignition_temperature(false),
                passive_plasma: r.max_plasma_temperature(false),
                passive_case: r.max_casing_temperature(false),
                passive_generation: r.passive_generation(false, false),
                active_min: r.min_injection_rate(true),
                active_ignition: r.ignition_temperature(true),
                active_plasma: r.max_plasma_temperature(true),
                active_case: r.max_casing_temperature(true),
                active_generation: r.passive_generation(true, false),
                steam_production: r.steam_per_tick(false),
            }
            .append(&mut values.data);
        } else if let Some(r) = data.as_any().downcast_ref::<FissionReactorMultiblockData>() {
            let powered = self.level.has_neighbor_signal(host, to_array(self.pos));
            let (mode_ordinal, status) = if self.casing == Casing::FissionAdapter {
                let ratio = r.config().fission_excess_waste_ratio.get();
                if let Some(live_adapter) = fission_adapter_of(self.tile) {
                    let mut adapter = live_adapter
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    // Power-change side effects run on server tick / neighbor_changed; this
                    // readout reflects the current live power and control_type.
                    let _changed = adapter.update_power(powered);
                    let can_function = adapter.can_function_state();
                    let status = adapter.status_server(host, r, ratio, can_function);
                    (adapter.logic().ordinal() as i32, status)
                } else {
                    let mut adapter = FissionLogicAdapterTile::new();
                    if let Some(name) = self.logic(host)?
                        && let Some(mode) = FissionReactorLogic::from_name(&name)
                    {
                        // Return value only signals whether the temporary mode changed.
                        let _changed = adapter.set_logic(mode);
                    }
                    let _changed = adapter.update_power(powered);
                    let can_function = adapter.can_function_state();
                    let status = adapter.status_server(host, r, ratio, can_function);
                    (adapter.logic().ordinal() as i32, status)
                }
            } else {
                let adapter = FissionLogicAdapterTile::new();
                let status = adapter.status_server(
                    host,
                    r,
                    r.config().fission_excess_waste_ratio.get(),
                    powered,
                );
                (adapter.logic().ordinal() as i32, status)
            };
            FissionValues {
                active: r.is_active(),
                force_disabled: r.is_force_disabled(),
                last_burn: r.last_burn_rate,
                last_boil: r.last_boil_rate,
                temperature: r.temperature(),
                damage: r.reactor_damage,
                rate_limit: r.rate_limit,
                max_burn: r.max_burn_rate(),
                heat_capacity: r.heat_capacitor.heat_capacity(host),
                area: r.surface_area(),
                efficiency: FissionCasingTile::new().boil_efficiency(r.boil_efficiency()),
                mode: mode_ordinal,
                status: status.ordinal() as i32,
                fuel: r.fuel_tank.amount_as_long(),
                fuel_cap: r.fuel_tank.capacity_as_long(host, None),
                waste: r.waste_tank.amount_as_long(),
                waste_cap: r.waste_tank.capacity_as_long(host, None),
                heated: r.heated_coolant_tank.amount_as_long(),
                heated_cap: r.heated_coolant_tank.capacity_as_long(host, None),
                coolant_water: r.coolant_tank.fluid_tank().amount_as_long(),
                coolant_chemical: r.coolant_tank.chemical_tank().amount_as_long(),
                coolant_cap: r.coolant_tank.chemical_tank().capacity_as_long(host, None),
            }
            .append(&mut values.data);
        } else if let Some(r) = data.as_any().downcast_ref::<TurbineMultiblockData>() {
            TurbineValues {
                production: r.production_rate(),
                flow: r.client_flow,
                flow_ratio: f64::from(r.client_flow_ratio),
                min_flow_ratio: r.min_flow_rate_for_spin,
                steam: r.chemical_tank.amount_as_long(),
                steam_capacity: r.steam_capacity(),
                max_flow: r.max_flow_rate_int(),
                stored: r.energy_container.amount_as_long(),
                capacity: r.energy_capacity(),
                last_input: r.last_steam_input,
                lower_volume: r.lower_volume(),
                dispersers: r.dispersers(),
                vents: r.vents,
                coils: r.coils,
                blades: r.blades(),
                max_production: r.max_production(),
                max_water: r.max_water_output(),
                disperser_flow: r.config().turbine_disperser_chemical_flow.get(),
                vent_flow: r.config().turbine_vent_chemical_flow.get(),
                blades_per_coil: r.config().turbine_blades_per_coil.get(),
            }
            .append(&mut values.data);
        } else {
            return Ok(None);
        }
        Ok(Some(values.data))
    }

    fn logic(&self, host: &dyn Host) -> Result<Option<String>, String> {
        mod_api::read_state(host, self.tile, &keys()?.logic, |mode| {
            mode.cloned().flatten()
        })
        .map_err(|e| format!("read reactor logic: {e:?}"))
    }

    fn apply(
        &self,
        host: &mut dyn ServerHost,
        packet: GeneratorsGuiInteract,
    ) -> Result<(), String> {
        let Some(effect) = network::gui_interact_effect(packet, self.casing.interaction()) else {
            return Ok(());
        };
        let mut data = self.data.lock().expect("generator multiblock lock");
        if !data.base().is_formed() {
            return Ok(());
        }
        let mode = match effect {
            GuiEffect::SetInjectionRate(rate) => {
                drop(data);
                host.transaction(|host, tx| -> Result<(), String> {
                    let mut data = self.data.lock().expect("generator multiblock lock");
                    if !data.base().is_formed() {
                        return Ok(());
                    }
                    if let Some(r) = data.as_any_mut().downcast_mut() {
                        // The reactor marks itself dirty only for a changed rate.
                        let _changed =
                            mekanism_generators_fusion::tile::injection_rate_from_packet_tx(
                                r, rate, host, tx,
                            )
                            .map_err(|e| format!("fusion injection rate: {e}"))?;
                    }
                    Ok(())
                })
                .map_err(|e| format!("fusion injection rate transaction: {e}"))?;
                return Ok(());
            }
            GuiEffect::SetRateLimit(rate) => {
                if let Some(r) = data
                    .as_any_mut()
                    .downcast_mut::<FissionReactorMultiblockData>()
                {
                    r.set_rate_limit(rate)
                }
                return Ok(());
            }
            GuiEffect::SetFissionActive(active) => {
                if let Some(r) = data
                    .as_any_mut()
                    .downcast_mut::<FissionReactorMultiblockData>()
                {
                    r.set_active(active)
                }
                return Ok(());
            }
            GuiEffect::SetFusionLogicType(value) => {
                let logic = FusionReactorLogic::from_id(value);
                if let Some(adapter) = fusion_adapter_of(self.tile) {
                    let _changed = adapter
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .set_logic(logic);
                }
                logic.name()
            }
            GuiEffect::SetFissionLogicType(value) => {
                let logic = FissionReactorLogic::from_ordinal(value as usize);
                let mut mark_dirty = false;
                if let Some(adapter) = fission_adapter_of(self.tile) {
                    mark_dirty = adapter
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .set_logic(logic);
                }
                drop(data);
                if mark_dirty && let Err(error) = self.tile.set_changed(host) {
                    log::warn!("{LOG_TAG} mark fission adapter changed: {error:?}");
                }
                if self.logic(host)?.as_deref().unwrap_or("disabled") != logic.name() {
                    mod_api::edit_part_state(host, self.tile, &keys()?.logic, |_, _, value| {
                        *value = Some(logic.name().to_owned())
                    })
                    .map_err(|e| format!("write reactor logic: {e:?}"))?;
                }
                return Ok(());
            }
        };
        drop(data);
        if self.logic(host)?.as_deref().unwrap_or("disabled") != mode {
            mod_api::edit_part_state(host, self.tile, &keys()?.logic, |_, _, value| {
                *value = Some(mode.to_owned())
            })
            .map_err(|e| format!("write reactor logic: {e:?}"))?;
        }
        Ok(())
    }

    fn open(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        page: &MenuDecl,
        replace: MenuReplace,
    ) -> Result<bool, String> {
        let Some(key) = mekanism_registration::menu::menu_key(host, &page.id()) else {
            return Err(format!("generator menu {} unavailable", page.name));
        };
        let Some(values) = self.values(host)? else {
            return Ok(false);
        };
        let title = match page.name {
            ids::INDUSTRIAL_TURBINE_MENU => GeneratorsLang::Turbine,
            ids::TURBINE_STATS_MENU => GeneratorsLang::TurbineStats,
            ids::FISSION_REACTOR_STATS_MENU => GeneratorsLang::FissionReactorStats,
            ids::FISSION_REACTOR_MENU | ids::FISSION_REACTOR_LOGIC_ADAPTER_MENU => {
                GeneratorsLang::FissionReactor
            }
            _ => GeneratorsLang::FusionReactor,
        };
        let mut request = ModMenuOpen::new(key, title.translate());
        let pos = to_array(self.pos);
        request.pos = Some(pos);
        request.extra = mekanism_menus::container_type::ContainerTarget::Tile { pos }.to_bytes();
        request.replace = replace;
        request.data = values;
        player
            .open_mod_menu(host, request)
            .map(|menu| menu.is_some())
            .map_err(|e| format!("open {}: {e:?}", page.name))
    }
}

struct BoundMenu {
    resident: Resident,
    published: std::sync::Mutex<Vec<i32>>,
}

#[derive(Clone)]
struct MenuKeys {
    logic: AttachmentKey<Option<String>>,
    cooled: AttachmentKey<bool>,
    opening: AttachmentKey<Option<Arc<BoundMenu>>>,
}
#[cfg(not(test))]
static MENU_KEYS: RwLock<Option<MenuKeys>> = RwLock::new(None);
#[cfg(test)]
thread_local! {
    static TEST_MENU_KEYS: RefCell<Option<MenuKeys>> = const { RefCell::new(None) };
}

fn store_menu_keys(value: MenuKeys) {
    #[cfg(not(test))]
    {
        *MENU_KEYS.write().expect("generator menu keys") = Some(value);
    }
    #[cfg(test)]
    {
        TEST_MENU_KEYS.with(|slot| *slot.borrow_mut() = Some(value));
    }
}

fn keys() -> Result<MenuKeys, String> {
    #[cfg(not(test))]
    {
        MENU_KEYS
            .read()
            .expect("generator menu keys")
            .clone()
            .ok_or_else(|| "generator menu keys unavailable".into())
    }
    #[cfg(test)]
    {
        TEST_MENU_KEYS
            .with(|slot| slot.borrow().clone())
            .ok_or_else(|| "generator menu keys unavailable".into())
    }
}

pub(crate) fn register_menu_state(r: &mut dyn Registrar) -> Result<(), String> {
    use mekanism_api::serialization_constants::LOGIC_TYPE;
    use mod_api::{AttachmentCodec, AttachmentError, CodecContext, Compound, JavaString, Tag};

    fn encode_logic(
        mode: &Option<String>,
        _: &CodecContext,
    ) -> Result<Option<Compound>, AttachmentError> {
        Ok(mode.as_ref().map(|mode| {
            Compound::from([(
                JavaString::from(LOGIC_TYPE),
                Tag::String(JavaString::from(mode.as_str())),
            )])
        }))
    }

    fn decode_logic(tag: &Compound, _: &CodecContext) -> Result<Option<String>, AttachmentError> {
        match tag.get(&JavaString::from(LOGIC_TYPE)) {
            Some(Tag::String(mode)) => Ok(Some(mode.to_string_lossy())),
            _ => Err(AttachmentError::Decode),
        }
    }

    let logic = r.register_attachment_type(
        AttachmentDescriptor::new("mekanismgenerators:reactor_logic", || None::<String>)
            .serialize(AttachmentCodec::new(encode_logic, decode_logic)),
    )?;
    let cooled = r.register_attachment_type(
        AttachmentDescriptor::new("mekanismgenerators:active_cooled", || false).serialize(
            AttachmentCodec::new(
                |active, _| {
                    Ok((*active).then(|| Compound::from([("active_cooled".into(), Tag::Byte(1))])))
                },
                |tag, _| match tag.get(&"active_cooled".into()) {
                    Some(Tag::Byte(value)) => Ok(*value != 0),
                    _ => Err(AttachmentError::Decode),
                },
            ),
        ),
    )?;
    let opening = r.register_attachment_type(AttachmentDescriptor::new(
        "mekanismgenerators:reactor_menu",
        || None,
    ))?;
    store_menu_keys(MenuKeys {
        logic,
        cooled,
        opening,
    });
    Ok(())
}

/// Returns the live menu data words for the formed generator multiblock resident at `(level, pos)`,
/// or `Ok(None)` when unformed or absent.
pub fn menu_values_for(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
) -> Result<Option<Vec<i32>>, String> {
    let Some(resident) = Resident::resolve(host, level, from_array(pos)) else {
        return Ok(None);
    };
    resident.values(host)
}

pub(crate) fn open_main(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    player: PlayerRef,
) -> bool {
    let Some(resident) = Resident::resolve(host, level, from_array(pos)) else {
        return false;
    };
    let Some(page) = resident.casing.main() else {
        return false;
    };
    match resident.open(host, player, page, MenuReplace::CloseFirst) {
        Ok(opened) => opened,
        Err(error) => {
            log::warn!("{LOG_TAG} {error}");
            false
        }
    }
}

pub(crate) fn menu_opened(
    host: &mut dyn ServerHost,
    event: &mod_api::PlayerContainerOpenEvent<'_>,
) {
    let Some(page) = event
        .menu_type
        .strip_prefix("mekanismgenerators:")
        .and_then(pages::by_name)
    else {
        return;
    };
    if ids::SIMPLE_GENERATOR_BLOCKS.contains(&page.name) {
        return;
    }
    let Some(menu) = event.menu else { return };
    let resident = host
        .player(event.player)
        .and_then(|player| player.level(host))
        .zip(event.pos)
        .and_then(|(level, pos)| Resident::resolve(host, level, from_array(pos)))
        .filter(|r| r.casing.accepts(page));
    if let Some(resident) = resident {
        match keys().and_then(|keys| {
            keys.opening
                .set(
                    host,
                    menu.holder(),
                    Some(Arc::new(BoundMenu {
                        resident,
                        published: Default::default(),
                    })),
                )
                .map_err(|e| format!("bind {}: {e:?}", page.name))
        }) {
            Ok(()) => return,
            Err(e) => log::warn!("{LOG_TAG} {e}"),
        }
    }
    menu.close_container(host);
}

fn opening(host: &dyn Host, menu: MenuRef) -> Result<Option<Arc<BoundMenu>>, String> {
    keys()?
        .opening
        .read(host, menu.holder(), |r| r.cloned().flatten())
        .map_err(|e| format!("read generator opening: {e:?}"))
}

pub(crate) fn refresh_menu(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(menu) = player.container_menu(host) else {
        return;
    };
    if menu.container_id(host) == Some(0) {
        return;
    }
    let mut refresh = || -> Result<(), String> {
        let Some(bound) = opening(host, menu)? else {
            return Ok(());
        };
        let resident = &bound.resident;
        if resident.current(host, player)
            && let Some(values) = resident.values(host)?
        {
            let mut published = bound.published.lock().expect("published generator menu");
            for (index, &value) in values.iter().enumerate() {
                if published.get(index) == Some(&value) {
                    continue;
                }
                menu.set_data_slot(host, index, value)
                    .map_err(|e| format!("sync generator slot {index}: {e:?}"))?;
            }
            *published = values;
        } else {
            menu.close_container(host);
        }
        Ok(())
    };
    if let Err(e) = refresh() {
        log::warn!("{LOG_TAG} {e}");
    }
}

fn with_target(
    ctx: &mut dyn IPayloadContext,
    pos: BlockPos,
    action: impl FnOnce(&Resident, &mut dyn ServerHost, PlayerRef) -> Result<(), String>,
) -> Result<(), String> {
    let player = ctx
        .player()
        .map_err(|e| format!("generator packet player: {e:?}"))?;
    let host = ctx
        .server_host()
        .map_err(|e| format!("generator packet host: {e:?}"))?;
    let Some(menu) = player.container_menu(host) else {
        return Ok(());
    };
    let Some(bound) = opening(host, menu)? else {
        return Ok(());
    };
    let r = &bound.resident;
    if r.pos == pos
        && r.current(host, player)
        && mekanism_network::utils::accessible_block_entity(host, player, pos) == Some(r.tile)
    {
        action(r, host, player)?;
    }
    Ok(())
}

pub(crate) fn gui_interact(
    packet: GeneratorsGuiInteract,
    ctx: &mut dyn IPayloadContext,
) -> Result<(), String> {
    with_target(ctx, packet.pos, |r, host, _| r.apply(host, packet))
}

pub(crate) fn tile_button(
    packet: GeneratorsTileButtonPress,
    ctx: &mut dyn IPayloadContext,
) -> Result<(), String> {
    with_target(ctx, packet.pos, |r, host, player| {
        if let Some(page) = r.casing.tab(packet.button_clicked) {
            // A refused or stale opening does not switch pages.
            r.open(host, player, page, MenuReplace::InPlace)?;
        }
        Ok(())
    })
}

struct FusionCooling(LevelRef, BlockPos, BlockEntityRef);
impl mekanism_tile::gui_interaction::GuiInteraction for FusionCooling {
    fn consume(
        &self,
        host: &mut dyn ServerHost,
        interaction: u16,
        _: i32,
    ) -> mekanism_tile::gui_interaction::InteractionOutcome {
        use mekanism_tile::gui_interaction::{InteractionOutcome, ordinal};
        if !matches!(interaction, ordinal::NEXT_MODE | ordinal::PREVIOUS_MODE) {
            return InteractionOutcome::Ignored;
        }
        let Some(r) = Resident::resolve(host, self.0, self.1) else {
            return InteractionOutcome::Ignored;
        };
        if r.tile != self.2 || r.casing != Casing::FusionAdapter {
            return InteractionOutcome::Ignored;
        }
        let mut next_active = None;
        match keys().and_then(|keys| {
            mod_api::edit_part_state(host, r.tile, &keys.cooled, |_, _, active| {
                *active = !*active;
                next_active = Some(*active);
            })
            .map_err(|e| format!("fusion cooling toggle: {e:?}"))
        }) {
            Ok(()) => {
                if let (Some(active), Some(adapter)) = (next_active, fusion_adapter_of(r.tile)) {
                    adapter
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .set_active_cooled(active);
                }
                InteractionOutcome::Handled
            }
            Err(error) => {
                log::warn!("{LOG_TAG} {error}");
                InteractionOutcome::Ignored
            }
        }
    }
}

// ============================================================================================
// Fission live port capabilities, output caches, server tick, and logic-adapter lifecycle
// ============================================================================================

type ResidentDataMap = HashMap<(LevelRef, BlockPos), (BlockEntityRef, SharedData)>;
type FissionPortStateMap = HashMap<(LevelRef, BlockPos), (BlockEntityRef, Arc<FissionPortState>)>;
type FissionAdapterMap = HashMap<BlockEntityRef, Arc<Mutex<FissionLogicAdapterTile>>>;

/// Per-resident `FissionPortState` indexed by `(level, pos)` and verified against `BlockEntityRef`.
static FISSION_PORT_STATES: LazyLock<Mutex<FissionPortStateMap>> = LazyLock::new(Mutex::default);

/// Live formed fission reactor ports indexed by `(level, pos)` so capability providers can resolve
/// formed data without a `&dyn Host` loan while still verifying live resident identity.
static LIVE_FISSION_PORTS: LazyLock<Mutex<ResidentDataMap>> = LazyLock::new(Mutex::default);

/// Per-resident `FissionLogicAdapterTile` instances (`LOGIC_TYPE`, `CONTROL_TYPE`, `REDSTONE`,
/// `prev_status`) keyed by `BlockEntityRef` (`TileEntityFissionReactorLogicAdapter.java`).
static FISSION_ADAPTERS: LazyLock<Mutex<FissionAdapterMap>> = LazyLock::new(Mutex::default);

/// Last observed formed fission reactor per logic-adapter resident so `neighbor_changed`
/// (`LevelWriteHost`) can immediately apply `Activation`-mode `on_power_change`.
static LIVE_FISSION_ADAPTER_DATA: LazyLock<Mutex<HashMap<BlockEntityRef, SharedData>>> =
    LazyLock::new(Mutex::default);

thread_local! {
    /// Per-thread generation-invalidated `FissionPortOutputs` caches keyed by `SharedData` pointer
    /// (`dyn ResourceHandler<ChemicalResource>` is `!Send`).
    static FISSION_OUTPUTS: RefCell<HashMap<usize, FissionPortOutputs>> =
        RefCell::new(HashMap::new());
}

fn fission_port_state(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    default_mode: FissionPortMode,
) -> Arc<FissionPortState> {
    let mut states = FISSION_PORT_STATES
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if let Some((resident, state)) = states.get(&(level, pos))
        && *resident == entity
    {
        return Arc::clone(state);
    }
    let state = Arc::new(FissionPortState::new(default_mode));
    states.insert((level, pos), (entity, Arc::clone(&state)));
    state
}

fn fission_adapter_of(tile: BlockEntityRef) -> Option<Arc<Mutex<FissionLogicAdapterTile>>> {
    FISSION_ADAPTERS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&tile)
        .cloned()
}

fn ensure_fission_adapter(
    host: &dyn Host,
    tile: BlockEntityRef,
) -> Arc<Mutex<FissionLogicAdapterTile>> {
    if let Some(existing) = fission_adapter_of(tile) {
        return existing;
    }
    let mut adapter = FissionLogicAdapterTile::new();
    if let Ok(keys) = keys() {
        match mod_api::read_state(host, tile, &keys.logic, |mode| mode.cloned().flatten()) {
            Ok(Some(name)) => {
                if let Some(mode) = FissionReactorLogic::from_name(&name) {
                    // Return value only reports whether the newly constructed tile's mode changed.
                    let _changed = adapter.set_logic(mode);
                }
            }
            Ok(None) => {}
            Err(error) => {
                log::warn!("{LOG_TAG} reading fission logic mode attachment: {error:?}");
            }
        }
    }
    let arc = Arc::new(Mutex::new(adapter));
    let mut map = FISSION_ADAPTERS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    Arc::clone(map.entry(tile).or_insert(arc))
}

fn lookup_registered_fission_port(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
) -> Option<SharedData> {
    let ports = LIVE_FISSION_PORTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let (resident, data) = ports.get(&(level, pos))?;
    if *resident != entity {
        return None;
    }
    let formed = data
        .lock()
        .expect("fission multiblock lock")
        .base()
        .is_formed();
    formed.then(|| Arc::clone(data))
}

fn fission_data_lookup() -> FissionDataLookup {
    Arc::new(|host, level, pos, entity| {
        if host.block_entity(level, to_array(pos)) != Some(entity) {
            return None;
        }
        if let Some(live) = formed_data(host, level, pos, FISSION_REACTOR) {
            return Some(live);
        }
        lookup_registered_fission_port(level, pos, entity)
    })
}

/// Records all live ports of a formed fission reactor so capability providers at those positions
/// resolve to `shared`, and prunes unformed entries.
pub(crate) fn register_fission_ports(host: &dyn Host, level: LevelRef, shared: &SharedData) {
    let (formed, valve_positions) = {
        let guard = shared.lock().expect("fission multiblock lock");
        let Some(reactor) = guard
            .as_any()
            .downcast_ref::<FissionReactorMultiblockData>()
        else {
            return;
        };
        reactor.sync_form();
        let formed = reactor.base().is_formed();
        let valves: Vec<BlockPos> = valves_of(reactor.base()).keys().copied().collect();
        (formed, valves)
    };
    let mut ports = LIVE_FISSION_PORTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if !formed {
        ports.retain(|_, (_, data)| !Arc::ptr_eq(data, shared));
        return;
    }
    for pos in valve_positions {
        if let Some(entity) = host.block_entity(level, to_array(pos)) {
            let mode = FissionPortState::read_block_mode(host, level, pos)
                .unwrap_or(FissionPortMode::Input);
            let state = fission_port_state(level, pos, entity, mode);
            state.refresh_mode(host, level, pos);
            ports.insert((level, pos), (entity, Arc::clone(shared)));
        }
    }
}

/// Drives one formed fission reactor's server tick (`FissionReactorMultiblockData::tick_server_with_comparator`),
/// guarded by `claim_host_tick(now)`, synced against per-reactor [`FissionPortOutputs`], and
/// updating port comparators when reported.
pub(crate) fn drive_formed_fission_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    shared: &SharedData,
    now: i64,
) -> Result<(bool, Vec<BlockPos>), String> {
    register_fission_ports(host, level, shared);
    let valve_dirs: Vec<(BlockPos, Direction)> = {
        let mut guard = shared.lock().expect("fission multiblock lock");
        let Some(reactor) = guard
            .as_any_mut()
            .downcast_mut::<FissionReactorMultiblockData>()
        else {
            return Ok((false, Vec::new()));
        };
        if !reactor.base().is_formed() || !reactor.claim_host_tick(now) {
            return Ok((false, Vec::new()));
        }
        valves_of(reactor.base())
            .iter()
            .map(|(&vpos, valve)| (vpos, valve.side))
            .collect()
    };

    let mut live_ports = Vec::with_capacity(valve_dirs.len());
    for (vpos, side) in valve_dirs {
        if let Some(port_entity) = host.block_entity(level, to_array(vpos)) {
            let mode = FissionPortState::read_block_mode(host, level, vpos)
                .unwrap_or(FissionPortMode::Input);
            let state = fission_port_state(level, vpos, port_entity, mode);
            live_ports.push((vpos, side, port_entity, state));
        }
    }

    let key = Arc::as_ptr(shared) as *const () as usize;
    let outcome = FISSION_OUTPUTS.with(|cell| {
        let mut map = cell.borrow_mut();
        let outputs = map.entry(key).or_default();
        outputs.sync_valves(host, level, &live_ports);
        host.transaction(|host, tx| -> Result<(bool, Vec<BlockPos>), String> {
            let mut guard = shared.lock().expect("fission multiblock lock");
            let Some(reactor) = guard
                .as_any_mut()
                .downcast_mut::<FissionReactorMultiblockData>()
            else {
                return Ok((false, Vec::new()));
            };
            reactor
                .tick_server_with_comparator(host, level, tx, outputs.outputs_mut())
                .map_err(|error| format!("fission tick: {error}"))
        })
        .map_err(|error| format!("fission tick transaction: {error}"))
    })?;

    let (needs_packet, ref comparator_valves) = outcome;
    if needs_packet {
        // Return value reports whether the chunk was loaded.
        let _loaded = level.send_block_updated(host, to_array(pos));
        if let Err(error) = entity.set_changed(host) {
            log::error!("{LOG_TAG} mark fission casing changed at {pos:?}: {error:?}");
        }
    }
    for &valve_pos in comparator_valves {
        let at = to_array(valve_pos);
        if let Some(source) = level.block_state(host, at)
            && let Err(error) =
                level.update_neighbors(host, at, source, NeighbourUpdate::OutputSignal)
        {
            log::error!("{LOG_TAG} update fission port comparator at {valve_pos:?}: {error:?}");
        }
    }
    Ok(outcome)
}

/// Runs [`FissionReactorMultiblockData::meltdown_happened_with_cache`] with an owned
/// [`FissionReactorCache`] inside the caller's transaction so tank clears, heat reset, scalars,
/// and cache sync commit atomically (`FissionReactorMultiblockData.java:365-398`).
pub fn meltdown_fission_with_cache(
    reactor: &mut FissionReactorMultiblockData,
    host: &mut dyn ServerHost,
    level: LevelRef,
    tx: &TransactionContext,
    cache: Option<&mut FissionReactorCache>,
) -> Result<(), String> {
    reactor
        .meltdown_happened_with_cache(host, level, tx, cache)
        .map_err(|error| format!("fission meltdown with cache: {error}"))
}

fn retire_fission_data(shared: &SharedData) {
    let key = Arc::as_ptr(shared) as *const () as usize;
    FISSION_OUTPUTS.with(|cell| {
        cell.borrow_mut().remove(&key);
    });
    LIVE_FISSION_PORTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .retain(|_, (_, data)| !Arc::ptr_eq(data, shared));
    LIVE_FISSION_ADAPTER_DATA
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .retain(|_, data| !Arc::ptr_eq(data, shared));
}

fn retire_fission_port(level: LevelRef, pos: BlockPos, entity: BlockEntityRef) {
    let removed = {
        let mut ports = LIVE_FISSION_PORTS
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let entry = ports
            .get(&(level, pos))
            .and_then(|(resident, data)| (*resident == entity).then(|| Arc::clone(data)));
        if entry.is_some() {
            ports.remove(&(level, pos));
        }
        entry
    };
    if let Some(data) = removed {
        let formed = data
            .lock()
            .expect("fission multiblock lock")
            .base()
            .is_formed();
        if !formed {
            retire_fission_data(&data);
        }
    }
}

pub(crate) fn fission_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
) {
    let Some(shared) = formed_data(host, level, pos, FISSION_REACTOR) else {
        retire_fission_port(level, pos, entity);
        return;
    };
    let Some(now) = level.game_time(host) else {
        return;
    };
    if let Err(error) = drive_formed_fission_tick(host, level, pos, entity, &shared, now) {
        log::error!("{LOG_TAG} fission reactor tick at {pos:?}: {error}");
    }
}

pub(crate) fn fission_removed(entity: BlockEntityRef) {
    let mut unformed = Vec::new();
    {
        let mut ports = LIVE_FISSION_PORTS
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        ports.retain(|_, (resident, data)| {
            let still_formed = data
                .lock()
                .expect("fission multiblock lock")
                .base()
                .is_formed();
            if !still_formed {
                unformed.push(Arc::clone(data));
                return false;
            }
            *resident != entity
        });
    }
    FISSION_PORT_STATES
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .retain(|_, (resident, _)| *resident != entity);
    for data in unformed {
        retire_fission_data(&data);
    }
}

/// Runs one server tick of a resident `fission_reactor_logic_adapter` against `formed`
/// (`TileEntityFissionReactorLogicAdapter.java:61-101,159-169`).
pub(crate) fn drive_fission_adapter_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    state: BlockState,
    tile: BlockEntityRef,
    formed: Option<SharedData>,
) -> Result<bool, String> {
    let adapter_arc = ensure_fission_adapter(host, tile);
    let powered = level.has_neighbor_signal(host, to_array(pos));

    {
        let mut links = LIVE_FISSION_ADAPTER_DATA
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        match &formed {
            Some(shared) => {
                links.insert(tile, Arc::clone(shared));
            }
            None => {
                links.remove(&tile);
            }
        }
    }

    let mut adapter = adapter_arc
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let power_changed = adapter.update_power(powered);
    if power_changed {
        if let Some(shared) = &formed {
            let mut guard = shared.lock().expect("fission adapter reactor");
            if let Some(reactor) = guard
                .as_any_mut()
                .downcast_mut::<FissionReactorMultiblockData>()
            {
                adapter.on_power_change(reactor);
            }
        }
        if let Err(error) = tile.set_changed(host) {
            log::warn!("{LOG_TAG} mark fission logic adapter changed at {pos:?}: {error:?}");
        }
    }

    if let Some(shared) = &formed {
        let guard = shared.lock().expect("fission adapter reactor");
        if let Some(reactor) = guard
            .as_any()
            .downcast_ref::<FissionReactorMultiblockData>()
        {
            let ratio = reactor.config().fission_excess_waste_ratio.get();
            let can_function = adapter.can_function_state();
            let (mask, powered_input) =
                adapter.signal_mask(host, reactor, pos, ratio, can_function);
            // Publish updated signal before notifying neighbours so readers see the new strength.
            let _changed =
                mekanism_generators::block_types::publish_adapter_signal(tile, mask, powered_input);
            return adapter
                .on_update_server(host, level, pos, state, reactor, ratio, can_function)
                .map_err(|error| format!("fission logic adapter notify: {error:?}"));
        }
    }

    // Unformed reactor: clear emitted signal and notify neighbours once when transitioning to Idle.
    let _changed = mekanism_generators::block_types::publish_adapter_signal(tile, 0, false);
    if adapter.prev_status() != RedstoneStatus::Idle {
        adapter
            .notify(host, level, pos, state, None)
            .map_err(|error| format!("fission logic adapter unformed notify: {error:?}"))?;
        // Return value is true since prev_status != Idle.
        let _updated = adapter.tick(RedstoneStatus::Idle);
        return Ok(true);
    }
    Ok(false)
}

pub(crate) fn fission_adapter_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    tile: BlockEntityRef,
) {
    fission_tick(host, level, pos, tile);
    let Some(state) = level.block_state(host, to_array(pos)) else {
        return;
    };
    let formed = formed_data(host, level, pos, FISSION_REACTOR);
    if let Err(error) = drive_fission_adapter_tick(host, level, pos, state, tile, formed) {
        log::error!("Fission logic adapter at {pos:?}: {error}");
    }
}

pub(crate) fn fission_adapter_removed(tile: BlockEntityRef) {
    fission_removed(tile);
    FISSION_ADAPTERS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .remove(&tile);
    LIVE_FISSION_ADAPTER_DATA
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .remove(&tile);
    // Return value only reports whether a signal entry existed.
    let _cleared = mekanism_generators::block_types::publish_adapter_signal(tile, 0, false);
}

/// Copies a fission logic adapter's sustained data (`LOGIC_TYPE`, `CONTROL_TYPE`) into `tag`.
pub fn write_fission_adapter_sustained(tile: BlockEntityRef, tag: &mut mod_api::Compound) {
    if let Some(adapter) = fission_adapter_of(tile) {
        adapter
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .write_sustained_data(tag);
    }
}

/// Restores a fission logic adapter's sustained data (`LOGIC_TYPE`, `CONTROL_TYPE`) from `tag`.
pub fn read_fission_adapter_sustained(tile: BlockEntityRef, tag: &mod_api::Compound) {
    let mut map = FISSION_ADAPTERS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let adapter = map
        .entry(tile)
        .or_insert_with(|| Arc::new(Mutex::new(FissionLogicAdapterTile::new())));
    adapter
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .read_sustained_data(tag);
}

#[derive(Debug)]
struct FissionPortEntityPart;

#[mod_api::sunrise_part]
impl mod_api::BlockPart for FissionPortEntityPart {}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for FissionPortEntityPart {
    fn block_entity_on_load(&self, event: &mut mod_api::BlockEntityOnLoadEvent<'_>) {
        let mod_api::BlockEntitySideScope::Server(scope) = &mut event.subject else {
            return;
        };
        let Some((entity, level, pos)) =
            scope.with_view(|v| (v.handle(), v.level(), from_array(v.position())))
        else {
            return;
        };
        let mode = FissionPortState::read_block_mode(scope.host(), level, pos)
            .unwrap_or(FissionPortMode::Input);
        let state = fission_port_state(level, pos, entity, mode);
        state.refresh_mode(scope.host(), level, pos);
    }

    fn set_removed(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::SetRemovedEvent,
    ) {
        fission_removed(event.block_entity);
    }

    fn on_chunk_unloaded(&self, host: HostSide<'_>, event: &mut mod_api::OnChunkUnloadedEvent<'_>) {
        if matches!(host, HostSide::Server(_)) {
            fission_removed(event.block_entity);
        }
    }
}

#[derive(Debug)]
struct FissionLogicAdapterEntityPart;

#[mod_api::sunrise_part]
impl mod_api::BlockPart for FissionLogicAdapterEntityPart {}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for FissionLogicAdapterEntityPart {
    fn block_entity_on_load(&self, event: &mut mod_api::BlockEntityOnLoadEvent<'_>) {
        let mod_api::BlockEntitySideScope::Server(scope) = &mut event.subject else {
            return;
        };
        let Some((entity, tag)) = scope.with_view(|v| (v.handle(), v.nbt().clone())) else {
            return;
        };
        let mut adapter = FissionLogicAdapterTile::new();
        adapter.load_additional(&tag);
        if !tag.contains_key(&mod_api::JavaString::from(
            mekanism_api::serialization_constants::LOGIC_TYPE,
        )) && let Ok(keys) = keys()
        {
            match mod_api::read_state(scope.host(), entity, &keys.logic, |mode| {
                mode.cloned().flatten()
            }) {
                Ok(Some(name)) => {
                    if let Some(mode) = FissionReactorLogic::from_name(&name) {
                        // Return value only reports whether the freshly loaded mode changed.
                        let _changed = adapter.set_logic(mode);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    log::warn!("{LOG_TAG} loading fission logic mode attachment: {error:?}");
                }
            }
        }
        FISSION_ADAPTERS
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(entity, Arc::new(Mutex::new(adapter)));
    }

    fn block_entity_save_additional(
        &self,
        host: &dyn LevelHost,
        event: &mut mod_api::BlockEntitySaveAdditionalEvent<'_>,
    ) {
        let Some(entity) = host.block_entity(event.pos) else {
            return;
        };
        if let Some(adapter) = fission_adapter_of(entity) {
            adapter
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .save_additional(event.tag);
        }
    }

    fn set_removed(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::SetRemovedEvent,
    ) {
        fission_adapter_removed(event.block_entity);
    }

    fn on_chunk_unloaded(&self, host: HostSide<'_>, event: &mut mod_api::OnChunkUnloadedEvent<'_>) {
        if matches!(host, HostSide::Server(_)) {
            fission_adapter_removed(event.block_entity);
        }
    }
}

/// Handles immediate redstone `neighbor_changed` updates on `fission_reactor_logic_adapter`
/// (`TileEntityFissionReactorLogicAdapter.java:159-169`).
#[derive(Debug)]
struct FissionLogicAdapterBlockPart;

#[mod_api::sunrise_part]
impl mod_api::BlockPart for FissionLogicAdapterBlockPart {
    fn neighbor_changed(
        &self,
        level: &mut dyn LevelWriteHost,
        event: &mut mod_api::NeighborChangedEvent,
    ) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let Some(entity) = level.block_entity(pos) else {
            return;
        };
        let Some(powered) = level.has_neighbor_signal(pos) else {
            return;
        };
        let Some(adapter_arc) = fission_adapter_of(entity) else {
            return;
        };
        let mut adapter = adapter_arc
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if !adapter.update_power(powered) {
            return;
        }
        let shared = LIVE_FISSION_ADAPTER_DATA
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&entity)
            .cloned();
        if let Some(shared) = shared {
            let mut guard = shared.lock().expect("fission adapter reactor");
            if let Some(reactor) = guard
                .as_any_mut()
                .downcast_mut::<FissionReactorMultiblockData>()
            {
                adapter.on_power_change(reactor);
            }
        }
    }
}

/// Attaches live fission port (`CHEMICALS`, `FLUIDS`, `CONFIGURABLE`) and logic-adapter lifecycle
/// parts (`TileEntityFissionReactorPort.java`, `TileEntityFissionReactorLogicAdapter.java`).
pub(crate) fn attach_fission_capabilities(registrar: &mut dyn Registrar, block_name: &'static str) {
    match block_name {
        ids::FISSION_REACTOR_PORT_BLOCK => {
            let kind = registrar.block_entity_type_key(&ids::block_id(block_name));
            if let Err(error) = registrar.block_entity_part(&kind, FissionPortEntityPart) {
                log::error!("{LOG_TAG} fission port lifecycle part refused: {error:?}");
            }
            let lookup = fission_data_lookup();
            let chem_lookup = Arc::clone(&lookup);
            registrar.block_entity_capability(
                &CHEMICALS,
                &kind,
                move |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_fission_port(at.level, pos, entity) else {
                        return;
                    };
                    let port_state =
                        fission_port_state(at.level, pos, entity, FissionPortMode::Input);
                    let lookup = Arc::clone(&chem_lookup);
                    offer.offer(move || {
                        Box::new(FissionPortChemicalHandler::new(
                            at.level, pos, entity, at.side, port_state, data, lookup,
                        ))
                    });
                },
            );
            let fluid_lookup = Arc::clone(&lookup);
            registrar.block_entity_capability(
                &FLUIDS,
                &kind,
                move |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_fission_port(at.level, pos, entity) else {
                        return;
                    };
                    let port_state =
                        fission_port_state(at.level, pos, entity, FissionPortMode::Input);
                    let lookup = Arc::clone(&fluid_lookup);
                    offer.offer(move || {
                        Box::new(FissionPortFluidHandler::new(
                            at.level, pos, entity, at.side, port_state, data, lookup,
                        ))
                    });
                },
            );
            registrar.block_entity_capability(
                &CONFIGURABLE,
                &kind,
                |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let port_state =
                        fission_port_state(at.level, pos, entity, FissionPortMode::Input);
                    offer.offer(move || {
                        Box::new(FissionPortConfigurable::new(
                            at.level,
                            pos,
                            entity,
                            Some(port_state),
                            None,
                        ))
                    });
                },
            );
        }
        ids::FISSION_REACTOR_LOGIC_ADAPTER_BLOCK => {
            let kind = registrar.block_entity_type_key(&ids::block_id(block_name));
            if let Err(error) = registrar.block_entity_part(&kind, FissionLogicAdapterEntityPart) {
                log::error!("{LOG_TAG} fission logic adapter entity part refused: {error:?}");
            }
            let block_key = registrar.block_key(&ids::block_id(block_name));
            registrar.block_part(block_key, FissionLogicAdapterBlockPart);
        }
        _ => {}
    }
}

fn clear_fission_runtime() {
    LIVE_FISSION_PORTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clear();
    FISSION_PORT_STATES
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clear();
    FISSION_ADAPTERS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clear();
    LIVE_FISSION_ADAPTER_DATA
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clear();
    FISSION_OUTPUTS.with(|cell| cell.borrow_mut().clear());
}

// ============================================================================================
// Fusion live port & laser capabilities, output caches, server tick, and adapter lifecycle
// ============================================================================================

type FusionPortStateMap = HashMap<(LevelRef, BlockPos), (BlockEntityRef, Arc<FusionPortState>)>;
type FusionAdapterMap = HashMap<BlockEntityRef, Arc<Mutex<LogicAdapter>>>;

/// Per-resident `FusionPortState` indexed by `(level, pos)` and verified against `BlockEntityRef`.
static FUSION_PORT_STATES: LazyLock<Mutex<FusionPortStateMap>> = LazyLock::new(Mutex::default);

/// Live formed fusion ports and laser focus matrices indexed by `(level, pos)` so capability
/// providers can answer without a `&dyn Host` loan while still verifying live identity.
static LIVE_FUSION_ENDPOINTS: LazyLock<Mutex<ResidentDataMap>> = LazyLock::new(Mutex::default);

/// Per-resident `LogicAdapter` state (`prev_outputting` edge tracking across ticks).
static FUSION_ADAPTERS: LazyLock<Mutex<FusionAdapterMap>> = LazyLock::new(Mutex::default);

thread_local! {
    /// Per-thread generation-invalidated `FusionPortOutputs` caches keyed by `SharedData` pointer.
    static FUSION_OUTPUTS: RefCell<HashMap<usize, FusionPortOutputs>> =
        RefCell::new(HashMap::new());
}

fn fusion_port_state(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    default_mode: PortMode,
) -> Arc<FusionPortState> {
    let mut states = FUSION_PORT_STATES
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if let Some((resident, state)) = states.get(&(level, pos))
        && *resident == entity
    {
        return Arc::clone(state);
    }
    let state = Arc::new(FusionPortState::new(default_mode));
    states.insert((level, pos), (entity, Arc::clone(&state)));
    state
}

fn fusion_adapter_of(tile: BlockEntityRef) -> Option<Arc<Mutex<LogicAdapter>>> {
    FUSION_ADAPTERS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&tile)
        .cloned()
}

fn ensure_fusion_adapter(host: &dyn Host, tile: BlockEntityRef) -> Arc<Mutex<LogicAdapter>> {
    let adapter_arc = {
        let mut map = FUSION_ADAPTERS
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        Arc::clone(
            map.entry(tile)
                .or_insert_with(|| Arc::new(Mutex::new(LogicAdapter::default()))),
        )
    };
    if let Ok(keys) = keys() {
        let logic =
            match mod_api::read_state(host, tile, &keys.logic, |mode| mode.cloned().flatten()) {
                Ok(Some(name)) => FusionReactorLogic::from_name(&name),
                Ok(None) => None,
                Err(error) => {
                    log::warn!("{LOG_TAG} reading fusion logic mode attachment: {error:?}");
                    None
                }
            };
        let cooled = match mod_api::read_state(host, tile, &keys.cooled, |v| v.copied()) {
            Ok(value) => value,
            Err(error) => {
                log::warn!("{LOG_TAG} reading fusion active_cooled attachment: {error:?}");
                None
            }
        };
        let mut adapter = adapter_arc
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(mode) = logic {
            // Return value only reports whether the synced mode changed.
            let _changed = adapter.set_logic(mode);
        }
        if let Some(active) = cooled {
            adapter.set_active_cooled(active);
        }
    }
    adapter_arc
}

fn lookup_registered_fusion_endpoint(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
) -> Option<SharedData> {
    let endpoints = LIVE_FUSION_ENDPOINTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let (resident, data) = endpoints.get(&(level, pos))?;
    if *resident != entity {
        return None;
    }
    let formed = data
        .lock()
        .expect("fusion multiblock lock")
        .base()
        .is_formed();
    formed.then(|| Arc::clone(data))
}

fn fusion_data_lookup() -> LiveFusionLookup {
    Arc::new(|host, level, pos, entity| {
        if host.block_entity(level, to_array(pos)) != Some(entity) {
            return None;
        }
        if let Some(live) = formed_data(
            host,
            level,
            pos,
            MekanismGeneratorsMultiblocks::FUSION_REACTOR,
        ) {
            return Some(live);
        }
        lookup_registered_fusion_endpoint(level, pos, entity)
    })
}

/// Records all live ports and laser focus matrices of a formed fusion reactor so capability
/// providers resolve to `shared`, and prunes unformed entries.
pub(crate) fn register_fusion_endpoints(host: &dyn Host, level: LevelRef, shared: &SharedData) {
    let (formed, valve_positions, all_locations) = {
        let guard = shared.lock().expect("fusion multiblock lock");
        let Some(reactor) = guard.as_any().downcast_ref::<FusionReactorMultiblockData>() else {
            return;
        };
        reactor.sync_form();
        let formed = reactor.base().is_formed();
        let valves: Vec<BlockPos> = valves_of(reactor.base()).keys().copied().collect();
        let locations: Vec<BlockPos> = reactor.base().locations.iter().copied().collect();
        (formed, valves, locations)
    };
    let mut endpoints = LIVE_FUSION_ENDPOINTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if !formed {
        endpoints.retain(|_, (_, data)| !Arc::ptr_eq(data, shared));
        return;
    }
    for pos in valve_positions {
        if let Some(entity) = host.block_entity(level, to_array(pos)) {
            let active = FusionPortState::read_block_active(host, level, pos).unwrap_or(false);
            let mode = if active {
                PortMode::Output
            } else {
                PortMode::Input
            };
            let state = fusion_port_state(level, pos, entity, mode);
            // Refresh the cached AtomicBool from the live block state property.
            let _mode = state.mode(host, level, pos);
            endpoints.insert((level, pos), (entity, Arc::clone(shared)));
        }
    }
    for pos in all_locations {
        if endpoints.contains_key(&(level, pos)) {
            continue;
        }
        if let Some(entity) = host.block_entity(level, to_array(pos)) {
            endpoints.insert((level, pos), (entity, Arc::clone(shared)));
        }
    }
}

/// Drives one formed fusion reactor's server tick (`FusionPortOutputs::sync`, `tick_reactor` /
/// `tick_server_with_comparator`, comparator notifications, and burning-reactor `kill_entities`),
/// guarded by `claim_host_tick(now)`.
pub(crate) fn drive_formed_fusion_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    shared: &SharedData,
    now: i64,
) -> Result<(bool, Vec<BlockPos>), String> {
    register_fusion_endpoints(host, level, shared);
    let (valve_dirs, locations) = {
        let mut guard = shared.lock().expect("fusion multiblock lock");
        let Some(reactor) = guard
            .as_any_mut()
            .downcast_mut::<FusionReactorMultiblockData>()
        else {
            return Ok((false, Vec::new()));
        };
        if !reactor.base().is_formed() || !reactor.claim_host_tick(now) {
            return Ok((false, Vec::new()));
        }
        let valves: Vec<(BlockPos, Direction)> = valves_of(reactor.base())
            .iter()
            .map(|(&vpos, valve)| (vpos, valve.side))
            .collect();
        (valves, reactor.base().locations.clone())
    };

    let mut live_ports = Vec::with_capacity(valve_dirs.len());
    for (vpos, side) in valve_dirs {
        if let Some(port_entity) = host.block_entity(level, to_array(vpos)) {
            let active = FusionPortState::read_block_active(host, level, vpos).unwrap_or(false);
            let mode = if active {
                PortMode::Output
            } else {
                PortMode::Input
            };
            let state = fusion_port_state(level, vpos, port_entity, mode);
            // Sync the AtomicBool from the live block property before emitting.
            let _mode = state.mode(host, level, vpos);
            live_ports.push((vpos, side, port_entity, state));
        }
    }

    let key = Arc::as_ptr(shared) as *const () as usize;
    let outcome = FUSION_OUTPUTS.with(|cell| {
        let mut map = cell.borrow_mut();
        let outputs = map.entry(key).or_default();
        outputs.sync(level, &live_ports, &locations);
        host.transaction(|host, tx| -> Result<(bool, Vec<BlockPos>), String> {
            let mut guard = shared.lock().expect("fusion multiblock lock");
            let Some(reactor) = guard
                .as_any_mut()
                .downcast_mut::<FusionReactorMultiblockData>()
            else {
                return Ok((false, Vec::new()));
            };
            outputs
                .tick_reactor(reactor, host, tx, &LiveHohlraum)
                .map_err(|error| format!("fusion tick: {error}"))
        })
        .map_err(|error| format!("fusion tick transaction: {error}"))
    })?;

    let (needs_packet, ref comparator_valves) = outcome;
    if needs_packet {
        // Return value reports whether the chunk was loaded.
        let _loaded = level.send_block_updated(host, to_array(pos));
        if let Err(error) = entity.set_changed(host) {
            log::error!("{LOG_TAG} mark fusion block changed at {pos:?}: {error:?}");
        }
    }
    for &valve_pos in comparator_valves {
        let at = to_array(valve_pos);
        if let Some(source) = level.block_state(host, at)
            && let Err(error) =
                level.update_neighbors(host, at, source, NeighbourUpdate::OutputSignal)
        {
            log::error!("{LOG_TAG} update fusion port comparator at {valve_pos:?}: {error:?}");
        }
    }

    // `FusionReactorMultiblockData.java:264-270,307-314`: hurt entities inside death zone while
    // burning (outside the container transaction).
    let is_burning = {
        let guard = shared.lock().expect("fusion multiblock lock");
        guard
            .as_any()
            .downcast_ref::<FusionReactorMultiblockData>()
            .is_some_and(FusionReactorMultiblockData::is_burning)
    };
    if is_burning {
        let guard = shared.lock().expect("fusion multiblock lock");
        if let Some(reactor) = guard.as_any().downcast_ref::<FusionReactorMultiblockData>()
            && let Err(error) = reactor.kill_entities(host, level)
        {
            log::warn!("{LOG_TAG} fusion death-zone check at {pos:?}: {error:?}");
        }
    }

    Ok(outcome)
}

fn retire_fusion_data(shared: &SharedData) {
    let key = Arc::as_ptr(shared) as *const () as usize;
    FUSION_OUTPUTS.with(|cell| {
        cell.borrow_mut().remove(&key);
    });
    LIVE_FUSION_ENDPOINTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .retain(|_, (_, data)| !Arc::ptr_eq(data, shared));
}

fn retire_fusion_endpoint(level: LevelRef, pos: BlockPos, entity: BlockEntityRef) {
    let removed = {
        let mut endpoints = LIVE_FUSION_ENDPOINTS
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let entry = endpoints
            .get(&(level, pos))
            .and_then(|(resident, data)| (*resident == entity).then(|| Arc::clone(data)));
        if entry.is_some() {
            endpoints.remove(&(level, pos));
        }
        entry
    };
    if let Some(data) = removed {
        let formed = data
            .lock()
            .expect("fusion multiblock lock")
            .base()
            .is_formed();
        if !formed {
            retire_fusion_data(&data);
        }
    }
}

pub(crate) fn fusion_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
) {
    let formed = formed_data(
        host,
        level,
        pos,
        MekanismGeneratorsMultiblocks::FUSION_REACTOR,
    );
    if let Some(state) = level.block_state(host, to_array(pos))
        && blocks()
            .and_then(|keys| Casing::at(keys, state))
            .is_some_and(|casing| casing == Casing::FusionController)
        && let Err(error) =
            FusionController::sync_active_property(host, level, pos, formed.is_some())
    {
        log::error!("{LOG_TAG} sync fusion controller active state at {pos:?}: {error:?}");
    }
    let Some(shared) = formed else {
        retire_fusion_endpoint(level, pos, entity);
        return;
    };
    let Some(now) = level.game_time(host) else {
        return;
    };
    if let Err(error) = drive_formed_fusion_tick(host, level, pos, entity, &shared, now) {
        log::error!("{LOG_TAG} fusion reactor tick at {pos:?}: {error}");
    }
}

pub(crate) fn fusion_removed(entity: BlockEntityRef) {
    let mut unformed = Vec::new();
    {
        let mut endpoints = LIVE_FUSION_ENDPOINTS
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        endpoints.retain(|_, (resident, data)| {
            let still_formed = data
                .lock()
                .expect("fusion multiblock lock")
                .base()
                .is_formed();
            if !still_formed {
                unformed.push(Arc::clone(data));
                return false;
            }
            *resident != entity
        });
    }
    FUSION_PORT_STATES
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .retain(|_, (resident, _)| *resident != entity);
    for data in unformed {
        retire_fusion_data(&data);
    }
}

/// Runs one server tick of a resident `fusion_reactor_logic_adapter` against `formed`
/// (`TileEntityFusionReactorLogicAdapter.java:60-88`).
pub(crate) fn drive_fusion_adapter_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    state: BlockState,
    tile: BlockEntityRef,
    formed: Option<SharedData>,
) -> Result<bool, String> {
    if mekanism_tile::gui_interaction::handler(tile).is_none() {
        mekanism_tile::gui_interaction::install(tile, Arc::new(FusionCooling(level, pos, tile)));
    }
    let adapter_arc = ensure_fusion_adapter(host, tile);
    let mut adapter = adapter_arc
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());

    if let Some(shared) = &formed {
        let guard = shared.lock().expect("fusion adapter reactor");
        if let Some(reactor) = guard.as_any().downcast_ref::<FusionReactorMultiblockData>() {
            let mut mask = 0u8;
            if adapter.check_mode(reactor) {
                mask = 1 << 6;
                for side in Direction::ALL {
                    let [dx, dy, dz] = side.normal();
                    if reactor
                        .base()
                        .is_position_outside_bounds(pos.offset(dx, dy, dz))
                    {
                        mask |= 1 << (side as u8);
                    }
                }
            }
            let _changed =
                mekanism_generators::block_types::publish_adapter_signal(tile, mask, false);
            return adapter
                .tick_and_notify(host, level, pos, state, Some(reactor))
                .map_err(|error| format!("fusion logic adapter notify: {error:?}"));
        }
    }

    let _changed = mekanism_generators::block_types::publish_adapter_signal(tile, 0, false);
    adapter
        .tick_and_notify(host, level, pos, state, None)
        .map_err(|error| format!("fusion logic adapter unformed notify: {error:?}"))
}

pub(crate) fn fusion_adapter_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    tile: BlockEntityRef,
) {
    fusion_tick(host, level, pos, tile);
    let Some(state) = level.block_state(host, to_array(pos)) else {
        return;
    };
    let formed = formed_data(
        host,
        level,
        pos,
        MekanismGeneratorsMultiblocks::FUSION_REACTOR,
    );
    if let Err(error) = drive_fusion_adapter_tick(host, level, pos, state, tile, formed) {
        log::error!("Fusion logic adapter at {pos:?}: {error}");
    }
}

pub(crate) fn fusion_adapter_removed(tile: BlockEntityRef) {
    fusion_removed(tile);
    FUSION_ADAPTERS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .remove(&tile);
    // Both removals may find no entry if the adapter never ticked.
    mekanism_tile::gui_interaction::remove(tile);
    let _cleared = mekanism_generators::block_types::publish_adapter_signal(tile, 0, false);
}

#[derive(Debug)]
struct FusionPortEntityPart;

#[mod_api::sunrise_part]
impl mod_api::BlockPart for FusionPortEntityPart {}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for FusionPortEntityPart {
    fn block_entity_on_load(&self, event: &mut mod_api::BlockEntityOnLoadEvent<'_>) {
        let mod_api::BlockEntitySideScope::Server(scope) = &mut event.subject else {
            return;
        };
        let Some((entity, level, pos)) =
            scope.with_view(|v| (v.handle(), v.level(), from_array(v.position())))
        else {
            return;
        };
        let active = FusionPortState::read_block_active(scope.host(), level, pos).unwrap_or(false);
        let mode = if active {
            PortMode::Output
        } else {
            PortMode::Input
        };
        let state = fusion_port_state(level, pos, entity, mode);
        let _mode = state.mode(scope.host(), level, pos);
    }

    fn set_removed(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::SetRemovedEvent,
    ) {
        fusion_removed(event.block_entity);
    }

    fn on_chunk_unloaded(&self, host: HostSide<'_>, event: &mut mod_api::OnChunkUnloadedEvent<'_>) {
        if matches!(host, HostSide::Server(_)) {
            fusion_removed(event.block_entity);
        }
    }
}

/// Creative-mode ignition handler for `laser_focus_matrix` (`TileEntityLaserFocusMatrix.java:32-44`).
struct LaserFocusMatrixConfigurable {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    data: SharedData,
    lookup: LiveFusionLookup,
}

impl Configurable for LaserFocusMatrixConfigurable {
    fn on_sneak_right_click(
        &self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _player: PlayerRef,
    ) -> InteractionResult {
        InteractionResult::Pass
    }

    fn on_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
    ) -> InteractionResult {
        if level != self.level || player.has_infinite_materials(host) != Some(true) {
            return InteractionResult::Pass;
        }
        if host.block_entity(level, to_array(self.pos)) != Some(self.entity) {
            return InteractionResult::Pass;
        }
        let Some(live) = (self.lookup)(host, self.level, self.pos, self.entity) else {
            return InteractionResult::Pass;
        };
        if !Arc::ptr_eq(&live, &self.data) {
            return InteractionResult::Pass;
        }
        match host.transaction(|host, tx| -> Result<bool, String> {
            let guard = live.lock().expect("fusion multiblock lock");
            let Some(reactor) = guard.as_any().downcast_ref::<FusionReactorMultiblockData>() else {
                return Ok(false);
            };
            LaserFocusMatrix::creative_ignite_tx(reactor, host, tx)
                .map_err(|error| format!("laser focus matrix creative ignite: {error:?}"))
        }) {
            Ok(true) => InteractionResult::SuccessServer,
            Ok(false) => InteractionResult::Pass,
            Err(error) => {
                log::error!("{LOG_TAG} {error}");
                InteractionResult::Pass
            }
        }
    }
}

/// Attaches live fusion port (`CHEMICALS`, `FLUIDS`, `ENERGY`, `HEAT`, `CONFIGURABLE`) and laser
/// focus matrix (`LASER_RECEPTOR`, `CONFIGURABLE`) capabilities (`TileEntityFusionReactorPort.java`,
/// `TileEntityLaserFocusMatrix.java`).
pub(crate) fn attach_fusion_capabilities(registrar: &mut dyn Registrar, block_name: &'static str) {
    match block_name {
        ids::FUSION_REACTOR_PORT_BLOCK => {
            let kind = registrar.block_entity_type_key(&ids::block_id(block_name));
            if let Err(error) = registrar.block_entity_part(&kind, FusionPortEntityPart) {
                log::error!("{LOG_TAG} fusion port lifecycle part refused: {error:?}");
            }
            let lookup = fusion_data_lookup();
            let chem_lookup = Arc::clone(&lookup);
            registrar.block_entity_capability(
                &CHEMICALS,
                &kind,
                move |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_fusion_endpoint(at.level, pos, entity)
                    else {
                        return;
                    };
                    let port_state = fusion_port_state(at.level, pos, entity, PortMode::Input);
                    let lookup = Arc::clone(&chem_lookup);
                    offer.offer(move || {
                        Box::new(FusionPortChemicalHandler::new(
                            at.level, pos, entity, at.side, port_state, data, lookup,
                        ))
                    });
                },
            );
            let fluid_lookup = Arc::clone(&lookup);
            registrar.block_entity_capability(
                &FLUIDS,
                &kind,
                move |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_fusion_endpoint(at.level, pos, entity)
                    else {
                        return;
                    };
                    let port_state = fusion_port_state(at.level, pos, entity, PortMode::Input);
                    let lookup = Arc::clone(&fluid_lookup);
                    offer.offer(move || {
                        Box::new(FusionPortFluidHandler::new(
                            at.level, pos, entity, at.side, port_state, data, lookup,
                        ))
                    });
                },
            );
            let energy_lookup = Arc::clone(&lookup);
            registrar.block_entity_capability(
                &ENERGY,
                &kind,
                move |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_fusion_endpoint(at.level, pos, entity)
                    else {
                        return;
                    };
                    let port_state = fusion_port_state(at.level, pos, entity, PortMode::Input);
                    let lookup = Arc::clone(&energy_lookup);
                    offer.offer(move || {
                        Box::new(FusionPortEnergyHandler::new(
                            at.level, pos, entity, at.side, port_state, data, lookup,
                        ))
                    });
                },
            );
            let heat_lookup = Arc::clone(&lookup);
            registrar.block_entity_capability(
                &HEAT,
                &kind,
                move |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_fusion_endpoint(at.level, pos, entity)
                    else {
                        return;
                    };
                    let lookup = Arc::clone(&heat_lookup);
                    offer.offer(move || {
                        Box::new(FusionPortHeatHandler::new(
                            at.level, pos, entity, at.side, data, lookup,
                        ))
                    });
                },
            );
            registrar.block_entity_capability(
                &CONFIGURABLE,
                &kind,
                |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let port_state = fusion_port_state(at.level, pos, entity, PortMode::Input);
                    offer.offer(move || {
                        Box::new(FusionPortConfigurable::new(
                            at.level, pos, entity, port_state,
                        ))
                    });
                },
            );
        }
        ids::LASER_FOCUS_MATRIX_BLOCK => {
            let kind = registrar.block_entity_type_key(&ids::block_id(block_name));
            let lookup = fusion_data_lookup();
            let laser_lookup = Arc::clone(&lookup);
            registrar.block_entity_capability(
                &LASER_RECEPTOR,
                &kind,
                move |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_fusion_endpoint(at.level, pos, entity)
                    else {
                        return;
                    };
                    let lookup = Arc::clone(&laser_lookup);
                    offer.offer(move || {
                        Box::new(LaserFocusMatrixReceptor::new(
                            at.level, pos, entity, data, lookup,
                        ))
                    });
                },
            );
            registrar.block_entity_capability(
                &CONFIGURABLE,
                &kind,
                move |_level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(data) = lookup_registered_fusion_endpoint(at.level, pos, entity)
                    else {
                        return;
                    };
                    let lookup = Arc::clone(&lookup);
                    offer.offer(move || {
                        Box::new(LaserFocusMatrixConfigurable {
                            level: at.level,
                            pos,
                            entity,
                            data,
                            lookup,
                        })
                    });
                },
            );
        }
        _ => {}
    }
}

fn clear_fusion_runtime() {
    LIVE_FUSION_ENDPOINTS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clear();
    FUSION_PORT_STATES
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clear();
    FUSION_ADAPTERS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clear();
    FUSION_OUTPUTS.with(|cell| cell.borrow_mut().clear());
}
