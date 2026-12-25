// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! ItemRobit.useOn and the entity constructor. N14 owns the living type and its goals.

use crate::ReportError as _;
use std::sync::{Arc, LazyLock, Mutex};

use mekanism_api::security::{ENTITY_OWNER, ENTITY_SECURITY, SecurityUtils as _};
use mekanism_api::{lang::MekanismLang, text::LangEntry};
use mekanism_components::registry::descriptors;
use mekanism_inventory::slot::resource::EnergyConversions as _;
use mekanism_machines::base::Recipes;
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_machines::smelting::SmeltingEntry;
use mekanism_menus::container_type::ids;
use mekanism_menus::recipes_used::{AwardedRecipe, experience_points, normalize_recipe_id};
use mekanism_network::to_server::{
    button::ClickedEntityButton as Tab,
    gui::GuiInteractionEntity as Gui,
    robit::{self as payload, RobitAction},
};
use mekanism_recipes::cache::RecipeError;
use mekanism_recipes::mekanism_recipe::MekanismRecipe as _;
use mekanism_robit::inventory::{RobitItems, RobitSlotLayout, SlotKind};
use mekanism_robit::{
    ROBIT_ENTITY_ID, RobitDefaults, RobitPackage, RobitRenderStateModifier, RobitStateHandle,
    SMELTING_TICKS, SmeltingErrors, checks_home,
    entity::{HomeCheck, home_check, item_component, item_variant, placed_state},
    smelting::energy_per_tick,
};
use mekanism_security::{SecurityUtils, security::sync};
use mod_api::{
    BlockEntityTypeKey, BlockPos, EntityJoinLevelEvent, EntityRef, EntitySpawn,
    EntityTickPostEvent, Flow, GameEventContext, GlobalPos, Host, HostBlockStates, HostSide,
    HostTransaction, Identifier, InteractionResult, ItemPart, ItemResource, ItemStack, LayerTarget,
    LegacyRandomSource, LevelRef, MenuPart, MenuSlotTakeEvent, PathType, PlayerRef, RandomSource,
    Registrar, RenderStateModifiers, ResourceHandler as _, ServerHost, SpawnBody, SpawnReason,
    UseOnEvent, WorldgenRandom,
};

static PACKAGE: LazyLock<RobitPackage> = LazyLock::new(RobitPackage::default);

#[cfg(test)]
thread_local! {
    /// Each test thread installs its own `install_parts_fixture` generation, while `PACKAGE` is
    /// process-global; keeping this thread's live `AttachmentKey<RobitState>` avoids `StaleKey`
    /// races when parallel tests re-run `Mekanism::register`.
    static TEST_STATE_KEY: std::cell::RefCell<Option<mod_api::AttachmentKey<mekanism_robit::RobitState>>> =
        const { std::cell::RefCell::new(None) };
}

/// The game drops this attachment with the window, including when a window id is reused.
#[derive(Clone)]
struct RobitWindow {
    entity: EntityRef,
    tab: Tab,
    skin_tracker: Option<i32>,
    sent_skins: Option<Arc<[Identifier]>>,
    sent_errors: Option<[bool; 4]>,
}

type WindowKey = mod_api::AttachmentKey<Option<RobitWindow>>;
static WINDOW_KEY: Mutex<Option<WindowKey>> = Mutex::new(None);

fn window_key() -> Option<WindowKey> {
    WINDOW_KEY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Live attachment key for [`mekanism_robit::RobitState`], honoring per-thread test fixtures.
pub fn state_key() -> Option<mod_api::AttachmentKey<mekanism_robit::RobitState>> {
    #[cfg(test)]
    if let Some(key) = TEST_STATE_KEY.with(|cell| cell.borrow().clone())
        && key.is_live()
    {
        return Some(key);
    }
    PACKAGE.state_key()
}

/// State of the Robit identified by the caller's level and entity-type checks.
pub fn state_of(entity: EntityRef) -> Option<RobitStateHandle> {
    state_key().map(|key| RobitStateHandle::new(entity, key))
}

/// Registers the client render-state modifier that extracts the resident synced Robit skin and
/// animated texture frame into [`mod_api::EntityRenderState`] (`RenderRobit.java:52-55`,
/// `EntityRobit.java:762-808`).
pub fn register_render_state_modifiers(modifiers: &mut dyn RenderStateModifiers) {
    if let Err(err) = modifiers.register(
        LayerTarget::Entity(ROBIT_ENTITY_ID.to_owned()),
        Arc::new(RobitRenderStateModifier::new(state_key)),
    ) {
        log::error!("mekanism: Robit render-state modifier registration failed: {err}");
    }
}

pub(crate) fn register(r: &mut dyn Registrar) {
    match PACKAGE.register(r) {
        Ok(_installed) => {
            #[cfg(test)]
            TEST_STATE_KEY.with(|cell| *cell.borrow_mut() = Some(_installed.state));
        }
        Err(error) => {
            log::error!("mekanism: registering Robit: {error:?}");
            return;
        }
    }
    let key = match r.register_attachment_type(mod_api::AttachmentDescriptor::new(
        "mekanism:robit_window",
        || None,
    )) {
        Ok(key) => key,
        Err(err) => {
            log::error!("mekanism: Robit menu attachment: {err}");
            return;
        }
    };
    *WINDOW_KEY.lock().unwrap_or_else(|e| e.into_inner()) = Some(key);
    payload::install(handle_action);
    // The default living-entity handler exposes equipment; the Robit's direct inventory wins.
    r.entity_capability_before_game(&mod_api::ENTITY_ITEMS, ROBIT_ENTITY_ID, |_, entity, ()| {
        Some(Box::new(RobitItems {
            state: state_of(entity)?,
            accepts_special,
        }))
    });
    r.entity_capability(&ENTITY_OWNER, ROBIT_ENTITY_ID, |_, entity, ()| {
        Some(Box::new(state_of(entity)?))
    });
    r.entity_capability(&ENTITY_SECURITY, ROBIT_ENTITY_ID, |_, entity, ()| {
        Some(Box::new(state_of(entity)?))
    });
    r.entity_capability(
        &mod_api::ENTITY_ENERGY,
        ROBIT_ENTITY_ID,
        |_, entity, _side| {
            Some(Box::new(RobitEnergy {
                state: state_of(entity)?,
            }))
        },
    );
    let item = r.item_key(ROBIT_ENTITY_ID);
    let pad = r.block_entity_type_key("mekanism:chargepad");
    r.item_part(item, PlaceRobit { pad });
    r.menu_part(ids::SMELTING_ROBIT, SmeltingRobitMenuPart);
}

pub(crate) fn joined(host: &mut dyn ServerHost, event: &EntityJoinLevelEvent<'_>) -> Flow {
    if event.kind != ROBIT_ENTITY_ID {
        return Flow::Continue;
    }
    let setup = RobitDefaults::default().navigation_setup();
    let entity = event.subject;
    if let Some(mob) = host.mob(entity)
        && mob.set_can_float(host, setup.can_float)
        && mob.set_pathfinding_malus(host, PathType::UnpassableRail, setup.unpassable_rail_malus)
        && entity.set_custom_name_visible(host, setup.custom_name_visible)
    {
        return Flow::Continue;
    }
    log::error!("mekanism: unable to initialize Robit navigation or name visibility");
    if event.loaded_from_disk {
        Flow::Continue
    } else {
        Flow::Cancel
    }
}

struct RobitEnergy {
    state: RobitStateHandle,
}

impl mod_api::EnergyHandler for RobitEnergy {
    fn amount(&self, host: &mut dyn ServerHost) -> i64 {
        self.state.energy(host)
    }

    fn capacity(&self, _host: &mut dyn ServerHost) -> i64 {
        mekanism_robit::RobitEnergyRules::from_config().capacity
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &mod_api::TransactionContext,
        amount: u32,
    ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::TransactionError::InvalidContext);
        }
        let capacity = mekanism_robit::RobitEnergyRules::from_config()
            .capacity
            .max(0);
        let current = self.state.energy(host).clamp(0, capacity);
        let accepted = i64::from(amount).min(capacity - current);
        if accepted <= 0 {
            return Ok(0);
        }
        if let Err(error) = self.state.set_energy(host, current + accepted) {
            log::error!("mekanism: updating Robit energy: {error:?}");
            return Ok(0);
        }
        Ok(accepted as u32)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &mod_api::TransactionContext,
        _amount: u32,
    ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::TransactionError::InvalidContext);
        }
        Ok(0)
    }
}

struct PlaceRobit {
    pad: BlockEntityTypeKey,
}

impl PlaceRobit {
    fn inactive_pad(&self, host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
        host.block_entity(level, pos)
            .and_then(|tile| tile.kind(host))
            == Some(self.pad)
            && level.block_state(host, pos).is_some_and(|state| {
                state.property(&host.block_states(), "active") == Ok(Some("false"))
            })
    }
}

#[mod_api::sunrise_part]
impl ItemPart for PlaceRobit {
    fn use_on(&self, side: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let reader: &dyn Host = match &side {
            HostSide::Server(host) => &**host,
            HostSide::Client(host) => &**host,
        };
        let player = reader.player(event.player)?;
        let level = player.level(reader)?;
        if !self.inactive_pad(reader, level, event.pos) {
            return Some(InteractionResult::Pass);
        }
        let HostSide::Server(host) = side else {
            return Some(InteractionResult::Success);
        };
        Some(self.place(host, level, player, event))
    }
}

impl PlaceRobit {
    fn place(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
        event: &UseOnEvent<'_>,
    ) -> InteractionResult {
        let Some(body) = player.body(host) else {
            return InteractionResult::Fail;
        };
        let pos = event.pos;
        let place = mod_api::ItemPlace::PlayerHand {
            player: player.uuid(),
            hand: event.hand,
        };
        let resource = ItemResource::of(event.stack);
        if place.resource(host).as_ref() != Some(&resource) {
            return InteractionResult::Fail;
        }
        let Some(dimension) = level
            .dimension()
            .id(host)
            .and_then(|id| Identifier::parse(id).reported("Robit level identifier"))
        else {
            return InteractionResult::Fail;
        };
        let home = GlobalPos::new(dimension, BlockPos::new(pos[0], pos[1], pos[2]));
        let mut initial = placed_state(host, &resource, home, player.uuid());
        initial.owner_name = mekanism_util::mekanism::get_last_known_username(host, initial.owner);
        let name = item_component(host, &resource, &descriptors::ROBIT_NAME);
        let requested_skin = item_component(host, &resource, &descriptors::ROBIT_SKIN);
        let new_owner = item_component(host, &resource, &descriptors::OWNER).is_none();
        let [x, y, z] = pos.map(f64::from);
        // BlockChargepad.BASE is the full-width one-pixel-high collision surface.
        let at = [x + 0.5, y + 1.0 / 16.0, z + 0.5];
        let spawn = EntitySpawn::new(SpawnBody::Living {
            reason: SpawnReason::SpawnItemUse,
        });
        // Allow join listeners to refuse the entity before consuming the held item.
        let Some(entity) = level.spawn_entity(host, ROBIT_ENTITY_ID, at, &spawn) else {
            return InteractionResult::Fail;
        };
        let result = host.transaction(|host, tx| {
            if player.body(host) != Some(body)
                || player.level(host) != Some(level)
                || !self.inactive_pad(host, level, pos)
                || place.resource(host).as_ref() != Some(&resource)
            {
                return Err("chargepad or hand changed during spawn");
            }
            let state = state_of(entity).ok_or("missing Robit registration")?;
            let non_base_skin = requested_skin.filter(|skin| skin != &initial.skin);
            state
                .edit(host, |s| *s = initial)
                .map_err(|_| "could not initialize Robit attachment")?;
            let changed_skin = non_base_skin.filter(|skin| {
                SecurityUtils::get().can_access_object_player(host, player, &state)
                    && mekanism_robit::state::with_skin(host, level, skin, |skin| {
                        skin.is_unlocked(host, player)
                    }) == Some(true)
            });
            if let Some(skin) = &changed_skin {
                state
                    .edit(host, |s| s.skin = skin.clone())
                    .map_err(|_| "could not set Robit skin")?;
            }
            if name.is_some()
                && !entity
                    .set_custom_name(host, name)
                    .map_err(|_| "invalid Robit name")?
            {
                return Err("could not set Robit name");
            }
            // PlayerHand extracts one matching item and preserves infinite materials.
            if place
                .extract(host, tx, &resource, 1)
                .map_err(|_| "hand extraction failed")?
                != 1
            {
                return Err("Robit item no longer in hand");
            }
            Ok(changed_skin)
        });
        let changed_skin = match result {
            Ok(skin) => skin,
            Err(error) => {
                log::error!("mekanism: Robit placement refused: {error:?}");
                entity.discard(host);
                return InteractionResult::Fail;
            }
        };
        level.game_event(
            host,
            "minecraft:entity_place",
            pos.map(|v| f64::from(v) + 0.5),
            GameEventContext {
                source_entity: Some(body.entity()),
                affected_state: None,
            },
        );
        if new_owner {
            let payload = sync::SyncSecurity::of_player(host, player);
            if !matches!(sync::send_to_all(host, &payload), Some(Ok(_))) {
                log::error!("mekanism: could not send Robit owner security update");
            }
        }
        if let Some(skin) = changed_skin
            && let Err(error) = crate::criteria::change_robit_skin(host, player, skin.as_str())
        {
            log::error!("mekanism: Robit skin criterion: {error:?}");
        }
        InteractionResult::Success
    }
}

fn accepts_special(
    host: &mut dyn ServerHost,
    state: &RobitStateHandle,
    kind: SlotKind,
    resource: &ItemResource,
) -> bool {
    match kind {
        SlotKind::Energy => {
            use mekanism_api::energy::EnergyContainer;
            use mekanism_capabilities::energy::BasicEnergyContainer;
            use mekanism_machines::conversions::EnergyConversionTable;
            let capacity = mekanism_robit::RobitEnergyRules::from_config().capacity;
            let Some(buffer) = BasicEnergyContainer::create(capacity, |_| false, |_| true, None)
                .reported("construct Robit energy buffer")
            else {
                return false;
            };
            if buffer
                .set_energy(state.energy(host), None)
                .reported("load Robit energy")
                .is_none()
            {
                return false;
            }
            mekanism_inventory::slot::resource::can_fill_or_convert_energy(
                host,
                &buffer,
                Some(&EnergyConversionTable::new(Recipes::installed())),
                resource,
            )
        }
        SlotKind::SmeltingInput => {
            let input = resource.to_stack(1);
            if Recipes::installed()
                .table()
                .is_some_and(|table| table.smelting.cache.contains_input(&input))
            {
                return true;
            }
            let Some(level) = state.entity().level(host) else {
                return false;
            };
            let recipe = Identifier::parse("minecraft:smelting").expect("smelting id");
            level
                .recipe_for(
                    host,
                    &recipe,
                    &mod_api::RecipeInput::Single(resource.as_stack().clone()),
                )
                .reported("query Robit smelting recipe")
                .flatten()
                .is_some()
        }
        _ => false,
    }
}

fn accessible(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    entity: EntityRef,
) -> Option<RobitStateHandle> {
    if player.level(host)? != level
        || entity.level(host)? != level
        || entity.kind(host)?.id(host)?.as_str() != ROBIT_ENTITY_ID
        || !entity.is_alive(host)?
    {
        return None;
    }
    let state = state_of(entity)?;
    (state.has_state(host).reported("check Robit state")?
        && SecurityUtils::get().can_access_object_player(host, player, &state))
    .then_some(state)
}

#[derive(Debug)]
enum MenuRefusal {
    EntityWorkstation(Tab),
    Unavailable,
    Open(mod_api::OpenMenuError),
    Back(mod_api::MenuSlotBackRefusal),
}

fn open_tab(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    state: &RobitStateHandle,
    tab: Tab,
    replace: mod_api::MenuReplace,
) -> Result<(), MenuRefusal> {
    let (id, title) = match tab {
        Tab::RobitMain => (ids::MAIN_ROBIT, MekanismLang::Robit),
        Tab::RobitInventory => (ids::INVENTORY_ROBIT, MekanismLang::RobitInventory),
        Tab::RobitSmelting => (ids::SMELTING_ROBIT, MekanismLang::RobitSmelting),
        Tab::RobitCrafting | Tab::RobitRepair => return Err(MenuRefusal::EntityWorkstation(tab)),
    };
    let key = mekanism_registration::menu::menu_key(host, id).ok_or(MenuRefusal::Unavailable)?;
    let entity = state.entity();
    let mut request = mod_api::ModMenuOpen::new(key, title.translate());
    request.replace = replace;
    request.extra = mekanism_menus::container_type::ContainerTarget::Entity {
        id: entity.wire_id(),
    }
    .to_bytes();
    request.data = match tab {
        Tab::RobitMain => mekanism_menus::sync::split_long(state.energy(host)).to_vec(),
        Tab::RobitSmelting => vec![state.progress(host)],
        _ => Vec::new(),
    };
    let menu = player
        .open_mod_menu(host, request)
        .map_err(MenuRefusal::Open)?
        .ok_or(MenuRefusal::Unavailable)?;
    if player
        .level(host)
        .and_then(|level| accessible(host, player, level, entity))
        .is_none()
    {
        menu.close_container(host);
        return Err(MenuRefusal::Unavailable);
    }
    let places = mekanism_robit::menu_slots(id)
        .into_iter()
        .map(|slot| mod_api::MenuSlotPlace::EntityItems { entity, slot })
        .collect();
    if let Err(refusal) = menu.back_slots(host, places) {
        menu.close_container(host);
        return Err(MenuRefusal::Back(refusal));
    }
    let window = RobitWindow {
        entity,
        tab,
        skin_tracker: None,
        sent_skins: None,
        sent_errors: None,
    };
    if !window_key().is_some_and(|key| key.set(host, menu.holder(), Some(window)).is_ok()) {
        menu.close_container(host);
        return Err(MenuRefusal::Unavailable);
    }
    Ok(())
}

impl std::fmt::Display for MenuRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EntityWorkstation(tab) => write!(f, "entity workstation unavailable for {tab:?}"),
            Self::Unavailable => write!(f, "menu unavailable"),
            Self::Open(err) => write!(f, "opening: {err:?}"),
            Self::Back(err) => write!(f, "inventory backing: {err:?}"),
        }
    }
}

fn handle_action(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    entity: EntityRef,
    action: RobitAction,
) -> Result<(), String> {
    let Some(state) = accessible(host, player, level, entity) else {
        return Ok(());
    };
    match action {
        RobitAction::Open(tab) => {
            if let Err(refusal) = open_tab(host, player, &state, tab, mod_api::MenuReplace::InPlace)
            {
                log::debug!("mekanism: Robit tab: {refusal}");
            }
        }
        RobitAction::Rename(name) => {
            if entity
                .set_custom_name(host, Some(mekanism_api::text::get_string(&name)))
                .map_err(|err| format!("{err:?}"))?
                && mekanism_robit::rename_changes_skin(&state.skin(host))
                && let Some(skin) = level
                    .with_random(host, |rng| {
                        mekanism_robit::random_easter_egg_skin(&name, rng)
                    })
                    .flatten()
            {
                state
                    .set_skin(host, &skin, None, |_| true)
                    .map_err(|err| format!("{err:?}"))?;
            }
        }
        RobitAction::Skin(skin) => {
            if skin == state.skin(host) {
                return Ok(());
            }
            let unlocked = |id: &Identifier| {
                mekanism_robit::state::with_skin(host, level, id, |s| s.is_unlocked(host, player))
            };
            let requested = unlocked(&skin);
            let allowed = requested
                .or_else(|| unlocked(&mekanism_robit::base_skin()))
                .unwrap_or(false);
            let change = state
                .set_skin(host, &skin, Some((true, allowed)), |_| requested.is_some())
                .map_err(|err| format!("{err:?}"))?;
            if let mekanism_robit::SkinChange::Applied { skin, .. } = change {
                crate::criteria::change_robit_skin(host, player, skin.as_str())
                    .map_err(|e| format!("{e:?}"))?;
            }
        }
        RobitAction::Interact(action, extra) => match action {
            Gui::Follow => state
                .edit(host, |s| s.follow = !s.follow)
                .map_err(|e| format!("{e:?}"))?,
            Gui::PickupDrops => state
                .edit(host, |s| s.drop_pickup = !s.drop_pickup)
                .map_err(|e| format!("{e:?}"))?,
            Gui::GoHome => go_home(host, level, &state)?,
            Gui::NextSecurityMode => {
                SecurityUtils::get().increment_security_mode(host, player, Some(&state), None)
            }
            Gui::PreviousSecurityMode => {
                SecurityUtils::get().decrement_security_mode(host, player, Some(&state), None)
            }
            Gui::ContainerStopTracking | Gui::ContainerTrackSkinSelect => {
                set_tracking(
                    host,
                    player,
                    entity,
                    extra,
                    action == Gui::ContainerTrackSkinSelect,
                )?;
            }
            Gui::CollectXp => {
                pop_experience_for_player(host, level, player, &state)?;
            }
        },
    }
    Ok(())
}

fn window(host: &dyn Host, menu: mod_api::MenuRef) -> Option<RobitWindow> {
    window_key()?
        .read(host, menu.holder(), |value| value.and_then(Clone::clone))
        .reported("read Robit menu attachment")?
}

fn set_tracking(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    entity: EntityRef,
    tracker: i32,
    start: bool,
) -> Result<(), String> {
    let Some(menu) = player.container_menu(host) else {
        return Ok(());
    };
    let Some(mut view) = window(host, menu) else {
        return Ok(());
    };
    if view.entity != entity
        || view.tab != Tab::RobitMain
        || (!start && view.skin_tracker != Some(tracker))
    {
        return Ok(());
    }
    view.skin_tracker = start.then_some(tracker);
    view.sent_skins = None;
    window_key()
        .expect("registered window")
        .set(host, menu.holder(), Some(view))
        .map_err(|err| format!("{err:?}"))?;
    if start {
        refresh_menu(host, player);
    }
    Ok(())
}

/// Per-player server tick. Only Robit openings carry the unsaved window attachment.
pub fn refresh_menu(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(menu) = player.container_menu(host) else {
        return;
    };
    if menu.container_id(host) == Some(0) {
        return;
    }
    let Some(mut view) = window(host, menu) else {
        return;
    };
    let Some(level) = player.level(host) else {
        return;
    };
    let Some(state) = accessible(host, player, level, view.entity) else {
        menu.close_container(host);
        return;
    };
    match view.tab {
        Tab::RobitMain => {
            for (i, value) in mekanism_menus::sync::split_long(state.energy(host))
                .into_iter()
                .enumerate()
            {
                if let Err(error) = menu.set_data_slot(host, i, value) {
                    log::debug!("mekanism: syncing Robit energy slot {i}: {error:?}");
                    return;
                }
            }
            if view.skin_tracker.is_some()
                && let Some(opening) = menu.opening(host)
            {
                let skins = match mekanism_robit::packets::unlocked_skins(host, level, player) {
                    Ok(skins) => skins,
                    Err(error) => {
                        log::debug!("mekanism: reading unlocked Robit skins: {error:?}");
                        return;
                    }
                };
                if view.sent_skins.as_deref() == Some(skins.as_slice()) {
                    return;
                }
                let mut writer = mod_api::wire::Writer::new();
                writer.put(&skins);
                // The menu tracks the long energy value first, then the skin list.
                if mekanism_network::to_client::container::send_container_values(
                    host,
                    player,
                    opening,
                    &[(1, writer.into_bytes())],
                ) == 1
                {
                    view.sent_skins = Some(skins.into());
                    if let Err(err) = window_key().expect("registered window").set(
                        host,
                        menu.holder(),
                        Some(view),
                    ) {
                        log::debug!("mekanism: Robit skin tracker: {err:?}");
                    }
                }
            }
        }
        Tab::RobitSmelting => {
            let ticks = state.progress(host);
            if let Err(error) = menu.set_data_slot(host, 0, ticks) {
                log::debug!("mekanism: syncing Robit smelting progress: {error:?}");
                return;
            }
            // `EntityRobit.java:691-692`: property 0 is operatingTicks, properties 1..=4 are
            // the four `trackedErrors` booleans (`trackArray(trackedErrors)`).
            let flags = state.tracked_errors(host).flags();
            if view.sent_errors != Some(flags)
                && let Some(opening) = menu.opening(host)
            {
                let updates: Vec<(i32, Vec<u8>)> = flags
                    .iter()
                    .enumerate()
                    .map(|(i, &flag)| {
                        let mut writer = mod_api::wire::Writer::new();
                        writer.put(&flag);
                        (i as i32 + 1, writer.into_bytes())
                    })
                    .collect();
                if mekanism_network::to_client::container::send_container_values(
                    host, player, opening, &updates,
                ) == 1
                {
                    view.sent_errors = Some(flags);
                    if let Err(err) = window_key().expect("registered window").set(
                        host,
                        menu.holder(),
                        Some(view),
                    ) {
                        log::debug!("mekanism: Robit smelting error tracker: {err:?}");
                    }
                }
            }
        }
        _ => {}
    }
}

/// `Math.random()`: shared stream for vanilla `AbstractFurnaceBlockEntity.createExperience`
/// fractional XP rounding (`RecipeCacheLookupMonitor.java:337`).
fn math_random() -> f64 {
    static STREAM: LazyLock<Mutex<LegacyRandomSource>> = LazyLock::new(|| {
        let seed = WorldgenRandom::unique().next_long();
        Mutex::new(LegacyRandomSource::new(seed))
    });
    STREAM
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .next_double()
}

/// Resolved smelting recipe for the Robit's smelting monitor (`EntityRobit.java:624-643`).
struct SmeltingMatch {
    id: String,
    output: ItemStack,
}

fn find_smelting_recipe(
    host: &dyn Host,
    level: LevelRef,
    input: &ItemStack,
) -> Option<SmeltingMatch> {
    let wrapped = Some(input.clone());
    if let Some(table) = Recipes::installed().table()
        && let Some(recipe) = table.smelting.cache.find_first_recipe(&wrapped)
    {
        let id = table
            .smelting
            .recipe_type
            .holder_id(recipe)
            .map(|h| h.to_string())
            .unwrap_or_default();
        return Some(SmeltingMatch {
            id,
            output: recipe.output_raw().clone(),
        });
    }
    let smelting_id = Identifier::parse("minecraft:smelting").expect("smelting id");
    match level.recipe_for(
        host,
        &smelting_id,
        &mod_api::RecipeInput::Single(input.clone()),
    ) {
        Ok(Some(matched)) => {
            return Some(SmeltingMatch {
                id: matched.recipe.to_string(),
                output: matched.output,
            });
        }
        Ok(None) | Err(mod_api::RecipeLookupError::NotMatchable) => {}
        Err(error) => {
            log::error!("mekanism: querying Robit smelting recipe: {error:?}");
        }
    }
    let published = host.recipes_of_type("minecraft:smelting");
    for file in published.iter() {
        let Some(entry) = SmeltingEntry::from_recipe(host, file) else {
            continue;
        };
        if entry.items.contains(&input.item()) {
            return Some(SmeltingMatch {
                id: entry.id.to_string(),
                output: entry.output,
            });
        }
    }
    None
}

/// Looks up the per-operation experience of a normalized recipe id (`RecipeCacheLookupMonitor.java:330-335`).
fn recipe_experience(host: &dyn Host, id: &str) -> Option<f32> {
    if let Some(table) = Recipes::installed().table()
        && let Some(exp) = table
            .smelting
            .recipe_type
            .recipes()
            .iter()
            .find(|recipe| {
                table
                    .smelting
                    .recipe_type
                    .holder_id(recipe)
                    .and_then(|holder| normalize_recipe_id(holder.as_ref()))
                    .as_deref()
                    == Some(id)
            })
            .map(|recipe| recipe.experience())
    {
        return Some(exp);
    }
    host.recipes_of_type("minecraft:smelting")
        .iter()
        .find(|file| file.id == id)
        .and_then(|file| {
            file.experience.or_else(|| {
                file.json
                    .get("experience")
                    .and_then(mod_api::serde_json::Value::as_f64)
                    .map(|value| value as f32)
            })
        })
}

fn award_experience_list(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [f64; 3],
    awarded: &[AwardedRecipe],
) {
    for AwardedRecipe { id, count } in awarded {
        let Some(experience) = recipe_experience(host, id) else {
            continue;
        };
        let points = experience_points(*count, experience, math_random);
        if points > 0 && !level.award_experience(host, at[0], at[1], at[2], points) {
            log::warn!(
                "{} robit: {points} experience could not be dropped in {level:?}",
                crate::LOG_TAG
            );
        }
    }
}

/// `EntityRobit.popExperience(ServerPlayer)` (`EntityRobit.java:464-466`,
/// `RecipeCacheLookupMonitor.java:243-299`). A Robit always has XP containment
/// (`SupportsXpContainment.java:8-10`).
pub(crate) fn pop_experience_for_player(
    host: &mut dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    state: &RobitStateHandle,
) -> Result<(), String> {
    let body = player
        .body(host)
        .ok_or("Robit experience recipient has no body")?;
    let awarded = state
        .take_awarded_recipes(host)
        .map_err(|err| format!("reading Robit used recipes: {err:?}"))?;
    if awarded.is_empty() {
        return Ok(());
    }
    let recipes: Vec<&str> = awarded.iter().map(|entry| entry.id.as_str()).collect();
    if player.award_recipes(host, &recipes).is_none() {
        log::debug!("mekanism: Robit recipe award skipped for unavailable player");
    }
    let at = body
        .entity()
        .position(host)
        .or_else(|| state.entity().position(host))
        .unwrap_or([0.0; 3]);
    award_experience_list(host, level, at, &awarded);
    Ok(())
}

/// `EntityRobit.baseTick` smelting monitor step (`EntityRobit.java:352, 654-675`):
/// runs one tick of `OneInputCachedRecipe` over slot 28 (input) and slot 29 (output),
/// requiring `MekanismConfig.usage.energizedSmelter` FE/tick for `SMELTING_TICKS` (100) ticks.
pub(crate) fn tick_smelting(host: &mut dyn ServerHost, level: LevelRef, state: &RobitStateHandle) {
    let items = RobitItems {
        state: state.clone(),
        accepts_special,
    };
    let Some(input_slot) = items.slot_stack(host, RobitSlotLayout::SMELTING_INPUT_SLOT) else {
        return;
    };
    let Some(input_resource) = input_slot.resource().cloned() else {
        // No input: reset progress and clear tracked errors.
        if (state.progress(host) != 0 || state.tracked_errors(host) != SmeltingErrors::new())
            && let Err(err) = state.edit(host, |s| {
                s.progress = 0;
                s.tracked_errors.clear();
            })
        {
            log::error!("mekanism: resetting idle Robit smelting state: {err:?}");
        }
        return;
    };
    let Some(input_stack) = input_resource.to_stack(1) else {
        return;
    };
    let Some(matched) = find_smelting_recipe(host, level, &input_stack) else {
        let mut errors = SmeltingErrors::new();
        errors.update(&[RecipeError::NOT_ENOUGH_INPUT]);
        if (state.progress(host) != 0 || state.tracked_errors(host) != errors)
            && let Err(err) = state.edit(host, |s| {
                s.progress = 0;
                s.tracked_errors = errors;
            })
        {
            log::error!("mekanism: updating Robit no-recipe errors: {err:?}");
        }
        return;
    };
    let output_resource = ItemResource::of(&matched.output);
    let output_count = matched.output.count();
    let mut active_errors = Vec::new();
    let per_tick = i64::from(energy_per_tick().max(0));
    if state.energy(host) < per_tick {
        active_errors.push(RecipeError::NOT_ENOUGH_ENERGY);
    }
    let output_fits = match items.slot_stack(host, RobitSlotLayout::SMELTING_OUTPUT_SLOT) {
        Some(existing) => {
            if let Some(held) = existing.resource() {
                held == &output_resource
                    && existing.amount().saturating_add(i64::from(output_count))
                        <= items.capacity(
                            host,
                            RobitSlotLayout::SMELTING_OUTPUT_SLOT,
                            Some(&output_resource),
                        )
            } else {
                i64::from(output_count)
                    <= items.capacity(
                        host,
                        RobitSlotLayout::SMELTING_OUTPUT_SLOT,
                        Some(&output_resource),
                    )
            }
        }
        None => false,
    };
    if !output_fits {
        active_errors.push(RecipeError::NOT_ENOUGH_OUTPUT_SPACE);
    }
    if !active_errors.is_empty() {
        let mut errors = SmeltingErrors::new();
        errors.update(&active_errors);
        if state.tracked_errors(host) != errors
            && let Err(err) = state.set_tracked_errors(host, errors)
        {
            log::error!("mekanism: updating Robit smelting errors: {err:?}");
        }
        return;
    }

    let outcome = host.transaction(|host, tx| -> Result<(), &'static str> {
        let current_energy = state.energy(host);
        if current_energy < per_tick {
            return Err("insufficient energy during smelting commit");
        }
        let next_progress = state.progress(host) + 1;
        if next_progress >= SMELTING_TICKS {
            let taken = items
                .extract_at(
                    host,
                    tx,
                    RobitSlotLayout::SMELTING_INPUT_SLOT,
                    &input_resource,
                    1,
                )
                .map_err(|_| "smelting input extraction failed")?;
            if taken != 1 {
                return Err("smelting input missing on finish");
            }
            let placed = items
                .insert_internal_at(
                    host,
                    tx,
                    RobitSlotLayout::SMELTING_OUTPUT_SLOT,
                    &output_resource,
                    output_count,
                )
                .map_err(|_| "smelting output insertion failed")?;
            if placed != output_count {
                return Err("smelting output room exhausted on finish");
            }
            state
                .edit(host, |s| {
                    s.energy = s.energy.saturating_sub(per_tick);
                    s.progress = 0;
                    s.tracked_errors.clear();
                    s.recipes_used
                        .set_recipe_used_operations(Some(&matched.id), 1);
                })
                .map_err(|_| "could not commit finished Robit smelt")?;
        } else {
            state
                .edit(host, |s| {
                    s.energy = s.energy.saturating_sub(per_tick);
                    s.progress = next_progress;
                    s.tracked_errors.clear();
                })
                .map_err(|_| "could not advance Robit smelting tick")?;
        }
        Ok(())
    });
    if let Err(err) = outcome {
        log::debug!("mekanism: Robit smelting tick rolled back: {err:?}");
    }
}

/// `EntityRobit.baseTick` energy-slot charging (`EntityRobit.java:351`:
/// `energySlot.fillContainerOrConvert(null)`).
pub(crate) fn tick_energy_slot(host: &mut dyn ServerHost, state: &RobitStateHandle) {
    let capacity = mekanism_robit::RobitEnergyRules::from_config().capacity;
    let needed = capacity.saturating_sub(state.energy(host));
    if needed <= 0 {
        return;
    }
    let items = RobitItems {
        state: state.clone(),
        accepts_special,
    };
    let Some(slot_stack) = items.slot_stack(host, RobitSlotLayout::ENERGY_SLOT) else {
        return;
    };
    let Some(resource) = slot_stack.resource().cloned() else {
        return;
    };
    let count = (slot_stack.amount().min(i64::from(u32::MAX))) as u32;
    let Some(stack) = resource.to_stack(count) else {
        return;
    };
    // 1. Try draining energy from an energy-holding item (`ITEM_ENERGY`).
    let asked = needed.min(i64::from(i32::MAX)) as u32;
    let drained_item = host.transaction(|host, tx| -> Result<bool, &'static str> {
        let scratch = host
            .scratch_stack(stack.clone(), |host, sub, place| {
                let Some(handler) = place.capability(host, &mod_api::ITEM_ENERGY) else {
                    return Ok::<u32, ()>(0);
                };
                match handler.extract(host, sub, asked) {
                    Ok(moved) => Ok(moved),
                    Err(_) => Err(()),
                }
            })
            .map_err(|_| "energy item scratch failed")?;
        let (moved, updated) = scratch;
        if moved == 0 {
            return Ok(false);
        }
        let taken = items
            .extract_at(host, tx, RobitSlotLayout::ENERGY_SLOT, &resource, count)
            .map_err(|_| "energy slot extract failed")?;
        if taken != count {
            return Err("energy slot changed during charge");
        }
        if let Some(updated_stack) = updated {
            let new_res = ItemResource::of(&updated_stack);
            let inserted = items
                .insert_internal_at(
                    host,
                    tx,
                    RobitSlotLayout::ENERGY_SLOT,
                    &new_res,
                    updated_stack.count(),
                )
                .map_err(|_| "energy slot writeback failed")?;
            if inserted != updated_stack.count() {
                return Err("energy slot writeback incomplete");
            }
        }
        state
            .edit(host, |s| {
                s.energy = s.energy.saturating_add(i64::from(moved)).min(capacity);
            })
            .map_err(|_| "could not credit Robit energy")?;
        Ok(true)
    });
    if matches!(drained_item, Ok(true)) {
        return;
    }
    // 2. Otherwise try an energy conversion recipe (`EnergyInventorySlot.java:129`).
    let conversions = EnergyConversionTable::new(Recipes::installed());
    let Some(conversion) = conversions.find(host, &stack) else {
        return;
    };
    let output = conversion.energy;
    if output <= 0 || needed < i64::from(output) {
        return;
    }
    let input_needed = conversion.input.count();
    let input_resource = ItemResource::of(&conversion.input);
    let converted = host.transaction(|host, tx| -> Result<(), &'static str> {
        let extracted = items
            .extract_at(
                host,
                tx,
                RobitSlotLayout::ENERGY_SLOT,
                &input_resource,
                input_needed,
            )
            .map_err(|_| "energy conversion extract failed")?;
        if extracted != input_needed {
            return Err("insufficient conversion input");
        }
        state
            .edit(host, |s| {
                s.energy = s.energy.saturating_add(i64::from(output)).min(capacity);
            })
            .map_err(|_| "could not credit converted Robit energy")?;
        Ok(())
    });
    if let Err(err) = converted {
        log::debug!("mekanism: Robit energy conversion rolled back: {err:?}");
    }
}

fn is_on_chargepad(host: &dyn Host, level: LevelRef, entity: EntityRef) -> bool {
    let Some(pos) = entity.block_position(host) else {
        return false;
    };
    host.block_entity(level, pos)
        .and_then(|tile| tile.kind(host))
        .and_then(|kind| kind.id(host))
        == Some("mekanism:chargepad")
}

/// Server-side Robit tick (`EntityRobit.tick` + `EntityRobit.baseTick`, `EntityRobit.java:296-359`).
pub fn tick_server(host: &mut dyn ServerHost, level: LevelRef, entity: EntityRef) {
    let Some(state) = state_of(entity) else {
        return;
    };
    if state.has_state(host).reported("check Robit state") != Some(true) {
        return;
    }
    // `EntityRobit.java:299-317`: discard without home; once a second verify home chargepad.
    let home = state.home(host);
    let tick_count = entity.tick_count(host).unwrap_or(0).max(0) as u64;
    if home.is_none() {
        let _discarded = entity.discard(host);
        return;
    }
    if checks_home(tick_count)
        && let Some(home) = &home
    {
        let home_pos = [home.pos().x, home.pos().y, home.pos().z];
        let home_level = host.level(home.dimension().as_str());
        let loaded = home_level.is_some_and(|l| l.is_loaded(host, home_pos));
        let has_pad = home_level
            .and_then(|l| host.block_entity(l, home_pos))
            .and_then(|tile| tile.kind(host))
            .and_then(|kind| kind.id(host))
            == Some("mekanism:chargepad");
        match home_check(true, loaded, has_pad) {
            HomeCheck::DiscardNoHome => {
                let _discarded = entity.discard(host);
                return;
            }
            HomeCheck::DropAndDiscard => {
                let _dropped = drop_robit(host, level, entity, &state);
                return;
            }
            HomeCheck::Keep => {}
        }
    }
    // `EntityRobit.java:347-349`: auto go-home when empty and off the chargepad.
    if state.energy(host) <= 0
        && !is_on_chargepad(host, level, entity)
        && let Err(err) = go_home(host, level, &state)
    {
        log::debug!("mekanism: Robit auto go-home failed: {err}");
    }
    // `EntityRobit.java:351-352`: charge from slot 27 and tick smelting monitor.
    tick_energy_slot(host, &state);
    tick_smelting(host, level, &state);
    // `EntityRobit.java:354-357`: holiday skin randomization for non-manual base skin.
    let holidays = mekanism_config::MekanismConfig::local()
        .holidays
        .get_or_default();
    if !state.default_skin_manually_selected(host)
        && crate::HolidayManager::global().has_robit_skins_today(holidays)
        && state.skin(host).as_str() == mekanism_robit::BASE
        && let Some(chosen) = level.with_random(host, |rng| {
            crate::HolidayManager::global()
                .random_base_skin(holidays, |len| rng.next_int_bound(len as i32) as usize)
        })
        && let Some(skin) = Identifier::parse(chosen).reported("holiday Robit skin id")
        && let Err(err) = state.set_skin(host, &skin, None, |_| true)
    {
        log::debug!("mekanism: applying holiday Robit skin: {err:?}");
    }
}

/// `Hooks::entity_tick_post` entry point for `mekanism:robit`.
pub fn tick_post(side: HostSide<'_>, event: &EntityTickPostEvent<'_>) {
    if event.kind != ROBIT_ENTITY_ID {
        return;
    }
    let HostSide::Server(host) = side else {
        return;
    };
    let Some(level) = host.level(event.dimension) else {
        return;
    };
    let Some(entity) = level.entity_by_network_id(host, event.entity) else {
        return;
    };
    tick_server(host, level, entity);
}

/// `EntityRobit.drop()` (`EntityRobit.java:431-456`): builds the recovered item with live state
/// and cargo, spawns it at `y + 0.3`, discards the entity, and pops accumulated smelting XP.
fn drop_robit(
    host: &mut dyn ServerHost,
    level: LevelRef,
    entity: EntityRef,
    state: &RobitStateHandle,
) -> bool {
    let Some(item) = host.item_key(&Identifier::parse(ROBIT_ENTITY_ID).expect("Robit item id"))
    else {
        return false;
    };
    let Some(value) = state.state(host).reported("recover Robit state") else {
        return false;
    };
    let Some(name) = entity.custom_name(host).reported("recover Robit name") else {
        return false;
    };
    let pos = entity.position(host);
    let awarded = value.recipes_used.recipes_to_award();
    // EntityRobit.java:431–450 constructs the complete item before dropping or discarding.
    let Some(stack) = item_variant(item, name, &value).reported("build recovered Robit item")
    else {
        return false;
    };
    let drop = match entity
        .spawn_at_location(host, stack, 0.3)
        .reported("drop recovered Robit")
    {
        Some(Some(drop)) => drop,
        _ => return false,
    };
    if !entity.discard(host) {
        drop.discard(host);
        return false;
    }
    if let Some(pos) = pos
        && !awarded.is_empty()
    {
        award_experience_list(host, level, pos, &awarded);
    }
    true
}

/// `OutputInventorySlot.setOnTakeCheck(recipeCacheLookupMonitor)` (`EntityRobit.java:232-233`):
/// taking from slot 1 of `mekanism:smelting_robit` awards used recipes and pops smelting XP.
#[derive(Default)]
struct SmeltingRobitMenuPart;

#[mod_api::sunrise_part]
impl MenuPart for SmeltingRobitMenuPart {
    fn menu_slot_take(&self, event: &mut MenuSlotTakeEvent<'_>) {
        // Slot 0 is smelting input, slot 1 is smelting output (`smelting_robit.json`).
        if event.slot != 1 {
            return;
        }
        let player_uuid = event.player;
        let mut subject = event.subject.reborrow();
        let host = subject.host();
        let Some(player) = host.player(player_uuid) else {
            return;
        };
        let Some(menu) = player.container_menu(host) else {
            return;
        };
        let Some(view) = window(host, menu) else {
            return;
        };
        if view.tab != Tab::RobitSmelting {
            return;
        }
        let Some(level) = player.level(host) else {
            return;
        };
        let Some(state) = accessible(host, player, level, view.entity) else {
            return;
        };
        if let Err(err) = pop_experience_for_player(host, level, player, &state) {
            log::error!("mekanism: Robit output take XP award failed: {err}");
        }
    }
}

fn go_home(
    host: &mut dyn ServerHost,
    level: LevelRef,
    state: &RobitStateHandle,
) -> Result<(), String> {
    let Some(home) = state.home(host) else {
        return Ok(());
    };
    let id = level
        .dimension()
        .id(host)
        .ok_or("Robit level has no dimension id")?;
    let dimension = Identifier::parse(id)
        .map_err(|error| format!("invalid Robit dimension {id}: {error:?}"))?;
    let entity = state.entity();
    let target_level = host.level(home.dimension().as_str());
    let mut event =
        mekanism_api::event::RobitTeleportEvent::from_home(entity, dimension, &home, target_level);
    if host.post(&mut event).cancelled {
        return Ok(());
    }
    state
        .set_following(host, false)
        .map_err(|e| format!("{e:?}"))?;
    if host.level(event.target_dimension.as_str()).is_some() {
        entity
            .set_delta_movement(host, [0.0; 3])
            .map_err(|e| format!("{e:?}"))?;
        if event.is_trans_dimensional() {
            entity.teleport_to_level(host, event.target_dimension.as_str(), event.target, None);
        } else {
            entity.teleport_to(host, event.target, None);
        }
    }
    Ok(())
}

/// EntityRobit.mobInteract opens its main menu or recovers the Robit with a configurator.
pub(crate) fn interact(
    side: HostSide<'_>,
    event: &mod_api::EntityInteractEvent<'_>,
) -> Option<InteractionResult> {
    if event.kind != ROBIT_ENTITY_ID {
        return None;
    }
    let (reader, player): (&dyn Host, PlayerRef) = match &side {
        HostSide::Client(host) => (&**host, host.local_player()?),
        HostSide::Server(host) => (&**host, host.players().acting_player()?),
    };
    let body = player.body(reader)?;
    let shift = body.entity().is_shift_key_down(reader)?;
    let configurator = event
        .stack
        .and_then(|s| s.item().id(reader))
        .is_some_and(|id| id == "mekanism:configurator");
    let HostSide::Server(host) = side else {
        return Some(if shift && !configurator {
            InteractionResult::Pass
        } else {
            InteractionResult::Success
        });
    };
    let level = player.level(host)?;
    let entity = level.entity_by_network_id(host, u32::try_from(event.entity).ok()?)?;
    let Some(state) = accessible(host, player, level, entity) else {
        return Some(InteractionResult::Fail);
    };
    if !shift {
        if let Some(pos) = entity.position(host) {
            level.game_event(
                host,
                "minecraft:entity_interact",
                pos,
                GameEventContext {
                    source_entity: Some(body.entity()),
                    affected_state: None,
                },
            );
        }
        return Some(
            match open_tab(
                host,
                player,
                &state,
                Tab::RobitMain,
                mod_api::MenuReplace::CloseFirst,
            ) {
                Ok(()) => InteractionResult::Success,
                Err(e) => {
                    log::debug!("mekanism: Robit main menu: {e}");
                    InteractionResult::Fail
                }
            },
        );
    }
    if !configurator {
        return Some(InteractionResult::Pass);
    }
    Some(if drop_robit(host, level, entity, &state) {
        InteractionResult::Success
    } else {
        InteractionResult::Fail
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::ItemsHost;
    use mod_api::{
        BlockHit, Hand, Hooks, ItemStack, ModEntry, RegistrationContext, Tag,
        testing::{self, FakeHost},
    };

    #[test]
    fn workstation_tabs_refuse_before_replacing_the_open_menu() {
        // CraftingRobitContainer.java:17–26 and RepairRobitContainer.java:17–26 delegate
        // to CraftingMenu and AnvilMenu. A storage grid cannot run either workstation.
        use mod_api::prelude::{EntitiesHost, PlayersHost};
        let mut host = FakeHost::new();
        let key = testing::install_attachment_fixture(
            "mekanism",
            mekanism_robit::robit_state_descriptor(),
        );
        host.level.entity(29, "mekanism:robit");
        host.join(81, 7);
        let state = RobitStateHandle::new(host.entity(29).unwrap(), key);
        let player = host.player(81).unwrap();
        let original = player.container_menu(&host);
        for tab in [Tab::RobitCrafting, Tab::RobitRepair] {
            assert!(
                matches!(open_tab(&mut host,player,&state,tab,mod_api::MenuReplace::InPlace),Err(MenuRefusal::EntityWorkstation(refused)) if refused == tab)
            );
            assert_eq!(player.container_menu(&host), original);
        }
    }

    #[test]
    fn robit_registration_identifies_the_refused_declaration() {
        // MekanismEntityTypes.java:27 and EntityRobit.java:268–279 require the entity and state.
        struct Duplicate;
        #[mod_api::__subscriptions]
        impl Hooks for Duplicate {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                use mekanism_robit::RobitRegistrationError;
                r.register_attachment_type(mekanism_robit::robit_state_descriptor())
                    .unwrap();
                let package = RobitPackage::default();
                assert!(matches!(
                    package.register(r),
                    Err(RobitRegistrationError::Attachment(_))
                ));
                assert!(matches!(
                    package.register(r),
                    Err(RobitRegistrationError::Entity(
                        mod_api::LivingEntityRegistrationError::Duplicate
                    ))
                ));
                assert!(package.state_key().is_none());
            }
        }
        let entries = || vec![ModEntry::new("mekanism", Box::new(Duplicate))];
        testing::with_mods(entries().into(), || {
            assert!(mod_api::__private::part_tests::install_parts_fixture(&entries()).is_err());
        });
    }

    #[test]
    fn using_the_registered_robit_on_a_non_chargepad_leaves_the_hand_intact() {
        // ItemRobit.java:70–75,107: no matching chargepad means PASS, without consuming the item.
        struct RobitMod;
        #[mod_api::__subscriptions]
        impl Hooks for RobitMod {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                super::register(r);
            }
        }
        let entries = || vec![ModEntry::new("mekanism", Box::new(RobitMod))];
        testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut host = FakeHost::new();
            let id = Identifier::parse(ROBIT_ENTITY_ID).unwrap();
            crate::test_items::resolve(&mut host);
            let stack = ItemStack::of(host.item_key(&id).unwrap());
            host.join(7, 41).slots.insert(0, stack.clone());
            let pos = [1, 64, 2];
            let face = [0, 1, 0];
            host.level.set_block(pos, "minecraft:stone");
            let mut result = None;
            mod_api::dispatch_use_on(
                HostSide::Server(&mut host),
                mod_api::__private::UseOnCall {
                    stack: &stack,
                    pos,
                    face,
                    hand: Hand::Main,
                    hit: BlockHit::new([1.5, 65.0, 2.5], face, false),
                    player: 7,
                    player_entity_id: 41,
                    result: &mut result,
                },
            );
            assert_eq!(result, Some(InteractionResult::Pass));
            assert_eq!(host.players.get(7).unwrap().main_hand(), Some(&stack));
        });
    }

    struct RobitTestMod;
    #[mod_api::__subscriptions]
    impl Hooks for RobitTestMod {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            mekanism_api::registries::declare_serializers(
                r,
                mekanism_containers::enum_color_pigment_serializer(),
            );
            mekanism_api::robit::declare_robit_skin_datapack_registry(r).unwrap();
            super::register(r);
            crate::criteria::register(r);
        }
        fn component_types(
            &self,
            _: &RegistrationContext,
            event: &mut mod_api::ComponentTypesEvent<'_>,
        ) {
            crate::registration::register_component_types(event);
        }
        fn entity_interact(
            &self,
            host: mod_api::HostSide<'_>,
            event: &mut mod_api::EntityInteractEvent<'_>,
        ) -> Option<mod_api::InteractionResult> {
            super::interact(host, event)
        }
    }

    fn setup_robit_host() -> (mekanism_test_host::TestHost, LevelRef, EntityRef, PlayerRef) {
        use mod_api::prelude::{EntitiesHost, PlayersHost};
        let mut host = mekanism_test_host::TestHost::default();
        crate::test_items::resolve(&mut host.fake);
        let level = host.fake.level.level();
        host.fake
            .level
            .block_entity([1, 64, 2])
            .of_type("mekanism:chargepad");
        host.fake.level.entity(55, ROBIT_ENTITY_ID);
        host.fake.resolve_entity_types().unwrap();
        host.fake.join(1, 101);
        host.fake.join(2, 102);
        let robit = host.entity(55).expect("robit entity");
        let owner = host.player(1).expect("owner player");
        host.entity_positions.insert(robit, [1.5, 64.0625, 2.5]);
        host.entity_positions
            .insert(owner.body(&host).unwrap().entity(), [2.5, 64.0, 2.5]);
        let intruder = host.player(2).expect("second player");
        host.entity_positions
            .insert(intruder.body(&host).unwrap().entity(), [2.5, 64.0, 3.5]);
        let state = state_of(robit).expect("registered robit state");
        state
            .edit(&mut host, |s| {
                s.owner = Some(owner.uuid());
                s.owner_name = String::from("Owner");
                s.home = Some(GlobalPos::new(
                    Identifier::parse("minecraft:overworld").unwrap(),
                    BlockPos::new(1, 64, 2),
                ));
                s.energy = 500;
            })
            .expect("initialize robit state");
        (host, level, robit, owner)
    }

    fn item_of(host: &mekanism_test_host::TestHost, id: &str, count: u32) -> ItemStack {
        let key = host
            .item_key(&Identifier::parse(id).expect("valid item id"))
            .expect("resolved test item");
        ItemStack::new(key, count).expect("positive stack count")
    }

    #[test]
    fn robit_smelts_in_100_ticks_records_used_recipe_and_awards_xp_once() {
        // EntityRobit.java:172,220-246,352,459-466,654-694:
        // 5*20 = 100 ticks at 5 FE/tick = 500 FE; slot 28 -> slot 29; CollectXp awards recipe & XP once.
        let entries = || vec![ModEntry::new("mekanism", Box::new(RobitTestMod))];
        testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let (mut host, level, robit, owner) = setup_robit_host();
            let ore = item_of(&host, "minecraft:iron_ore", 1);
            let ingot = item_of(&host, "minecraft:iron_ingot", 1);
            let recipe_id = "minecraft:iron_ingot_from_smelting_iron_ore";
            host.fake.recipes.recipe(
                "minecraft:smelting",
                recipe_id,
                r#"{"type":"minecraft:smelting","ingredient":"minecraft:iron_ore","result":{"id":"minecraft:iron_ingot"},"experience":1.0,"cookingtime":200}"#,
            );
            host.recipe_matches.insert(
                ("minecraft:smelting".to_owned(), ore.item()),
                mod_api::RecipeMatch::new(
                    Identifier::parse(recipe_id).unwrap(),
                    ingot.clone(),
                    Vec::new(),
                    1.0,
                    200,
                ),
            );

            let state = state_of(robit).unwrap();
            let items = RobitItems {
                state: state.clone(),
                accepts_special,
            };
            let ore_res = ItemResource::of(&ore);
            let ingot_res = ItemResource::of(&ingot);
            // Slot 28 accepts smeltable input; slot 29 refuses external insertion.
            host.transaction(
                |host, tx| -> Result<(), mod_api::TransactionError<mod_api::Overanswered>> {
                    assert_eq!(
                        items.insert_at(
                            host,
                            tx,
                            RobitSlotLayout::SMELTING_INPUT_SLOT,
                            &ore_res,
                            1
                        )?,
                        1
                    );
                    assert_eq!(
                        items.insert_at(
                            host,
                            tx,
                            RobitSlotLayout::SMELTING_OUTPUT_SLOT,
                            &ingot_res,
                            1
                        )?,
                        0
                    );
                    Ok(())
                },
            )
            .unwrap();

            // 99 ticks: still in progress, no output, no used recipe yet.
            for tick in 1..100 {
                host.entity_tick_counts.insert(robit, tick);
                tick_server(&mut host, level, robit);
            }
            assert_eq!(state.progress(&host), 99);
            assert_eq!(state.energy(&host), 5);
            assert_eq!(
                items.amount(&mut host, RobitSlotLayout::SMELTING_INPUT_SLOT),
                1
            );
            assert_eq!(
                items.amount(&mut host, RobitSlotLayout::SMELTING_OUTPUT_SLOT),
                0
            );
            assert!(state.recipes_used(&host).recipes_used().is_empty());
            assert_eq!(state.tracked_errors(&host), SmeltingErrors::new());

            // Tick 100 commits the smelt atomically.
            host.entity_tick_counts.insert(robit, 100);
            tick_server(&mut host, level, robit);
            assert_eq!(state.progress(&host), 0);
            assert_eq!(state.energy(&host), 0);
            assert_eq!(
                items.amount(&mut host, RobitSlotLayout::SMELTING_INPUT_SLOT),
                0
            );
            assert_eq!(
                items.amount(&mut host, RobitSlotLayout::SMELTING_OUTPUT_SLOT),
                1
            );
            assert_eq!(
                items.resource(&mut host, RobitSlotLayout::SMELTING_OUTPUT_SLOT),
                Some(ingot_res)
            );
            assert_eq!(
                state.recipes_used(&host).recipes_used().get(recipe_id),
                Some(&1)
            );

            // First CollectXp awards the recipe and spawns 1 XP orb at the player's position.
            handle_action(
                &mut host,
                owner,
                level,
                robit,
                RobitAction::Interact(Gui::CollectXp, 0),
            )
            .expect("collect xp");
            assert_eq!(host.awarded_recipes, vec![(1, vec![recipe_id.to_owned()])]);
            assert_eq!(host.awarded_experience, vec![(level, [2.5, 64.0, 2.5], 1)]);
            assert!(state.recipes_used(&host).recipes_used().is_empty());

            // Second CollectXp awards nothing further.
            handle_action(
                &mut host,
                owner,
                level,
                robit,
                RobitAction::Interact(Gui::CollectXp, 0),
            )
            .expect("collect xp again");
            assert_eq!(host.awarded_recipes.len(), 1);
            assert_eq!(host.awarded_experience.len(), 1);
        });
    }

    #[test]
    fn smelting_stalls_on_low_energy_or_full_output_and_reports_tracked_errors() {
        // EntityRobit.java:163-168, 660-684: tracks NOT_ENOUGH_ENERGY and NOT_ENOUGH_OUTPUT_SPACE
        // without consuming input or recording used recipes.
        let entries = || vec![ModEntry::new("mekanism", Box::new(RobitTestMod))];
        testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let (mut host, level, robit, _) = setup_robit_host();
            let ore = item_of(&host, "minecraft:iron_ore", 1);
            let ingot = item_of(&host, "minecraft:iron_ingot", 1);
            let recipe_id = "minecraft:iron_ingot_from_smelting_iron_ore";
            host.recipe_matches.insert(
                ("minecraft:smelting".to_owned(), ore.item()),
                mod_api::RecipeMatch::new(
                    Identifier::parse(recipe_id).unwrap(),
                    ingot.clone(),
                    Vec::new(),
                    1.0,
                    200,
                ),
            );
            let state = state_of(robit).unwrap();
            let items = RobitItems {
                state: state.clone(),
                accepts_special,
            };
            let ore_res = ItemResource::of(&ore);
            let ingot_res = ItemResource::of(&ingot);
            host.transaction(
                |host, tx| -> Result<(), mod_api::TransactionError<mod_api::Overanswered>> {
                    assert_eq!(
                        items.insert_at(
                            host,
                            tx,
                            RobitSlotLayout::SMELTING_INPUT_SLOT,
                            &ore_res,
                            1
                        )?,
                        1
                    );
                    Ok(())
                },
            )
            .unwrap();

            // Insufficient energy (4 < 5 FE/tick).
            state.set_energy(&mut host, 4).unwrap();
            tick_smelting(&mut host, level, &state);
            assert!(state.tracked_errors(&host).is_set(0));
            assert!(!state.tracked_errors(&host).output_warns());
            assert_eq!(state.progress(&host), 0);
            assert_eq!(state.energy(&host), 4);
            assert_eq!(
                items.amount(&mut host, RobitSlotLayout::SMELTING_INPUT_SLOT),
                1
            );

            // Sufficient energy, but output slot full with 64 ingots.
            state.set_energy(&mut host, 500).unwrap();
            host.transaction(
                |host, tx| -> Result<(), mod_api::TransactionError<mod_api::Overanswered>> {
                    assert_eq!(
                        items.insert_internal_at(
                            host,
                            tx,
                            RobitSlotLayout::SMELTING_OUTPUT_SLOT,
                            &ingot_res,
                            64
                        )?,
                        64
                    );
                    Ok(())
                },
            )
            .unwrap();
            tick_smelting(&mut host, level, &state);
            assert!(!state.tracked_errors(&host).is_set(0));
            assert!(state.tracked_errors(&host).output_warns());
            assert_eq!(state.progress(&host), 0);
            assert_eq!(state.energy(&host), 500);
            assert!(state.recipes_used(&host).recipes_used().is_empty());
        });
    }

    #[test]
    fn denied_pickup_after_security_change_leaves_entity_and_inventory_untouched() {
        // EntityRobit.java:409-456: after owner switches security to PRIVATE, another player's
        // shift+configurator pickup fails and leaves the Robit alive with intact inventory.
        use mod_api::prelude::PlayersHost;
        let entries = || vec![ModEntry::new("mekanism", Box::new(RobitTestMod))];
        testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let (mut host, level, robit, owner) = setup_robit_host();
            let state = state_of(robit).unwrap();
            let items = RobitItems {
                state: state.clone(),
                accepts_special,
            };
            let stone = item_of(&host, "minecraft:stone", 5);
            let stone_res = ItemResource::of(&stone);
            host.transaction(
                |host, tx| -> Result<(), mod_api::TransactionError<mod_api::Overanswered>> {
                    assert_eq!(items.insert_at(host, tx, 0, &stone_res, 5)?, 5);
                    Ok(())
                },
            )
            .unwrap();

            // Owner switches security Public -> Private.
            handle_action(
                &mut host,
                owner,
                level,
                robit,
                RobitAction::Interact(Gui::NextSecurityMode, 0),
            )
            .expect("switch security");
            assert_eq!(
                state.security_mode(&host),
                mekanism_api::security::SecurityMode::Private
            );

            // Intruder shift+configurator click is denied and mutates nothing.
            let intruder = host.player(2).unwrap();
            let configurator = item_of(&host, "mekanism:configurator", 1);
            host.fake.players.acting = Some(2);
            host.sneaking
                .insert(intruder.body(&host).unwrap().entity(), true);
            let mut result = None;
            mod_api::dispatch_entity_interact(
                HostSide::Server(&mut host),
                Hand::Main,
                robit.wire_id(),
                ROBIT_ENTITY_ID,
                Some(&configurator),
                &mut result,
            );
            assert_eq!(result, Some(InteractionResult::Fail));
            assert!(!host.discarded_entities.contains(&robit));
            assert!(host.spawned_drops.is_empty());
            assert_eq!(items.amount(&mut host, 0), 5);
            assert_eq!(state.energy(&host), 500);

            // Owner shift+configurator click succeeds and drops the carried cargo & state.
            host.fake.players.acting = Some(1);
            host.sneaking
                .insert(owner.body(&host).unwrap().entity(), true);
            let mut owner_result = None;
            mod_api::dispatch_entity_interact(
                HostSide::Server(&mut host),
                Hand::Main,
                robit.wire_id(),
                ROBIT_ENTITY_ID,
                Some(&configurator),
                &mut owner_result,
            );
            assert_eq!(owner_result, Some(InteractionResult::Success));
            assert!(host.discarded_entities.contains(&robit));
            assert_eq!(host.spawned_drops.len(), 1);
            let (_, ref dropped, y_off) = host.spawned_drops[0];
            assert!((y_off - 0.3).abs() < 1e-6);
            assert_eq!(dropped.get(&descriptors::OWNER), Some(1));
            assert_eq!(dropped.get(&descriptors::ATTACHED_ENERGY), Some(500));
            let patch = dropped.components().unwrap().as_nbt();
            let Tag::List(slots) = patch
                .get(&"mekanism:items".into())
                .unwrap()
                .get("containers")
                .unwrap()
            else {
                panic!("expected carried item list");
            };
            assert_eq!(slots[0].get("amount"), Some(&Tag::Long(5)));
        });
    }

    #[test]
    fn go_home_payload_teleports_robit_home_and_denies_unauthorized_player() {
        // EntityRobit.java:383-403, PacketEntityGuiInteract.java:76-80.
        use mod_api::prelude::PlayersHost;
        let entries = || vec![ModEntry::new("mekanism", Box::new(RobitTestMod))];
        testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let (mut host, level, robit, owner) = setup_robit_host();
            let state = state_of(robit).unwrap();
            state
                .edit(&mut host, |s| {
                    s.follow = true;
                    s.security_mode = mekanism_api::security::SecurityMode::Private;
                })
                .unwrap();
            host.entity_positions.insert(robit, [12.0, 64.0, 15.0]);

            // Non-owner cannot send the private Robit home.
            let intruder = host.player(2).unwrap();
            handle_action(
                &mut host,
                intruder,
                level,
                robit,
                RobitAction::Interact(Gui::GoHome, 0),
            )
            .expect("unauthorized go home");
            assert_eq!(host.entity_positions.get(&robit), Some(&[12.0, 64.0, 15.0]));
            assert!(state.following(&host));

            // Owner's GoHome clears follow, zeroes velocity, and teleports to home (1.5, 64.3, 2.5).
            handle_action(
                &mut host,
                owner,
                level,
                robit,
                RobitAction::Interact(Gui::GoHome, 0),
            )
            .expect("owner go home");
            assert!(!state.following(&host));
            assert_eq!(host.entity_velocities.get(&robit), Some(&[0.0; 3]));
            assert_eq!(host.entity_positions.get(&robit), Some(&[1.5, 64.3, 2.5]));
        });
    }

    #[test]
    fn resident_skin_sync_and_render_modifier_update_on_skin_change() {
        // EntityRobit.java:732-808, RenderRobit.java:52-55.
        let entries = || vec![ModEntry::new("mekanism", Box::new(RobitTestMod))];
        testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let (mut host, level, robit, owner) = setup_robit_host();
            let entry = |tex: &str| mod_api::DatapackEntry {
                values: vec![
                    (
                        "type".to_owned(),
                        mod_api::DatapackValue::Text(
                            mekanism_api::robit::BASIC_SERIALIZER_ID.to_owned(),
                        ),
                    ),
                    (
                        "textures".to_owned(),
                        mod_api::DatapackValue::List(vec![mod_api::DatapackValue::Text(
                            tex.to_owned(),
                        )]),
                    ),
                ],
            };
            host.datapacks.insert(
                (level, mekanism_robit::ROBIT_SKIN_REGISTRY.to_owned()),
                [
                    ("mekanism:robit".to_owned(), entry("mekanism:robit")),
                    ("mekanism:pride".to_owned(), entry("mekanism:robit_pride")),
                ]
                .into_iter()
                .collect(),
            );

            let modifier = RobitRenderStateModifier::new(state_key);
            let before =
                modifier.extract(&host, Some(robit), robit.id().get(), 0, [1.5, 64.0, 2.5]);
            assert_eq!(before.skin.as_str(), "mekanism:robit");
            assert_eq!(before.texture.as_str(), "mekanism:robit");

            let pride = Identifier::parse("mekanism:pride").unwrap();
            handle_action(
                &mut host,
                owner,
                level,
                robit,
                RobitAction::Skin(pride.clone()),
            )
            .expect("skin change");
            assert_eq!(
                host.triggered_criteria,
                vec![(1, Identifier::parse("mekanism:change_robit_skin").unwrap())]
            );
            let synced = state_of(robit)
                .unwrap()
                .state(&mut host)
                .unwrap()
                .to_sync_compound();
            assert_eq!(
                mekanism_robit::RobitState::from_sync_compound(&synced).skin,
                pride
            );
            let after = modifier.extract(&host, Some(robit), robit.id().get(), 1, [1.5, 64.0, 2.5]);
            assert_eq!(after.skin, pride);
            assert_eq!(after.texture.as_str(), "mekanism:robit_pride");
        });
    }
}
