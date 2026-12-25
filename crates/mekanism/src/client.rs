// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The client's own state and its startup (`mekanism.client.ClientRegistration`, `MekanismClient`).
//!
//! Java keeps the client's long-lived state in statics of `MekanismClient`, `ClientRegistration`,
//! `SoundHandler` and `SpecialColors`, and fills it in from `FMLClientSetupEvent` (`ClientRegistration.init`)
//! and the event bus. This module is that state and those moments, in one place:
//!
//! * **startup** ([`client_setup`]): the two colour atlases, the MekaSuit module models and the
//!   tick handler's two pieces of state — the mouse wheel's accumulation and the portable
//!   teleporter's pending delays — plus the resolved block models ([`models`], which the renderers
//!   read) and the sound registry, now that the sound engine exists.
//! * **a resource reload** ([`client_resources_reloaded`]): the models again, because a reload
//!   invalidates the handles a `client_setup` resolved.
//! * **the sound registry** ([`sounds`]): [`PlayerSounds`] is `SoundHandler`'s player-sound map, the
//!   Geiger clicks included. A reset clears it; a gear change starts a sound.
//! * **a gear change's client half** ([`gear_state_changed`]): the `Jetpack`/`ScubaMask`/
//!   `GravitationalModulator` payload to the server when the change is the local player's, then the
//!   looping sound (`PlayerState#setJetpackState` and its two siblings).
//!
//! What is not here yet, and why: `client_tick_pre`/`client_tick_post` (which read the player's
//! gear each tick, then start/restart/fade the sounds through `PlayerSounds::start` and a
//! [`mod_api::SoundRef`]) need the per-tick module state that package E15 owns; [`gear_state_changed`]
//! is the call they make. The HUD layers, particle providers, screens, renderers and atlases are
//! `Hooks::register`'s (`registration.rs`), and the ticks' fog, scroll and teleport pieces need the
//! same E15 state.

use crate::ReportError as _;
use mekanism_client::colors::SpecialColors;
use mekanism_client::module_helper::default_module_specs;
use mekanism_client::sound::DEFAULT_SUBTITLE_FREQUENCY;
use mekanism_client::sound::handler::{
    PlayerSounds, SoundSlot, StartOutcome, player_sounds_enabled,
};
use mekanism_network::codec::GearType;
use mekanism_network::to_server::gear::{GearStateUpdate, gear_state_update_channel};
use mekanism_render::armor::SuitModels;
use mekanism_render::lib_render::ScrollIncrementer;
use mekanism_render::models::ModelCache;
use mod_api::{
    ClientHost, ClientReloadHost, ClientResourcesReloadedEvent, ClientSetupContext, FluidModel,
    RegisterFluidModelsEvent, SoundSource,
};
use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};

/// The player-sound registry (`SoundHandler`'s player-sound maps and `radiationSoundMap`).
static SOUNDS: LazyLock<Mutex<PlayerSounds>> = LazyLock::new(|| Mutex::new(PlayerSounds::new()));

/// The MekaSuit's module models (`ClientModuleHelper.addMekaSuitModuleModels`' registration).
static SUIT_MODELS: OnceLock<SuitModels> = OnceLock::new();

/// The block entity renderers' resolved models, resolved once per resource load.
static MODELS: LazyLock<Mutex<ModelCache>> = LazyLock::new(|| Mutex::new(ModelCache::new()));

/// The mouse wheel's accumulation (`ClientTickHandler.scrollIncrementer`).
static SCROLL: Mutex<ScrollIncrementer> = Mutex::new(ScrollIncrementer::new(true));

/// Portable teleporters waiting for their delay, by player (`ClientTickHandler.portableTeleports`).
static PENDING_TELEPORTS: LazyLock<Mutex<BTreeMap<u128, i64>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// The player-sound registry (`SoundHandler`).
pub fn sounds() -> &'static Mutex<PlayerSounds> {
    &SOUNDS
}

/// `SoundHandler.clearPlayerSounds()`: forget every player's looping sound.
pub fn clear_player_sounds() {
    lock(sounds()).clear_all();
}

/// `SoundHandler.clearPlayerSounds(UUID)`: forget one player's looping sounds.
pub fn clear_player_sounds_for(uuid: u128) {
    lock(sounds()).clear_player(uuid);
}

/// `SoundHandler.radiationSoundMap.clear()`: forget the Geiger clicks.
pub fn clear_radiation_sounds() {
    lock(sounds()).clear_clicks();
}

/// Stops every live Geiger click on `host` and clears `SoundHandler.radiationSoundMap`
/// (`MekanismClient.reset()` / login/logout/dimension cleanup).
pub fn stop_radiation_sounds(host: &dyn ClientHost) -> usize {
    lock(sounds()).stop_and_clear_clicks(host)
}

/// Advances client Geiger counter click sounds for one client tick
/// (`ClientTickHandler.java:154, 235-242`, `GeigerSound.java:10-40`).
///
/// Sunrise's `entity_is_silent` read is server-only (`entity_flags.rs:9`), so the client treats
/// the local player as non-silent here.
pub fn tick_geiger_sounds(
    host: &dyn ClientHost,
    player_pos: [f64; 3],
    alive: bool,
    runs_normally: bool,
    enable_player_sounds: bool,
    base_sound_volume: f32,
) {
    let scale = mekanism_radiation::client::reading().scale();
    let player_sounds_on = player_sounds_enabled(
        host.sound_source_scale(SoundSource::Master),
        host.sound_source_scale(SoundSource::Players),
    );
    lock(sounds()).tick_geiger(
        host,
        scale,
        player_pos,
        alive,
        false,
        runs_normally,
        enable_player_sounds,
        base_sound_volume,
        player_sounds_on,
    );
}

/// Snapshot of the two colour atlases (`SpecialColors`), updated by resource reload
/// (`client_models::add_client_reload_listeners`).
pub fn special_colors() -> SpecialColors {
    crate::client_models::special_colors()
}

/// The MekaSuit's module models, once [`client_setup`] has registered them.
pub fn suit_models() -> Option<&'static SuitModels> {
    SUIT_MODELS.get()
}

/// The block entity renderers' resolved models.
pub fn models() -> &'static Mutex<ModelCache> {
    &MODELS
}

/// The mouse wheel's accumulation (`ClientTickHandler.scrollIncrementer`).
pub fn scroll_incrementer() -> &'static Mutex<ScrollIncrementer> {
    &SCROLL
}

/// Portable teleporters waiting for their delay, by player (`ClientTickHandler.portableTeleports`).
pub fn pending_teleports() -> &'static Mutex<BTreeMap<u128, i64>> {
    &PENDING_TELEPORTS
}

/// `ClientRegistration.init`: the client's statics, filled in once the client has started
/// (`FMLClientSetupEvent`).
pub fn client_setup(context: &mut dyn ClientSetupContext) {
    // `addMekaSuitModuleModels`: the three module model specs the suit's plan is built from.
    SUIT_MODELS.get_or_init(|| SuitModels::mekanism(default_module_specs().to_vec()));
    // The sound engine exists from here on, so a sound that lost its channel can be replayed
    // (`SoundEngineLoadEvent` in `SoundHandler`).
    lock(sounds()).set_engine_loaded(true);
    // A stale model draws nothing, so the renderers' cache is resolved here and again on a reload,
    // never per frame.
    lock(models()).resolve(context.render_assets());
    // The tick handler's two pieces of state start empty (`ClientTickHandler`'s fields).
    *lock(&SCROLL) = ScrollIncrementer::new(true);
    lock(pending_teleports()).clear();
    // The client-bound payloads' client half (`mekanism_network::to_client`'s sink): the network
    // crate cannot depend on this side, so the client installs it once (W14).
    mekanism_client::registration::install_network_sink();
    if let Some(portal) = crate::registration::portal_particle() {
        crate::client_fx::install(portal, mekanism_recipe_viewer::transfer::complete_transfer);
    }
    reload_fluid_labels(context);
}

/// `Hooks::client_resources_reloaded`: a resource reload invalidated every resolved model handle,
/// so they are resolved again (`ClientResourceLoadFinishedEvent`).
pub fn client_resources_reloaded(
    context: &dyn ClientReloadHost,
    _event: &mut ClientResourcesReloadedEvent,
) {
    lock(models()).resolve(context.render_assets());
    crate::client_models::refresh_sprites_on_reload(context);
    crate::base::player_state::p64::client_resources_reloaded(context.render_assets());
    match mekanism_machine_screens::reload_gui_object_colors(context) {
        Ok(_) | Err(mod_api::AtlasSpriteError::NoSuchSprite) => {}
        Err(error) => log::warn!("[Mekanism] reloading GUI object colormap failed: {error:?}"),
    }
    reload_fluid_labels(context);
}

fn reload_fluid_labels(
    host: &(impl mod_api::prelude::BlockStatesHost + mod_api::HostFluidStates + ?Sized),
) {
    let ids = ["minecraft:water", "minecraft:lava"]
        .into_iter()
        .filter_map(|id| mod_api::Identifier::parse(id).ok())
        .chain(
            crate::fluids::all()
                .into_iter()
                .filter_map(|spec| mod_api::Identifier::parse(&spec.id()).ok()),
        );
    mekanism_machine_screens::readout::reload_fluid_labels(host, ids);
}

/// The looping sound a gear item plays (`JetpackSound`, `ScubaMaskSound`,
/// `GravitationalModulationSound`).
pub const fn sound_slot(gear: GearType) -> SoundSlot {
    match gear {
        GearType::Jetpack => SoundSlot::Jetpack,
        GearType::ScubaMask => SoundSlot::ScubaMask,
        GearType::GravitationalModulator => SoundSlot::GravitationalModulator,
    }
}

/// `PlayerState#setJetpackState`'s client half, and its siblings'
/// (`PlayerState.java:113-126`, `:167-178`, `:214-225`): the state changed on the client, so the
/// server hears about it when it is the local player's, and an item that just switched on starts its
/// looping sound.
///
/// The pure gear state is [`crate::player_state`]'s; this is the part that needs the client's own
/// services. Its caller is the client tick that reads the player's gear
/// (`ClientTickHandler.onTick`) and calls it when the setter returned `true`.
pub fn gear_state_changed(
    host: &mut dyn ClientHost,
    gear: GearType,
    uuid: u128,
    active: bool,
    is_local: bool,
) {
    if is_local
        && let Some(channel) = gear_state_update_channel()
        && let Err(error) = channel.send(
            host,
            &GearStateUpdate {
                gear_type: gear,
                uuid,
                state: active,
            },
        )
    {
        log::error!("mekanism: sending {gear:?} change for {uuid}: {error:?}");
    }
    if active
        && mekanism_config::MekanismConfig::client()
            .enable_player_sounds
            .get()
    {
        start_gear_sound(host, gear, uuid);
    }
}

/// `SoundHandler.startSound(Level, UUID, SoundType)`: create the sound, replay one that lost its
/// channel, or keep a playing one — then hand the state to the sound engine.
fn start_gear_sound(host: &mut dyn ClientHost, gear: GearType, uuid: u128) {
    let slot = sound_slot(gear);
    let enabled = player_sounds_enabled(
        host.sound_source_scale(SoundSource::Master),
        host.sound_source_scale(SoundSource::Players),
    );
    // `world.getPlayerByUUID(uuid)`: no position means no player, and no sound to start.
    let position = host
        .player(uuid)
        .and_then(|player| player.body(host)?.entity().position(host));
    let (outcome, state) = {
        let mut sounds = lock(sounds());
        let outcome = sounds.start(uuid, slot, enabled, position, DEFAULT_SUBTITLE_FREQUENCY);
        let state = match outcome {
            StartOutcome::Created(state) => Some(state),
            // A restarted sound keeps its fade and position, so its state is the one still stored.
            StartOutcome::Restarted => sounds.get(uuid, slot).map(|entry| entry.state),
            StartOutcome::Kept | StartOutcome::Muted | StartOutcome::NoPlayer => None,
        };
        (outcome, state)
    };
    if !matches!(outcome, StartOutcome::Created(_) | StartOutcome::Restarted) {
        return;
    }
    let Some(state) = state else {
        return;
    };
    let playing = host
        .play_local_sound(&PlayerSounds::player_sound_play(slot, state.position()), 0)
        .is_some();
    if !playing {
        // The engine refused the play, so the registry does not claim a channel for it.
        lock(sounds()).set_playing(uuid, slot, false);
    }
}

/// `Hooks::register_fluid_models`: one [`FluidModel`] per declared fluid, so its flowing and
/// overlay surfaces use Mekanism's own sprites instead of water's.
///
/// `FluidDeferredRegister.java:58-62` gives every fluid a still sprite, a flowing sprite and an
/// overlay, and `MekanismFluidType`'s render properties carry the pair; the still sprite and tint
/// are the fluid's data file, and the other two are a model the client registers. Sunrise asks for
/// them through the `register_fluid_models` hook, once at startup and again on every resource
/// reload, before the sprites are baked.
pub fn register_fluid_models(event: &mut RegisterFluidModelsEvent<'_>) {
    for spec in crate::fluids::all() {
        event.register(fluid_model(&spec));
    }
}

/// The model of one fluid: its id, and the still, flowing and overlay sprites its render spec
/// names (`FluidDeferredRegister.FluidTypeRenderProperties`).
pub fn fluid_model(spec: &crate::fluids::FluidSpec) -> FluidModel {
    // `FluidModel` is `#[non_exhaustive]`, so it is built from its default and then set.
    let mut model = FluidModel::default();
    model.fluid = spec.id();
    model.still = Some(spec.render.still_texture.clone());
    model.flowing = Some(spec.render.flowing_texture.clone());
    model.overlay = Some(spec.render.overlay_texture.clone());
    model
}

use mekanism_recipe_viewer::{Catalyst, Name, RvRecipeType, ghost, page, table, transfer};
use mod_api::{ItemKey, ItemStack, PanelEvent, RecipeLayout, RecipePage, RecipeView, Stack};

struct RecipeGroup {
    category: &'static RvRecipeType,
    title: String,
    recipes: Vec<page::CategoryRecipe>,
}

#[derive(Default)]
struct Viewer {
    items: Vec<ItemKey>,
    subject: String,
    groups: Vec<RecipeGroup>,
    selected: Option<usize>,
    shown: Option<page::ViewerPage>,
    // A completion belongs to the page from which the request was made.
    transferred: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

static VIEWER: LazyLock<Mutex<Viewer>> = LazyLock::new(Default::default);

fn item_name(host: &dyn ClientHost, item: ItemKey) -> Option<String> {
    let name = host
        .hover_name(&ItemStack::of(item))
        .reported(format_args!("recipe viewer name for {item:?}"))?;
    Some(host.text_string(&name))
}

fn panel_items(host: &mut dyn ClientHost, search: &str) {
    let search = search.to_lowercase();
    let items: Vec<_> = host
        .item_keys()
        .into_iter()
        .filter(|&item| {
            let Some(id) = item.id(host) else {
                return false;
            };
            id != "minecraft:air"
                && (search.is_empty()
                    || id.contains(&search)
                    || item_name(host, item)
                        .is_some_and(|name| name.to_lowercase().contains(&search)))
        })
        .take(8192)
        .collect();
    let stacks = items
        .iter()
        .map(|&item| Stack {
            item,
            count: 1,
            components: String::new(),
        })
        .collect();
    lock(&VIEWER).items = items;
    host.panel_items("mekanism", stacks);
}

/// Install the draggable item list when the client receives a recipe generation.
pub fn viewer_loaded(host: &mut dyn ClientHost) {
    *lock(&VIEWER) = Viewer::default();
    host.panel_recipes("mekanism", None);
    panel_items(host, "");
}

pub fn viewer_unload(host: &mut dyn ClientHost) {
    *lock(&VIEWER) = Viewer::default();
    host.panel_recipes("mekanism", None);
    host.panel_items("mekanism", Vec::new());
    transfer::clear_pending();
    crate::client_fx::clear();
}

fn has_station(category: &RvRecipeType, id: &str) -> bool {
    category.catalysts().iter().any(|c| match c {
        Catalyst::Item(item) => *item == id,
        Catalyst::Composite(items) => items.contains(&id),
    })
}

fn group_title(host: &dyn ClientHost, category: &RvRecipeType) -> Option<String> {
    match category.name() {
        Name::Lang(lang) => Some(
            host.translate(lang.key())
                .unwrap_or_else(|| lang.key().to_owned()),
        ),
        Name::Item(id) => {
            let id = mod_api::Identifier::parse(id).reported("recipe viewer category item id")?;
            item_name(host, host.item_key(&id)?)
        }
    }
}

fn browse(host: &mut dyn ClientHost, item: ItemKey, uses: bool) {
    let Some(level) = host.local_player().and_then(|player| player.level(host)) else {
        return;
    };
    let Some(id) = item.id(host) else {
        return;
    };
    let station = table::ALL.iter().any(|category| has_station(category, id));
    let tags = mekanism_recipe_lookup::chemical_tags(host);
    let read: &dyn mod_api::Host = host;
    let context = mekanism_recipes::HostContext::with_chemical_tags(read, &tags);
    let mut groups = Vec::new();
    for category in &table::ALL {
        if station && !has_station(category, id) {
            continue;
        }
        let mut recipes = page::loaded_entries(
            host,
            &context,
            category,
            &mekanism_recipes::display::level_chemicals(host, level),
        );
        if !station {
            recipes.retain(|r| {
                if uses {
                    r.view.slots.iter().flatten().any(|s| s.item == item)
                } else {
                    r.view
                        .results
                        .iter()
                        .flat_map(|r| &r.stacks)
                        .any(|s| s.item == item)
                }
            });
        }
        if !recipes.is_empty()
            && let Some(title) = group_title(host, category)
        {
            groups.push(RecipeGroup {
                category,
                title,
                recipes,
            });
        }
    }
    if groups.is_empty() {
        return;
    }
    let selected = (groups.len() == 1).then_some(0);
    {
        let Some(subject) = item_name(host, item) else {
            return;
        };
        let mut viewer = lock(&VIEWER);
        viewer.subject = subject;
        viewer.groups = groups;
    }
    show_group(host, selected, 0);
}

fn show_group(host: &mut dyn ClientHost, selected: Option<usize>, tab: usize) {
    let page = {
        let mut viewer = lock(&VIEWER);
        viewer.selected = selected;
        viewer.transferred = Default::default();
        if let Some(group) = selected.and_then(|index| viewer.groups.get(index)) {
            let shown = page::category_page(
                host,
                group.category,
                &group.title,
                group.recipes.clone(),
                tab,
            );
            let page = shown.page.clone();
            viewer.shown = Some(shown);
            page
        } else {
            viewer.shown = None;
            let rows = viewer
                .groups
                .iter()
                .map(|g| {
                    RecipeView::new(RecipeLayout::Single)
                        .with_note(&g.title)
                        .with_action(true)
                })
                .collect();
            RecipePage::new(&viewer.subject, rows)
        }
    };
    host.panel_recipes("mekanism", Some(page));
}

fn page_action(host: &mut dyn ClientHost, index: usize) {
    let (id, view, category, completion) = {
        let viewer = lock(&VIEWER);
        let Some(selected) = viewer.selected else {
            let valid = index < viewer.groups.len();
            drop(viewer);
            if valid {
                show_group(host, Some(index), 0);
            }
            return;
        };
        let Some(shown) = &viewer.shown else { return };
        let Some(view) = shown
            .page
            .recipes
            .get(index)
            .filter(|r| r.action == Some(true))
        else {
            return;
        };
        (
            shown.recipe_ids[index].clone(),
            view.clone(),
            viewer.groups[selected].category,
            viewer.transferred.clone(),
        )
    };
    let max = host.modifiers().shift();
    // The Mekanism packet describes a solved mapping of machine input slots. Use it
    // only when every slot has exactly one plain item and this is the machine's menu.
    let machine = host
        .local_player()
        .and_then(|p| p.container_menu(host))
        .and_then(|menu| menu.kind(host))
        .flatten();
    if !max
        && machine
            .as_deref()
            .is_some_and(|id| matches!(category.name(), Name::Item(station) if id == station))
        && category
            .recipe_type()
            .is_some_and(|kind| kind.starts_with("mekanism:"))
        && !view.slots.is_empty()
        && view.extra_inputs.is_empty()
        && view.fluid_inputs.is_empty()
        && let Some(result_state) = view
            .slots
            .iter()
            .enumerate()
            .map(|(slot, candidates)| {
                let [stack] = candidates.as_slice() else {
                    return None;
                };
                if !stack.components.is_empty() {
                    return None;
                }
                Some((
                    slot as i32,
                    mod_api::Identifier::parse(stack.item.id(host)?)
                        .reported("recipe transfer item id")?,
                    i32::try_from(stack.count).reported("recipe transfer item count")?,
                ))
            })
            .collect::<Option<Vec<_>>>()
        && let Some(channel) = mekanism_network::to_server::misc::transfer_recipe_channel()
    {
        transfer::request(
            |transfer_id| {
                channel
                    .send(
                        host,
                        &mekanism_network::to_server::misc::TransferRecipe {
                            result_state,
                            transfer_id,
                        },
                    )
                    .reported("send recipe transfer")
                    .is_some()
            },
            Box::new(move |success| {
                if success {
                    completion.store(true, std::sync::atomic::Ordering::Release);
                }
            }),
        );
    } else {
        host.transfer_recipe_id(&id, max);
    }
}

/// Apply a successful packet reply on the client thread if its page is still visible.
pub fn viewer_tick(host: &mut dyn ClientHost) {
    if lock(&VIEWER)
        .transferred
        .swap(false, std::sync::atomic::Ordering::Acquire)
    {
        close_viewer_page(host);
    }
}

fn close_viewer_page(host: &mut dyn ClientHost) {
    {
        let mut viewer = lock(&VIEWER);
        viewer.shown = None;
        viewer.selected = None;
        viewer.groups.clear();
        viewer.transferred = Default::default();
    }
    host.panel_recipes("mekanism", None);
}

pub fn panel_event(host: &mut dyn ClientHost, mod_id: &str, event: &PanelEvent) {
    if mod_id != "mekanism" {
        return;
    }
    match event {
        PanelEvent::Clicked { index, right } => {
            let item = lock(&VIEWER).items.get(*index as usize).copied();
            if let Some(item) = item {
                browse(host, item, *right);
            }
        }
        PanelEvent::Key { key, stack } if key == "key.keyboard.r" || key == "key.keyboard.u" => {
            browse(host, stack.item, key == "key.keyboard.u")
        }
        PanelEvent::SlotClicked {
            stack: Some(stack),
            right,
            ..
        } => browse(host, stack.item, *right),
        PanelEvent::Search(query) => panel_items(host, query),
        PanelEvent::Tab(tab) => {
            let selected = lock(&VIEWER).selected;
            if selected.is_some() {
                show_group(host, selected, *tab as usize);
            }
        }
        PanelEvent::Action(index) => page_action(host, *index as usize),
        PanelEvent::Back => {
            let chooser = {
                let viewer = lock(&VIEWER);
                viewer.selected.is_some() && viewer.groups.len() > 1
            };
            if chooser {
                show_group(host, None, 0)
            } else {
                close_viewer_page(host)
            }
        }
        PanelEvent::Dropped { stack, x, y } => {
            mekanism_screens::screen::registry::with_open_screen(|screen| {
                let frame = screen.frame();
                if let Some(window) = ghost::covering_window(
                    screen.elements_mut().windows_mut(),
                    frame,
                    [x.floor() as i32, y.floor() as i32],
                ) {
                    ghost::drop_on(window, host, frame, stack, *x, *y);
                } else {
                    ghost::drop_on(screen.root_mut(), host, frame, stack, *x, *y);
                }
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_registration::fluid::{
        DEFAULT_FLOWING_TEXTURE, DEFAULT_OVERLAY_TEXTURE, DEFAULT_STILL_TEXTURE,
    };

    #[test]
    fn loaded_separator_page_shows_water_hydrogen_and_oxygen() {
        use mod_api::prelude::BlockStatesHost;
        struct FluidTags(mod_api::testing::FakeRecipes);
        impl mod_api::Host for FluidTags {}
        mod_api::impl_host_areas!(FluidTags, except(recipes));
        impl mod_api::prelude::RecipesHost for FluidTags {
            fn recipe_fluid_ingredient(
                &self,
                json: &str,
            ) -> Result<Option<mod_api::SizedFluidIngredient>, mod_api::RecipeJsonError>
            {
                let value = serde_json::from_str(json)
                    .map_err(|_| mod_api::RecipeJsonError::InvalidJson)?;
                Ok(mod_api::SizedFluidIngredient::from_json(&value, &self.0))
            }
        }
        let mut host = mod_api::testing::FakeHost::new();
        host.registries.resolve_fluids(["minecraft:water"]).unwrap();
        crate::test_items::resolve(&mut host);
        // datagen/generated/mekanism/data/mekanism/recipe/separator/water.json:2–16
        let id = "mekanism:separator/water";
        host.recipes.fluid_tag("minecraft:water", ["minecraft:water"]).recipe("mekanism:separating",id,r##"{
            "type":"mekanism:separating","experience":1.00000005E-4,
            "input":{"amount":2,"ingredient":"#minecraft:water"},
            "output":{"left":{"amount":2,"id":"mekanism:hydrogen"},"right":{"amount":1,"id":"mekanism:oxygen"}}
        }"##);
        let tags = FluidTags(host.recipes.clone());
        let context = mekanism_recipes::HostContext::new(&tags);
        let entries = page::loaded_entries(&host, &context, &table::SEPARATING, &|_| {
            Some(Box::new(
                mekanism_api::chemical::decode_basic_chemical_json(
                    &serde_json::json!({"icon":"mekanism:mek_liquid/liquid","tint":-1}),
                )
                .unwrap(),
            ))
        });
        let shown = page::category_page(&host, &table::SEPARATING, "Separator", entries, 0);
        assert_eq!(shown.recipe_ids, [id]);
        let view = &shown.page.recipes[0];
        assert_eq!(
            view.fluid_inputs,
            [mod_api::FluidStack::new(
                host.fluid_key("minecraft:water").unwrap(),
                2
            )]
        );
        assert_eq!(view.extra_outputs.len(), 2);
        for (well, (id, amount)) in view
            .extra_outputs
            .iter()
            .zip([("mekanism:hydrogen", 2), ("mekanism:oxygen", 1)])
        {
            assert_eq!((well.amount, well.unit.as_str()), (amount, "mB"));
            assert_eq!(
                well.tooltip,
                [mekanism_api::chemical::translated_name(
                    &mod_api::Identifier::parse(id).unwrap()
                )]
            );
        }
    }

    /// `FluidDeferredRegister.java:58-62` and `MekanismFluids.java:54-64`: a chemical draws
    /// Mekanism's liquid sprites, steam its own pair, heavy water vanilla water's, and every fluid
    /// overlays as water does (`FluidDeferredRegister.OVERLAY`). The models are one per declared
    /// fluid, in the table's order.
    #[test]
    fn every_fluid_registers_its_own_sprites() {
        let models: Vec<FluidModel> = crate::fluids::all().iter().map(fluid_model).collect();
        let by_fluid = |id: &str| {
            models
                .iter()
                .find(|model| model.fluid == id)
                .unwrap_or_else(|| panic!("{id} has a model"))
        };
        let hydrogen = by_fluid("mekanism:hydrogen");
        assert_eq!(hydrogen.still.as_deref(), Some(DEFAULT_STILL_TEXTURE));
        assert_eq!(hydrogen.flowing.as_deref(), Some(DEFAULT_FLOWING_TEXTURE));
        assert_eq!(hydrogen.overlay.as_deref(), Some(DEFAULT_OVERLAY_TEXTURE));
        let steam = by_fluid("mekanism:steam");
        assert_eq!(steam.still.as_deref(), Some("mekanism:mek_liquid/steam"));
        assert_eq!(
            steam.flowing.as_deref(),
            Some("mekanism:mek_liquid/steam_flow"),
            "`MekanismFluids.java:58-59` gives steam its own pair"
        );
        let heavy_water = by_fluid("mekanism:heavy_water");
        assert_eq!(
            heavy_water.still.as_deref(),
            Some("minecraft:block/water_still"),
            "`MekanismFluids.java:60-62`: vanilla water's sprites, tinted"
        );
        assert_eq!(
            heavy_water.flowing.as_deref(),
            Some("minecraft:block/water_flow")
        );
        assert_eq!(models.len(), crate::fluids::all().len());
    }

    #[test]
    fn each_gear_starts_its_own_sound() {
        assert_eq!(sound_slot(GearType::Jetpack), SoundSlot::Jetpack);
        assert_eq!(sound_slot(GearType::ScubaMask), SoundSlot::ScubaMask);
        assert_eq!(
            sound_slot(GearType::GravitationalModulator),
            SoundSlot::GravitationalModulator
        );
        // The three slots are the three gear sounds, not the flamethrower's: Mekanism registers
        // them as `item.jetpack`, `item.scuba_mask` and `item.gravitational_modulation_unit`
        // (`MekanismSounds.java:46-48`).
        assert_eq!(
            sound_slot(GearType::Jetpack).sound_event(),
            "mekanism:item.jetpack"
        );
        assert_eq!(
            sound_slot(GearType::ScubaMask).sound_event(),
            "mekanism:item.scuba_mask"
        );
        assert_eq!(
            sound_slot(GearType::GravitationalModulator).sound_event(),
            "mekanism:item.gravitational_modulation_unit"
        );
    }

    #[test]
    fn clearing_one_players_sounds_leaves_the_others() {
        let mine = 0xC1_u128;
        let theirs = 0xC2_u128;
        {
            let mut sounds = lock(sounds());
            sounds.start(mine, SoundSlot::Jetpack, true, Some([0.0, 64.0, 0.0]), 60);
            sounds.start(theirs, SoundSlot::Jetpack, true, Some([1.0, 64.0, 0.0]), 60);
        }
        clear_player_sounds_for(mine);
        let sounds = lock(sounds());
        assert!(sounds.get(mine, SoundSlot::Jetpack).is_none());
        assert!(sounds.get(theirs, SoundSlot::Jetpack).is_some());
    }
}
