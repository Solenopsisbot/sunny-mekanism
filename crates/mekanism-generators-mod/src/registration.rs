// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the module declares at startup (`MekanismGenerators`' registration half).
//!
//! `lib.rs`'s hooks delegate here, one call per moment:
//!
//! | Hook | Body | Mekanism |
//! |---|---|---|
//! | [`register`] | config files, block entity types, payloads, the module itself | the constructor and `GeneratorsPacketHandler` |
//! | [`register_blocks`] | the 24 blocks | `GeneratorsBlocks.BLOCKS.register` |
//! | [`register_items`] | the three standalone items | `GeneratorsItems.ITEMS.register` |
//! | [`register_component_types`] | the four item components | `GeneratorsDataComponents.register` |
//!
//! The *content* is F1a's: every id, block type, shape, menu layout, sound key and item rule lives
//! in [`mekanism_generators`], and this module only submits it. That is why the block table is read
//! from [`mekanism_generators::blocks::all`] rather than restated here — a block's declaration and
//! its type cannot disagree.
//!
//! # Menus
//!
//! Sunrise declares a custom menu type's layout as data (`data/<id>/sunrise/menu/<name>.json`), not
//! in code, and F1a's [`mekanism_generators::menus`] is exactly that declaration as a value:
//! The six simple menus ship their layouts under `data/mekanismgenerators/sunrise/menu`.
//! Their backing slots are N19's persisted block inventory.

#[path = "tiles.rs"]
pub mod tiles;

use std::sync::Arc;

use crate::{GeneratorsModule, LOG_TAG};
use mekanism_generators::{blocks, components, ids, items as generator_items, menus, network};
use mekanism_registration::{
    ComponentEntry, ComponentRegister, ItemEntry, ItemRegister, NamedEntry,
};
use mod_api::{BlocksEvent, ComponentTypesEvent, ItemsEvent, Registrar, RegistrationContext, Tag};

/// The wire version of the module's two payloads (`BasePacketHandler`'s
/// `event.registrar(version.toString())`).
///
/// Wire's schema fingerprint already refuses a peer whose field types or order differ, so this is
/// the marker for a change of *meaning* without a change of encoding — the reason package C5 keeps
/// the same constant for the core mod's payloads.
pub const PAYLOAD_VERSION: &str = "1";

/// The module's 16 menus, as the layouts the carried data declares (`GeneratorsContainerTypes`).
///
/// A layout is [`menus::MenuDecl`], whose `MenuLayoutSpec` renders the `sunrise/menu` JSON
/// (`MenuLayoutSpec::to_sunrise_menu_json`); see the module docs for why they are listed rather
/// than registered.
pub const MENUS: [menus::MenuDecl; 16] = menus::ALL;

/// `Hooks::register`: the block entity types, the two payloads, the screens and the module's own
/// record.
///
/// The config files are [`crate::config`]'s, registered by `lib.rs` before this call; the block keys
/// the three multiblocks read are asked here, because a registry key may only be requested during
/// registration (`crate::server::resolve_blocks`).
pub fn register(registrar: &mut dyn Registrar) {
    register_block_entity_types(registrar);
    register_simple_menus(registrar);
    if let Err(error) = crate::server::register_menu_state(registrar) {
        log::error!("{LOG_TAG} generator menus unavailable: {error}");
    }
    register_payloads(registrar);
    register_hohlraum(registrar);
    crate::server::resolve_blocks(registrar);
    crate::client::register_screens(registrar);
    add_module();
}

/// The module's 24 block entity types (`GeneratorsTileEntityTypes.TILE_ENTITY_TYPES.register`).
///
/// Each type is its block's own id, and its only valid block is that block: Java's
/// `TileEntityType.Builder.of(TileEntityX::new, GeneratorsBlocks.X)`.
///
/// The six simple generators attach a server Part and expose their simulation's buffers.
pub fn register_block_entity_types(registrar: &mut dyn Registrar) {
    let casings = match mekanism::multiblocks::ModuleCasings::new(
        registrar,
        "mekanismgenerators:multiblock_casing",
    ) {
        Ok(casings) => casings.with_opener(crate::server::open_main),
        Err(error) => {
            log::error!("{LOG_TAG} casing attachment refused: {error}");
            return;
        }
    };
    tiles::register_types(registrar, &casings);
}

fn register_rotor(registrar: &mut dyn Registrar, path: &'static str) {
    use crate::server::rotor::{RotorInteractions, RotorPart};
    use mekanism_registration::{BlockEntityRegister, BlockEntry};

    let part = match RotorPart::register(registrar) {
        Ok(part) => part,
        Err(error) => {
            log::error!("{LOG_TAG} rotor attachment refused: {error}");
            return;
        }
    };
    let block = BlockEntry::new(ids::GENERATORS_MOD_ID, path);
    if let Err(error) = BlockEntityRegister::for_block(registrar, block)
        .part_with_state(part.clone())
        .build()
    {
        log::error!("{LOG_TAG} rotor state refused: {error:?}");
        return;
    }
    let key = registrar.block_key(&ids::block_id(path));
    registrar.block_part(key, RotorInteractions(part));
}

/// The module's two server-bound payloads (`GeneratorsPacketHandler.registerClientToServer`).
///
pub fn register_payloads(registrar: &mut dyn Registrar) {
    let mut handlers = registrar.payload_handlers();
    let mut view = handlers.registrar(PAYLOAD_VERSION);
    if !network::register(
        &mut view,
        crate::server::gui_interact,
        crate::server::tile_button,
    ) {
        log::error!("{LOG_TAG} the generators' payloads were registered already");
    }
}

/// `Mekanism.addModule(instance = this)`: the core mod's account of the modules it loaded.
///
/// A second call in one process replaces nothing (the core appends), so this is one per load, from
/// [`register`].
pub fn add_module() {
    let Some(version) = mekanism_helpers::Version::parse(env!("CARGO_PKG_VERSION")) else {
        log::error!(
            "Invalid generators module version {}",
            env!("CARGO_PKG_VERSION")
        );
        return;
    };
    mekanism::add_module(Arc::new(GeneratorsModule(version)));
}

/// `Hooks::blocks`: every block of the module, in `GeneratorsBlocks`' registration order.
///
/// The declarations are F1a's ([`mekanism_generators::blocks::all`], which folds each block type's
/// properties, shapes and light into a `mod_api::Block`); the *order* is [`ids::BLOCKS`], because
/// that is the id table that follows `GeneratorsBlocks.java:62-149`, and registration order is part
/// of the game's content identity. A block with no declaration is an error louder than a missing
/// row: it is logged with its id and skipped, which the registrar reports at freeze.
pub fn register_blocks(_context: &RegistrationContext, event: &mut BlocksEvent<'_>) {
    let decls = blocks::all();
    for path in ids::BLOCKS {
        let Some(decl) = decls.iter().find(|decl| decl.name == path) else {
            log::error!("{LOG_TAG} no declaration for block {path}");
            continue;
        };
        if let Err(err) = event.register(decl.declare()) {
            log::error!("{LOG_TAG} block {} refused: {err:?}", decl.id());
        }
    }
}

/// One standalone item's handle (`GeneratorsItems.ITEMS`), in the module's own namespace.
pub fn item_entry(path: &'static str) -> ItemEntry {
    ItemEntry::new(ids::GENERATORS_MOD_ID, path)
}

/// `Hooks::items`: the three items, one ordered list (`GeneratorsItems.java:22-24`: solar panel,
/// hohlraum, turbine blade), with the Hohlraum's stack size and marker.
///
/// The Hohlraum is the only one with anything on it: `stacksTo(1)` and the unit marker
/// `mekanismgenerators:reaction_starter` (`ItemHohlraum`'s constructor), which the fusion reactor's
/// logic adapter tests (`FusionReactorMultiblockData.hasReactionStarter`).
///
pub fn register_items(_context: &RegistrationContext, event: &mut ItemsEvent<'_>) {
    let mut items = ItemRegister::new(event);
    for path in ids::ITEMS {
        let entry = item_entry(path);
        let declared = if path == ids::HOHLRAUM_ITEM {
            let marker = reaction_starter_tag();
            items.register(entry, "minecraft:stick", |item| {
                item.max_stack_size = Some(generator_items::HOHLRAUM_STACK_SIZE);
                item.components.push((
                    ids::id(components::REACTION_STARTER_COMPONENT),
                    Some(marker),
                ));
            })
        } else {
            items.register_plain(entry)
        };
        if let Err(err) = declared {
            log::error!("{LOG_TAG} item {} refused: {err:?}", entry.id_string());
        }
    }
}

/// The unit marker's NBT: `Codec.unit(Unit.INSTANCE)` encodes an empty compound.
pub fn reaction_starter_tag() -> Tag {
    Tag::Compound(Default::default())
}

/// The module's four item components, as A9's handles (`GeneratorsDataComponents`).
pub const COMPONENTS: [ComponentEntry; 4] = [
    ComponentEntry::new(ids::GENERATORS_MOD_ID, ids::FISSION_LOGIC_COMPONENT),
    ComponentEntry::new(ids::GENERATORS_MOD_ID, ids::FUSION_LOGIC_COMPONENT),
    ComponentEntry::new(ids::GENERATORS_MOD_ID, ids::ACTIVE_COOLED_COMPONENT),
    ComponentEntry::new(ids::GENERATORS_MOD_ID, ids::REACTION_STARTER_COMPONENT),
];

/// `Hooks::component_types`: the four components, stored as NBT under their own ids.
///
/// Java registers `fission_logic` and `fusion_logic` as their own enums' codecs,
/// `active_cooled` as a boolean and `reaction_starter` as a unit; the port keeps each as the
/// component's own tag (`ComponentType::new`), which is what the item declarations and the fusion
/// reactor's marker test read.
pub fn register_component_types(
    _context: &RegistrationContext,
    event: &mut ComponentTypesEvent<'_>,
) {
    ComponentRegister::new(event).register_all(&COMPONENTS);
}

/// The hohlraum's chemical rule (`ItemHohlraum`'s tank filter, `#mekanismgenerators:fusion_fuel`):
/// re-exported so the item's wiring and its rule sit beside each other.
pub use generator_items::hohlraum_accepts as hohlraum_accepts_item;

use mekanism_api::chemical::{ChemicalResource, ChemicalResourceCodec, ITEM_CHEMICALS};
use mekanism_api::transaction::{SharedRateLimitTracker, manual_bypass_rate_limit};
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::resource::{
    AttachedResources, ComponentBackedResourceContainer, ComponentBackedResourceHandler,
};
use mekanism_components::registry::descriptors::ATTACHED_CHEMICALS;
use mekanism_generators::config::GeneratorsConfig;
use mod_api::{ItemPlace, ResourceHandler};
use std::sync::{
    Mutex,
    atomic::{AtomicI64, Ordering},
};

static SERVER_TICK: AtomicI64 = AtomicI64::new(0);
// A second capability query for this place in the same tick shares its remaining allowance.
static FILL_LIMITS: Mutex<Vec<(ItemPlace, SharedRateLimitTracker)>> = Mutex::new(Vec::new());

pub(crate) fn begin_tick() {
    SERVER_TICK.fetch_add(1, Ordering::Relaxed);
    FILL_LIMITS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(_, limit)| Arc::strong_count(&limit.0) > 1);
}

fn register_hohlraum(registrar: &mut dyn Registrar) {
    let Some(config) = crate::config::live() else {
        return;
    };
    let config = config.generators.clone();
    let id = ids::item_id(ids::HOHLRAUM_ITEM);
    let item = registrar.item_key(&id);
    registrar.item_capability(&ITEM_CHEMICALS, &id, move |_, place| {
        let limit = {
            let mut limits = FILL_LIMITS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, limit)) = limits.iter().find(|(p, _)| p == place) {
                limit.clone()
            } else {
                let cfg = config.clone();
                let limit = manual_bypass_rate_limit(
                    || SERVER_TICK.load(Ordering::Relaxed),
                    move || cfg.hohlraum_fill_rate.get(),
                );
                limits.push((place.clone(), limit.clone()));
                limit
            }
        };
        Some(Box::new(hohlraum_tank(
            ComponentBackedAccess::new(place.clone(), Some(item)),
            config.clone(),
            limit,
            Arc::new(|host, resource| generator_items::hohlraum_accepts(host.tags(), resource)),
        )))
    });
    registrar.register_tooltip_appender(
        &ids::id(components::REACTION_STARTER_COMPONENT),
        mod_api::TooltipPlacement::AfterAll,
        Arc::new(Hohlraum),
    );
    registrar.item_part(item, Hohlraum);
}

fn hohlraum_tank(
    access: ComponentBackedAccess,
    cfg: Arc<GeneratorsConfig>,
    limit: SharedRateLimitTracker,
    validator: mekanism_components::containers::resource::ResourceValidatorFn<ChemicalResource>,
) -> impl ResourceHandler<ChemicalResource> {
    ComponentBackedResourceHandler::new(access, 1, move |place, index| {
        let cfg = cfg.clone();
        Arc::new(ComponentBackedResourceContainer::new(
            place,
            mod_api::ComponentId::new("mekanism:chemicals").unwrap(),
            Arc::new(ChemicalResourceCodec),
            Arc::new(|_| Some(AttachedResources::with_empty_slots(1))),
            index,
            Arc::new(|_, auto| !auto.is_external()),
            Arc::new(|_, _| true),
            validator.clone(),
            Arc::new(move |_| cfg.hohlraum_max_gas.get()),
            Some(Box::new(limit.clone())),
            None,
        ))
    })
}

#[derive(Debug)]
struct Hohlraum;

impl mod_api::TooltipAppender for Hohlraum {
    fn append(
        &self,
        host: &dyn mod_api::ClientHost,
        stack: &mod_api::ItemStack,
        _: &mod_api::TooltipAppendContext,
        lines: &mut Vec<(mod_api::Text, u32)>,
    ) {
        let Some(config) = crate::config::live() else {
            return;
        };
        let ready = stack.get(&ATTACHED_CHEMICALS).is_some_and(|tanks| {
            tanks.get(0).is_some_and(|tank| {
                tank.resource()
                    .is_some_and(|r| generator_items::hohlraum_accepts(host.tags(), r))
                    && generator_items::hohlraum_ready(
                        tank.amount(),
                        config.generators.hohlraum_max_gas.get(),
                    )
            })
        });
        use mekanism_api::text::{EnumColor, color};
        let tone = if ready {
            EnumColor::DarkGreen
        } else {
            EnumColor::DarkRed
        };
        lines.push((
            color(components::hohlraum_state_line(ready), tone.default_rgb()),
            u32::MAX,
        ));
    }
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for Hohlraum {
    fn item_bar(&self, host: &dyn mod_api::ClientHost, event: &mut mod_api::ItemBarEvent<'_>) {
        use mekanism_components::containers::container_type::storage_bar_width;
        *event.bar = None;
        let Some(config) = crate::config::live() else {
            return;
        };
        let Some(tanks) = event.stack.get(&ATTACHED_CHEMICALS) else {
            return;
        };
        let Some(tank) = tanks.get(0) else { return };
        let Some(chemical) = tank.resource() else {
            return;
        };
        if !generator_items::hohlraum_bar_visible(tank.amount()) {
            return;
        }
        let capacity = config.generators.hohlraum_max_gas.get();
        let ratio = mekanism_api::math::divide_to_level(tank.amount() as f64, capacity as f64);
        let mut rgb = 0xffffff;
        if let Some(level) = host.local_player().and_then(|player| player.level(host))
            && let Err(error) = level.datapack_read(
                host,
                mekanism_api::registries::keys::CHEMICAL,
                chemical.id().as_str(),
                &mut |entry| {
                    if let Ok(value) =
                        mekanism_api::chemical::decode_chemical_datapack_entry(host, entry)
                            .inspect_err(|error| {
                                log::error!("Decoding chemical {}: {error:?}", chemical.id())
                            })
                    {
                        rgb = value.color_representation();
                    }
                },
            )
        {
            log::error!("Reading chemical {}: {error:?}", chemical.id());
        }
        *event.bar = Some((storage_bar_width(ratio), rgb));
    }
}

fn register_simple_menus(registrar: &mut dyn Registrar) {
    let sent = registrar
        .register_attachment_type(mod_api::AttachmentDescriptor::new(
            "mekanismgenerators:menu_fuel",
            || None::<FuelAppearance>,
        ))
        .expect("generator menu fuel attachment");
    for path in ids::SIMPLE_GENERATOR_BLOCKS {
        let menu = menus::by_name(path).expect("simple generator menu");
        let id = menu.id();
        let block = registrar.block_key(&id);
        registrar.block_container(
            &block,
            mod_api::ModContainer {
                items_path: Vec::new(),
                slots: menu.layout.slots as usize,
                menu: Some(id.clone()),
                ..Default::default()
            },
        );
        let kind = registrar.block_entity_type_key(&id);
        let part = GeneratorMenuPart {
            menu: id,
            plan: menu_plan(path),
            sent: sent.clone(),
        };
        if let Err(error) = registrar.block_entity_part(&kind, part) {
            log::error!("{LOG_TAG} {path} menu readout refused: {error:?}");
        }
    }
}

use mekanism_api::resource::ResourceContainer;
use mekanism_generators_client::readout::{FuelAppearance, menu_plan};
use mekanism_tile::menu_data::{DoubleBits, MenuPlan, SyncValue};
use tiles::Simulation;

#[derive(Debug)]
struct GeneratorMenuPart {
    menu: String,
    plan: MenuPlan,
    sent: mod_api::AttachmentKey<Option<FuelAppearance>>,
}

fn write_value<T: SyncValue>(slots: &mut [i32], index: i32, value: T) {
    let start = index as usize;
    value.encode(&mut slots[start..start + T::WIDTH]);
}

fn menu_values(
    plan: &MenuPlan,
    host: &mut dyn mod_api::ServerHost,
    level: mod_api::LevelRef,
    simulation: &Simulation,
    active: bool,
) -> (Vec<i32>, Option<FuelAppearance>) {
    let mut slots = vec![0; plan.width() as usize];
    let mut look = None;
    let base = simulation.base();
    let energy = plan.energy.unwrap();
    write_value(&mut slots, energy.amount, base.stored());
    write_value(&mut slots, energy.capacity.unwrap(), base.capacity());
    write_value(&mut slots, plan.active.unwrap(), active);
    let extra = |name| plan.extra(name).expect("field of this generator").slot;
    let rate = match simulation {
        Simulation::Bio(g) => {
            let tank = &g.bio_fuel_tank;
            write_value(&mut slots, extra("fuel"), tank.amount_as_long());
            write_value(
                &mut slots,
                extra("tank_capacity"),
                tank.capacity_as_long(host, None),
            );
            look = tank.resource().and_then(|r| fluid_appearance(host, &r));
            g.bio_generation
        }
        Simulation::Heat(g) => {
            let tank = &g.lava_tank;
            write_value(&mut slots, extra("fuel"), tank.amount_as_long());
            write_value(
                &mut slots,
                extra("tank_capacity"),
                tank.capacity_as_long(host, None),
            );
            look = tank.resource().and_then(|r| fluid_appearance(host, &r));
            write_value(
                &mut slots,
                extra("temperature"),
                DoubleBits(g.temperature(host)),
            );
            write_value(
                &mut slots,
                extra("transfer_loss"),
                DoubleBits(g.last_transfer_loss),
            );
            write_value(
                &mut slots,
                extra("environment_loss"),
                DoubleBits(g.last_environment_loss),
            );
            base.last_production()
        }
        Simulation::Gas(g) => {
            let tank = &g.fuel_tank;
            write_value(&mut slots, extra("fuel"), tank.amount_as_long());
            write_value(
                &mut slots,
                extra("tank_capacity"),
                tank.capacity_as_long(host, None),
            );
            write_value(&mut slots, extra("used"), g.gas_used_last_tick);
            if let Some(fuel) = tank.resource() {
                let mut appearance = FuelAppearance {
                    translation: mekanism_api::chemical::translation_key(Some(fuel.id())),
                    sprite: None,
                    tint: u32::MAX,
                };
                if let Err(error) = level.datapack_read(
                    host,
                    mekanism_api::registries::keys::CHEMICAL,
                    fuel.id().as_str(),
                    &mut |entry| {
                        if let Ok(value) =
                            mekanism_api::chemical::decode_chemical_datapack_entry(host, entry)
                                .inspect_err(|error| {
                                    log::error!("Decoding chemical {}: {error:?}", fuel.id())
                                })
                        {
                            appearance.sprite = Some(value.icon().to_string());
                            appearance.tint = 0xff000000 | value.tint();
                        }
                    },
                ) {
                    log::error!("Reading chemical {}: {error:?}", fuel.id());
                }
                look = Some(appearance);
            }
            g.cached_fuel.map_or(0, |f| f.energy_density())
        }
        Simulation::Solar(g) => {
            write_value(&mut slots, extra("sees_sun"), g.check.can_see_sun);
            base.last_production()
        }
        Simulation::Advanced(g) => {
            write_value(&mut slots, extra("sees_sun"), g.sees_sun());
            base.last_production()
        }
        Simulation::Wind(g) => {
            write_value(&mut slots, extra("blacklisted"), g.blacklist_dimension);
            g.current_generation()
        }
    };
    write_value(&mut slots, energy.per_tick.unwrap(), rate);
    (slots, look)
}

fn fluid_appearance(
    host: &dyn mod_api::Host,
    fluid: &mod_api::FluidResource,
) -> Option<FuelAppearance> {
    let id = match fluid.fluid() {
        mod_api::FluidIdentity::Resolved(key) => key.id(host)?,
        mod_api::FluidIdentity::Unresolved(name) => name.id().as_str(),
        _ => return None,
    };
    let (sprite, tint) = match id {
        "minecraft:lava" | "minecraft:flowing_lava" => {
            (Some("minecraft:block/lava_still".into()), u32::MAX)
        }
        "mekanismgenerators:bioethanol" => (Some("mekanism:mek_liquid/liquid".into()), 0xffceeb3d),
        _ => (None, u32::MAX),
    };
    Some(FuelAppearance {
        translation: format!("block.{}", id.replace(':', ".")),
        sprite,
        tint,
    })
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for GeneratorMenuPart {}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for GeneratorMenuPart {
    fn block_entity_tick(&self, event: &mut mod_api::BlockEntityTickEvent<'_>) {
        use mekanism_menus::live;
        let Some((entity, level, pos)) = event
            .subject
            .with_view(|v| (v.handle(), v.level(), v.position()))
        else {
            return;
        };
        let viewers = live::openings_at(level.dimension_id(), pos);
        if viewers.is_empty() {
            return;
        }
        let host = event.subject.host();
        let Some(generator) = tiles::generator_of(host, entity) else {
            return;
        };
        let (slots, look) = {
            let tile = generator.tile.lock().unwrap_or_else(|e| e.into_inner());
            let active = tile.state.lock().active.current();
            menu_values(&self.plan, host, level, &tile.simulation, active)
        };
        event.subject.with_view(|mut v| {
            if v.data_slots() != slots {
                v.set_data_slots(&slots);
            }
        });
        let Some(property) = self.plan.payloads.first() else {
            return;
        };
        let host = event.subject.host();
        for opening in viewers {
            if opening.menu_type.as_deref() != Some(&self.menu) {
                continue;
            }
            let holder = opening.menu.holder();
            match self.sent.read(host, holder, |last| last == Some(&look)) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(error) => {
                    log::error!("Reading generator menu synchronization state: {error:?}");
                    continue;
                }
            }
            let Some(token) = opening.menu.opening(host) else {
                continue;
            };
            let Some(player) = host.player(opening.player) else {
                continue;
            };
            use mod_api::wire::{Wire, Writer};
            let mut writer = Writer::new();
            look.put(&mut writer);
            if mekanism_network::to_client::container::send_container_values(
                host,
                player,
                token,
                &[(property.property, writer.into_bytes())],
            ) != 0
                && let Err(error) = self.sent.set(host, holder, look.clone())
            {
                log::error!("Updating generator menu synchronization state: {error:?}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_tile::menu_data::MenuValues;
    use mod_api::{
        DimensionKey, HostTransaction, Identifier, ItemStack, LevelRef, WorldEpoch,
        prelude::ItemsHost, testing::FakeHost,
    };

    #[test]
    fn hohlraum_uses_the_pack_fuel_and_live_limits_across_transactions() {
        // GeneratorsItems.java:22–26: addInternalStorage(rate, capacity, fusion fuel tag).
        struct Pack;
        impl mod_api::Tags for Pack {
            fn registry_tag(
                &self,
                registry: &Identifier,
                tag: &Identifier,
            ) -> mod_api::TagMembers<Identifier> {
                assert_eq!(registry.as_str(), "mekanism:chemical");
                assert_eq!(tag.as_str(), "mekanismgenerators:fusion_fuel");
                mod_api::TagMembers::Members(vec![
                    Identifier::parse("test:alternative_fuel").unwrap(),
                ])
            }
        }

        let mut host = FakeHost::new();
        let id = Identifier::parse("mekanismgenerators:hohlraum").unwrap();
        host.registries.resolve_items([id.clone()]).unwrap();
        let key = host.item_key(&id).unwrap();
        let level = LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD);
        host.players.join(11, 1, level);
        host.players
            .get_mut(11)
            .unwrap()
            .slots
            .insert(0, ItemStack::of(key));
        let place = ItemPlace::PlayerSlot {
            player: 11,
            slot: 0,
        };
        let cfg = Arc::new(GeneratorsConfig::new());
        let clock = Arc::new(AtomicI64::new(1));
        let rate = manual_bypass_rate_limit(
            {
                let clock = clock.clone();
                move || clock.load(Ordering::Relaxed)
            },
            {
                let cfg = cfg.clone();
                move || cfg.hohlraum_fill_rate.get()
            },
        );
        let handler = hohlraum_tank(
            ComponentBackedAccess::new(place.clone(), Some(key)),
            cfg.clone(),
            rate,
            Arc::new(|_, fuel| generator_items::hohlraum_accepts(&Pack, fuel)),
        );
        let fuel = ChemicalResource::parse("test:alternative_fuel").unwrap();
        let untagged = ChemicalResource::parse("mekanismgenerators:fusion_fuel").unwrap();
        assert_eq!(
            host.transaction(|host, tx| handler.insert(host, tx, &untagged, 20))
                .unwrap(),
            0
        );
        assert_eq!(
            host.transaction(|host, tx| handler.insert(host, tx, &fuel, 20))
                .unwrap(),
            1
        );
        assert_eq!(
            host.transaction(|host, tx| handler.insert(host, tx, &fuel, 20))
                .unwrap(),
            0
        );
        cfg.hohlraum_fill_rate.set(4);
        cfg.hohlraum_max_gas.set(4);
        clock.store(2, Ordering::Relaxed);
        assert!(
            host.transaction(|host, tx| {
                assert_eq!(handler.insert(host, tx, &fuel, 20).unwrap(), 3);
                Err::<(), _>(())
            })
            .is_err()
        );
        assert_eq!(
            host.transaction(|host, tx| handler.insert(host, tx, &fuel, 20))
                .unwrap(),
            3
        );
        let held = place.resource(&mut host).unwrap();
        let attached = held
            .value(
                &host,
                &mod_api::ComponentId::new("mekanism:chemicals").unwrap(),
            )
            .unwrap();
        let tanks =
            AttachedResources::decode_nbt(&host, &ChemicalResourceCodec, &attached).unwrap();
        let tank = tanks.get(0).unwrap();
        assert_eq!((tank.resource(), tank.amount()), (Some(&fuel), 4));
        assert!(generator_items::hohlraum_ready(
            tank.amount(),
            cfg.hohlraum_max_gas.get()
        ));
    }

    #[test]
    fn wind_menu_reads_wide_energy_and_follows_the_resident_multiplier_and_blacklist() {
        // TileEntityWindGenerator.java:81–83,165–168: generationMin * multiplier and blacklist.
        let mut host = FakeHost::new();
        let level = LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD);
        let plan = menu_plan(ids::WIND_GENERATOR_BLOCK);
        let data = mekanism_screens::screen::registry::MenuData::new();
        let reader = data.clone();
        let read = MenuValues::new(plan.clone(), Arc::new(move |i| reader.get(i)));
        let mut wind = mekanism_generators::wind::WindGenerator::new(1_i64 << 36, 9, 81, 0, 200);
        assert!(wind.base.set_stored(1_i64 << 33, &mut host));
        wind.current_multiplier = 2.5;
        let mut simulation = Simulation::Wind(wind);
        data.set(&menu_values(&plan, &mut host, level, &simulation, true).0);
        assert_eq!(
            (read.energy_amount(), read.energy_capacity()),
            (1_i64 << 33, 1_i64 << 36)
        );
        assert_eq!(read.energy_per_tick(), 22);
        assert!(read.active());
        let Simulation::Wind(wind) = &mut simulation else {
            unreachable!()
        };
        wind.current_multiplier = 0.0;
        wind.blacklist_dimension = true;
        data.set(&menu_values(&plan, &mut host, level, &simulation, false).0);
        assert_eq!(read.energy_per_tick(), 0);
        assert!(!read.active());
        assert!(read.bool_at("blacklisted"));
    }
}
