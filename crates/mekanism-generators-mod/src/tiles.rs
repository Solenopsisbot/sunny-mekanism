// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Server adapter for the simple generators. Each entity owns its simulation and exposes
//! that simulation's tanks and energy buffer to capability queries.

use crate::config::LiveConfig;
use mekanism_api::{
    AutomationType, RelativeSide,
    chemical::{CHEMICALS, ChemicalResource, ChemicalResourceCodec, ITEM_CHEMICALS},
    datamaps::chemical::attribute::ChemicalFuel,
    energy::{EnergyContainer, EnergyHandlerAdapter, ITEM_ENERGY},
    fluid::{FluidResourceCodec, ITEM_FLUIDS},
    heat::{HEAT, HeatCapacitor, HeatHandler, ambient_temp_at},
    resource::{ResourceContainer, ResourceHandlerAdapter},
    serialization_constants as nbt,
};
use mekanism_blocks::{AttributeSet, content::blocktype::BlockType};
use mekanism_components::{
    read_list_from_nbt, read_single_from_nbt, save_list_to_nbt, save_single_to_nbt,
};
use mekanism_generators::{
    bio::BioGenerator,
    block_types,
    gas::GasGenerator,
    generator::{FuelSlot, FuelTank, Generator, GeneratorEnv, GeneratorInventory},
    heat::HeatGenerator,
    ids, slots,
    solar::{self, AdvancedSolarGenerator, SolarGenerator},
    wind::{RECHECK_TICKS, TOP_OFFSET, WindGenerator},
};
use mekanism_registration::BlockEntityRegister;
use mekanism_tile::{SharedState, TileFacts, TileTick};
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockEntityItemError, BlockEntityPartState,
    BlockEntityRef, BlockPos, BlockSide, BlockState, ComponentId, Compound, Direction, ENERGY,
    EnergyHandler, FLUIDS, FluidIdentity, FluidResource, Host, HostBlockStates, HostTransaction,
    ITEMS, Identifier, ItemCapabilityKey, ItemResource, ItemStack, LevelHost, LevelRef,
    Overanswered, Registrar, ResourceHandler, ServerHost, StorageSlot, Tag, TransactionContext,
    TransactionError,
};
use std::sync::{Arc, LazyLock, Mutex};

pub enum Simulation {
    Bio(BioGenerator),
    Gas(GasGenerator),
    Heat(HeatGenerator),
    Solar(SolarGenerator),
    Advanced(AdvancedSolarGenerator),
    Wind(WindGenerator),
}

impl Simulation {
    pub fn base(&self) -> &Generator {
        match self {
            Self::Bio(g) => &g.base,
            Self::Gas(g) => &g.base,
            Self::Heat(g) => &g.base,
            Self::Solar(g) => &g.base,
            Self::Advanced(g) => &g.base,
            Self::Wind(g) => &g.base,
        }
    }

    fn new(
        id: &str,
        config: &LiveConfig,
        host: &dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
    ) -> Option<(Self, bool)> {
        let cfg = Arc::clone(&config.generators);
        let capacity = config.storage.capacity_of(id);
        let mut solar_checked = true;
        let sim = match id {
            ids::BIO_GENERATOR_BLOCK => {
                let generation = cfg.bio_generation.get();
                Self::Bio(BioGenerator::with_tank_capacity(
                    capacity?,
                    move || cfg.bio_tank_capacity.get(),
                    generation,
                ))
            }
            ids::GAS_BURNING_GENERATOR_BLOCK => {
                let density = match ChemicalFuel::get(host, "mekanism:hydrogen") {
                    Ok(Some(f)) => f.energy_density(),
                    Ok(None) => 0,
                    Err(error) => {
                        log::error!("Reading hydrogen fuel properties: {error:?}");
                        return None;
                    }
                };
                let capacity = i64::from(density.saturating_mul(1000));
                Self::Gas(GasGenerator::with_tank_capacity(capacity, move || {
                    cfg.gbg_tank_capacity.get()
                }))
            }
            ids::HEAT_GENERATOR_BLOCK => {
                Self::Heat(HeatGenerator::with_tank_capacity(capacity?, move || {
                    cfg.heat_tank_capacity.get()
                }))
            }
            ids::SOLAR_GENERATOR_BLOCK => {
                // TileEntitySolarGenerator.java:66-68 defers recheckSettings to server tick if
                // the biome climate read is not yet available at load time.
                let peak = match solar::calculate_solar_production(host, level, pos) {
                    Some(peak) => peak,
                    None => {
                        solar_checked = false;
                        0.0
                    }
                };
                Self::Solar(SolarGenerator::new(
                    capacity?,
                    cfg.solar_generation.get(),
                    peak,
                ))
            }
            ids::ADVANCED_SOLAR_GENERATOR_BLOCK => {
                let mut peaks = [0.0; 9];
                for (peak, panel) in peaks.iter_mut().zip(solar::panel_positions(pos)) {
                    match solar::calculate_solar_production(host, level, panel) {
                        Some(value) => *peak = value,
                        None => {
                            solar_checked = false;
                            break;
                        }
                    }
                }
                let mut g = AdvancedSolarGenerator::new(
                    capacity?,
                    cfg.advanced_solar_generation.get(),
                    peaks[0],
                );
                for (panel, peak) in g.panels.iter_mut().zip(&peaks[1..]) {
                    panel.peak_multiplier = *peak;
                }
                Self::Advanced(g)
            }
            ids::WIND_GENERATOR_BLOCK => Self::Wind(WindGenerator::new(
                capacity?,
                cfg.wind_generation_min.get(),
                cfg.wind_generation_max.get(),
                cfg.wind_generation_min_y.get(),
                cfg.wind_generation_max_y.get(),
            )),
            _ => return None,
        };
        Some((sim, solar_checked))
    }

    fn fluid(&self) -> Option<&dyn ResourceContainer<FluidResource>> {
        match self {
            Self::Bio(g) => Some(&*g.bio_fuel_tank),
            Self::Heat(g) => Some(&*g.lava_tank),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct OutputSides {
    front: bool,
    bottom: bool,
}

impl OutputSides {
    fn for_block(id: &str) -> Self {
        Self {
            front: id != ids::SOLAR_GENERATOR_BLOCK,
            bottom: matches!(
                id,
                ids::WIND_GENERATOR_BLOCK
                    | ids::SOLAR_GENERATOR_BLOCK
                    | ids::ADVANCED_SOLAR_GENERATOR_BLOCK
            ),
        }
    }

    fn allows(self, facing: Option<Direction>, side: Option<Direction>) -> bool {
        let Some(face) = side else {
            return true;
        };
        if self.bottom && face == Direction::Down {
            return true;
        }
        self.front
            && facing.is_some_and(|f| RelativeSide::from_directions(f, face) == RelativeSide::Front)
    }

    fn iter(self, facing: Option<Direction>) -> impl Iterator<Item = Direction> {
        [
            facing.filter(|_| self.front),
            self.bottom.then_some(Direction::Down),
        ]
        .into_iter()
        .flatten()
    }
}

/// Whether `side` exposes a generator's fluid/chemical fuel tank (`RelativeSide.LEFT`, `RIGHT`,
/// `BACK`, `TOP`, `BOTTOM` — every face except `FRONT`, plus unsided `None`;
/// `TileEntityBioGenerator.java:67-68`, `TileEntityGasGenerator.java:62`,
/// `TileEntityHeatGenerator.java:101-102`).
fn allows_fuel_tank_side(facing: Option<Direction>, side: Option<Direction>) -> bool {
    match side {
        None => true,
        Some(face) => {
            facing.is_some_and(|f| RelativeSide::from_directions(f, face) != RelativeSide::Front)
        }
    }
}

/// Result of sampling sunlight for a solar generator (`LightLevelUtils.java:18-20`).
///
/// Positioned `EnvironmentAttributes.SKY_LIGHT_FACTOR` is blocked under **B2** (#4749). This enum
/// separates genuine darkness from an unavailable level read so a missing host/weather read never
/// silently masquerades as night or zero brightness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SunlightSample {
    /// Genuine darkness (night, no skylight dimension, or sky blocked).
    Dark,
    /// Scalar level-wide daylight approximation from `day_time` and `weather` (B2: NOT positioned
    /// `SKY_LIGHT_FACTOR` parity).
    ScalarApproximation(f32),
    /// Required sky/weather/time or positioned environment-attribute input is unavailable; the
    /// caller must defer without overwriting prior production state.
    Unavailable,
}

/// Reads the generator's sunlight sample at `level`, separating night/blocked sky from missing
/// time/weather reads (B2).
pub fn read_sunlight(host: &dyn ServerHost, level: LevelRef, sees_sun: bool) -> SunlightSample {
    if !sees_sun {
        return SunlightSample::Dark;
    }
    // GAP(B2): LightLevelUtils.java:18-20 reads `EnvironmentAttributes.SKY_LIGHT_FACTOR` at the
    // cell position. Sunrise #4749 does not expose positioned environment attributes yet, so normal
    // daylight falls back to the level's time/weather scalar without claiming positional parity,
    // and refuses to fabricate zero weather/brightness when either level read is unavailable.
    let (Some(day_time), Some((rain, thunder))) = (level.day_time(host), level.weather(host))
    else {
        return SunlightSample::Unavailable;
    };
    SunlightSample::ScalarApproximation(mekanism_transfer_machines::solar::brightness_at(
        day_time, rain, thunder,
    ))
}

struct PanelVisibility {
    position: [i32; 3],
    interval: i64,
    checked: i64,
    visible: bool,
}

impl PanelVisibility {
    fn read(&mut self, host: &dyn ServerHost, level: LevelRef, daytime: bool, time: i64) -> bool {
        if !daytime {
            self.visible = false;
        } else if time >= self.checked + self.interval {
            self.checked = time;
            self.visible = match level.fluid_state(host, self.position) {
                Some(f) if f.is_empty() => level.can_see_sky(host, self.position) == Some(true),
                Some(_) => {
                    let above = offset(self.position, Direction::Up);
                    level.can_see_sky(host, above) == Some(true)
                        && level.fluid_state(host, above).is_some_and(|f| f.is_empty())
                        && level
                            .block_state(host, above)
                            .and_then(|s| host.block_states().light_dampening(s))
                            == Some(0)
                }
                None => false,
            };
        }
        self.visible
    }
}

pub struct GeneratorTile {
    inventory: GeneratorInventory,
    pub simulation: Simulation,
    pub state: SharedState,
    kind: Arc<BlockType>,
    config: Arc<LiveConfig>,
    facts: TileFacts,
    ticker: i32,
    panels: Option<Box<[PanelVisibility; 9]>>,
    solar_settings_checked: bool,
    outputs: OutputSides,
    heat_tag: Compound,
    no_wind: bool,
}

fn restore_heat(host: &mut dyn ServerHost, generator: &HeatGenerator, tag: &Compound) -> Compound {
    read_single_from_nbt(
        tag,
        nbt::HEAT_CAPACITOR,
        Some(&generator.capacitor),
        |c, t| {
            c.deserialize_tag(host, t);
        },
    );
    let mut restored = Compound::new();
    generator.capacitor.serialize_tag(host, &mut restored);
    restored
}

impl GeneratorTile {
    fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) {
        self.state.lock().read(self.facts, tag);
        let energy = self.simulation.base().energy_container();
        read_single_from_nbt(tag, nbt::ENERGY_CONTAINER, Some(&energy), |e, t| {
            e.deserialize_tag(t)
        });
        if let Some(fluid) = self.simulation.fluid() {
            read_list_from_nbt(tag, nbt::FLUID_TANKS, &[fluid], |c, t| {
                c.deserialize_tag(host, &FluidResourceCodec, t)
            });
        }
        match &self.simulation {
            Simulation::Gas(g) => {
                read_list_from_nbt(tag, nbt::CHEMICAL_TANKS, &[&g.fuel_tank], |c, t| {
                    c.deserialize_tag(host, &ChemicalResourceCodec, t)
                })
            }
            Simulation::Heat(g) => {
                self.heat_tag = restore_heat(host, g, tag);
            }
            _ => {}
        }
    }

    fn save(&self, tag: &mut Compound) {
        self.state.lock().write(self.facts, tag);
        for key in [
            nbt::ENERGY_CONTAINER,
            nbt::CHEMICAL_TANKS,
            nbt::FLUID_TANKS,
            nbt::HEAT_CAPACITOR,
        ] {
            tag.remove(&key.into());
        }
        let energy = self.simulation.base().energy_container();
        save_single_to_nbt(tag, nbt::ENERGY_CONTAINER, Some(&energy), |e, t| {
            e.serialize_tag(t)
        });
        if let Some(fluid) = self.simulation.fluid() {
            save_list_to_nbt(tag, nbt::FLUID_TANKS, &[fluid], |c, t| {
                let stack = c.as_stack();
                let Some(resource) = stack.resource() else {
                    return;
                };
                let ctx = mod_api::CodecContext::empty();
                let id = match resource.fluid() {
                    FluidIdentity::Resolved(key) => ctx.fluid_key_id(*key),
                    FluidIdentity::Unresolved(name) => Some(name.id().as_str()),
                    _ => None,
                };
                if let Some(id) = id {
                    let mut value = Compound::new();
                    value.insert(nbt::ID.into(), Tag::String(id.into()));
                    if let Some(components) = resource.to_stack(1).components
                        && !components.as_nbt().is_empty()
                    {
                        value.insert(
                            nbt::COMPONENTS.into(),
                            Tag::Compound(components.as_nbt().clone()),
                        );
                    }
                    write_stack(t, Tag::Compound(value), stack.amount());
                }
            });
        }
        match &self.simulation {
            Simulation::Gas(g) => {
                save_list_to_nbt(tag, nbt::CHEMICAL_TANKS, &[&g.fuel_tank], |c, t| {
                    let stack = c.as_stack();
                    if let Some(r) = stack.resource() {
                        write_stack(t, Tag::String(r.id().as_str().into()), stack.amount());
                    }
                })
            }
            Simulation::Heat(_) if !self.heat_tag.is_empty() => {
                tag.insert(
                    nbt::HEAT_CAPACITOR.into(),
                    Tag::Compound(self.heat_tag.clone()),
                );
            }
            _ => {}
        }
    }
}

fn write_stack(t: &mut Compound, resource: Tag, amount: i64) {
    t.insert(
        nbt::STORED.into(),
        Tag::compound([(nbt::TYPE, resource), (nbt::AMOUNT, Tag::Long(amount))]),
    );
}

fn offset(pos: [i32; 3], direction: Direction) -> [i32; 3] {
    let step = direction.normal();
    std::array::from_fn(|i| pos[i] + step[i])
}

impl TileTick for GeneratorTile {
    fn state(&self) -> SharedState {
        self.state.clone_handle()
    }
    fn facts(&self) -> TileFacts {
        self.facts
    }
    fn attributes(&self) -> &AttributeSet {
        self.kind.attributes()
    }
    fn deactivation_delay(&self) -> i32 {
        mekanism_config::MekanismConfig::general()
            .block_deactivation_delay
            .get()
    }

    fn on_update_server(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> bool {
        let powered = level.has_neighbor_signal(host, pos);
        let run = {
            let mut state = self.state.lock();
            state
                .redstone
                .update_power(self.facts.supports_redstone, powered);
            state
                .redstone
                .is_redstone_activated(self.facts.supports_redstone)
        };
        let base = self.simulation.base();
        if run && base.stored() > 0 {
            let facing = self.attributes().facing(host, state);
            let source = base.endpoint();
            for side in self.outputs.iter(facing) {
                if let Some(target) =
                    level.capability(host, &ENERGY, offset(pos, side), Some(side.opposite()))
                    && let Err(error) = host.transaction(|host, tx| {
                        mod_api::move_energy(
                            host,
                            &source as &dyn EnergyHandler,
                            &target,
                            i32::MAX as u32,
                            tx,
                        )
                    })
                {
                    log::error!(
                        "Generator energy transfer at {pos:?} to {side:?} failed: {error:?}"
                    );
                }
            }
        }
        self.inventory.tick(host);
        let cfg = &self.config.generators;
        let mut env = GeneratorEnv::default();
        let mut sync = false;
        match &mut self.simulation {
            Simulation::Gas(g) => g.tick_live(host, run),
            Simulation::Bio(g) => {
                g.bio_generation = cfg.bio_generation.get();
                sync = g.tick(host, run);
            }
            Simulation::Heat(g) => {
                env.ultrawarm = level.dimension().id(host) == Some("minecraft:the_nether");
                if cfg.heat_generation_lava.get() != 0
                    && let Some(lava) = mekanism_generators::tags::fluids::LAVA.resolve(host.tags())
                {
                    env.lava_sides = Direction::ALL
                        .into_iter()
                        .map(|s| offset(pos, s))
                        .chain([pos])
                        .filter(|p| {
                            level
                                .fluid_state(host, *p)
                                .and_then(|f| f.is_in_tag(host.tags(), lava))
                                == Some(true)
                        })
                        .count() as i32;
                }
                let ambient =
                    ambient_temp_at(host, Some(level), BlockPos::new(pos[0], pos[1], pos[2]));
                g.tick(host, &env, ambient, cfg, run);
                self.heat_tag.clear();
                g.capacitor.serialize_tag(host, &mut self.heat_tag);
            }
            Simulation::Solar(g) => {
                g.configured_max = cfg.solar_generation.get();
                if !self.solar_settings_checked {
                    let Some(peak) = solar::calculate_solar_production(host, level, pos) else {
                        return false;
                    };
                    g.check.peak_multiplier = peak;
                    self.solar_settings_checked = true;
                }
                let sees_sun = solar::can_see_sun(host, level, pos);
                match read_sunlight(host, level, sees_sun) {
                    SunlightSample::Dark => {
                        env.sees_sun = false;
                        env.sun_brightness = 0.0;
                        g.tick(host, &env, run);
                    }
                    SunlightSample::ScalarApproximation(brightness) => {
                        env.sees_sun = true;
                        env.sun_brightness = brightness;
                        g.tick(host, &env, run);
                    }
                    SunlightSample::Unavailable => {
                        // B2: refuse missing level time/weather read without substituting zero or
                        // clobbering the previous production snapshot.
                        return false;
                    }
                }
            }
            Simulation::Advanced(g) => {
                g.configured_max = cfg.advanced_solar_generation.get();
                if !self.solar_settings_checked {
                    let mut peaks = [0.0; 9];
                    for (peak, panel) in peaks.iter_mut().zip(solar::panel_positions(pos)) {
                        let Some(value) = solar::calculate_solar_production(host, level, panel)
                        else {
                            return false;
                        };
                        *peak = value;
                    }
                    g.main.peak_multiplier = peaks[0];
                    for (panel, peak) in g.panels.iter_mut().zip(&peaks[1..]) {
                        panel.peak_multiplier = *peak;
                    }
                    self.solar_settings_checked = true;
                }
                let daytime = level.dimension_type(host).is_some_and(|d| d.has_skylight)
                    && level.get_sky_darken(host).is_some_and(|d| d < 4);
                let Some(time) = level.game_time(host) else {
                    return false;
                };
                let visible = self
                    .panels
                    .as_mut()
                    .expect("advanced panel checks")
                    .each_mut()
                    .map(|p| p.read(host, level, daytime, time));
                let sees_sun = visible.iter().filter(|&&v| v).count() > 4;
                match read_sunlight(host, level, sees_sun) {
                    SunlightSample::Dark => {
                        env.sees_sun = false;
                        env.sun_brightness = 0.0;
                        g.tick(host, &env, run, |_| false);
                    }
                    SunlightSample::ScalarApproximation(brightness) => {
                        env.sees_sun = visible[0];
                        env.sun_brightness = brightness;
                        g.tick(host, &env, run, |i| visible[i + 1]);
                    }
                    SunlightSample::Unavailable => {
                        // B2: refuse missing level time/weather read without substituting zero or
                        // clobbering the previous production snapshot.
                        return false;
                    }
                }
            }
            Simulation::Wind(g) => {
                env.no_wind = self.no_wind;
                let top = [pos[0], pos[1] + TOP_OFFSET, pos[2]];
                if self.ticker % RECHECK_TICKS == 0 {
                    g.min_y = cfg.wind_generation_min_y.get();
                    g.max_y = cfg.wind_generation_max_y.get();
                    g.generation_min = cfg.wind_generation_min.get();
                    g.generation_max = cfg.wind_generation_max.get();
                    if let Some(d) = level.dimension_type(host) {
                        env.min_y = d.min_y;
                        env.max_y = d.min_y + d.height - 1;
                        env.logical_height = d.logical_height;
                        env.sky_clear = level.fluid_state(host, top).is_some_and(|f| f.is_empty())
                            && level.can_see_sky(host, top) == Some(true);
                    }
                }
                g.tick(host, &env, top[1], self.ticker, run);
            }
        }
        self.ticker = self.ticker.wrapping_add(1);
        self.state.lock().active.request(
            self.simulation.base().is_active(),
            self.facts.is_activatable,
            self.facts.has_active_state,
            self.deactivation_delay(),
        );
        sync
    }
}

type Factory<H> = Box<dyn Fn() -> Box<H> + Send + Sync>;

/// Which fuel slot automation rules a simple generator's slot 0 enforces.
#[derive(Clone)]
enum FuelAutomation {
    Bio {
        tank: Arc<dyn mekanism_api::fluid::FluidTank>,
        config: Arc<mekanism_generators::config::GeneratorsConfig>,
    },
    Heat {
        tank: Arc<dyn mekanism_api::fluid::FluidTank>,
    },
    Gas {
        tank: Arc<dyn mekanism_api::chemical::ChemicalTank>,
    },
}

/// Lock-free handle snapshot used by `GeneratorItems` so capability predicates never hold
/// `ResidentGenerator::tile`'s mutex while opening scratch transactions or reading item caps.
#[derive(Clone)]
struct GeneratorItemHandles {
    energy: Arc<dyn EnergyContainer>,
    fuel: Option<FuelAutomation>,
}

/// Capability queries can re-enter this entity while a neighbour receives energy.
pub struct ResidentGenerator {
    pub tile: Mutex<GeneratorTile>,
    energy: Factory<dyn EnergyHandler>,
    fluid: Option<Factory<dyn ResourceHandler<FluidResource>>>,
    chemical: Option<Factory<dyn ResourceHandler<ChemicalResource>>>,
    heat: Option<Factory<dyn HeatHandler>>,
    items: GeneratorItemHandles,
}

impl ResidentGenerator {
    fn new(tile: GeneratorTile) -> Self {
        let energy_container = tile.simulation.base().energy_container();
        let energy = tile.simulation.base().buffer();
        let fluid_tank = match &tile.simulation {
            Simulation::Bio(g) => Some(g.bio_fuel_tank.clone()),
            Simulation::Heat(g) => Some(g.lava_tank.clone()),
            _ => None,
        };
        let fluid = fluid_tank.map(|tank| {
            Box::new(move || {
                Box::new(ResourceHandlerAdapter::external(FuelTank(tank.clone())))
                    as Box<dyn ResourceHandler<FluidResource>>
            }) as Factory<_>
        });
        let chemical = match &tile.simulation {
            Simulation::Gas(g) => {
                let tank = g.fuel_tank.clone();
                Some(Box::new(move || {
                    Box::new(ResourceHandlerAdapter::external(FuelTank(tank.clone())))
                        as Box<dyn ResourceHandler<ChemicalResource>>
                }) as Factory<_>)
            }
            _ => None,
        };
        let heat = match &tile.simulation {
            Simulation::Heat(g) => {
                let cap = g.capacitor.clone();
                Some(Box::new(move || Box::new(cap.clone()) as Box<dyn HeatHandler>) as Factory<_>)
            }
            _ => None,
        };
        let fuel_automation = match &tile.simulation {
            Simulation::Bio(g) => Some(FuelAutomation::Bio {
                tank: g.bio_fuel_tank.clone(),
                config: Arc::clone(&tile.config.generators),
            }),
            Simulation::Heat(g) => Some(FuelAutomation::Heat {
                tank: g.lava_tank.clone(),
            }),
            Simulation::Gas(g) => Some(FuelAutomation::Gas {
                tank: g.fuel_tank.clone(),
            }),
            _ => None,
        };
        let items = GeneratorItemHandles {
            energy: energy_container,
            fuel: fuel_automation,
        };
        Self {
            tile: Mutex::new(tile),
            energy: Box::new(move || Box::new(EnergyHandlerAdapter::external(energy.clone()))),
            fluid,
            chemical,
            heat,
            items,
        }
    }
}

/// Rotated face projection for a simple generator's item slots (`getInitialInventory`):
///
/// - Bio, Gas and Heat generators expose slot 0 (fuel) on `FRONT, LEFT, BACK, TOP, BOTTOM` and
///   slot 1 (energy) on `RIGHT` only (`TileEntityBioGenerator.java:73-80`,
///   `TileEntityGasGenerator.java:67-74`, `TileEntityHeatGenerator.java:107-117`).
/// - Solar, Advanced Solar and Wind generators expose slot 0 (energy) on all six faces
///   (`TileEntitySolarGenerator.java:52-56`, `TileEntityWindGenerator.java:48-52`).
/// - Unsided queries (`side == None`) expose all handler slots read-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ItemFaceProjection {
    slots: &'static [usize],
    can_insert: bool,
    can_extract: bool,
}

impl ItemFaceProjection {
    fn resolve(has_fuel: bool, facing: Option<Direction>, side: Option<Direction>) -> Option<Self> {
        const BOTH: &[usize] = &[0, 1];
        const SLOT_0: &[usize] = &[0];
        const SLOT_1: &[usize] = &[1];

        let Some(face) = side else {
            return Some(Self {
                slots: if has_fuel { BOTH } else { SLOT_0 },
                can_insert: false,
                can_extract: false,
            });
        };
        if !has_fuel {
            return Some(Self {
                slots: SLOT_0,
                can_insert: true,
                can_extract: true,
            });
        }
        let facing = facing?;
        let slots = match RelativeSide::from_directions(facing, face) {
            RelativeSide::Right => SLOT_1,
            RelativeSide::Front
            | RelativeSide::Left
            | RelativeSide::Back
            | RelativeSide::Top
            | RelativeSide::Bottom => SLOT_0,
        };
        Some(Self {
            slots,
            can_insert: true,
            can_extract: true,
        })
    }

    fn handler_slot(self, index: usize) -> Option<usize> {
        self.slots.get(index).copied()
    }
}

fn max_stack_limit(host: &dyn Host, resource: &ItemResource) -> Option<u32> {
    static MAX_STACK_SIZE: LazyLock<ComponentId> = LazyLock::new(|| {
        ComponentId::new("minecraft:max_stack_size").expect("vanilla component identifier")
    });
    let item_limit = match resource.value(host, &MAX_STACK_SIZE) {
        Some(Tag::Int(size)) if size >= 0 => Some(size as u32),
        Some(Tag::Int(_)) => None,
        _ => host.max_stack_size(resource.item()),
    }?;
    Some(item_limit.min(slots::SLOT_STACK_SIZE))
}

fn has_cooking_fuel_component(host: &dyn Host, resource: &ItemResource) -> bool {
    static COOKING_FUEL: LazyLock<ComponentId> = LazyLock::new(|| {
        ComponentId::new("minecraft:cooking_fuel").expect("vanilla component identifier")
    });
    resource.value(host, &COOKING_FUEL).is_some()
}

fn is_bio_fuel_item(
    host: &dyn Host,
    resource: &ItemResource,
    config: &mekanism_generators::config::GeneratorsConfig,
) -> bool {
    static BIO_ITEM_TAG: LazyLock<Identifier> = LazyLock::new(|| {
        Identifier::parse(mekanism_generators::tags::BIO_FUEL_TAG).expect("biofuel item tag")
    });
    static BIO_BLOCK_TAG: LazyLock<Identifier> =
        LazyLock::new(|| Identifier::parse("c:fuels/block/bio").expect("biofuel block tag"));
    let tags = host.tags();
    let in_tag = |tag: &Identifier| {
        tags.key(tag)
            .and_then(|key| resource.item().is_in_tag(tags, key.typed()))
            == Some(true)
    };
    slots::bio_fuel_value(
        config.bio_fuel_per_item.get(),
        in_tag(&BIO_ITEM_TAG),
        in_tag(&BIO_BLOCK_TAG),
    ) > 0
}

fn can_fill_from_item<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
    resource: &ItemResource,
) -> bool {
    let Some(stack) = resource.to_stack(1) else {
        return false;
    };
    match host.scratch_slots(stack, |host, tx, place| -> Result<(), bool> {
        let Some(handler) = place.capability(host, capability) else {
            return Err(false);
        };
        let size = handler.size(host);
        for index in 0..size {
            let Some(held) = handler.resource(host, index) else {
                continue;
            };
            let accepted =
                container.is_valid_for_insertion(&*host, &held, AutomationType::Internal)
                    && match container.resource() {
                        None => true,
                        Some(stored) => stored == held,
                    };
            if !accepted {
                continue;
            }
            match handler.extract_at(host, tx, index, &held, 1) {
                Ok(n) if n > 0 => return Err(true),
                Ok(_) => {}
                Err(error) => {
                    log::error!("Probing generator fuel item container: {error:?}");
                    return Err(false);
                }
            }
        }
        Err(false)
    }) {
        Err(mod_api::ScratchError::Aborted(found)) => found,
        Ok(_) => false,
        Err(error) => {
            log::error!("Probing generator fuel item scratch slot: {error:?}");
            false
        }
    }
}

fn can_drain_energy_item(
    host: &mut dyn ServerHost,
    energy: &dyn EnergyContainer,
    resource: &ItemResource,
) -> bool {
    let Some(stack) = resource.to_stack(1) else {
        return false;
    };
    let stored = energy.amount_as_long();
    let capacity = energy.capacity_as_long().min(u32::MAX as i64) as u32;
    match host.scratch_slots(stack, |host, tx, place| -> Result<(), bool> {
        let Some(handler) = place.capability(host, &ITEM_ENERGY) else {
            return Err(false);
        };
        if stored == 0 {
            return Err(handler.amount(host) < handler.capacity(host));
        }
        if !energy.is_valid_for_extraction(AutomationType::Internal) {
            return Err(false);
        }
        match handler.insert(host, tx, capacity) {
            Ok(n) => Err(n > 0),
            Err(error) => {
                log::error!("Probing generator energy item container: {error:?}");
                Err(false)
            }
        }
    }) {
        Err(mod_api::ScratchError::Aborted(found)) => found,
        Ok(_) => false,
        Err(error) => {
            log::error!("Probing generator energy item scratch slot: {error:?}");
            false
        }
    }
}

impl GeneratorItemHandles {
    fn has_fuel(&self) -> bool {
        self.fuel.is_some()
    }

    fn allows_external(
        &self,
        host: &mut dyn ServerHost,
        handler_slot: usize,
        resource: &ItemResource,
        insert: bool,
    ) -> bool {
        if handler_slot == 0
            && let Some(fuel) = &self.fuel
        {
            match fuel {
                FuelAutomation::Bio { tank, config } => {
                    let is_fuel = is_bio_fuel_item(&*host, resource, config);
                    let can_fill = can_fill_from_item(host, tank.as_ref(), &ITEM_FLUIDS, resource);
                    if insert {
                        slots::can_insert(is_fuel, can_fill, AutomationType::External)
                    } else {
                        slots::can_extract(is_fuel, can_fill, AutomationType::External)
                    }
                }
                FuelAutomation::Heat { tank } => {
                    let is_fuel = has_cooking_fuel_component(&*host, resource);
                    let can_fill = can_fill_from_item(host, tank.as_ref(), &ITEM_FLUIDS, resource);
                    if insert {
                        slots::can_insert(is_fuel, can_fill, AutomationType::External)
                    } else {
                        slots::can_extract(is_fuel, can_fill, AutomationType::External)
                    }
                }
                FuelAutomation::Gas { tank } => {
                    let can_fill =
                        can_fill_from_item(host, tank.as_ref(), &ITEM_CHEMICALS, resource);
                    if insert { can_fill } else { !can_fill }
                }
            }
        } else {
            let can_drain = can_drain_energy_item(host, self.energy.as_ref(), resource);
            if insert { can_drain } else { !can_drain }
        }
    }
}

/// Rotated `ITEMS` capability handler over a simple generator's engine-owned container slots.
struct GeneratorItems {
    at: BlockSide,
    entity: BlockEntityRef,
    kind: Arc<BlockType>,
    handles: GeneratorItemHandles,
}

impl GeneratorItems {
    fn projected(&self, host: &dyn Host) -> Option<ItemFaceProjection> {
        if host.block_entity(self.at.level, self.at.pos)? != self.entity {
            return None;
        }
        let facing = match self.at.side {
            Some(_) => self
                .at
                .level
                .block_state(host, self.at.pos)
                .and_then(|state| self.kind.attributes().facing(host, state)),
            None => None,
        };
        ItemFaceProjection::resolve(self.handles.has_fuel(), facing, self.at.side)
    }

    fn stack(&self, host: &dyn Host, index: usize) -> Option<ItemStack> {
        let face = self.projected(host)?;
        let slot = face.handler_slot(index)?;
        match self.entity.item_slot(host, slot as u32) {
            Ok(stack) => stack,
            Err(error) => {
                log::error!("Reading generator item slot {slot}: {error:?}");
                None
            }
        }
    }

    fn transfer(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
        insert: bool,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let face = self.projected(host).ok_or(TransactionError::Unavailable)?;
        let Some(slot) = face.handler_slot(index) else {
            return Ok(0);
        };
        let face_allows = if insert {
            face.can_insert
        } else {
            face.can_extract
        };
        if !face_allows || amount == 0 {
            return Ok(0);
        }
        if !self.handles.allows_external(host, slot, resource, insert) {
            return Ok(0);
        }
        let existing = match self.entity.item_slot(host, slot as u32) {
            Ok(stack) => stack,
            Err(error) => {
                log::error!("Reading generator item slot {slot} for transfer: {error:?}");
                return Err(TransactionError::Unavailable);
            }
        };
        let (moved, next) = if insert {
            let Some(limit) = max_stack_limit(&*host, resource) else {
                return Ok(0);
            };
            match existing {
                Some(stack) => {
                    if !resource.matches(&stack) {
                        return Ok(0);
                    }
                    let room = limit.saturating_sub(stack.count());
                    let moved = amount.min(room);
                    if moved == 0 {
                        return Ok(0);
                    }
                    let Some(next) = resource.to_stack(stack.count() + moved) else {
                        return Ok(0);
                    };
                    (moved, Some(next))
                }
                None => {
                    let moved = amount.min(limit);
                    if moved == 0 {
                        return Ok(0);
                    }
                    let Some(next) = resource.to_stack(moved) else {
                        return Ok(0);
                    };
                    (moved, Some(next))
                }
            }
        } else {
            let Some(stack) = existing else {
                return Ok(0);
            };
            if !resource.matches(&stack) {
                return Ok(0);
            }
            let moved = amount.min(stack.count());
            if moved == 0 {
                return Ok(0);
            }
            let remaining = stack.count() - moved;
            let next = if remaining == 0 {
                None
            } else {
                resource.to_stack(remaining)
            };
            (moved, next)
        };
        match self.entity.set_item_slot(host, tx, slot as u32, next) {
            Ok(_) => Ok(moved),
            Err(BlockEntityItemError::Stale | BlockEntityItemError::Unavailable) => {
                Err(TransactionError::Unavailable)
            }
            Err(error) => {
                log::error!("Writing generator item slot {slot}: {error:?}");
                Err(TransactionError::Unavailable)
            }
        }
    }
}

impl ResourceHandler<ItemResource> for GeneratorItems {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        self.projected(host).map_or(0, |face| face.slots.len())
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        self.stack(host, index).as_ref().map(ItemResource::of)
    }

    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u64 {
        self.stack(host, index)
            .map_or(0, |stack| u64::from(stack.count()))
    }

    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&ItemResource>,
    ) -> u64 {
        let Some(face) = self.projected(host) else {
            return 0;
        };
        if face.handler_slot(index).is_none() {
            return 0;
        }
        match resource {
            Some(resource) => max_stack_limit(&*host, resource).map_or(0, u64::from),
            None => u64::from(slots::SLOT_STACK_SIZE),
        }
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, _resource: &ItemResource) -> bool {
        self.projected(host)
            .is_some_and(|face| face.handler_slot(index).is_some())
    }

    fn backing(&self, host: &mut dyn ServerHost, index: usize) -> Option<StorageSlot> {
        let face = self.projected(host)?;
        let slot = face.handler_slot(index)?;
        Some(StorageSlot {
            level: self.at.level,
            pos: self.at.pos,
            slot,
        })
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.transfer(host, tx, index, resource, amount, true)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.transfer(host, tx, index, resource, amount, false)
    }
}

pub type GeneratorAttachment = Option<Arc<ResidentGenerator>>;

static GENERATOR_KEY: Mutex<Option<AttachmentKey<GeneratorAttachment>>> = Mutex::new(None);

/// The live server generator behind an open menu or a block interaction.
pub fn generator_of(host: &dyn mod_api::Host, entity: BlockEntityRef) -> GeneratorAttachment {
    let key = GENERATOR_KEY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()?;
    match mod_api::read_state(host, entity, &key, |state| state.cloned().flatten()) {
        Ok(value) => value,
        Err(error) => {
            log::error!("Reading generator attachment: {error:?}");
            None
        }
    }
}

#[derive(Clone)]
struct GeneratorPart {
    path: &'static str,
    kind: Arc<BlockType>,
    key: AttachmentKey<GeneratorAttachment>,
}

impl std::fmt::Debug for GeneratorPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("GeneratorPart").field(&self.path).finish()
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for GeneratorPart {}

impl mekanism_blocks::TileBehaviour for GeneratorPart {
    fn has_gui(&self) -> bool {
        self.kind
            .attributes()
            .has::<mekanism_blocks::attribute::types::AttributeGui>()
    }

    fn open_gui(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        player: mod_api::PlayerRef,
    ) -> mod_api::InteractionResult {
        use mod_api::InteractionResult;
        let Some(entity) = host.block_entity(level, pos) else {
            return InteractionResult::Pass;
        };
        if !self.has_gui() || player.is_secondary_use_active(host) != Some(false) {
            return InteractionResult::TryWithEmptyHand;
        }
        if let Err(error) = player.open_menu(host, entity) {
            log::error!("{} open {} menu: {error:?}", crate::LOG_TAG, self.path);
            return InteractionResult::Fail;
        }
        InteractionResult::Consume
    }
}

impl BlockEntityPartState for GeneratorPart {
    type Data = GeneratorAttachment;
    fn state_key(&self) -> &AttachmentKey<Self::Data> {
        &self.key
    }
}

impl GeneratorPart {
    fn resident(&self, host: &dyn LevelHost, entity: BlockEntityRef) -> GeneratorAttachment {
        match self.state_existing_in(host, entity, |s| s.cloned().flatten()) {
            Ok(value) => value,
            Err(error) => {
                log::error!("Reading resident generator: {error:?}");
                None
            }
        }
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for GeneratorPart {
    fn block_entity_on_load(&self, event: &mut mod_api::BlockEntityOnLoadEvent<'_>) {
        let mod_api::BlockEntitySideScope::Server(scope) = &mut event.subject else {
            return;
        };
        let Some((entity, level, pos, saved, contents)) = scope.with_view(|v| {
            let contents =
                std::array::from_fn(|i| v.item_slot(i as u32).and_then(|s| s.to_owned()));
            (
                v.handle(),
                v.level(),
                v.position(),
                v.nbt().clone(),
                contents,
            )
        }) else {
            return;
        };
        let host = scope.host();
        let Some(config) = crate::config::live() else {
            return;
        };
        let Some((simulation, solar_settings_checked)) =
            Simulation::new(self.path, &config, host, level, pos)
        else {
            return;
        };
        let no_wind = self.path == ids::WIND_GENERATOR_BLOCK
            && level
                .dimension_type(host)
                .and_then(|d| host.registry_entry("minecraft:dimension_type", d.id))
                .and_then(|e| host.registry_entry_in_tag(&e, "c:no_wind"))
                == Some(true);
        let fuel = match &simulation {
            Simulation::Bio(g) => Some(FuelSlot::bio(
                g.bio_fuel_tank.clone(),
                config.generators.clone(),
            )),
            Simulation::Gas(g) => Some(FuelSlot::chemical(g.fuel_tank.clone())),
            Simulation::Heat(g) => Some(FuelSlot::heat(g.lava_tank.clone())),
            _ => None,
        };
        let panels = if matches!(simulation, Simulation::Advanced(_)) {
            let Some(panels) = level.with_random(host, |rng| {
                solar::panel_positions(pos).map(|position| PanelVisibility {
                    position,
                    checked: 0,
                    visible: false,
                    interval: i64::from(10 + rng.next_int_bound(21)),
                })
            }) else {
                log::error!(
                    "{} {} load: level random unavailable",
                    crate::LOG_TAG,
                    self.path
                );
                return;
            };
            Some(Box::new(panels))
        } else {
            None
        };
        let inventory = GeneratorInventory::bind(simulation.base(), fuel, entity, &contents);
        let mut tile = GeneratorTile {
            inventory,
            simulation,
            state: SharedState::empty(),
            facts: TileFacts::of(&self.kind, false),
            kind: Arc::clone(&self.kind),
            config,
            ticker: 0,
            panels,
            solar_settings_checked,
            outputs: OutputSides::for_block(self.path),
            heat_tag: Compound::new(),
            no_wind,
        };
        tile.load(host, &saved);
        if let Err(e) = self.edit_state(host, entity, |_, _, slot| {
            *slot = Some(Arc::new(ResidentGenerator::new(tile)))
        }) {
            log::warn!("{} {} load: {e:?}", crate::LOG_TAG, self.path);
        }
    }

    fn block_entity_tick(&self, event: &mut mod_api::BlockEntityTickEvent<'_>) {
        let Some((entity, level, pos, state)) = event
            .subject
            .with_view(|v| (v.handle(), v.level(), v.position(), v.state()))
        else {
            return;
        };
        let host = event.subject.host();
        let value = match self.state_existing(host, entity, |s| s.cloned().flatten()) {
            Ok(Some(value)) => value,
            Ok(None) => return,
            Err(error) => {
                log::error!("Reading generator state on tick: {error:?}");
                return;
            }
        };
        let mut tile = value.tile.lock().unwrap_or_else(|e| e.into_inner());
        mekanism_tile::tick::run(host, &mut *tile, level, pos, state);
        drop(tile);
        if let Err(error) = entity.set_changed(host) {
            log::error!("Marking generator dirty: {error:?}");
        }
    }

    fn block_entity_save_additional(
        &self,
        host: &dyn LevelHost,
        event: &mut mod_api::BlockEntitySaveAdditionalEvent<'_>,
    ) {
        if let Some(entity) = host.block_entity(event.pos)
            && let Some(tile) = self.resident(host, entity)
        {
            tile.tile
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .save(event.tag);
        }
    }
}

pub(super) fn register_types(
    r: &mut dyn Registrar,
    casings: &mekanism::multiblocks::ModuleCasings,
) {
    let declarations = mekanism_generators::blocks::all();
    let key = match r.register_attachment_type(AttachmentDescriptor::new(
        "mekanismgenerators:generator",
        || None,
    )) {
        Ok(key) => Some(key),
        Err(error) => {
            log::error!("Registering generator attachment: {error:?}");
            None
        }
    };
    *GENERATOR_KEY.lock().unwrap_or_else(|e| e.into_inner()) = key.clone();
    let mut kinds = block_types::simple_generators();
    for path in ids::TILE_TYPES {
        if path == mekanism_generators::items::BLADE_TARGET_BLOCK {
            super::register_rotor(r, path);
            continue;
        }
        if !ids::SIMPLE_GENERATOR_BLOCKS.contains(&path) {
            let decl = declarations
                .iter()
                .find(|decl| decl.name == path)
                .expect("declared casing");
            crate::server::casings::register(r, casings, decl);
            continue;
        }
        let Some(key) = &key else {
            continue;
        };
        let Some(index) = kinds
            .iter()
            .position(|k| k.id().split_once(':').is_some_and(|(_, p)| p == path))
        else {
            continue;
        };
        let decl = declarations
            .iter()
            .find(|decl| decl.name == path)
            .expect("declared simple generator");
        let part = GeneratorPart {
            path,
            kind: Arc::new(kinds.swap_remove(index)),
            key: key.clone(),
        };
        let block_key = r.block_key(&ids::block_id(path));
        let prefab = mekanism_blocks::prefab::MekanismBlockPart::new(
            Arc::new(part.kind.attributes().clone()),
            decl.prefab,
        )
        .with_wrench_check(mekanism_blocks::content::blocktype::parts::wrench_check())
        .with_tile(Arc::new(part.clone()));
        r.block_part(block_key, prefab);
        let p = part.clone();
        let output = OutputSides::for_block(path);
        let mut builder = BlockEntityRegister::for_block(r, part.kind.entry())
            .server_ticker_only()
            .part_with_state(part.clone())
            .with_capability(&ENERGY, move |host, at, state, entity, offer| {
                let facing = p.kind.attributes().facing_in(host, state);
                if output.allows(facing, at.side)
                    && let Some(value) = p.resident(host, entity)
                {
                    offer.offer(|| (value.energy)());
                }
            });
        if matches!(path, ids::BIO_GENERATOR_BLOCK | ids::HEAT_GENERATOR_BLOCK) {
            let p = part.clone();
            builder = builder.with_capability(&FLUIDS, move |host, at, state, entity, offer| {
                if allows_fuel_tank_side(p.kind.attributes().facing_in(host, state), at.side)
                    && let Some(v) = p.resident(host, entity)
                    && let Some(handler) = &v.fluid
                {
                    offer.offer(handler);
                }
            });
        } else if path == ids::GAS_BURNING_GENERATOR_BLOCK {
            let p = part.clone();
            builder = builder.with_capability(&CHEMICALS, move |host, at, state, entity, offer| {
                if allows_fuel_tank_side(p.kind.attributes().facing_in(host, state), at.side)
                    && let Some(v) = p.resident(host, entity)
                    && let Some(handler) = &v.chemical
                {
                    offer.offer(handler);
                }
            });
        }
        if path == ids::HEAT_GENERATOR_BLOCK {
            let p = part.clone();
            builder = builder.with_capability(&HEAT, move |host, _at, _state, entity, offer| {
                if let Some(v) = p.resident(host, entity)
                    && let Some(handler) = &v.heat
                {
                    offer.offer(handler);
                }
            });
        }
        if let Err(e) = builder.build() {
            log::error!("{} {path}: {e:?}", crate::LOG_TAG);
        }
        // Register the rotated ITEMS capability ahead of the engine container's raw handler so
        // external automation honours Java's fuel-vs-energy faces and slot predicates.
        let be_key = r.block_entity_type_key(&ids::tile_type_id(path));
        let p = part.clone();
        let has_fuel = matches!(
            path,
            ids::BIO_GENERATOR_BLOCK | ids::GAS_BURNING_GENERATOR_BLOCK | ids::HEAT_GENERATOR_BLOCK
        );
        r.block_entity_capability_before_game(
            &ITEMS,
            &be_key,
            move |host, at, state, entity, offer| {
                let facing = match at.side {
                    Some(_) => p.kind.attributes().facing_in(host, state),
                    None => None,
                };
                if ItemFaceProjection::resolve(has_fuel, facing, at.side).is_none() {
                    return;
                }
                let Some(value) = p.resident(host, entity) else {
                    return;
                };
                let kind = Arc::clone(&p.kind);
                let handles = value.items.clone();
                offer.offer(move || {
                    Box::new(GeneratorItems {
                        at,
                        entity,
                        kind,
                        handles,
                    })
                });
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_test_host::TestHost;
    use mekanism_tile::RedstoneControl;
    use mod_api::prelude::ItemsHost;
    use mod_api::{BiomeProperties, ItemKey, Precipitation};

    fn block_type_of(path: &str) -> Arc<BlockType> {
        Arc::new(
            block_types::simple_generators()
                .into_iter()
                .find(|k| k.id().split_once(':').is_some_and(|(_, p)| p == path))
                .expect("simple generator block type"),
        )
    }

    fn build_tile(
        host: &mut TestHost,
        path: &'static str,
        config: Arc<LiveConfig>,
        level: LevelRef,
        pos: [i32; 3],
        entity: BlockEntityRef,
    ) -> GeneratorTile {
        let kind = block_type_of(path);
        let (simulation, solar_settings_checked) =
            Simulation::new(path, &config, host, level, pos).expect("generator simulation");
        let fuel = match &simulation {
            Simulation::Bio(g) => Some(FuelSlot::bio(
                g.bio_fuel_tank.clone(),
                config.generators.clone(),
            )),
            Simulation::Gas(g) => Some(FuelSlot::chemical(g.fuel_tank.clone())),
            Simulation::Heat(g) => Some(FuelSlot::heat(g.lava_tank.clone())),
            _ => None,
        };
        let panels = matches!(simulation, Simulation::Advanced(_)).then(|| {
            Box::new(solar::panel_positions(pos).map(|position| PanelVisibility {
                position,
                checked: -20,
                visible: false,
                interval: 10,
            }))
        });
        let inventory = GeneratorInventory::bind(simulation.base(), fuel, entity, &[None, None]);
        GeneratorTile {
            inventory,
            simulation,
            state: SharedState::empty(),
            facts: TileFacts::of(&kind, false),
            kind,
            config,
            ticker: 0,
            panels,
            solar_settings_checked,
            outputs: OutputSides::for_block(path),
            heat_tag: Compound::new(),
            no_wind: false,
        }
    }

    fn register_test_items(host: &mut TestHost) -> (ItemKey, ItemKey, ItemKey) {
        let coal_id = Identifier::parse("minecraft:coal").unwrap();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        let bucket_id = Identifier::parse("minecraft:bucket").unwrap();
        host.fake
            .registries
            .resolve_items([coal_id.clone(), stone_id.clone(), bucket_id.clone()])
            .unwrap();
        host.fake.registries.item_component(
            "minecraft:coal",
            "minecraft:cooking_fuel",
            Tag::Int(1600),
        );
        let coal = host.item_key(&coal_id).unwrap();
        let stone = host.item_key(&stone_id).unwrap();
        let bucket = host.item_key(&bucket_id).unwrap();
        (coal, stone, bucket)
    }

    fn register_facing_block(
        host: &mut TestHost,
        level: LevelRef,
        pos: [i32; 3],
        facing: &str,
        slots: usize,
    ) -> (BlockState, BlockEntityRef) {
        host.fake
            .level
            .set_block(pos, "mekanismgenerators:heat_generator");
        host.fake.level.block_entity(pos).with_items(slots);
        let entity = host.fake.block_entity(pos).unwrap();
        let state = host.fake.block_state(pos).unwrap();
        host.block_states_at.insert((level, pos), state);
        host.state_properties.insert(
            state,
            std::collections::HashMap::from([("facing".to_owned(), facing.to_owned())]),
        );
        for slot in 0..slots as u32 {
            host.slots.insert((entity, slot), Ok(None));
        }
        (state, entity)
    }

    #[test]
    fn a_rejected_heat_tag_saves_the_resident_capacitor() {
        // IHeatCapacitor.java:76–82 writes live heat and capacity after a failed decode.
        let mut host = mod_api::testing::FakeHost::new();
        let generator = HeatGenerator::new(240, 1000);
        generator.capacitor.set_heat(412.0, None).unwrap();
        let saved = Compound::from([(
            nbt::HEAT_CAPACITOR.into(),
            Tag::Compound(Compound::from([(nbt::STATE.into(), Tag::Int(-1))])),
        )]);
        let restored = restore_heat(&mut host, &generator, &saved);
        let state = mekanism_api::heat::CapacitorState::from_tag(
            &restored[&mod_api::JavaString::from(nbt::STATE)],
        )
        .unwrap();
        assert_eq!((state.heat(), state.heat_capacity()), (412.0, 10.0));
    }

    #[test]
    fn gas_generator_burns_ten_at_full_five_at_half_and_stops_on_redstone() {
        // TileEntityGasGenerator.java:77-113: hydrogen maxBurnPerTick=10, energy=2.
        // Full tank (1000/1000) burns ceil(10 * 1.0) = 10 mB -> 20 FE;
        // half tank (500/1000) burns ceil(10 * 0.5) = 5 mB -> 10 FE;
        // redstone disabled burns 0 mB and stays inactive.
        let mut host = TestHost::default();
        host.fake.data_maps.set(
            "mekanism:chemical",
            ChemicalFuel::ID,
            &[(
                "mekanism:hydrogen",
                Tag::compound([("maxBurnPerTick", Tag::Int(10)), ("energy", Tag::Int(2))]),
            )],
        );
        let level = host.fake.level.level();
        let pos = [4, 64, 4];
        let (state, entity) = register_facing_block(&mut host, level, pos, "north", 2);
        host.signals.insert((level, pos), false);
        let config = Arc::new(LiveConfig::new());
        config.generators.gbg_tank_capacity.set(1_000);

        let hydrogen = ChemicalResource::parse("mekanism:hydrogen").unwrap();
        let mut tile = build_tile(
            &mut host,
            ids::GAS_BURNING_GENERATOR_BLOCK,
            Arc::clone(&config),
            level,
            pos,
            entity,
        );

        // Full tank (1000/1000): burns 10 mB -> 20 FE.
        {
            let Simulation::Gas(g) = &mut tile.simulation else {
                unreachable!()
            };
            g.fuel_tank
                .set_contents_parts(Some(hydrogen.clone()), 1_000, None)
                .unwrap();
        }
        tile.on_update_server(&mut host, level, pos, state);
        {
            let Simulation::Gas(g) = &tile.simulation else {
                unreachable!()
            };
            assert_eq!(g.gas_used_last_tick, 10);
            assert_eq!(g.fuel_tank.amount_as_long(), 990);
            assert_eq!(g.base.stored(), 20);
            assert!(g.base.is_active());
        }

        // Half tank (500/1000): burns 5 mB -> 10 FE.
        {
            let Simulation::Gas(g) = &mut tile.simulation else {
                unreachable!()
            };
            g.fuel_tank
                .set_contents_parts(Some(hydrogen.clone()), 500, None)
                .unwrap();
            assert!(g.base.set_stored(0, &mut host));
        }
        tile.on_update_server(&mut host, level, pos, state);
        {
            let Simulation::Gas(g) = &tile.simulation else {
                unreachable!()
            };
            assert_eq!(g.gas_used_last_tick, 5);
            assert_eq!(g.fuel_tank.amount_as_long(), 495);
            assert_eq!(g.base.stored(), 10);
            assert!(g.base.is_active());
        }

        // Disable with redstone (Low mode + active signal): burns 0, stores no additional energy.
        assert!(
            tile.state
                .lock()
                .redstone
                .set_control_type(RedstoneControl::Low, true, |m| m != RedstoneControl::Pulse)
        );
        host.signals.insert((level, pos), true);
        tile.on_update_server(&mut host, level, pos, state);
        {
            let Simulation::Gas(g) = &tile.simulation else {
                unreachable!()
            };
            assert_eq!(g.gas_used_last_tick, 0);
            assert_eq!(g.fuel_tank.amount_as_long(), 495);
            assert_eq!(g.base.stored(), 10);
            assert!(!g.base.is_active());
        }
    }

    #[test]
    fn rotated_faces_project_fuel_energy_fluid_and_chemical_capabilities() {
        // TileEntityBioGenerator.java:64-80, TileEntityGasGenerator.java:60-74,
        // TileEntityHeatGenerator.java:98-117, TileEntitySolarGenerator.java:34,52-56,
        // TileEntityWindGenerator.java:34,48-57.
        // Facing North: Front=North, Right=West, Left=East, Back=South.
        assert_eq!(
            ItemFaceProjection::resolve(true, Some(Direction::North), Some(Direction::North))
                .unwrap()
                .slots,
            &[0]
        );
        assert_eq!(
            ItemFaceProjection::resolve(true, Some(Direction::North), Some(Direction::West))
                .unwrap()
                .slots,
            &[1]
        );
        // Rotating 90° to East: Front=East, Right=North, Left=South, Back=West.
        assert_eq!(
            ItemFaceProjection::resolve(true, Some(Direction::East), Some(Direction::North))
                .unwrap()
                .slots,
            &[1]
        );
        assert_eq!(
            ItemFaceProjection::resolve(true, Some(Direction::East), Some(Direction::West))
                .unwrap()
                .slots,
            &[0]
        );
        // Unsided exposes both slots read-only.
        let unsided = ItemFaceProjection::resolve(true, None, None).unwrap();
        assert_eq!(unsided.slots, &[0, 1]);
        assert!(!unsided.can_insert && !unsided.can_extract);

        // Energy output sides rotate with facing; Solar outputs only on Bottom.
        let bio_out = OutputSides::for_block(ids::BIO_GENERATOR_BLOCK);
        assert!(bio_out.allows(Some(Direction::North), Some(Direction::North)));
        assert!(!bio_out.allows(Some(Direction::North), Some(Direction::East)));
        assert!(bio_out.allows(Some(Direction::East), Some(Direction::East)));
        assert!(!bio_out.allows(Some(Direction::East), Some(Direction::North)));

        let solar_out = OutputSides::for_block(ids::SOLAR_GENERATOR_BLOCK);
        assert!(solar_out.allows(Some(Direction::North), Some(Direction::Down)));
        assert!(!solar_out.allows(Some(Direction::North), Some(Direction::North)));

        let wind_out = OutputSides::for_block(ids::WIND_GENERATOR_BLOCK);
        assert!(wind_out.allows(Some(Direction::East), Some(Direction::East)));
        assert!(wind_out.allows(Some(Direction::East), Some(Direction::Down)));
        assert!(!wind_out.allows(Some(Direction::East), Some(Direction::North)));

        // Fluid/chemical fuel tanks accept all faces except Front, rotating with facing.
        assert!(!allows_fuel_tank_side(
            Some(Direction::North),
            Some(Direction::North)
        ));
        assert!(allows_fuel_tank_side(
            Some(Direction::North),
            Some(Direction::East)
        ));
        assert!(allows_fuel_tank_side(
            Some(Direction::East),
            Some(Direction::North)
        ));
        assert!(!allows_fuel_tank_side(
            Some(Direction::East),
            Some(Direction::East)
        ));
        assert!(allows_fuel_tank_side(None, None));
        assert!(!allows_fuel_tank_side(None, Some(Direction::North)));
    }

    #[test]
    fn generator_items_enforces_fuel_predicates_rotation_and_transaction_rollback() {
        // TileEntityHeatGenerator.java:107-117 & FluidFuelInventorySlot.java:48-61:
        // Slot 0 accepts COOKING_FUEL items on non-Right faces, refuses extraction of fuel,
        // allows extraction of empty containers (non-fuel), and rotates immediately when facing
        // changes.
        mod_api::testing::with_recipe_types(&[], || {
            let mut host = TestHost::default();
            let (coal_key, stone_key, bucket_key) = register_test_items(&mut host);
            let coal = ItemResource::of(&ItemStack::of(coal_key));
            let stone = ItemResource::of(&ItemStack::of(stone_key));
            let bucket = ItemResource::of(&ItemStack::of(bucket_key));

            let level = host.fake.level.level();
            let pos = [1, 64, 2];
            let (state, entity) = register_facing_block(&mut host, level, pos, "north", 2);
            host.signals.insert((level, pos), false);
            let config = Arc::new(LiveConfig::new());
            let tile = build_tile(
                &mut host,
                ids::HEAT_GENERATOR_BLOCK,
                config,
                level,
                pos,
                entity,
            );
            let kind = Arc::clone(&tile.kind);
            let resident = ResidentGenerator::new(tile);

            let north_handler = GeneratorItems {
                at: BlockSide {
                    level,
                    pos,
                    side: Some(Direction::North),
                },
                entity,
                kind: Arc::clone(&kind),
                handles: resident.items.clone(),
            };
            let west_handler = GeneratorItems {
                at: BlockSide {
                    level,
                    pos,
                    side: Some(Direction::West),
                },
                entity,
                kind: Arc::clone(&kind),
                handles: resident.items.clone(),
            };

            // Facing North: North is Front (fuel slot 0), West is Right (energy slot 1).
            assert_eq!(north_handler.backing(&mut host, 0).map(|b| b.slot), Some(0));
            assert_eq!(west_handler.backing(&mut host, 0).map(|b| b.slot), Some(1));

            // Non-fuel stone is refused on fuel face; coal (COOKING_FUEL) is accepted.
            let rejected = host
                .transaction(|host, tx| north_handler.insert_at(host, tx, 0, &stone, 4))
                .unwrap();
            assert_eq!(rejected, 0);
            let aborted = host.transaction(|host, tx| -> Result<u32, ()> {
                let moved = north_handler.insert_at(host, tx, 0, &coal, 3).unwrap();
                assert_eq!(moved, 3);
                Err(())
            });
            assert!(aborted.is_err());
            assert_eq!(north_handler.amount(&mut host, 0), 0);

            // Commit coal insertion into slot 0, then verify hopper cannot extract unburned fuel.
            let inserted = host
                .transaction(|host, tx| north_handler.insert_at(host, tx, 0, &coal, 5))
                .unwrap();
            assert_eq!(inserted, 5);
            assert_eq!(north_handler.amount(&mut host, 0), 5);
            let stolen = host
                .transaction(|host, tx| north_handler.extract_at(host, tx, 0, &coal, 5))
                .unwrap();
            assert_eq!(stolen, 0);

            // Empty bucket residue in slot 0 IS extractable by external automation.
            host.slots
                .insert((entity, 0), Ok(Some(ItemStack::of(bucket_key))));
            let extracted = host
                .transaction(|host, tx| north_handler.extract_at(host, tx, 0, &bucket, 1))
                .unwrap();
            assert_eq!(extracted, 1);
            assert_eq!(host.slots.get(&(entity, 0)), Some(&Ok(None)));

            // Rotate the generator 90° to face East: North becomes Right (energy slot 1) and
            // refuses coal, while West becomes Back (fuel slot 0) and accepts coal.
            host.state_properties
                .get_mut(&state)
                .unwrap()
                .insert("facing".to_owned(), "east".to_owned());
            assert_eq!(north_handler.backing(&mut host, 0).map(|b| b.slot), Some(1));
            assert_eq!(west_handler.backing(&mut host, 0).map(|b| b.slot), Some(0));
            let refused_on_new_right = host
                .transaction(|host, tx| north_handler.insert_at(host, tx, 0, &coal, 2))
                .unwrap();
            assert_eq!(refused_on_new_right, 0);
            let accepted_on_new_back = host
                .transaction(|host, tx| west_handler.insert_at(host, tx, 0, &coal, 2))
                .unwrap();
            assert_eq!(accepted_on_new_back, 2);
            assert_eq!(west_handler.amount(&mut host, 0), 2);
        });
    }

    #[test]
    fn solar_and_advanced_solar_distinguish_night_from_b2_unavailable_read() {
        // LightLevelUtils.java:18-20 & B2: positioned SKY_LIGHT_FACTOR is unavailable (#4749).
        // Separate genuine night/blocked darkness from an unavailable time/weather read so a
        // missing level read never silently overwrites prior production with zero.
        mod_api::testing::with_recipe_types(&[], || {
            let mut host = TestHost::default();
            host.fake
                .registries
                .resolve_fluids(["minecraft:empty"])
                .unwrap();
            let empty_fluid =
                mod_api::prelude::BlockStatesHost::fluid_key(&host, "minecraft:empty").unwrap();
            let level = host.fake.level.level();
            let pos = [0, 70, 0];
            let (state, entity) = register_facing_block(&mut host, level, pos, "north", 1);
            host.signals.insert((level, pos), false);
            host.level_dimension_types
                .insert(level, TestHost::overworld_dimension_type());
            host.biome_properties.insert(
                (level, "minecraft:plains".to_owned()),
                BiomeProperties {
                    temperature: 0.8,
                    downfall: 0.4,
                    has_precipitation: true,
                    frozen: false,
                },
            );
            for panel in std::iter::once(pos).chain(solar::panel_positions(pos)) {
                host.biome_samples.insert(
                    (level, panel),
                    ("minecraft:plains".to_owned(), 0.8, Precipitation::Rain),
                );
                host.level_can_see_sky.insert((level, panel), true);
                host.level_fluid_states
                    .insert((level, panel), TestHost::empty_fluid_state(empty_fluid));
            }
            host.level_sky_darken.insert(level, 0);
            host.level_day_times.insert(level, 6_000);
            host.level_weather.insert(level, (0.0, 0.0));
            host.set_level_game_time(level, 100);

            let config = Arc::new(LiveConfig::new());
            // Default solarGenerator buffer is 40 FE (2 * 20 ticks); 25 * 0.88 = 21 FE fits unclamped.
            config.generators.solar_generation.set(25);
            let mut solar_tile = build_tile(
                &mut host,
                ids::SOLAR_GENERATOR_BLOCK,
                Arc::clone(&config),
                level,
                pos,
                entity,
            );

            // Normal midday scalar daylight in plains (temp=0.8, downfall=0.4):
            // Java float `1.0f - 0.3f * 0.4f = 0.879999995...`, so `(int)(25.0 * peak) = 21` FE.
            assert_eq!(
                read_sunlight(&host, level, true),
                SunlightSample::ScalarApproximation(1.0)
            );
            solar_tile.on_update_server(&mut host, level, pos, state);
            assert_eq!(solar_tile.simulation.base().last_production(), 21);
            assert_eq!(solar_tile.simulation.base().stored(), 21);
            assert!(solar_tile.simulation.base().is_active());

            // Missing weather read (B2 refusal): defers tick and preserves previous production & energy.
            host.level_weather.remove(&level);
            assert_eq!(
                read_sunlight(&host, level, true),
                SunlightSample::Unavailable
            );
            solar_tile.on_update_server(&mut host, level, pos, state);
            assert_eq!(solar_tile.simulation.base().last_production(), 21);
            assert_eq!(solar_tile.simulation.base().stored(), 21);

            // Genuine night (sky_darken = 11): Dark, sees_sun = false, production drops to 0.
            host.level_sky_darken.insert(level, 11);
            assert_eq!(read_sunlight(&host, level, false), SunlightSample::Dark);
            solar_tile.on_update_server(&mut host, level, pos, state);
            assert_eq!(solar_tile.simulation.base().last_production(), 0);
            assert!(!solar_tile.simulation.base().is_active());

            // Advanced Solar Generator: restores daylight, verifies 9-panel production, defers on
            // B2 unavailable weather read, and drops to 0 on genuine night.
            // Default advancedSolarGenerator buffer is 240 FE; 9-panel average in f32 gives 88 FE.
            host.level_sky_darken.insert(level, 0);
            host.level_weather.insert(level, (0.0, 0.0));
            config.generators.advanced_solar_generation.set(100);
            let mut adv_tile = build_tile(
                &mut host,
                ids::ADVANCED_SOLAR_GENERATOR_BLOCK,
                Arc::clone(&config),
                level,
                pos,
                entity,
            );
            adv_tile.on_update_server(&mut host, level, pos, state);
            // 9 panels all seeing sky at midday in plains (0.88 multiplier): 100 * 0.88 = 88 FE.
            assert_eq!(adv_tile.simulation.base().last_production(), 88);
            assert_eq!(adv_tile.simulation.base().stored(), 88);
            assert!(adv_tile.simulation.base().is_active());

            host.level_weather.remove(&level);
            adv_tile.on_update_server(&mut host, level, pos, state);
            assert_eq!(adv_tile.simulation.base().last_production(), 88);
            assert_eq!(adv_tile.simulation.base().stored(), 88);

            host.level_sky_darken.insert(level, 11);
            adv_tile.on_update_server(&mut host, level, pos, state);
            assert_eq!(adv_tile.simulation.base().last_production(), 0);
            assert!(!adv_tile.simulation.base().is_active());
        });
    }

    #[test]
    fn sparse_saves_omit_empty_containers_and_round_trip_occupied_buffers() {
        // Empty simple generators write no energy/fluid/chemical/heat tags; populated buffers
        // survive save/load and disappear again once emptied.
        mod_api::testing::with_recipe_types(&[], || {
            let mut host = TestHost::default();
            host.fake
                .registries
                .resolve_fluids(["minecraft:lava", "mekanismgenerators:bioethanol"])
                .unwrap();
            host.fake.data_maps.set(
                "mekanism:chemical",
                ChemicalFuel::ID,
                &[(
                    "mekanism:hydrogen",
                    Tag::compound([("maxBurnPerTick", Tag::Int(10)), ("energy", Tag::Int(2))]),
                )],
            );
            let level = host.fake.level.level();
            let pos = [8, 64, 8];
            let (_state, entity) = register_facing_block(&mut host, level, pos, "north", 2);
            let config = Arc::new(LiveConfig::new());

            for path in ids::SIMPLE_GENERATOR_BLOCKS {
                let mut tile = build_tile(&mut host, path, Arc::clone(&config), level, pos, entity);
                let mut empty_tag = Compound::new();
                tile.save(&mut empty_tag);
                for key in [
                    nbt::ENERGY_CONTAINER,
                    nbt::FLUID_TANKS,
                    nbt::CHEMICAL_TANKS,
                    nbt::HEAT_CAPACITOR,
                ] {
                    assert!(
                        !empty_tag.contains_key(&mod_api::JavaString::from(key)),
                        "{path}: empty generator should not write {key}"
                    );
                }

                assert!(tile.simulation.base().set_stored(75, &mut host));
                match &tile.simulation {
                    Simulation::Bio(g) => {
                        g.bio_fuel_tank
                            .set_contents_parts(BioGenerator::bioethanol(1), 128, None)
                            .unwrap();
                    }
                    Simulation::Gas(g) => {
                        g.fuel_tank
                            .set_contents_parts(
                                Some(ChemicalResource::parse("mekanism:hydrogen").unwrap()),
                                250,
                                None,
                            )
                            .unwrap();
                    }
                    Simulation::Heat(g) => {
                        g.lava_tank
                            .set_contents_parts(
                                slots::fluid_resource(slots::LAVA_FLUID, 1),
                                300,
                                None,
                            )
                            .unwrap();
                        g.capacitor.set_heat(500.0, None).unwrap();
                        tile.heat_tag.clear();
                        g.capacitor.serialize_tag(&mut host, &mut tile.heat_tag);
                    }
                    _ => {}
                }

                let mut filled_tag = Compound::new();
                tile.save(&mut filled_tag);
                assert!(
                    filled_tag.contains_key(&mod_api::JavaString::from(nbt::ENERGY_CONTAINER)),
                    "{path}: populated energy must save"
                );

                let mut reloaded =
                    build_tile(&mut host, path, Arc::clone(&config), level, pos, entity);
                reloaded.load(&mut host, &filled_tag);
                assert_eq!(reloaded.simulation.base().stored(), 75, "{path}");
                match &reloaded.simulation {
                    Simulation::Bio(g) => assert_eq!(g.bio_fuel_tank.amount_as_long(), 128),
                    Simulation::Gas(g) => assert_eq!(g.fuel_tank.amount_as_long(), 250),
                    Simulation::Heat(g) => {
                        assert_eq!(g.lava_tank.amount_as_long(), 300);
                        assert_eq!(g.temperature(&mut host), 50.0);
                    }
                    _ => {}
                }
            }
        });
    }

    #[test]
    fn all_six_simple_generator_menus_match_their_shipped_layouts() {
        // GeneratorsContainerTypes.java:27-42: verify every simple generator's menu plan width
        // matches both the Rust declaration and the shipped sunrise/menu JSON.
        let menu_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data/mekanismgenerators/sunrise/menu");
        for path in ids::SIMPLE_GENERATOR_BLOCKS {
            let decl = mekanism_generators::menus::by_name(path).expect("menu declaration");
            let plan = mekanism_generators_client::readout::menu_plan(path);
            assert_eq!(
                plan.width() as u32,
                decl.layout.data_slots,
                "{path}: plan width matches declaration"
            );
            let raw = std::fs::read_to_string(menu_dir.join(format!("{path}.json")))
                .expect("shipped simple generator menu JSON");
            let json: serde_json::Value = serde_json::from_str(&raw).expect("valid menu JSON");
            assert_eq!(
                json["slots"].as_u64(),
                Some(u64::from(decl.layout.slots)),
                "{path}: shipped JSON slots"
            );
            assert_eq!(
                json["data_slots"].as_u64(),
                Some(u64::from(decl.layout.data_slots)),
                "{path}: shipped JSON data_slots"
            );
            assert_eq!(
                json["player_equipment"].as_bool(),
                Some(true),
                "{path}: armor sidebar equipment enabled"
            );
        }
    }
}
