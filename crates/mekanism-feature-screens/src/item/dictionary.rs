// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiDictionary` (113 lines): the dictionary item's screen, which lists the tags of whatever the
//! player put in its slot.
//!
//! The panel is five pixels taller than a vanilla one, its title one pixel up and its inventory
//! label two up (`GuiDictionary.java:29-35`). The elements:
//!
//! | Element | Place |
//! |---|---|
//! | the target's slot | `(5, 5)`, 18 by 18, hovered |
//! | the tag list (`GuiTextScrollList`) | `(7, 29)`, 162 by 42 |
//! | the target (`GuiDictionaryTarget`) | `(6, 6)`, 16 by 16 |
//! | the tag-type drop-down | `(113, 73)`, 56 wide |
//!
//! and its foreground is the title (moved right of the target when there is one), the inventory
//! label and the right-aligned "tag type" line ending `imageWidth - 113 - 5` pixels short of the
//! panel's edge (`:56-63`).
//!
//! Two behaviours are this screen's: a shift-click on an empty target takes the hovered slot's item
//! as the target (`:66-80`), and changing the tag type refills the list (`:40-54`).

use std::sync::{Arc, Mutex, MutexGuard};

use mekanism_gui::element::{
    ClickEvent, DragEvent, DrawCtx, Element, ElementState, InputCtx, LEFT_BUTTON, ScrollEvent,
    UI_BUTTON_CLICK,
};
use mekanism_gui::geometry::{Rect, TextAlignment};
use mekanism_gui::scroll::lists::TextScrollList;
use mekanism_gui::slot::{GuiSlot, SlotType};
use mekanism_gui::text::{TEXT_TITLE, draw_scrolling_string};
use mekanism_gui::widgets::controls::{Dropdown, DropdownOption};
use mekanism_menus::container_type::ids::DICTIONARY;
use mekanism_menus::item::DICTIONARY_OFFSETS;
use mekanism_screens::screen::registry::{ElementSources, ScreenCatalog, ScreenKind};
use mekanism_screens::screen::{Blueprint, MekanismScreen};
use mod_api::{ClientHost, MenusRegistrar, SoundPlay, Text};

use crate::frames::feature_screen;
use crate::lang;
use crate::parts::dictionary_target::{DictionaryTarget, TargetStack, reconciled_tag_type};

/// The drop-down's x (`GuiDictionary.DROPDOWN_X`).
pub const DROPDOWN_X: i32 = 113;

/// The tag types the dictionary can list, in `GuiDictionary.DictionaryTagType`'s declaration order
/// (`:82-93`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DictionaryTagType {
    /// Item tags.
    Item,
    /// Block tags.
    Block,
    /// Block-entity type tags.
    BlockEntityType,
    /// Fluid tags.
    Fluid,
    /// Entity-type tags.
    EntityType,
    /// Attribute tags.
    Attribute,
    /// Potion tags.
    Potion,
    /// Mob-effect tags.
    MobEffect,
    /// Enchantment tags.
    Enchantment,
    /// Chemical tags (Mekanism's own registry).
    Chemical,
}

impl DictionaryTagType {
    /// Every type, in declaration order.
    pub const ALL: [Self; 10] = [
        Self::Item,
        Self::Block,
        Self::BlockEntityType,
        Self::Fluid,
        Self::EntityType,
        Self::Attribute,
        Self::Potion,
        Self::MobEffect,
        Self::Enchantment,
        Self::Chemical,
    ];

    /// The canonical registry identifier each tag type reads, in `BuiltInRegistries`/`Registries`.
    pub const fn registry_id(self) -> &'static str {
        match self {
            Self::Item => "minecraft:item",
            Self::Block => "minecraft:block",
            Self::BlockEntityType => "minecraft:block_entity_type",
            Self::Fluid => "minecraft:fluid",
            Self::EntityType => "minecraft:entity_type",
            Self::Attribute => "minecraft:attribute",
            Self::Potion => "minecraft:potion",
            Self::MobEffect => "minecraft:mob_effect",
            Self::Enchantment => "minecraft:enchantment",
            Self::Chemical => "mekanism:chemical",
        }
    }

    /// The type's short name (`getShortName`): `MekanismLang.DICTIONARY_*`.
    pub const fn name_key(self) -> &'static str {
        match self {
            Self::Item => lang::DICTIONARY_ITEM,
            Self::Block => lang::DICTIONARY_BLOCK,
            Self::BlockEntityType => lang::DICTIONARY_BLOCK_ENTITY_TYPE,
            Self::Fluid => lang::DICTIONARY_FLUID,
            Self::EntityType => lang::DICTIONARY_ENTITY_TYPE,
            Self::Attribute => lang::DICTIONARY_ATTRIBUTE,
            Self::Potion => lang::DICTIONARY_POTION,
            Self::MobEffect => lang::DICTIONARY_MOB_EFFECT,
            Self::Enchantment => lang::DICTIONARY_ENCHANTMENT,
            Self::Chemical => lang::DICTIONARY_CHEMICAL,
        }
    }

    /// The type's tooltip (`getTooltip`): `MekanismLang.DICTIONARY_*_DESC`.
    pub const fn tooltip_key(self) -> &'static str {
        match self {
            Self::Item => lang::DICTIONARY_ITEM_DESC,
            Self::Block => lang::DICTIONARY_BLOCK_DESC,
            Self::BlockEntityType => lang::DICTIONARY_BLOCK_ENTITY_TYPE_DESC,
            Self::Fluid => lang::DICTIONARY_FLUID_DESC,
            Self::EntityType => lang::DICTIONARY_ENTITY_TYPE_DESC,
            Self::Attribute => lang::DICTIONARY_ATTRIBUTE_DESC,
            Self::Potion => lang::DICTIONARY_POTION_DESC,
            Self::MobEffect => lang::DICTIONARY_MOB_EFFECT_DESC,
            Self::Enchantment => lang::DICTIONARY_ENCHANTMENT_DESC,
            Self::Chemical => lang::DICTIONARY_CHEMICAL_DESC,
        }
    }
}

impl DropdownOption for DictionaryTagType {
    fn short_name(&self) -> Text {
        Text::translate(self.name_key(), Vec::new())
    }

    fn tooltip(&self) -> Vec<Text> {
        vec![Text::translate(self.tooltip_key(), Vec::new())]
    }
}

/// Result of resolving tags for one [`DictionaryTagType`] against a host registry.
///
/// Distinguishes an authoritative empty tag list from an unavailable tag table (B10: Sunrise does
/// not expose arbitrary tag identity enumeration for every registry, such as `minecraft:attribute`
/// and `minecraft:mob_effect`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagScan {
    /// Authoritative tag table was readable; contains unique tag ids (empty means genuinely
    /// untagged).
    Resolved(Vec<String>),
    /// Authoritative tag enumeration is unavailable on this host for `registry` (B10).
    Unavailable {
        /// Canonical registry identifier whose tags could not be enumerated.
        registry: &'static str,
    },
}

impl TagScan {
    /// Whether an authoritative tag list was resolved (including genuinely empty).
    pub const fn is_resolved(&self) -> bool {
        matches!(self, Self::Resolved(_))
    }

    /// Whether authoritative tag enumeration was unavailable (B10).
    pub const fn is_unavailable(&self) -> bool {
        matches!(self, Self::Unavailable { .. })
    }

    /// The resolved tag ids, or an empty slice when unavailable.
    pub fn tags(&self) -> &[String] {
        match self {
            Self::Resolved(tags) => tags.as_slice(),
            Self::Unavailable { .. } => &[],
        }
    }
}

/// Resolved tag categories for one dictionary target (`GuiDictionaryTarget.setTargetSlot`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TargetInspection {
    /// Applicable categories in [`DictionaryTagType::ALL`] declaration order.
    pub by_type: Vec<(DictionaryTagType, TagScan)>,
}

impl TargetInspection {
    /// An empty inspection (no target or no applicable categories).
    pub const fn empty() -> Self {
        Self {
            by_type: Vec::new(),
        }
    }

    /// Records `scan` for `type_`, replacing any prior entry for that type.
    pub fn insert(&mut self, type_: DictionaryTagType, scan: TagScan) {
        if let Some((_, existing)) = self.by_type.iter_mut().find(|(kind, _)| *kind == type_) {
            *existing = scan;
        } else {
            self.by_type.push((type_, scan));
        }
    }

    /// The tag types applicable to the target, in Java `EnumMap` declaration order.
    pub fn supported_types(&self) -> Vec<DictionaryTagType> {
        DictionaryTagType::ALL
            .into_iter()
            .filter(|type_| self.by_type.iter().any(|(kind, _)| kind == type_))
            .collect()
    }

    /// The scan outcome for `type_`, if that category applies to this target.
    pub fn scan(&self, type_: DictionaryTagType) -> Option<&TagScan> {
        self.by_type
            .iter()
            .find(|(kind, _)| *kind == type_)
            .map(|(_, scan)| scan)
    }

    /// The resolved tags for `type_`, or empty if absent or unavailable.
    pub fn tags(&self, type_: DictionaryTagType) -> Vec<String> {
        self.scan(type_)
            .map(|scan| scan.tags().to_vec())
            .unwrap_or_default()
    }

    /// Every applicable category whose registry tags were unavailable (B10).
    pub fn unavailable_registries(&self) -> Vec<(DictionaryTagType, &'static str)> {
        self.by_type
            .iter()
            .filter_map(|(kind, scan)| match scan {
                TagScan::Unavailable { registry } => Some((*kind, *registry)),
                TagScan::Resolved(_) => None,
            })
            .collect()
    }
}

/// Resolves the tags of a dictionary target against the live client host
/// (`GuiDictionaryTarget.setTargetSlot`, `GuiDictionaryTarget.java:124-209`).
pub trait DictionaryResolver: Send + Sync {
    /// Inspects `target` using `host`'s authoritative synced registries and tags.
    fn inspect(&self, host: &dyn ClientHost, target: &TargetStack) -> TargetInspection;
}

/// Where each element of the dictionary's screen goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DictionaryGeometry {
    /// The panel's width.
    pub image_width: i32,
}

impl DictionaryGeometry {
    /// The geometry of a panel `image_width` wide.
    pub const fn new(image_width: i32) -> Self {
        Self { image_width }
    }

    /// The target's slot: `(5, 5)`, 18 by 18.
    pub const fn target_slot(&self) -> Rect {
        Rect::new(5, 5, 18, 18)
    }

    /// The tag list: `(7, 29)`, 162 by 42.
    pub const fn tag_list(&self) -> Rect {
        Rect::new(7, 29, 162, 42)
    }

    /// The target: `(6, 6)`, 16 by 16.
    pub const fn target(&self) -> Rect {
        Rect::new(6, 6, 16, 16)
    }

    /// The tag-type drop-down: `(113, 73)`, 56 wide.
    pub const fn tag_type_dropdown(&self) -> Rect {
        Rect::new(DROPDOWN_X, 73, 56, 12)
    }

    /// How far the "tag type" line stops short of the panel's right edge:
    /// `imageWidth - DROPDOWN_X - 5`.
    pub fn tag_type_pad(&self) -> i32 {
        self.image_width - DROPDOWN_X - 5
    }
}

/// What the dictionary's screen reads: the tags of its target for a tag type.
pub trait DictionaryTags: Send + Sync {
    /// The target the dictionary is naming, if any.
    fn target(&self) -> Option<TargetStack>;

    /// The tag ids the target has for `type_` (`GuiDictionaryTarget.getTags`).
    fn tags(&self, type_: DictionaryTagType) -> Vec<String>;

    /// The tag types the target supports, which decides whether the chosen type is valid.
    fn supported_types(&self) -> Vec<DictionaryTagType>;
}

/// The blueprint of `GuiDictionary` (`GuiDictionary.java:31-36`, `DictionaryContainer.java:17-19`):
/// 176×171, player inventory five pixels below vanilla (`[8, 89]`), title at `[8, 5]`, inventory
/// label at `[8, 75]`.
pub fn dictionary_blueprint() -> Blueprint {
    let mut blueprint = feature_screen(DICTIONARY)
        .expect("mekanism:dictionary is declared in FEATURE_SCREENS")
        .blueprint();
    blueprint.inventory = Some([DICTIONARY_OFFSETS.x, DICTIONARY_OFFSETS.y]);
    blueprint
}

/// Live state shared between the dictionary's target, tag list, dropdown and controller.
struct DictionaryViewState {
    target: Option<TargetStack>,
    current_type: DictionaryTagType,
    inspection: TargetInspection,
    /// Fallback static provider for [`add_dictionary`] callers without a live resolver.
    static_tags: Option<Arc<dyn DictionaryTags>>,
    revision: u64,
}

impl DictionaryViewState {
    fn new_static(tags: Arc<dyn DictionaryTags>) -> Self {
        let target = tags.target();
        let current_type = tag_type_after_change(DictionaryTagType::Item, &*tags);
        Self {
            target,
            current_type,
            inspection: TargetInspection::empty(),
            static_tags: Some(tags),
            revision: 1,
        }
    }

    fn new_live() -> Self {
        Self {
            target: None,
            current_type: DictionaryTagType::Item,
            inspection: TargetInspection::empty(),
            static_tags: None,
            revision: 1,
        }
    }

    fn current_tags(&self) -> Vec<String> {
        if let Some(static_tags) = &self.static_tags {
            static_tags.tags(self.current_type)
        } else {
            self.inspection.tags(self.current_type)
        }
    }

    fn set_type(&mut self, type_: DictionaryTagType) {
        if self.current_type != type_ {
            self.current_type = type_;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn apply_target(&mut self, target: Option<TargetStack>, inspection: TargetInspection) {
        self.target = target;
        let supported = inspection.supported_types();
        self.current_type = reconciled_tag_type(self.current_type, &supported);
        self.inspection = inspection;
        self.revision = self.revision.wrapping_add(1);
    }
}

fn lock_state(state: &Mutex<DictionaryViewState>) -> MutexGuard<'_, DictionaryViewState> {
    state.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Handle to inspect or drive a mounted live dictionary screen (ghost drops, slot shift-clicks,
/// and unit tests).
#[derive(Clone)]
pub struct DictionaryController {
    state: Arc<Mutex<DictionaryViewState>>,
    resolver: Arc<dyn DictionaryResolver>,
}

impl DictionaryController {
    /// Sets or clears the target slot (`GuiDictionaryTarget.setTargetSlot`).
    pub fn set_target_slot(&self, host: &dyn ClientHost, target: Option<TargetStack>) {
        let normalized = target.map(normalize_target);
        let inspection = match &normalized {
            Some(target) => self.resolver.inspect(host, target),
            None => TargetInspection::empty(),
        };
        lock_state(&self.state).apply_target(normalized, inspection);
    }

    /// Selects a tag type in the drop-down and refreshes the tag list (`GuiDictionary.java:51-54`).
    pub fn select_type(&self, type_: DictionaryTagType) {
        lock_state(&self.state).set_type(type_);
    }

    /// The currently selected tag type.
    pub fn current_type(&self) -> DictionaryTagType {
        lock_state(&self.state).current_type
    }

    /// The currently displayed target, if any.
    pub fn target(&self) -> Option<TargetStack> {
        lock_state(&self.state).target.clone()
    }

    /// The tag rows currently shown in the scroll list.
    pub fn displayed_tags(&self) -> Vec<String> {
        lock_state(&self.state).current_tags()
    }

    /// The full inspection result for the current target.
    pub fn inspection(&self) -> TargetInspection {
        lock_state(&self.state).inspection.clone()
    }
}

/// `GuiDictionaryTarget.java:133`: `ItemStack stack = itemStack.copyWithCount(1)`.
fn normalize_target(target: TargetStack) -> TargetStack {
    match target {
        TargetStack::Item(mut stack) => {
            if let Err(error) = stack.set_count(1) {
                log::warn!("dictionary target count normalization refused: {error:?}");
            }
            TargetStack::Item(stack)
        }
        other => other,
    }
}

/// Wraps [`TextScrollList`] so it refreshes its rows whenever the shared dictionary state changes.
struct LiveDictionaryList {
    list: TextScrollList,
    state: Arc<Mutex<DictionaryViewState>>,
    last_revision: u64,
}

impl LiveDictionaryList {
    fn new(rect: Rect, state: Arc<Mutex<DictionaryViewState>>) -> Self {
        let mut list = TextScrollList::new(rect.x, rect.y, rect.width, rect.height);
        let (rows, revision) = {
            let guard = lock_state(&state);
            (guard.current_tags(), guard.revision)
        };
        list.set_text(Some(rows));
        Self {
            list,
            state,
            last_revision: revision,
        }
    }

    fn sync(&mut self) {
        let (revision, rows) = {
            let guard = lock_state(&self.state);
            if guard.revision == self.last_revision {
                return;
            }
            (guard.revision, guard.current_tags())
        };
        self.list.set_text(Some(rows));
        self.last_revision = revision;
    }
}

impl Element for LiveDictionaryList {
    fn state(&self) -> &ElementState {
        self.list.state()
    }

    fn state_mut(&mut self) -> &mut ElementState {
        self.list.state_mut()
    }

    fn element_type(&self) -> &'static str {
        self.list.element_type()
    }

    fn viewport(&self) -> Option<Rect> {
        self.list.viewport()
    }

    fn hit_test_panel(&self, point: [i32; 2]) -> bool {
        self.list.hit_test_panel(point)
    }

    fn has_persistent_data(&self) -> bool {
        self.list.has_persistent_data()
    }

    fn tick(&mut self) {
        self.sync();
        self.list.tick();
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        self.sync();
        self.list.render_background_overlay(ctx);
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        self.sync();
        self.list.render_foreground(ctx);
    }

    fn mouse_clicked(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        self.sync();
        self.list.mouse_clicked(ctx, click)
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.list.on_click(ctx, click);
    }

    fn mouse_dragged(&mut self, ctx: &mut InputCtx<'_>, drag: &DragEvent) -> bool {
        self.list.mouse_dragged(ctx, drag)
    }

    fn mouse_released(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        self.list.mouse_released(ctx, click)
    }

    fn mouse_scrolled(&mut self, ctx: &mut InputCtx<'_>, scroll: &ScrollEvent) -> bool {
        self.list.mouse_scrolled(ctx, scroll)
    }
}

/// Interactive wrapper over [`DictionaryTarget`] that reads carried items on click, clears on
/// shift-click (`GuiDictionaryTarget.java:107-118`), and accepts shift-clicks on player inventory
/// slots when empty (`GuiDictionary.java:69-81`).
struct LiveDictionaryTarget {
    inner: DictionaryTarget,
    state: Arc<Mutex<DictionaryViewState>>,
    resolver: Option<Arc<dyn DictionaryResolver>>,
    last_revision: u64,
}

impl LiveDictionaryTarget {
    fn new(
        state: Arc<Mutex<DictionaryViewState>>,
        resolver: Option<Arc<dyn DictionaryResolver>>,
    ) -> Self {
        let mut inner = DictionaryTarget::new();
        let (target, revision) = {
            let guard = lock_state(&state);
            (guard.target.clone(), guard.revision)
        };
        inner.set_target(target);
        inner.state_mut().active = true;
        inner.state_mut().click_sound = Some(UI_BUTTON_CLICK);
        Self {
            inner,
            state,
            resolver,
            last_revision: revision,
        }
    }

    fn sync(&mut self) {
        let (revision, target) = {
            let guard = lock_state(&self.state);
            if guard.revision == self.last_revision {
                return;
            }
            (guard.revision, guard.target.clone())
        };
        self.inner.set_target(target);
        self.inner.state_mut().active = true;
        self.last_revision = revision;
    }

    fn set_slot(&mut self, host: &mut dyn ClientHost, target: Option<TargetStack>) {
        let Some(resolver) = &self.resolver else {
            return;
        };
        let normalized = target.map(normalize_target);
        let inspection = match &normalized {
            Some(target) => resolver.inspect(host, target),
            None => TargetInspection::empty(),
        };
        lock_state(&self.state).apply_target(normalized, inspection);
        self.sync();
        // `GuiDictionaryTarget.java:208`: `playClickSound(BUTTON_CLICK_SOUND)`.
        if host
            .play_local_sound(&SoundPlay::ui(UI_BUTTON_CLICK), 0)
            .is_none()
        {
            log::debug!("mekanism: dictionary target click sound unavailable");
        }
    }
}

/// Maps a panel click inside `DictionaryContainer`'s player inventory (`[8, 89]` and hotbar
/// `[8, 147]`) to its 0..36 menu slot index (`DictionaryContainer.java:17-19`).
fn player_inventory_menu_slot_at(point: [i32; 2]) -> Option<usize> {
    let [x, y] = point;
    let inv_x = DICTIONARY_OFFSETS.x;
    let inv_y = DICTIONARY_OFFSETS.y;
    let col = (x - inv_x).div_euclid(18);
    let local_x = (x - inv_x).rem_euclid(18);
    if !(0..9).contains(&col) || local_x >= 16 {
        return None;
    }
    if y >= inv_y && y < inv_y + 3 * 18 {
        let row = (y - inv_y) / 18;
        let local_y = (y - inv_y) % 18;
        if local_y < 16 {
            return Some((row * 9 + col) as usize);
        }
    }
    let hotbar_y = inv_y + 58;
    if y >= hotbar_y && y < hotbar_y + 16 {
        return Some((27 + col) as usize);
    }
    None
}

impl Element for LiveDictionaryTarget {
    fn state(&self) -> &ElementState {
        self.inner.state()
    }

    fn state_mut(&mut self) -> &mut ElementState {
        self.inner.state_mut()
    }

    fn element_type(&self) -> &'static str {
        self.inner.element_type()
    }

    fn tick(&mut self) {
        self.sync();
        self.inner.tick();
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        self.sync();
        self.inner.render_widget(ctx);
    }

    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        self.sync();
        self.inner.update_tooltip(mouse);
    }

    fn mouse_clicked(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        self.sync();
        if self.resolver.is_none() {
            return false;
        }
        // `GuiDictionaryTarget.onClick` (`GuiDictionaryTarget.java:107-118`).
        if self.rect().contains(click.x, click.y) {
            if click.has_shift_down() {
                if self.inner.has_target() {
                    self.set_slot(ctx.host, None);
                }
            } else if let Some(stack) = ctx
                .host
                .local_player()
                .and_then(|player| player.container_menu(ctx.host))
                .and_then(|menu| menu.carried(ctx.host))
                .flatten()
            {
                self.set_slot(ctx.host, Some(TargetStack::Item(stack)));
            }
            return true;
        }
        // `GuiDictionary.mouseClicked` (`GuiDictionary.java:69-81`): shift-left-click an inventory
        // slot while the target is empty to inspect that slot's item.
        if click.button == LEFT_BUTTON
            && click.has_shift_down()
            && !self.inner.has_target()
            && let Some(slot_index) = player_inventory_menu_slot_at([click.x, click.y])
            && let Some(stack) = ctx
                .host
                .local_player()
                .and_then(|player| player.container_menu(ctx.host))
                .and_then(|menu| menu.slot(ctx.host, slot_index))
                .flatten()
        {
            self.set_slot(ctx.host, Some(TargetStack::Item(stack)));
            return true;
        }
        false
    }
}

/// Draws the right-aligned "Tag Type" label (`GuiDictionary.java:64`, `GuiMekanism.java:299-303`).
struct DictionaryTagTypeLabel {
    state: ElementState,
    geometry: DictionaryGeometry,
    inventory_label_x: i32,
    inventory_label_y: i32,
}

impl DictionaryTagTypeLabel {
    fn new(geometry: DictionaryGeometry, inventory_label: [i32; 2]) -> Self {
        let mut state = ElementState::new(Rect::new(0, 0, geometry.image_width, 0));
        state.active = false;
        Self {
            state,
            geometry,
            inventory_label_x: inventory_label[0],
            inventory_label_y: inventory_label[1],
        }
    }
}

impl Element for DictionaryTagTypeLabel {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "dictionary_tag_type_label"
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        // `GuiMekanism.renderInventoryTextAndOther`: right-aligned from `inventoryLabelX + 50`
        // stopping `tag_type_pad()` pixels before the panel's right edge.
        let right_start = self.inventory_label_x + 50;
        let width = self.geometry.image_width - right_start - self.geometry.tag_type_pad();
        let label = Text::translate(lang::DICTIONARY_TAG_TYPE, Vec::new());
        draw_scrolling_string(
            ctx.draw,
            &label,
            right_start,
            self.inventory_label_y,
            TextAlignment::Right,
            TEXT_TITLE,
            width,
            6,
            false,
            ctx.frame.time_opened_ms,
        );
    }
}

/// Adds the dictionary's elements: the target's slot, the tag list, the target and the drop-down.
///
/// The list's rows follow [`DictionaryTags::tags`] and changing the drop-down updates the list.
pub fn add_dictionary(screen: &mut MekanismScreen, tags: Arc<dyn DictionaryTags>) {
    let state = Arc::new(Mutex::new(DictionaryViewState::new_static(tags)));
    mount_elements(screen, state, None);
}

/// Adds the live interactive dictionary elements backed by `resolver` (`GuiDictionary.java:39-81`).
pub fn add_live_dictionary(
    screen: &mut MekanismScreen,
    resolver: Arc<dyn DictionaryResolver>,
) -> DictionaryController {
    let state = Arc::new(Mutex::new(DictionaryViewState::new_live()));
    mount_elements(screen, Arc::clone(&state), Some(Arc::clone(&resolver)));
    DictionaryController { state, resolver }
}

fn mount_elements(
    screen: &mut MekanismScreen,
    state: Arc<Mutex<DictionaryViewState>>,
    resolver: Option<Arc<dyn DictionaryResolver>>,
) {
    let geometry = DictionaryGeometry::new(screen.frame().image_width);
    let inventory_label = screen.blueprint().inventory_label;
    let has_target = lock_state(&state).target.is_some();
    screen.root_mut().text_mut().title_label[0] = title_left(has_target, geometry);

    let slot = geometry.target_slot();
    screen.add_element(Box::new(
        GuiSlot::new(SlotType::Normal, slot.x, slot.y).set_render_hover(true),
    ));
    let list = geometry.tag_list();
    screen.add_element(Box::new(LiveDictionaryList::new(list, Arc::clone(&state))));
    screen.add_element(Box::new(LiveDictionaryTarget::new(
        Arc::clone(&state),
        resolver,
    )));
    let dropdown = geometry.tag_type_dropdown();
    let current_state = Arc::clone(&state);
    let select_state = Arc::clone(&state);
    screen.add_element(Box::new(Dropdown::new(
        dropdown.x,
        dropdown.y,
        dropdown.width,
        DictionaryTagType::ALL.to_vec(),
        move || lock_state(&current_state).current_type,
        move |selected: DictionaryTagType| {
            lock_state(&select_state).set_type(selected);
        },
    )));
    screen.add_element(Box::new(DictionaryTagTypeLabel::new(
        geometry,
        inventory_label,
    )));
}

/// The [`ScreenKind`] for `mekanism:dictionary` with live elements backed by `resolver`.
pub fn dictionary_screen_kind(resolver: Arc<dyn DictionaryResolver>) -> ScreenKind {
    ScreenKind::new(DICTIONARY, dictionary_blueprint()).with_elements(Arc::new(
        move |screen: &mut MekanismScreen, _sources: &ElementSources| {
            drop(add_live_dictionary(screen, Arc::clone(&resolver)));
        },
    ))
}

/// Registers the client menu screen for `mekanism:dictionary` (`ClientRegistration`).
pub fn register_screen(
    registrar: &mut dyn MenusRegistrar,
    resolver: Arc<dyn DictionaryResolver>,
) -> Result<(), String> {
    let mut catalog = ScreenCatalog::new();
    catalog.insert(dictionary_screen_kind(resolver));
    catalog.register(registrar)
}

/// The tag types a target supports, seen from the screen: the current type is kept when it is
/// supported, and an unsupported one moves to the first that is
/// ([`crate::parts::dictionary_target::reconciled_tag_type`]).
pub fn tag_type_after_change(
    current: DictionaryTagType,
    tags: &dyn DictionaryTags,
) -> DictionaryTagType {
    reconciled_tag_type(current, &tags.supported_types())
}

/// The dictionary's title's left edge: the target's right edge when there is a target, else the
/// panel's own (`renderTitleTextWithOffset(gui, target.getRelativeRight())`).
pub fn title_left(has_target: bool, geometry: DictionaryGeometry) -> i32 {
    if has_target {
        geometry.target().right()
    } else {
        mekanism_screens::screen::text::TITLE_LABEL_X
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_gui::screen::ScreenFrame;

    #[test]
    fn the_dictionary_places_its_slot_list_target_and_dropdown_where_java_does() {
        let geometry = DictionaryGeometry::new(176);
        assert_eq!(geometry.target_slot(), Rect::new(5, 5, 18, 18));
        assert_eq!(geometry.tag_list(), Rect::new(7, 29, 162, 42));
        // The target sits one pixel into the slot's border, as `GuiDictionaryTarget`'s `(6, 6)`.
        assert_eq!(geometry.target(), Rect::new(6, 6, 16, 16));
        assert_eq!(geometry.tag_type_dropdown(), Rect::new(113, 73, 56, 12));
        // `renderInventoryTextAndOther(..., imageWidth - DROPDOWN_X - 5)` = 58.
        assert_eq!(geometry.tag_type_pad(), 58);
    }

    #[test]
    fn the_tag_types_are_the_ten_java_declares_in_order() {
        // `GuiDictionary.DictionaryTagType`: ITEM, BLOCK, BLOCK_ENTITY_TYPE, FLUID, ENTITY_TYPE,
        // ATTRIBUTE, POTION, MOB_EFFECT, ENCHANTMENT, CHEMICAL.
        assert_eq!(DictionaryTagType::ALL.len(), 10);
        assert_eq!(DictionaryTagType::ALL[0], DictionaryTagType::Item);
        assert_eq!(DictionaryTagType::ALL[1], DictionaryTagType::Block);
        assert_eq!(
            DictionaryTagType::ALL[2],
            DictionaryTagType::BlockEntityType
        );
        assert_eq!(DictionaryTagType::ALL[7], DictionaryTagType::MobEffect);
        assert_eq!(DictionaryTagType::ALL[9], DictionaryTagType::Chemical);
        // Each names a label and a description, both under `dictionary.mekanism`.
        for type_ in DictionaryTagType::ALL {
            assert!(type_.name_key().starts_with("dictionary.mekanism."));
            assert!(type_.tooltip_key().ends_with(".desc"));
        }
    }

    #[test]
    fn the_title_moves_right_of_the_target_once_it_has_one() {
        // `renderTitleTextWithOffset(guiGraphics, target.getRelativeRight())` when a target is set.
        let geometry = DictionaryGeometry::new(176);
        assert_eq!(title_left(false, geometry), 8);
        assert_eq!(title_left(true, geometry), geometry.target().right());
    }

    #[test]
    fn dictionary_blueprint_shifts_player_inventory_five_pixels_down() {
        // `DictionaryContainer.getInventoryYOffset` (`DictionaryContainer.java:17-19`):
        // `BASE_Y_OFFSET + 5` = 89; `GuiDictionary.java:32-35`: height 171, title y 5, inv y 75.
        let blueprint = dictionary_blueprint();
        assert_eq!((blueprint.width, blueprint.height), (176, 171));
        assert_eq!(blueprint.inventory, Some([8, 89]));
        assert_eq!(blueprint.title_label, [8, 5]);
        assert_eq!(blueprint.inventory_label, [8, 75]);
        assert!(blueprint.dynamic_slots);
    }

    #[test]
    fn live_dictionary_reconciles_tag_types_and_records_unavailable_registries() {
        // `GuiDictionary.java:43-54` and B10: reconcile to first supported type, distinguish
        // genuinely untagged (`Resolved([])`) from unavailable (`Unavailable`).
        struct ScriptedResolver;
        impl DictionaryResolver for ScriptedResolver {
            fn inspect(&self, _: &dyn ClientHost, target: &TargetStack) -> TargetInspection {
                let mut report = TargetInspection::empty();
                match target {
                    TargetStack::Fluid { fluid, .. } if fluid == "minecraft:water" => {
                        report.insert(
                            DictionaryTagType::Fluid,
                            TagScan::Resolved(vec!["minecraft:water".to_owned()]),
                        );
                    }
                    TargetStack::Chemical { chemical, .. } if chemical == "mekanism:untagged" => {
                        report.insert(DictionaryTagType::Chemical, TagScan::Resolved(Vec::new()));
                    }
                    TargetStack::Chemical { .. } => {
                        report.insert(
                            DictionaryTagType::Attribute,
                            TagScan::Unavailable {
                                registry: "minecraft:attribute",
                            },
                        );
                    }
                    _ => {}
                }
                report
            }
        }

        let blueprint = dictionary_blueprint();
        let frame = ScreenFrame::new(0, 0, blueprint.width, blueprint.height, 320, 240, 0);
        let mut screen = MekanismScreen::new(
            frame,
            blueprint,
            Text::literal("Dictionary"),
            Text::literal("Inventory"),
        );
        let controller = add_live_dictionary(&mut screen, Arc::new(ScriptedResolver));
        let host = mod_api::testing::FakeHost::new();

        // Setting a fluid target moves the default `Item` selection to `Fluid` and fills the list.
        controller.set_target_slot(
            &host,
            Some(TargetStack::Fluid {
                fluid: "minecraft:water".to_owned(),
                sprite: "minecraft:block/water_still".to_owned(),
                tint: 0xFF3F_76E4,
            }),
        );
        assert_eq!(controller.current_type(), DictionaryTagType::Fluid);
        assert_eq!(controller.displayed_tags(), vec!["minecraft:water"]);

        // An untagged target resolves cleanly to an empty list, distinct from unavailable.
        controller.set_target_slot(
            &host,
            Some(TargetStack::Chemical {
                chemical: "mekanism:untagged".to_owned(),
                sprite: "mekanism:mek_liquid/liquid".to_owned(),
                tint: 0xFFFF_FFFF,
            }),
        );
        assert_eq!(controller.current_type(), DictionaryTagType::Chemical);
        assert_eq!(
            controller.inspection().scan(DictionaryTagType::Chemical),
            Some(&TagScan::Resolved(Vec::new()))
        );
        assert!(controller.displayed_tags().is_empty());

        // B10: an unavailable registry is preserved as `Unavailable`, never fabricated.
        controller.set_target_slot(
            &host,
            Some(TargetStack::Chemical {
                chemical: "mekanism:unknown_attr".to_owned(),
                sprite: "mekanism:mek_liquid/liquid".to_owned(),
                tint: 0xFFFF_FFFF,
            }),
        );
        assert_eq!(
            controller.inspection().unavailable_registries(),
            vec![(DictionaryTagType::Attribute, "minecraft:attribute")]
        );
        assert!(controller.displayed_tags().is_empty());
    }
}
