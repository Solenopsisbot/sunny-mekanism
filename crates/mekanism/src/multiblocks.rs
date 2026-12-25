// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E9's wiring: the multiblocks' blocks, their block entity types, and the registry their five
//! types are declared into (`MekanismMultiblocks`, `MekanismBlockTypes`' multiblock half and
//! `MekanismBlocks`' matching declarations).
//!
//! | Upstream | Here |
//! |---|---|
//! | `MekanismBlocks`' multiblock half (`:246-268`, `:889-900`) | [`register_blocks`] over `mekanism_blocks::content::multiblock` |
//! | `MekanismTileEntityTypes`' multiblock half | [`register`]: one block entity type per block |
//! | `MekanismMultiblocks` (`:23-27`), `MekanismMultiblockRegistry.register` | [`build_registry`], [`server_started`] |
//!
//! # Where each piece runs, and why not in `Hooks::register`
//!
//! A `BlockKey` may only be asked for in `Hooks::register`, so [`register`] resolves
//! [`MultiblockBlocks`] there and keeps it for the registry; the blocks themselves are
//! [`Hooks::blocks`](mod_api::Hooks::blocks)' ([`register_blocks`]), as every block is. The
//! registry is *not* a startup registry: `mekanism_multiblock`'s `MultiblockRegistry` is a value the
//! running server's levels walk (`LevelMultiblocks::end_of_tick`), so [`server_started`] builds it
//! once per server, exactly as `mekanism-generators-mod` does for its three types.
//!
//! The boiler and matrix casing Parts join a level's structure store. Their controllers run the
//! formation protocol and their inner cells lend the matrix their own energy containers.

pub(crate) mod liquids;
mod menus;
pub(crate) mod sps;
pub use menus::open_casing_tab;

/// Binds a newly opened multiblock casing menu (`menus` + `liquids` + `sps`).
pub fn casing_menu_opened(
    host: &mut dyn ServerHost,
    event: &mod_api::PlayerContainerOpenEvent<'_>,
) {
    menus::casing_menu_opened(host, event);
    liquids::casing_menu_opened(host, event);
    sps::casing_menu_opened(host, event);
}

use crate::ReportError as _;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, RwLock};

use crate::LOG_TAG;
use mekanism_api::serialization_constants as nbt;
use mekanism_blocks::MachineParts;
use mekanism_blocks::content::multiblock as table;
use mekanism_blocks::prefab::{MekanismBlockPart, PrefabKind};
use mekanism_multiblock::cache::CacheResult;
use mekanism_multiblock::data::SharedData;
use mekanism_multiblock::manager::{FormationRejects, MultiblockRegistry};
use mekanism_multiblock::tiles::LevelCasings;
use mekanism_multiblock::validator::CuboidRules;
use mekanism_multiblock::world::{MultiblockType, NodeInfo, StructureWorld, from_array, to_array};
use mekanism_multiblocks::MekanismMultiblocks;
use mekanism_multiblocks::blocks::{MultiblockBlock, MultiblockBlocks};
use mekanism_multiblocks::matrix::{MatrixCells, MatrixMember};
use mekanism_registration::{BlockEntityRegister, BlockEntry, NamedEntry};
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockEntityPartState, BlockPos, BlocksEvent, HostSide,
    HostTransaction, LevelHost, LevelRef, Registrar, RegistrationContext, ServerHost,
};

/// The vanilla block a multiblock block copies; every fact it differs in is declared on top
/// (`BlockType::declare` and, for the class's own properties,
/// [`multiblock_properties`](mekanism_blocks::prefab::multiblock_properties)), the same template
/// `content.rs` uses for the machines.
pub const MULTIBLOCK_TEMPLATE: &str = "minecraft:stone";

/// The multiblocks' block ids, in `MekanismBlockTypes`' order.
pub const BLOCKS: [&str; 23] = table::BLOCKS;

/// `Hooks::register`'s multiblock half: the block parts, the block entity types, and the block table
/// the registry is built from.
///
/// A block entity type is its block's id (Mekanism's `IHasTileEntity` one-type-per-block rule), one
/// valid block, and a casing Part for the boiler and matrix. Its block Part supplies the class,
/// its radiation particle and the wrench predicate — what Java's `BlockBasicMultiblock`,
/// `BlockTileGlass` and `BlockTile` answer themselves.
pub fn register(registrar: &mut dyn Registrar) {
    let cache_key = registrar.register_attachment_type(
        AttachmentDescriptor::new("mekanism:multiblock_caches", mod_api::Compound::new).serialize(
            mod_api::AttachmentCodec::new(
                |value, _| Ok((!value.is_empty()).then(|| value.clone())),
                |tag, _| Ok(tag.clone()),
            ),
        ),
    );
    match cache_key {
        Ok(key) => *CACHE_KEY.write().expect("cache attachment lock") = Some(key),
        Err(error) => {
            log::error!("{LOG_TAG} registering multiblock caches: {error}");
            return;
        }
    }
    menus::register(registrar);
    liquids::register(registrar);
    sps::register(registrar);
    let parts = MachineParts::request(registrar);
    let mut blocks = MultiblockBlocks::new();
    let key = match registrar.register_attachment_type(AttachmentDescriptor::new(
        "mekanism:multiblock_casing",
        || None::<CasingState>,
    )) {
        Ok(key) => key,
        Err(error) => {
            log::error!("{LOG_TAG} multiblock casing attachment refused: {error}");
            return;
        }
    };
    *CASING_KEY.write().expect("casing key lock") = Some(key.clone());
    for block in MultiblockBlock::ALL {
        // A creative induction cell or provider has no block (`MekanismBlocks` registers four
        // tiers), so it has neither a key nor a type.
        let Some(path) = block.path() else {
            continue;
        };
        let id = format!("{}:{path}", crate::MODID);
        let Some(block_type) = table::block_type(&id) else {
            log::error!("{LOG_TAG} {id} has no block type");
            continue;
        };
        let Some(prefab) = table::prefab(&id) else {
            log::error!("{LOG_TAG} no registered multiblock prefab for {id}");
            continue;
        };
        let block_key = registrar.block_key(&id);
        blocks.set(block, block_key);
        let prefab = multiblock_part(block_type, prefab, &parts);
        let participates = block.is_structural()
            || matches!(
                block.multiblock_type(),
                MekanismMultiblocks::BOILER
                    | MekanismMultiblocks::MATRIX
                    | MekanismMultiblocks::TANK
                    | MekanismMultiblocks::EVAPORATION
                    | MekanismMultiblocks::SPS
            );
        let built = if participates {
            let part = CasingPart {
                source: CasingSource::Core(block),
                node: blocks.node_info(block, None),
                key: key.clone(),
            };
            registrar.block_part(block_key, prefab.with_tile(Arc::new(part.clone())));
            let builder = BlockEntityRegister::for_block(registrar, block_type.entry())
                .server_ticker_only()
                .part_with_state(part.clone());
            let builder = liquids::attach_capabilities(block, part.clone(), builder);
            let builder = menus::io::attach_capabilities(block, part.clone(), builder);
            sps::attach_capabilities(block, part, builder).build()
        } else {
            registrar.block_part(block_key, prefab);
            BlockEntityRegister::for_block(registrar, block_type.entry()).build()
        };
        if let Err(error) = built {
            log::error!("{LOG_TAG} {id} block entity refused: {error:?}");
        }
    }
    *block_table()
        .write()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(blocks);
}

/// `Hooks::blocks`' multiblock half: the twenty-three blocks (`MekanismBlocks`' multiblock rows).
fn multiblock_part(
    block_type: &'static mekanism_blocks::BlockType,
    prefab: PrefabKind,
    parts: &MachineParts,
) -> MekanismBlockPart {
    MekanismBlockPart::new(Arc::new(block_type.attributes().clone()), prefab)
        .with_radiation_particle(parts.radiation())
        .with_wrench_check(mekanism_blocks::content::blocktype::parts::wrench_check())
}

/// The multiblocks' block ids, in `MekanismBlockTypes`' order, so the multiblock class and the
/// type a block joins are decided where Java decides it (`MekanismBlocks`).
pub fn register_blocks(_context: &RegistrationContext, event: &mut BlocksEvent<'_>) {
    let mut blocks = mekanism_registration::BlockRegister::new(event);
    for id in BLOCKS {
        let Some(block_type) = table::block_type(id) else {
            log::error!("{LOG_TAG} {id} has no block type");
            continue;
        };
        let defaults = block_type.item_defaults();
        let declared = blocks.register_mek(
            block_type.entry(),
            MULTIBLOCK_TEMPLATE,
            &defaults,
            |block| {
                block_type.declare(block);
                // The class's own properties (`BlockBasicMultiblock.defaultProperties`: hardness 5,
                // resistance 9; `BlockTileGlass`: glass' own), which the type's prefab does not
                // carry — `BlockType` can only name `BlockTile`.
                match table::prefab(id) {
                    Some(PrefabKind::BasicMultiblock) => {
                        mekanism_blocks::prefab::multiblock_properties(block)
                    }
                    Some(PrefabKind::Glass) => mekanism_blocks::prefab::glass_properties(block),
                    _ => {}
                }
            },
        );
        if let Err(error) = declared {
            log::error!("{LOG_TAG} {id} block refused: {error:?}");
        }
    }
}

/// The keys [`register`] resolved, once.
fn block_table() -> &'static RwLock<Option<MultiblockBlocks>> {
    static BLOCKS: LazyLock<RwLock<Option<MultiblockBlocks>>> = LazyLock::new(|| RwLock::new(None));
    &BLOCKS
}

/// The multiblocks' block keys, once [`register`] ran.
pub fn blocks() -> Option<MultiblockBlocks> {
    *block_table()
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
}

/// `MekanismMultiblocks.register`: the five types, in `MekanismMultiblocks.java:23-27`'s order.
///
/// Matrix validation reads the installed Part of each inner block.
pub fn build_registry(blocks: MultiblockBlocks) -> MultiblockRegistry {
    let mut registry = MultiblockRegistry::new();
    MekanismMultiblocks::register_with_providers(
        &mut registry,
        blocks,
        Arc::new(InstalledMembers),
        liquids::evaporation_recipes(),
        menus::io::energy_conversions(),
    );
    registry
}

/// The running server's multiblock registry, once [`server_started`] built it.
fn registry_slot() -> &'static RwLock<Option<Arc<MultiblockRegistry>>> {
    static REGISTRY: LazyLock<RwLock<Option<Arc<MultiblockRegistry>>>> =
        LazyLock::new(|| RwLock::new(None));
    &REGISTRY
}

/// The running server's multiblock registry, once [`server_started`] built it.
pub fn registry() -> Option<Arc<MultiblockRegistry>> {
    registry_slot()
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// The server opened its worlds: declare the five multiblock types
/// (`MekanismMultiblocks.register`).
///
/// A server whose `Hooks::register` resolved no block keys declares nothing: a registry over an
/// empty table would form no structure, and the error says why.
pub fn server_started() {
    let Some(blocks) = blocks() else {
        log::error!("{LOG_TAG} no multiblock block keys: the five multiblocks are not declared");
        return;
    };
    let registry = build_registry(blocks);
    log::info!(
        "{LOG_TAG} Declared {} multiblock types: {}",
        registry.kinds().len(),
        registry
            .kinds()
            .iter()
            .map(|kind| kind.multiblock_type().id().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    *registry_slot()
        .write()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(Arc::new(registry));
}

/// Add the kinds of a dependent module to the registry used by casing ticks and the
/// level's end-of-tick cache pass. Dependencies receive server_started first.
pub fn add_module_kinds(module: &MultiblockRegistry) {
    let mut slot = registry_slot().write().expect("registry lock");
    let Some(registry) = slot.as_mut() else {
        log::error!("{LOG_TAG} cannot add module multiblocks before core server startup");
        return;
    };
    let registry = Arc::make_mut(registry);
    for kind in module.kinds() {
        registry.register(Arc::clone(kind));
    }
}

/// A dependent module's attachment for its own casing types. All modules' residents
/// enter the same level store so structural glass and internal blocks can cross namespaces.
#[derive(Clone)]
pub struct ModuleCasings(AttachmentKey<Option<CasingState>>, ModuleCallbacks);

#[derive(Clone, Copy, Default)]
struct ModuleCallbacks {
    open: Option<ModuleOpener>,
    tick: Option<ModuleTick>,
    removed: Option<fn(mod_api::BlockEntityRef)>,
    client_unload: Option<fn(LevelRef, [i32; 3])>,
}

type ModuleTick = fn(&mut dyn ServerHost, LevelRef, BlockPos, mod_api::BlockEntityRef);

type ModuleOpener = fn(&mut dyn ServerHost, LevelRef, [i32; 3], mod_api::PlayerRef) -> bool;

impl ModuleCasings {
    pub fn new(registrar: &mut dyn Registrar, attachment: &'static str) -> Result<Self, String> {
        registrar
            .register_attachment_type(AttachmentDescriptor::new(attachment, || None))
            .map(|key| Self(key, ModuleCallbacks::default()))
    }

    /// Open a dependent module's formed menus from its existing casing Part.
    pub fn with_opener(mut self, opener: ModuleOpener) -> Self {
        self.1.open = Some(opener);
        self
    }

    /// Retire the dependent module's client render state when a casing leaves view.
    pub fn with_client_unload(mut self, unload: fn(LevelRef, [i32; 3])) -> Self {
        self.1.client_unload = Some(unload);
        self
    }

    pub fn with_adapter_lifecycle(
        mut self,
        tick: ModuleTick,
        removed: fn(mod_api::BlockEntityRef),
    ) -> Self {
        self.1.tick = Some(tick);
        self.1.removed = Some(removed);
        self
    }

    pub fn register(
        &self,
        registrar: &mut dyn Registrar,
        entry: BlockEntry,
        prefab: MekanismBlockPart,
        node: NodeInfo,
        rules: fn() -> Box<dyn CuboidRules>,
    ) {
        let part = CasingPart {
            source: CasingSource::Module(rules, self.1),
            key: self.0.clone(),
            node,
        };
        let id = entry.id_string();
        let key = registrar.block_key(&id);
        registrar.block_part(key, prefab.with_tile(Arc::new(part.clone())));
        if let Err(error) = BlockEntityRegister::for_block(registrar, entry)
            .server_ticker_only()
            .part_with_state(part)
            .build()
        {
            log::error!("{LOG_TAG} {id} casing refused: {error:?}");
        }
    }
}

#[derive(Clone, Copy)]
enum CasingSource {
    Core(MultiblockBlock),
    Module(fn() -> Box<dyn CuboidRules>, ModuleCallbacks),
}

#[derive(Clone)]
struct CasingState {
    level: LevelRef,
    member: Option<MatrixMember>,
}

#[derive(Clone)]
struct CasingPart {
    source: CasingSource,
    node: NodeInfo,
    key: AttachmentKey<Option<CasingState>>,
}

/// The formed caches' attachment key, as [`register`] issued it: the one registration pass of a
/// game (`game/modding/api_values.rs: install_parts`, once at startup), so the key a tile or a
/// save reads is the installed one's.
///
/// A key is live only in the installation that issued it (`AttachmentKey::is_live`), and a test
/// process installs one generation per thread while every thread's registration probe rewrites this
/// static. A test that reads or publishes caches therefore passes the key its own fixture issued
/// (`mod_api::testing::attachment_key`, after `install_parts_fixture`) instead of [`cache_key`].
static CACHE_KEY: RwLock<Option<AttachmentKey<mod_api::Compound>>> = RwLock::new(None);
static CASING_KEY: RwLock<Option<AttachmentKey<Option<CasingState>>>> = RwLock::new(None);
static LEVELS: LazyLock<Mutex<HashMap<LevelRef, LevelCasings>>> = LazyLock::new(Mutex::default);

struct InstalledMembers;

impl MatrixCells for InstalledMembers {
    fn member(&self, world: &dyn StructureWorld, pos: BlockPos) -> Option<MatrixMember> {
        let entity = world.block_entity(pos)?;
        if let Some(member) = menus::io::matrix_member_for(entity) {
            return Some(member);
        }
        let keys = CASING_KEY.read().expect("casing key lock");
        mod_api::read_state(world.host(), entity, keys.as_ref()?, |state| {
            state?.as_ref()?.member.clone()
        })
        .reported("read induction matrix member")
        .flatten()
    }
}

impl BlockEntityPartState for CasingPart {
    type Data = Option<CasingState>;
    fn state_key(&self) -> &AttachmentKey<Self::Data> {
        &self.key
    }
}

/// Data for a menu or handler at a resident casing. Removal immediately revokes both ends.
pub fn formed_data(
    host: &dyn mod_api::Host,
    level: LevelRef,
    pos: BlockPos,
    kind: MultiblockType,
) -> Option<SharedData> {
    let entity = host.block_entity(level, to_array(pos))?;
    LEVELS
        .lock()
        .expect("casing levels lock")
        .get(&level)?
        .formed(entity, pos, kind)
}

fn cache_key() -> CacheResult<AttachmentKey<mod_api::Compound>> {
    CACHE_KEY
        .read()
        .expect("cache attachment lock")
        .clone()
        .ok_or_else(|| "multiblock cache attachment unavailable".into())
}

fn restore_caches(
    casings: &mut LevelCasings,
    host: &mut dyn ServerHost,
    level: LevelRef,
    registry: &MultiblockRegistry,
    key: &AttachmentKey<mod_api::Compound>,
) -> CacheResult {
    if !casings.caches_loaded {
        if let Some(tag) = level
            .get_existing_attachment(host, key, |t| t.cloned())
            .map_err(|error| format!("read cache attachment: {error:?}"))?
        {
            casings.multiblocks.restore(registry, host, &tag)?;
        }
        casings.caches_loaded = true;
    }
    Ok(())
}

fn save_caches(
    casings: &mut LevelCasings,
    host: &mut dyn ServerHost,
    level: LevelRef,
    key: &AttachmentKey<mod_api::Compound>,
) -> CacheResult {
    if !casings.caches_loaded || casings.multiblocks.managers.is_empty() {
        return Ok(());
    }
    let previous = level
        .get_existing_attachment(host, key, |t| t.cloned().unwrap_or_default())
        .map_err(|error| format!("read previous cache attachment: {error:?}"))?;
    let snapshot = casings.multiblocks.snapshot(host, previous)?;
    level
        .set_attachment(host, key, snapshot)
        .map_err(|error| format!("publish cache attachment: {error:?}"))?;
    for manager in casings.multiblocks.managers.values_mut() {
        manager.published();
    }
    casings.publish_cache_ids(host);
    Ok(())
}

pub fn world_save_start(host: &mut dyn ServerHost) {
    let key = match cache_key() {
        Ok(key) => key,
        Err(error) => {
            log::error!("{LOG_TAG} saving multiblock caches: {error}");
            return;
        }
    };
    for (level, casings) in LEVELS.lock().expect("casing levels lock").iter_mut() {
        if let Err(error) = save_caches(casings, host, *level, &key) {
            log::error!("{LOG_TAG} saving multiblock caches in {level:?}: {error}");
        }
    }
}

pub fn level_tick_post(host: &mut dyn ServerHost, level: LevelRef) {
    if let Some(registry) = registry()
        && let Some(casings) = LEVELS.lock().expect("casing levels lock").get_mut(&level)
    {
        casings.multiblocks.end_of_tick(&registry, host);
    }
    finish_formation(host, level);
    menus::tick(host, level);
    liquids::tick_menus(host, level);
    sps::tick_menus(host, level);
}

fn finish_formation(host: &mut dyn ServerHost, level: LevelRef) {
    let pending = {
        let mut levels = LEVELS.lock().expect("casing levels lock");
        let Some(casings) = levels.get_mut(&level) else {
            return;
        };
        if casings
            .multiblocks
            .managers
            .values()
            .any(|m| m.changed_ids())
            && let Err(error) = cache_key().and_then(|key| save_caches(casings, host, level, &key))
        {
            log::error!("{LOG_TAG} publishing formed caches in {level:?}: {error}");
            return;
        }
        casings
            .multiblocks
            .managers
            .iter_mut()
            .flat_map(|(kind, manager)| {
                manager
                    .take_rejects()
                    .into_iter()
                    .map(|rejects| (*kind, rejects))
            })
            .collect::<Vec<_>>()
    };
    if pending.is_empty() {
        return;
    }
    // Entity spawning can call back into the mod. Release the level-store lock first.
    for (kind, rejects) in pending {
        if let Err(error) = dispose(host, level, &rejects) {
            log::error!("{LOG_TAG} disposing multiblock rejects in {level:?}: {error}");
            if let Some(casings) = LEVELS.lock().expect("casing levels lock").get_mut(&level) {
                casings.multiblocks.manager(kind).retry_rejects(rejects);
            }
        }
    }
    if let Some(casings) = LEVELS.lock().expect("casing levels lock").get_mut(&level)
        && let Err(error) = cache_key().and_then(|key| save_caches(casings, host, level, &key))
    {
        log::error!("{LOG_TAG} saving remaining multiblock rejects in {level:?}: {error}");
    }
}

fn dispose(host: &mut dyn ServerHost, level: LevelRef, batch: &FormationRejects) -> CacheResult {
    use std::ops::ControlFlow;
    let contents = &batch.contents;
    let (drops, dose) = contents.disposal(
        host,
        mekanism_radiation::manager::RadiationManagerImpl::enabled(),
    )?;
    let center = to_array(batch.pointer).map(|n| f64::from(n) + 0.5);
    let mut drop_pos = center;
    if !drops.is_empty() {
        let mut nearest = 25.0 * 25.0;
        let _visited = level
            .visit_online_players(host, &mut |player| {
                if mekanism_util::mekanism::is_playing_mode(host, player)
                    && let Some(body) = player.body(host)
                    && body.entity().is_alive(host) == Some(true)
                    && let Some(pos) = body.entity().position(host)
                {
                    let distance = (pos[0] - center[0]).powi(2)
                        + (pos[1] - center[1]).powi(2)
                        + (pos[2] - center[2]).powi(2);
                    if distance < nearest {
                        nearest = distance;
                        drop_pos = pos;
                    }
                }
                ControlFlow::Continue(())
            })
            .map_err(|e| format!("find drop recipient: {e:?}"))?;
    }
    let radiation = if dose > 0.0 {
        Some(crate::registration::radiation().ok_or("no radiation service")?)
    } else {
        None
    };
    host.transaction(|host, _| -> CacheResult {
        for stack in drops {
            level
                .spawn_item(host, drop_pos[0], drop_pos[1], drop_pos[2], stack, 0)
                .map_err(|e| format!("spawn rejected stack: {e:?}"))?
                .ok_or("rejected stack spawn refused")?;
        }
        if let Some(radiation) = radiation {
            radiation.radiate_pos(host, level, batch.center, dose);
        }
        // FormationProtocol.java:122–149 vents rejected fluids without a world effect.
        Ok(())
    })
    .map_err(|error| format!("multiblock disposal: {error}").into())
}

pub fn level_unload(host: &dyn mod_api::Host, dimension: &str) {
    sps::level_unload(host, dimension);
    menus::io::level_unload(host, dimension);
    LEVELS
        .lock()
        .expect("casing levels lock")
        .retain(|level, _| level.dimension().id(host) != Some(dimension));
}

/// Also drops levels whose final save failed and therefore had no level_unload callback.
pub fn server_stopped() {
    menus::clear();
    menus::io::clear_state();
    liquids::clear_menus();
    sps::clear_state();
    *registry_slot().write().expect("registry lock") = None;
    LEVELS.lock().expect("casing levels lock").clear();
}

fn retire(
    levels: &Mutex<HashMap<LevelRef, LevelCasings>>,
    entity: mod_api::BlockEntityRef,
    pos: BlockPos,
    source: CasingSource,
) {
    let (removed, prior_matrix) = {
        let mut guard = levels.lock().expect("casing levels lock");
        let mut prior_matrix = None;
        let mut removed = false;
        for residents in guard.values_mut() {
            if prior_matrix.is_none() {
                prior_matrix = residents.formed(entity, pos, MekanismMultiblocks::MATRIX);
            }
            if residents.remove(entity, pos) {
                removed = true;
                break;
            }
        }
        (removed, prior_matrix)
    };
    if let Some(matrix) = prior_matrix {
        menus::io::flush_matrix_if_unformed(&matrix);
    }
    if removed {
        match source {
            CasingSource::Core(block) => {
                liquids::remove_gui_interaction(block, entity);
                menus::io::retire_casing(block, entity, pos);
                sps::retire_casing(block, entity, pos);
            }
            CasingSource::Module(_, callbacks) => {
                if let Some(removed) = callbacks.removed {
                    removed(entity);
                }
            }
        }
    }
}

impl CasingPart {
    fn load(
        &self,
        host: &mut dyn ServerHost,
        entity: mod_api::BlockEntityRef,
        level: LevelRef,
        pos: BlockPos,
        tag: &mod_api::Compound,
    ) {
        let member_with_dirty = match self.source {
            CasingSource::Core(block) => menus::io::create_matrix_member(block),
            CasingSource::Module(..) => None,
        };
        if let Some((MatrixMember::Cell(cell), _)) = &member_with_dirty {
            mekanism_components::read_single_from_nbt(
                tag,
                nbt::ENERGY_CONTAINER,
                Some(cell),
                |cell, t| cell.deserialize_tag(t),
            );
        }
        let member = member_with_dirty.as_ref().map(|(m, _)| m.clone());
        if let Err(e) = self.edit_state(host, entity, |_, _, slot| {
            *slot = Some(CasingState { level, member })
        }) {
            log::warn!("{LOG_TAG} casing load at {pos:?}: {e:?}");
            return;
        }
        let mut node = self.node;
        if node.is_controller() {
            node.cache_id = tag
                .get(&nbt::INVENTORY_ID.into())
                .and_then(mekanism_multiblock::data::read_uuid);
        }
        // TileEntityStructuralGlass.canInterface rejects reactor types. Generator
        // reactor glass accepts all types (TileEntityReactorGlass.java:16-18).
        let accepts: fn(Option<MultiblockType>) -> bool = match self.source {
            CasingSource::Core(_) => {
                |kind| !kind.is_some_and(mekanism_multiblocks::tiles::refuses_reactor)
            }
            CasingSource::Module(..) => |_| true,
        };
        LEVELS
            .lock()
            .expect("casing levels lock")
            .entry(level)
            .or_default()
            .load(entity, pos, node, accepts);
        if let CasingSource::Core(block) = self.source {
            liquids::install_gui_interaction(block, entity, level, to_array(pos));
            menus::io::load_casing(host, block, entity, level, pos, member_with_dirty);
            sps::load_casing(host, block, entity, level, pos, tag);
        }
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for CasingPart {}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for CasingPart {
    fn block_entity_on_load(&self, event: &mut mod_api::BlockEntityOnLoadEvent<'_>) {
        let mod_api::BlockEntitySideScope::Server(scope) = &mut event.subject else {
            return;
        };
        if let Some((entity, level, pos, tag)) = scope.with_view(|v| {
            (
                v.handle(),
                v.level(),
                from_array(v.position()),
                v.nbt().clone(),
            )
        }) {
            self.load(scope.host(), entity, level, pos, &tag);
        }
    }

    fn block_entity_update_tag(
        &self,
        _host: &dyn mod_api::Host,
        event: &mut mod_api::BlockEntityUpdateTagEvent<'_>,
    ) -> Option<mod_api::Compound> {
        LEVELS
            .lock()
            .expect("casing levels lock")
            .get(&event.level)?
            .update_tag(from_array(event.pos))
    }

    fn block_entity_save_additional(
        &self,
        host: &dyn LevelHost,
        event: &mut mod_api::BlockEntitySaveAdditionalEvent<'_>,
    ) {
        let Some(entity) = host.block_entity(event.pos) else {
            return;
        };
        if let Err(error) = self.state_in(host, entity, |slot| {
            let Some(state) = slot else { return };
            if let Some(MatrixMember::Cell(cell)) = &state.member {
                event.tag.remove(&nbt::ENERGY_CONTAINER.into());
                mekanism_components::save_single_to_nbt(
                    event.tag,
                    nbt::ENERGY_CONTAINER,
                    Some(cell),
                    |cell, t| cell.serialize_tag(t),
                );
            }
            if matches!(self.source, CasingSource::Core(MultiblockBlock::SpsPort)) {
                sps::save_casing(state.level, from_array(event.pos), entity, event.tag);
            }
            if self.node.is_controller() {
                event.tag.remove(&nbt::INVENTORY_ID.into());
                if let Some(id) = LEVELS
                    .lock()
                    .expect("casing levels lock")
                    .get(&state.level)
                    .and_then(|level| level.saved_cache_id(entity, from_array(event.pos)))
                {
                    event.tag.insert(
                        nbt::INVENTORY_ID.into(),
                        mekanism_multiblock::data::uuid_tag(id),
                    );
                }
            }
        }) {
            log::error!("mekanism: saving multiblock casing: {error:?}");
        }
    }

    fn block_entity_tick(&self, event: &mut mod_api::BlockEntityTickEvent<'_>) {
        let Some((entity, level, pos)) = event
            .subject
            .with_view(|v| (v.handle(), v.level(), from_array(v.position())))
        else {
            return;
        };
        let host = event.subject.host();
        let Some(registry) = registry() else { return };
        let Some(now) = level.game_time(host) else {
            return;
        };
        let result = host.transaction(|host, tx| -> CacheResult<_> {
            let mut levels = LEVELS.lock().expect("casing levels lock");
            let Some(casings) = levels.get_mut(&level) else {
                return Ok(None);
            };
            restore_caches(casings, host, level, &registry, &cache_key()?)?;
            casings.check_neighbors(host, level, pos, now, || {
                if let CasingSource::Module(rules, _) = self.source {
                    return rules();
                }
                let blocks = blocks().expect("registered casing blocks");
                match self.node.multiblock_type {
                    Some(MekanismMultiblocks::MATRIX) => {
                        Box::new(mekanism_multiblocks::matrix::MatrixRules::new(
                            blocks,
                            Arc::new(InstalledMembers),
                        ))
                    }
                    Some(MekanismMultiblocks::TANK) => {
                        Box::new(mekanism_multiblocks::tank::TankRules::new(blocks))
                    }
                    Some(MekanismMultiblocks::EVAPORATION) => Box::new(
                        mekanism_multiblocks::evaporation::EvaporationRules::new(blocks),
                    ),
                    Some(MekanismMultiblocks::SPS) => {
                        Box::new(mekanism_multiblocks::sps::SpsRules::new(blocks))
                    }
                    _ => Box::new(mekanism_multiblocks::boiler::BoilerRules::new(blocks)),
                }
            });
            Ok(casings.tick(host, tx, level, pos, &registry, now))
        });
        if result.is_ok() {
            match self.source {
                CasingSource::Module(_, callbacks) => {
                    if let Some(tick) = callbacks.tick {
                        tick(host, level, pos, entity);
                    }
                }
                CasingSource::Core(block) => {
                    menus::io::tick_internal(host, level, pos, entity, block);
                }
            }
        }
        let Some(Some(mut result)) = result.reported(format_args!("tick casing at {pos:?}")) else {
            return;
        };
        if let CasingSource::Core(block) = self.source {
            liquids::tick_casing(host, level, pos, block, now, &mut result);
            menus::io::tick_casing(host, level, pos, entity, block, now, &mut result);
            sps::tick_casing(host, level, pos, entity, block, now, &mut result);
        }
        if result.invalidate_capabilities {
            level.invalidate_capabilities(host, to_array(pos));
        }
        if result.needs_packet {
            level.send_block_updated(host, to_array(pos));
            if let Err(error) = entity.set_changed(host) {
                log::error!("mekanism: mark casing changed: {error:?}");
            }
        }
        for pos in result
            .comparator_valves
            .into_iter()
            .chain(result.mark_comparator.then_some(pos))
        {
            let pos = to_array(pos);
            if let Some(source) = level.block_state(host, pos)
                && let Err(error) = level.update_neighbors(
                    host,
                    pos,
                    source,
                    mod_api::NeighbourUpdate::OutputSignal,
                )
            {
                log::error!("mekanism: update multiblock comparator at {pos:?}: {error:?}");
            }
        }
        // GAP(B8): WorldUtils.notifyNeighborOfChange needs the two callbacks on each stale neighbour.
    }

    fn set_removed(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::SetRemovedEvent,
    ) {
        retire(&LEVELS, event.block_entity, event.pos, self.source);
    }
    fn on_chunk_unloaded(&self, host: HostSide<'_>, event: &mut mod_api::OnChunkUnloadedEvent<'_>) {
        match host {
            HostSide::Server(_) => retire(
                &LEVELS,
                event.block_entity,
                from_array(event.pos),
                self.source,
            ),
            HostSide::Client(_) => {
                let level = event.block_entity.level();
                match self.source {
                    CasingSource::Core(_) => crate::client_fx::with_core_render(|registry| {
                        registry.remove_multiblock_tile(level, event.pos);
                    }),
                    CasingSource::Module(_, callbacks) => {
                        if let Some(unload) = callbacks.client_unload {
                            unload(level, event.pos);
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn try_form_and_tell(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    kind_id: MultiblockType,
    player: mod_api::PlayerRef,
) -> mod_api::InteractionResult {
    let Some(registry) = registry() else {
        return mod_api::InteractionResult::Pass;
    };
    let Some(kind) = registry.kind(kind_id) else {
        return mod_api::InteractionResult::Pass;
    };
    let result = host.transaction(|host, tx| -> CacheResult<_> {
        let mut levels = LEVELS.lock().expect("casing levels lock");
        let Some(casings) = levels.get_mut(&level) else {
            return Ok(None);
        };
        restore_caches(casings, host, level, &registry, &cache_key()?)?;
        Ok(casings.try_form(host, tx, level, from_array(pos), &*kind))
    });
    if result.is_ok() {
        use mod_api::SnapshotJournal;
        let queued = host.current_transaction(|host, tx| {
            mod_api::RootCommitJournal::new(move |host| finish_formation(host, level))
                .update_snapshots(host, tx)
        });
        match queued {
            None => finish_formation(host, level),
            Some(Ok(())) => {}
            Some(Err(error)) => log::error!("{LOG_TAG} enqueue formation effects: {error}"),
        }
    }
    if let Some(Some(result)) = result.reported(format_args!("form casing at {pos:?}"))
        && let Some(line) = result.text()
    {
        if let Err(error) = player.tell(host, line.clone()) {
            log::error!("mekanism: send multiblock formation result: {error:?}");
        }
        return mod_api::InteractionResult::SuccessServer;
    }
    mod_api::InteractionResult::Pass
}

impl mekanism_blocks::TileBehaviour for CasingPart {
    fn supports_comparator(&self) -> bool {
        matches!(
            self.source,
            CasingSource::Core(
                MultiblockBlock::TankValve
                    | MultiblockBlock::EvaporationValve
                    | MultiblockBlock::InductionPort
                    | MultiblockBlock::BoilerValve
                    | MultiblockBlock::SpsPort
            )
        )
    }

    fn comparator_output(&self, level: &dyn LevelHost, pos: [i32; 3]) -> Option<i32> {
        let CasingSource::Core(block) = self.source else {
            return None;
        };
        liquids::comparator_output(level, pos, self, block)
            .or_else(|| menus::io::comparator_output(level, pos, self, block))
            .or_else(|| sps::comparator_output(level, pos, self, block))
    }

    fn neighbor_changed(
        &self,
        host: &mut dyn mod_api::LevelWriteHost,
        pos: [i32; 3],
        _: mod_api::BlockState,
        _: mod_api::BlockKey,
        _: bool,
    ) {
        let Some(entity) = host.block_entity(pos) else {
            return;
        };
        if let Some(Some(level)) = self
            .state_in(host, entity, |slot| slot.as_ref().map(|tile| tile.level))
            .reported("notify casing neighbors")
            && let Some(casings) = LEVELS.lock().expect("casing levels lock").get_mut(&level)
        {
            casings.neighbor_changed(entity, from_array(pos));
        }
    }

    fn open_gui(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        player: mod_api::PlayerRef,
    ) -> mod_api::InteractionResult {
        if let CasingSource::Module(_, callbacks) = self.source
            && let Some(open) = callbacks.open
            && open(host, level, pos, player)
        {
            return mod_api::InteractionResult::SuccessServer;
        }
        if let Some(tile) = host.block_entity(level, pos)
            && (menus::open(
                host,
                player,
                tile,
                mekanism_network::to_server::button::ClickedTileButton::TabMain,
                mod_api::MenuReplace::CloseFirst,
            ) || liquids::open(host, player, tile, mod_api::MenuReplace::CloseFirst)
                || sps::open(host, player, tile, mod_api::MenuReplace::CloseFirst))
        {
            return mod_api::InteractionResult::SuccessServer;
        }
        let Some(kind_id) = self.node.multiblock_type else {
            return mod_api::InteractionResult::Pass;
        };
        try_form_and_tell(host, level, pos, kind_id, player)
    }

    fn on_activate(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        player: mod_api::PlayerRef,
        hand: mod_api::Hand,
    ) -> mod_api::InteractionResult {
        let Some(body) = player.body(host) else {
            return mod_api::InteractionResult::Fail;
        };
        if body.entity().is_shift_key_down(host) == Some(true) {
            return mod_api::InteractionResult::TryWithEmptyHand;
        }
        if matches!(
            self.source,
            CasingSource::Core(MultiblockBlock::Tank | MultiblockBlock::TankValve)
        ) && liquids::interact_with_tank(host, level, pos, player, hand)
        {
            return mod_api::InteractionResult::SuccessServer;
        }
        self.open_gui(host, level, pos, player)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::testing::with_mods;
    use mod_api::{ModEntry, Mods};
    use std::collections::BTreeSet;

    /// The mod, as the game installs it. A fresh list each call: `ModEntry` owns its `Hooks`
    /// object, so the list is moved into `with_mods` and into the fixture, never cloned.
    fn entries() -> Vec<ModEntry> {
        vec![ModEntry::new(crate::MODID, Box::new(crate::Mekanism))]
    }

    #[test]
    fn breaking_then_unloading_a_module_casing_retires_it_once() {
        use mod_api::testing::FakeHost;
        use std::sync::atomic::{AtomicUsize, Ordering};
        static REMOVED: AtomicUsize = AtomicUsize::new(0);
        let mut host = FakeHost::new();
        let pos = [3, 4, 5];
        host.level.block_entity(pos);
        let level = host.level.level();
        let entity = LevelHost::block_entity(&host, pos).expect("module casing in the fake level");
        let pos = from_array(pos);
        let mut residents = LevelCasings::default();
        residents.load(entity, pos, NodeInfo::structural(), |_| true);
        let levels = Mutex::new(HashMap::from([(level, residents)]));
        let source = CasingSource::Module(
            || unreachable!(),
            ModuleCallbacks {
                removed: Some(|_| {
                    REMOVED.fetch_add(1, Ordering::Relaxed);
                }),
                ..Default::default()
            },
        );
        retire(&levels, entity, pos, source);
        retire(&levels, entity, pos, source);
        assert_eq!(REMOVED.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn level_snapshots_keep_coincident_casings_separate_and_retry_a_failed_encode() {
        use mekanism_api::chemical::ChemicalResource;
        use mekanism_multiblock::cache::{BaseMultiblockCache, RejectContents, default_prefabs};
        use mod_api::testing::FakeHost;

        let mods: Mods = entries().into();
        with_mods(mods.clone(), || {
            // The engine platform routes to this same fixture; the core tests call it directly.
            mod_api::__private::part_tests::install_parts_fixture(&mods).unwrap();
            // This thread's installed generation issued the key. `CACHE_KEY` is process-wide and
            // another test thread's registration probe may have repointed it since.
            let key = mod_api::testing::attachment_key::<mod_api::Compound>(
                "mekanism",
                "multiblock_caches",
            );
            let registry = build_registry(blocks().unwrap());
            let mut host = FakeHost::new();
            let overworld = host.level.level();
            let nether = LevelRef::new(overworld.epoch(), mod_api::DimensionKey::NETHER);
            let kind = MekanismMultiblocks::MATRIX;
            let pos = BlockPos::new(2, 64, 3);
            let mut nether_host = FakeHost::new();
            nether_host.level = mod_api::testing::FakeLevel::new("minecraft:the_nether");
            for world in [&mut host, &mut nether_host] {
                world.level.block_entity(to_array(pos));
            }
            let first = LevelHost::block_entity(&host, to_array(pos)).unwrap();
            let second = LevelHost::block_entity(&nether_host, to_array(pos)).unwrap();
            let mut casings = LevelCasings::default();
            for (level, amount, resident, foreign) in
                [(overworld, 4, first, second), (nether, 7, second, first)]
            {
                casings = LevelCasings::default();
                restore_caches(&mut casings, &mut host, level, &registry, &key).unwrap();
                let mut node = NodeInfo::controller(kind, true);
                node.cache_id = Some(10);
                casings.load(resident, pos, node, |_| true);
                assert!(!casings.remove(foreign, pos));
                assert_eq!(casings.saved_cache_id(resident, pos), Some(10));
                let manager = casings.multiblocks.manager(kind);
                manager.track_cache(
                    10,
                    Arc::new(Mutex::new(BaseMultiblockCache::with_default_prefabs())),
                );
                manager.retry_rejects(FormationRejects {
                    pointer: pos,
                    center: pos,
                    contents: RejectContents {
                        rejected_chemicals: vec![(
                            ChemicalResource::parse("mekanism:plutonium").unwrap(),
                            amount,
                        )],
                        ..Default::default()
                    },
                });
                save_caches(&mut casings, &mut host, level, &key).unwrap();
            }

            // IListContainerType.java:81–86 writes a signed byte container index. A layout
            // with an occupied slot 128 cannot be encoded. Keep the prior complete snapshot.
            let mut invalid = BaseMultiblockCache::with_default_prefabs();
            invalid
                .inventory_slots
                .resize_with(129, default_prefabs().item.unwrap());
            let invalid = Arc::new(Mutex::new(invalid));
            casings
                .multiblocks
                .manager(kind)
                .track_cache(11, invalid.clone());
            assert!(save_caches(&mut casings, &mut host, nether, &key).is_err());
            for (level, expected) in [(overworld, 4), (nether, 7)] {
                let mut reopened = LevelCasings::default();
                restore_caches(&mut reopened, &mut host, level, &registry, &key).unwrap();
                let manager = reopened.multiblocks.manager(kind);
                assert_eq!(manager.cache_ids(), [10]);
                let batches = manager.take_rejects();
                assert_eq!(batches.len(), 1);
                assert_eq!((batches[0].pointer, batches[0].center), (pos, pos));
                assert_eq!(batches[0].contents.rejected_chemicals[0].1, expected);
            }

            assert!(casings.multiblocks.manager(kind).changed_ids());
            invalid.lock().unwrap().inventory_slots.truncate(2);
            save_caches(&mut casings, &mut host, nether, &key).unwrap();
            let mut reopened = LevelCasings::default();
            restore_caches(&mut reopened, &mut host, nether, &registry, &key).unwrap();
            assert!(
                reopened
                    .multiblocks
                    .manager(kind)
                    .get_cache(Some(11))
                    .is_some()
            );
        });
    }

    /// E9's table (`MultiblockBlock`, from `MekanismBlockTypes`) and C1's (`table::BLOCKS`, from the
    /// same Java table) name the same twenty-three blocks: a block in one and not the other would be
    /// a key with no type, or a declaration no multiblock claims.
    #[test]
    fn the_e9_table_and_the_c1_table_name_the_same_blocks() {
        let mut e9: BTreeSet<String> = BTreeSet::new();
        for block in MultiblockBlock::ALL {
            // Every row of E9's table is a block: cells and providers exist in four tiers only
            // (`MekanismBlocks.java:255-263`), so no creative tier has one.
            let path = block
                .path()
                .unwrap_or_else(|| panic!("{block:?} has no block"));
            let id = format!("{}:{path}", crate::MODID);
            assert!(table::block_type(&id).is_some(), "{id} is a C1 declaration");
            assert!(e9.insert(id), "E9 names a block twice");
        }
        let c1: BTreeSet<String> = table::BLOCKS.into_iter().map(str::to_owned).collect();
        assert_eq!(e9, c1);
        assert_eq!(e9.len(), 23, "`MekanismBlocks`' multiblock rows");
    }

    /// `MekanismMultiblocks.register` (`MekanismMultiblocks.java:23-27`): the five types, in
    /// declaration order, each with a data, a cache and a validator factory behind it.
    #[test]
    fn the_registry_declares_mekanisms_five_types_in_order() {
        let registry = build_registry(MultiblockBlocks::new());
        let ids: Vec<String> = registry
            .kinds()
            .iter()
            .map(|kind| kind.multiblock_type().id())
            .collect();
        assert_eq!(
            ids,
            [
                "mekanism:dynamic_tank",
                "mekanism:induction_matrix",
                "mekanism:thermoelectric_boiler",
                "mekanism:evaporation",
                "mekanism:sps",
            ]
        );
        for kind in registry.kinds() {
            assert!(
                kind.create_cache().lock().is_ok(),
                "a kind's cache is its own type's"
            );
        }
        let tank = registry
            .kind(MekanismMultiblocks::TANK)
            .expect("the tank is declared");
        assert!(
            !tank
                .create_data()
                .lock()
                .expect("data lock")
                .base()
                .is_formed(),
            "a fresh type has no formed structure"
        );
    }

    /// `Hooks::register` declares one block entity type per block, under the block's own id, and
    /// resolves every block's key into the table the registry is built from.
    #[test]
    fn register_declares_a_type_and_a_key_for_every_block() {
        with_mods(entries().into(), || {
            let fixture: Mods = entries().into();
            mod_api::__private::part_tests::install_parts_fixture(&fixture)
                .expect("the multiblocks' declarations must pass validation");

            // Every type the mod declares (the machines' and the transmitters' are declared by the
            // content tables, so this list is the whole mod's): each multiblock block owns one,
            // named after it.
            let declared: BTreeSet<&str> = mod_api::__private::block_entity_types()
                .iter()
                .filter(|(owner, _)| *owner == crate::MODID)
                .map(|(_, declaration)| declaration.id.as_str())
                .collect();
            let expected: BTreeSet<&str> = BLOCKS.into_iter().collect();
            assert!(
                expected.is_subset(&declared),
                "missing: {:?}",
                expected.difference(&declared).collect::<Vec<_>>()
            );

            let table = blocks().expect("Hooks::register resolved the multiblocks' keys");
            for block in MultiblockBlock::ALL {
                assert!(
                    table.key(block).is_some(),
                    "{block:?} has no key, so no state of it is a casing"
                );
            }
        });
    }

    /// `Hooks::blocks`' multiblock half: every block, in the type table's order, with its block item
    /// and the class's own properties (`BlockBasicMultiblock.defaultProperties`: hardness 5 and
    /// explosion resistance 9; `BlockTileGlass`: glass' 3.5 and 9.6).
    ///
    /// The hook declares the machines and the transmitters too (`content`'s half, which also runs
    /// from `Hooks::blocks`), so this reads the multiblock rows out of the whole submission.
    #[test]
    fn the_blocks_hook_declares_mekanisms_multiblock_blocks() {
        with_mods(entries().into(), || {
            let _guard = mod_api::__private::RegistrationGuard::open();
            let context = mod_api::RegistrationContext::new();
            let mut submitted = Vec::new();
            mod_api::dispatch_blocks(&context, &mut |listen| {
                assert!(listen(&mut |block| {
                    submitted.push(block);
                    Ok(())
                }));
            });
            let mine: Vec<_> = submitted
                .iter()
                .filter(|block| BLOCKS.contains(&block.answer.id.as_str()))
                .collect();
            let ids: Vec<&str> = mine.iter().map(|block| block.answer.id.as_str()).collect();
            assert_eq!(ids, BLOCKS, "every row, once, in the table's order");
            assert!(
                mine.iter().all(|block| block.answer.item),
                "each multiblock block has its block item (`BlockDeferredRegister`)"
            );
            let casing = mine
                .iter()
                .find(|block| block.answer.id == "mekanism:induction_casing")
                .expect("the matrix's frame is declared");
            assert_eq!(casing.answer.properties.hardness, Some(5.0));
            assert_eq!(casing.answer.properties.explosion_resistance, Some(9.0));
            let glass = mine
                .iter()
                .find(|block| block.answer.id == "mekanism:structural_glass")
                .expect("structural glass is declared");
            assert_eq!(glass.answer.properties.hardness, Some(3.5));
            assert_eq!(glass.answer.properties.explosion_resistance, Some(9.6));
            assert_eq!(glass.answer.properties.occludes, Some(false));
        });
    }
}

#[cfg(test)]
#[path = "multiblock_formation_tests.rs"]
mod formation_tests;
