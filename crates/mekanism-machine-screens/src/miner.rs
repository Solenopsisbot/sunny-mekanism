// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The digital miner's two screens: `GuiDigitalMiner` (122 Java lines) and
//! `GuiDigitalMinerConfig` (164).
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiDigitalMiner` | inner screen (7, 19, 77, 69), three switches at (19, 56), (38, 56) and (57, 56), power bar (157, 39, 47), visuals tab, missing-block slot (64, 21), energy tab, four buttons at (87, 19) and below |
//! | `GuiDigitalMinerConfig` | new-filter button (96, 136, 156, 20), back button (5, 5, 11), inverse switch (10, 115), inverse slot (13, 135), requires-replacement toggle (35, 137, 14), three fields on x 13, and four lines in the left screen |
//!
//! **The miner's status slot.** `new GuiSlot(this, missingStackX, 21)` is drawn above the menu's
//! slots, shows `tile.missingStack` as its validity stack, overrides itself with a check while the
//! miner has everything it needs, and hovers with `MINER_WELL` or `MINER_MISSING_BLOCK`.
//!
//! The config screen's shared filter holder lives in `mekanism_screens::screens`.
//!
//! **The miner's reads are here.** E3b's machine is `mekanism_miner`'s [`DigitalMiner`], which this
//! crate depends on but which has no readout of its own (it has no screen), so [`miner_readout`],
//! [`miner_view`] and [`miner_config_view`] build the three shapes the two screens take from it.
//!
//! The **client half of the same values** is the `*_from_values` family (`wiring round 7`): a
//! screen has no tile, so [`miner_readout_from_values`], [`miner_view_from_values`] and
//! [`miner_config_view_from_values`] read the menu's data slots through the miner's plan
//! (`mekanism_tile::menu_data`), and [`digital_miner_elements`] and
//! [`digital_miner_config_elements`] are the `ScreenElements` builders the core mod's
//! `MachineFamily::elements` hands the screen catalogue. The formulaic assembler's screen is its
//! own module, `crate::assemblicator`.

use std::sync::Arc;

use mekanism_api::energy::EnergyContainer;
use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{HasTextComponent, LangEntry, TextArg};
use mekanism_gui::button::{MekanismImageButton, TranslationButton};
use mekanism_gui::element::ClickEvent;
use mekanism_gui::element::Element;
use mekanism_gui::geometry::Rect;
use mekanism_gui::slot::{GuiSlot, SlotType};
use mekanism_gui::tab::{Tab, TabKind};
use mekanism_gui::text;
use mekanism_gui::text_field::GuiTextField;
use mekanism_gui::widgets::InnerScreen;
use mekanism_gui::widgets::controls::{DigitalSwitch, SwitchType};
use mekanism_inventory::SlotOverlay;
use mekanism_inventory::warning::WarningType;
use mekanism_miner::{DigitalMiner, SearchState};
use mekanism_network::to_server::button::ClickedTileButton;
use mekanism_network::to_server::gui::GuiInteraction;
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::{ElementSources, ScreenElements};
use mekanism_tile::menu_data::{MenuPlan, MenuValues};
use mekanism_tile::prefab::Errors;
use mekanism_util::text::YesNo;
use mekanism_util::text::input_validator::digit_or_negative;
use mekanism_util::text::text_utils::format_int;
use mod_api::{BlockPos, ClientHost, ItemStack, Text};

use crate::readout::{BoolSource, IntSource, LongSource, MachineReadout, menu_values, title_from};

/// `GuiDigitalMiner.EJECT`'s sprite (`switch/eject`).
pub const SWITCH_EJECT: &str = "mekanism:switch/eject";
/// `GuiDigitalMiner.INPUT`'s sprite (`switch/input`).
pub const SWITCH_INPUT: &str = "mekanism:switch/input";
/// `GuiDigitalMiner.SILK`'s sprite (`switch/silk`).
pub const SWITCH_SILK: &str = "mekanism:switch/silk";
/// `GuiDigitalMinerConfig.INVERSE`'s sprite (`switch/inverse`).
pub const SWITCH_INVERSE: &str = "mekanism:switch/inverse";

/// What `GuiDigitalMiner` reads from its machine (E3b's `TileEntityDigitalMiner`).
#[derive(Clone)]
pub struct MinerView {
    /// `tile.isRunning()`.
    pub running: BoolSource,
    /// `tile.searcher.state`: the search's state, whose translated name the inner screen shows
    /// (`state.getTextComponent()`) and whose value checks the first three buttons.
    pub search_state: Arc<dyn Fn() -> SearchState + Send + Sync>,
    /// `tile.getToMine()`: how many blocks are left to dig.
    pub to_mine: LongSource,
    /// `tile::getDoEject`.
    pub do_eject: BoolSource,
    /// `tile::getDoPull`.
    pub do_pull: BoolSource,
    /// `tile::getSilkTouch`.
    pub silk_touch: BoolSource,
    /// `tile.missingStack`: the block the miner needs and does not have (`ItemStack.EMPTY` as `None`).
    pub missing_stack: Arc<dyn Fn() -> Option<ItemStack> + Send + Sync>,
    /// `tile::hasOverflow`.
    pub overflow: BoolSource,
    /// `tile.getFilterManager().anyEnabledMatch(MinerFilter::hasBlacklistedElement)`.
    pub blacklisted: BoolSource,
}

/// The digital miner's readout (`GuiDigitalMiner`'s energy reads), over E3b's machine.
///
/// The miner's energy container is a `MinerEnergyContainer`, which the caller builds with
/// [`DigitalMiner::create_energy_container`]: this crate has no `mekanism-capabilities` edge, so it
/// takes the container as an [`EnergyContainer`] and the per-tick cost as its own closure
/// (`container.energy_per_tick()`, or `MinerEnergyTile::energy_per_tick`).
///
/// The miner is not a recipe machine: Java gives its screen no `getWarningCheck` lamps and no
/// progress arrow, so `errors` is empty and `scaled_progress` is zero.
pub fn miner_readout(
    miner: &Arc<DigitalMiner>,
    energy: Arc<dyn EnergyContainer>,
    energy_per_tick: IntSource,
) -> MachineReadout {
    let running = Arc::clone(miner);
    MachineReadout::new(
        energy,
        Arc::new(Errors::new(Vec::<RecipeError>::new())),
        Arc::new(move || running.is_running()),
        Arc::new(|| 0.0),
        energy_per_tick,
    )
}

/// What `GuiDigitalMiner` reads from its machine, built over E3b's miner (`MinerView`).
///
/// `blacklisted` is the filter manager's answer
/// (`getFilterManager().anyEnabledMatch(MinerFilter::hasBlacklistedElement)`), which the caller
/// closes over: the filters are package E21's, and the miner holds the manager only while it ticks.
pub fn miner_view(miner: &Arc<DigitalMiner>, blacklisted: BoolSource) -> MinerView {
    let running = Arc::clone(miner);
    let search = Arc::clone(miner);
    let to_mine = Arc::clone(miner);
    let eject = Arc::clone(miner);
    let pull = Arc::clone(miner);
    let silk = Arc::clone(miner);
    let missing = Arc::clone(miner);
    let overflow = Arc::clone(miner);
    MinerView {
        running: Arc::new(move || running.is_running()),
        search_state: Arc::new(move || search.search_state()),
        to_mine: Arc::new(move || i64::from(to_mine.to_mine())),
        do_eject: Arc::new(move || eject.do_eject()),
        do_pull: Arc::new(move || pull.do_pull()),
        silk_touch: Arc::new(move || silk.silk_touch()),
        // `new ItemStack(tile.missingStack)`; empty while the miner has what it needs.
        missing_stack: Arc::new(move || {
            missing
                .missing_stack()
                .map(|stack| stack.as_stack().clone())
        }),
        overflow: Arc::new(move || overflow.has_overflow()),
        blacklisted,
    }
}

/// `tile.searcher.state == State.IDLE || !tile.isRunning()`: the start button is pressable.
fn start_check(
    state: &Arc<dyn Fn() -> SearchState + Send + Sync>,
    running: &BoolSource,
) -> impl Fn() -> bool + Send + 'static {
    let state = Arc::clone(state);
    let running = Arc::clone(running);
    move || state() == SearchState::Idle || !running()
}

/// `tile.searcher.state != State.IDLE && tile.isRunning()`: the stop button is pressable.
fn stop_check(
    state: &Arc<dyn Fn() -> SearchState + Send + Sync>,
    running: &BoolSource,
) -> impl Fn() -> bool + Send + 'static {
    let state = Arc::clone(state);
    let running = Arc::clone(running);
    move || state() != SearchState::Idle && running()
}

/// `tile.searcher.state == State.IDLE`: the config button is pressable.
fn config_check(
    state: &Arc<dyn Fn() -> SearchState + Send + Sync>,
) -> impl Fn() -> bool + Send + 'static {
    let state = Arc::clone(state);
    move || state() == SearchState::Idle
}

/// The digital miner's readout from the values its menu tracks, for a screen with no tile
/// (`MachineReadout::from_values` over the miner's plan).
///
/// The miner is not a recipe machine, so Java gives its screen no `getWarningCheck` lamps: the
/// lamp list is empty, as in [`miner_readout`]. The energy tab's own three lines stay the screen's
/// (`energy_tab_with`), because they are `MinerEnergyContainer`'s and not the base energy values.
pub fn miner_readout_from_values(values: &MenuValues) -> MachineReadout {
    MachineReadout::from_values(values, Vec::<RecipeError>::new())
}

/// What `GuiDigitalMiner` reads, built from the values its menu tracks
/// (`TileEntityDigitalMiner.addContainerTrackers`), for a screen with no tile.
///
/// `missing_stack` is the menu's `missing_stack` payload (`SyncableItemStack.create(() ->
/// missingStack, …)`); `blacklisted` is the caller's, because the filter list is the one value with
/// no producer yet (`docs/gaps/port-w27.md`'s `filters` row), so the warning tab has no filter
/// warning until it has one.
pub fn miner_view_from_values(values: &MenuValues, blacklisted: BoolSource) -> MinerView {
    let state = values.clone();
    let to_mine = values.clone();
    let eject = values.clone();
    let pull = values.clone();
    let silk = values.clone();
    let overflow = values.clone();
    let running = values.clone();
    let missing = values.clone();
    MinerView {
        running: Arc::new(move || running.bool_at("running")),
        search_state: Arc::new(move || SearchState::by_ordinal(state.i32_at("search_state"))),
        to_mine: Arc::new(move || i64::from(to_mine.i32_at("to_mine"))),
        do_eject: Arc::new(move || eject.bool_at("auto_eject")),
        do_pull: Arc::new(move || pull.bool_at("auto_pull")),
        silk_touch: Arc::new(move || silk.bool_at("silk_touch")),
        // `SyncableItemStack.create(() -> missingStack, …)`: a payload value. A payload decodes to
        // `Option<Option<ItemStack>>` — no bytes, then the value itself.
        missing_stack: Arc::new(move || {
            missing
                .payload::<Option<ItemStack>>("missing_stack")
                .flatten()
        }),
        overflow: Arc::new(move || overflow.bool_at("overflow")),
        blacklisted,
    }
}

/// What `GuiDigitalMinerConfig` reads, built from the values its window tracks.
///
/// The configuration window is a second menu over the same block entity, and its values are the
/// first five of the miner's own list (`DigitalMinerConfigContainer.addContainerTrackers` calls
/// `tile.addConfigContainerTrackers`, which is `radius`, `minY`, `maxY`, `inverse` and
/// `inverseRequiresReplacement`), so its screen decodes them at the offset the plan gives them —
/// after the base list a block menu carries.
///
/// `inverse_replace_target` is the menu's `inverse_target` payload: Java's
/// `SyncableRegistryEntry.create(BuiltInRegistries.ITEM, this::getInverseReplaceTarget, …)` sends
/// the item, and the port sends it as a count-1 stack (`docs/briefs/wiring-8.md` § W42).
pub fn miner_config_view_from_values(
    values: &MenuValues,
    filter_count: IntSource,
    blacklisted: BoolSource,
    radius_length: usize,
    height_length: usize,
) -> MinerConfigView {
    let inverse = values.clone();
    let requires = values.clone();
    let radius = values.clone();
    let min_y = values.clone();
    let max_y = values.clone();
    let target = values.clone();
    MinerConfigView {
        inverse: Arc::new(move || inverse.bool_at("inverse")),
        inverse_requires_replacement: Arc::new(move || {
            requires.bool_at("inverse_requires_replacement")
        }),
        inverse_replace_target: Arc::new(move || {
            target
                .payload::<Option<ItemStack>>("inverse_target")
                .flatten()
        }),
        radius: Arc::new(move || radius.i32_at("radius")),
        min_y: Arc::new(move || min_y.i32_at("min_y")),
        max_y: Arc::new(move || max_y.i32_at("max_y")),
        filter_count,
        blacklisted,
        radius_length,
        height_length,
    }
}

/// What `GuiDigitalMinerConfig` reads from its machine, built over E3b's miner (`MinerConfigView`).
///
/// The inverse slot shows the block the miner's filters say to put back
/// (`tile.getInverseReplaceTarget`, which `MinerFilter`'s replace target fills) and the two
/// requires-replacement answers the switch and the toggle follow.
///
/// `filter_count` is the filter manager's `count()`, `blacklisted` its
/// `anyEnabledMatch(MinerFilter::hasBlacklistedElement)`, and the two field lengths are the caller's
/// (`maxRadius` from `MekanismConfig.general.minerMaxRadius`, and `max(minY, maxY)` in characters),
/// because neither the config table nor the filters are reachable from this crate.
pub fn miner_config_view(
    miner: &Arc<DigitalMiner>,
    filter_count: IntSource,
    blacklisted: BoolSource,
    radius_length: usize,
    height_length: usize,
) -> MinerConfigView {
    let inverse = Arc::clone(miner);
    let requires = Arc::clone(miner);
    let target = Arc::clone(miner);
    let radius = Arc::clone(miner);
    let min_y = Arc::clone(miner);
    let max_y = Arc::clone(miner);
    MinerConfigView {
        inverse: Arc::new(move || inverse.inverse()),
        inverse_requires_replacement: Arc::new(move || requires.inverse_requires_replacement()),
        inverse_replace_target: Arc::new(move || {
            target
                .inverse_replace_target()
                .map(|stack| stack.as_stack().clone())
        }),
        radius: Arc::new(move || radius.radius()),
        min_y: Arc::new(move || min_y.min_y()),
        max_y: Arc::new(move || max_y.max_y()),
        filter_count,
        blacklisted,
        radius_length,
        height_length,
    }
}

/// `GuiDigitalMiner.addGuiElements`: the inner screen of the miner's state, the three switches under
/// it, the power bar, the visuals tab, the missing-block slot, the energy tab and the four buttons.
///
/// The switches are 15 by 31 (`SwitchType.LOWER_ICON`: two 15 by 8 halves with a 5 by 5 icon under
/// them) and the buttons are 61 by 18 at (87, 19), (87, 36), (87, 53) and (87, 70).
pub fn digital_miner(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    pos: BlockPos,
    view: &MinerView,
) {
    // `getMaxTextWidth(row)`: the first two lines stop at the missing-block slot's column
    // (`missingStackX - relativeX + 4`, 64 - 7 + 4 = 61 of 77), so they never run under the slot.
    // The port's `InnerScreen` has one inset for the whole screen, so the third line is inset too;
    // Java draws that one under the slot at the full width.
    let running = Arc::clone(&view.running);
    let search_state = Arc::clone(&view.search_state);
    let to_mine = Arc::clone(&view.to_mine);
    let per_tick = Arc::clone(&read.energy_per_tick);
    let capacity = read.energy_capacity();
    let mut inner = InnerScreen::new(7, 19, 77, 69)
        .clear_spacing()
        .clear_format()
        .text(move || {
            let running_type = if i64::from(per_tick()) > capacity {
                MekanismLang::MinerLowPower
            } else if running() {
                MekanismLang::MinerRunning
            } else {
                MekanismLang::Idle
            };
            vec![
                running_type.translate(),
                Text::translate(search_state().translation_key(), vec![]),
                MekanismLang::MinerToMine.translate_args(&[TextArg::from(format_int(to_mine()))]),
            ]
        });
    inner.set_max_width_inset(77 - 61);
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    let switch = |x: i32, sprite: &'static str, state: BoolSource, interaction: GuiInteraction| {
        let toggled = std::sync::Arc::clone(&state);
        DigitalSwitch::new(
            x,
            56,
            Some(sprite),
            move || toggled(),
            Box::new(
                move |ctx: &mut mekanism_gui::element::InputCtx<'_>, _click: &ClickEvent| {
                    mekanism_gui::packets::send_gui_interaction(ctx.host, pos, interaction, 0)
                },
            ),
            SwitchType::LowerIcon,
        )
    };
    screen.add_element(Box::new(switch(
        19,
        SWITCH_EJECT,
        std::sync::Arc::clone(&view.do_eject),
        GuiInteraction::AutoEjectButton,
    )));
    screen.add_element(Box::new(switch(
        38,
        SWITCH_INPUT,
        std::sync::Arc::clone(&view.do_pull),
        GuiInteraction::AutoPullButton,
    )));
    screen.add_element(Box::new(switch(
        57,
        SWITCH_SILK,
        std::sync::Arc::clone(&view.silk_touch),
        GuiInteraction::SilkTouchButton,
    )));

    let mut power = read.vertical_power_bar(157, 39, 47);
    power.add_warning(Box::new({
        let per_tick = std::sync::Arc::clone(&read.energy_per_tick);
        let energy = std::sync::Arc::clone(&read.energy);
        move || i64::from(per_tick()) > energy.amount_as_long()
    }));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(Tab::left(TabKind::Visuals)));

    // The missing-block slot: 18 by 18 at (64, 21), above the menu's own slots, checked while the
    // miner has everything it needs.
    let missing = std::sync::Arc::clone(&view.missing_stack);
    let missing_for_overlay = std::sync::Arc::clone(&view.missing_stack);
    let missing_for_hover = std::sync::Arc::clone(&view.missing_stack);
    screen.add_element(Box::new(
        GuiSlot::bare(64, 21)
            .validity(Box::new(move || missing()))
            .set_render_above_slots()
            .with_overlay(Box::new(move || {
                if missing_for_overlay().is_none() {
                    Some(SlotOverlay::Check)
                } else {
                    None
                }
            }))
            .hover(Box::new(move |_slot| {
                if missing_for_hover().is_none() {
                    vec![MekanismLang::MinerWell.translate()]
                } else {
                    vec![MekanismLang::MinerMissingBlock.translate()]
                }
            })),
    ));

    // The energy tab's own three lines (`MinerEnergyContainer`'s capacity, usage and free buffer).
    let tab_per_tick = std::sync::Arc::clone(&read.energy_per_tick);
    let tab_needed = std::sync::Arc::clone(&read.energy);
    let capacity = read.energy_capacity();
    screen.add_element(Box::new(MachineReadout::energy_tab_with(move || {
        let needed = tab_needed.needed_as_long();
        vec![
            MekanismLang::MinerEnergyCapacity.translate_args(&[TextArg::from(
                mekanism_util::text::EnergyDisplay::of(capacity, false).text_component(),
            )]),
            MekanismLang::NeededPerTick.translate_args(&[TextArg::from(
                mekanism_util::text::EnergyDisplay::of(i64::from(tab_per_tick()), false)
                    .text_component(),
            )]),
            MekanismLang::MinerBufferFree.translate_args(&[TextArg::from(
                mekanism_util::text::EnergyDisplay::of(needed, false).text_component(),
            )]),
        ]
    })));

    // The four buttons, the first three checked while the miner's search lets them run
    // (`setCheckActive`): start while the search is idle or the miner is stopped, stop while a
    // search runs, config while the search is idle.
    let label = |key: MekanismLang| key.translate();
    let start = TranslationButton::new(
        Rect::new(87, 19, 61, 18),
        label(MekanismLang::ButtonStart),
        move |host: &mut dyn ClientHost, _click: &ClickEvent| {
            mekanism_gui::packets::send_gui_interaction(host, pos, GuiInteraction::StartButton, 0)
        },
    )
    .set_check_active(start_check(&view.search_state, &view.running));
    let stop = TranslationButton::new(
        Rect::new(87, 36, 61, 18),
        label(MekanismLang::ButtonStop),
        move |host: &mut dyn ClientHost, _click: &ClickEvent| {
            mekanism_gui::packets::send_gui_interaction(host, pos, GuiInteraction::StopButton, 0)
        },
    )
    .set_check_active(stop_check(&view.search_state, &view.running));
    let config = TranslationButton::new(
        Rect::new(87, 53, 61, 18),
        label(MekanismLang::ButtonConfig),
        move |host: &mut dyn ClientHost, _click: &ClickEvent| {
            crate::packets::send_tile_button(host, pos, ClickedTileButton::DigitalMinerConfig)
        },
    )
    .set_check_active(config_check(&view.search_state));
    screen.add_element(Box::new(start));
    screen.add_element(Box::new(stop));
    screen.add_element(Box::new(config));
    screen.add_element(Box::new(TranslationButton::new(
        Rect::new(87, 70, 61, 18),
        label(MekanismLang::MinerReset),
        move |host: &mut dyn ClientHost, _click: &ClickEvent| {
            mekanism_gui::packets::send_gui_interaction(host, pos, GuiInteraction::ResetButton, 0)
        },
    )));

    // `trackWarning`: a disabled filter can hold a blacklisted element, and the miner's overflow
    // slot can be full — both warn on the warning tab.
    let blacklisted = std::sync::Arc::clone(&view.blacklisted);
    screen.track_warning(
        WarningType::FilterHasBlacklistedElement,
        std::sync::Arc::new(move || blacklisted()),
    );
    let overflow = std::sync::Arc::clone(&view.overflow);
    screen.track_warning(
        WarningType::NoSpaceInOutputOverflow,
        std::sync::Arc::new(move || overflow()),
    );
}

/// What `GuiDigitalMinerConfig` reads from its machine and its player (E3b's `TileEntityDigitalMiner`).
#[derive(Clone)]
pub struct MinerConfigView {
    /// `tile.getInverse()`.
    pub inverse: BoolSource,
    /// `tile.getInverseRequiresReplacement()`.
    pub inverse_requires_replacement: BoolSource,
    /// `new ItemStack(tile.getInverseReplaceTarget())`: the block the inverse mode places back,
    /// `None` while the machine's target is air.
    pub inverse_replace_target: std::sync::Arc<dyn Fn() -> Option<ItemStack> + Send + Sync>,
    /// `tile.getRadius()`.
    pub radius: IntSource,
    /// `tile.getMinY()`.
    pub min_y: IntSource,
    /// `tile.getMaxY()`.
    pub max_y: IntSource,
    /// `tile.getFilterManager().count()`.
    pub filter_count: IntSource,
    /// `tile.getFilterManager().anyEnabledMatch(MinerFilter::hasBlacklistedElement)`.
    pub blacklisted: BoolSource,
    /// `MekanismConfig.general.minerMaxRadius.get()`'s length, which caps the radius field.
    pub radius_length: usize,
    /// `max(integer(minY).length, integer(maxY).length)`, which caps the two Y fields.
    pub height_length: usize,
}

/// What the config screen's inverse slot does with a press, which E3b's tile sends
/// (`PacketTileGuiInteractItem`).
pub type InverseReplacePress = Box<dyn FnMut(&mut dyn ClientHost, Option<ItemStack>) + Send>;

/// `GuiDigitalMinerConfig.addGuiElements`: the new-filter button, the back button, the inverse
/// switch, the inverse slot, the requires-replacement toggle, the three fields and the four lines.
///
/// The lines are drawn in the left screen's box at 0.8 scale: `FILTER_COUNT` at (9, 22),
/// `MINER_RADIUS` at (9, 35), `MIN_DIGITAL_MINER` at (9, 61) and `MAX_DIGITAL_MINER` at (9, 88)
/// (`drawScreenText(guiGraphics, text, 0, y)` on the element at (9, 17)).
#[allow(clippy::too_many_arguments)]
pub fn digital_miner_config(
    screen: &mut MekanismScreen,
    pos: BlockPos,
    view: &MinerConfigView,
    on_new_filter: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    on_inverse_replace: InverseReplacePress,
    on_radius: impl FnMut(&mut dyn ClientHost, i32) + Send + 'static,
    on_min_y: impl FnMut(&mut dyn ClientHost, i32) + Send + 'static,
    on_max_y: impl FnMut(&mut dyn ClientHost, i32) + Send + 'static,
) {
    screen.add_element(Box::new(TranslationButton::new(
        Rect::new(96, 136, 156, 20),
        MekanismLang::ButtonNewFilter.translate(),
        on_new_filter,
    )));

    // The back button is 11 by 11 at (5, 5) and asks the server for the miner's own screen.
    screen.add_element(Box::new(
        MekanismImageButton::square(5, 5, 11, "mekanism:button/back", move |host, _click| {
            crate::packets::send_tile_button(host, pos, ClickedTileButton::BackButton)
        })
        .map_base(|button| {
            button.set_tooltip_source(Box::new(|| {
                Some(mekanism_gui::geometry::Tooltip::line(
                    MekanismLang::Back.translate(),
                ))
            }))
        }),
    ));

    let inverse = std::sync::Arc::clone(&view.inverse);
    screen.add_element(Box::new(DigitalSwitch::new(
        10,
        115,
        Some(SWITCH_INVERSE),
        move || inverse(),
        Box::new(
            move |ctx: &mut mekanism_gui::element::InputCtx<'_>, _click: &ClickEvent| {
                mekanism_gui::packets::send_gui_interaction(
                    ctx.host,
                    pos,
                    GuiInteraction::InverseButton,
                    0,
                )
            },
        ),
        SwitchType::LeftIcon,
    )));

    // The inverse slot: `new GuiSlot(SlotType.NORMAL, this, 13, 135)`, drawn above the menu's slots
    // with its own hover fill; a press with a block in hand sets the target, a shift press clears it.
    let target = std::sync::Arc::clone(&view.inverse_replace_target);
    let menu = screen.menu();
    let replace = Arc::new(std::sync::Mutex::new(on_inverse_replace));
    let dropped = Arc::clone(&replace);
    screen.add_element(Box::new(
        GuiSlot::new(SlotType::Normal, 13, 135)
            .set_render_above_slots()
            .set_render_hover(true)
            .stored(Box::new(move || target()))
            .click(
                move |host: &mut dyn ClientHost, click: &ClickEvent, _double: bool| {
                    let target = if click.has_shift_down() {
                        None
                    } else {
                        let Some(stack) = menu.and_then(|menu| menu.carried(host)).flatten() else {
                            return false;
                        };
                        if host.item_block(stack.item()).is_none() {
                            return false;
                        }
                        Some(ItemStack::of(stack.item()))
                    };
                    replace.lock().unwrap_or_else(|e| e.into_inner())(host, target);
                    true
                },
            )
            .on_block_drop(Box::new(move |host, item| {
                dropped.lock().unwrap_or_else(|e| e.into_inner())(host, Some(ItemStack::of(item)));
            })),
    ));

    // `tile::getInverseRequiresReplacement` decides which of the two tooltips the toggle shows.
    let requires = std::sync::Arc::clone(&view.inverse_requires_replacement);
    screen.add_element(Box::new(
        MekanismImageButton::square(
            35,
            137,
            14,
            "mekanism:button/exclamation",
            move |host, _click| {
                mekanism_gui::packets::send_gui_interaction(
                    host,
                    pos,
                    GuiInteraction::InverseRequiresReplacementButton,
                    0,
                )
            },
        )
        .with_toggle_tooltip(
            move || requires(),
            MekanismLang::MinerRequireReplaceInverse
                .translate_args(&[TextArg::from(YesNo::YES.text_component())]),
            MekanismLang::MinerRequireReplaceInverse
                .translate_args(&[TextArg::from(YesNo::NO.text_component())]),
        ),
    ));

    // The three fields on x 13: the radius at y 45, the minimum Y at 71 and the maximum at 98.
    let radius = field(13, 45, 38, 11, view.radius_length, false);
    let mut on_radius = on_radius;
    let radius = radius.configure_digital_border_input(move |host, text| {
        if let Ok(value) = text.parse::<i32>() {
            on_radius(host, value);
        }
    });
    screen.add_element(Box::new(radius));

    let min_field = field(13, 71, 38, 11, view.height_length, true);
    let mut on_min_y = on_min_y;
    let min_field = min_field.configure_digital_border_input(move |host, text| {
        if let Ok(value) = text.parse::<i32>() {
            on_min_y(host, value);
        }
    });
    screen.add_element(Box::new(min_field));

    let max_field = field(13, 98, 38, 11, view.height_length, true);
    let mut on_max_y = on_max_y;
    let max_field = max_field.configure_digital_border_input(move |host, text| {
        if let Ok(value) = text.parse::<i32>() {
            on_max_y(host, value);
        }
    });
    screen.add_element(Box::new(max_field));

    // The four lines in the left screen, and the title moved past the back button.
    let filters = std::sync::Arc::clone(&view.filter_count);
    let radius_value = std::sync::Arc::clone(&view.radius);
    let min = std::sync::Arc::clone(&view.min_y);
    let max = std::sync::Arc::clone(&view.max_y);
    screen.root_mut().text_mut().extra = Some(Box::new(move |draw, time| {
        let lines = [
            (
                MekanismLang::FilterCount
                    .translate_args(&[TextArg::from(format_int(i64::from(filters())))]),
                22,
            ),
            (
                MekanismLang::MinerRadius
                    .translate_args(&[TextArg::from(format_int(i64::from(radius_value())))]),
                35,
            ),
            (
                MekanismLang::MinDigitalMiner
                    .translate_args(&[TextArg::from(format_int(i64::from(min())))]),
                61,
            ),
            (
                MekanismLang::MaxDigitalMiner
                    .translate_args(&[TextArg::from(format_int(i64::from(max())))]),
                88,
            ),
        ];
        for (line, y) in lines {
            text::draw_scaled_scrolling_string(
                draw,
                &line,
                9,
                y,
                mekanism_gui::geometry::TextAlignment::Left,
                text::TEXT_SCREEN,
                85,
                12,
                5,
                false,
                0.8,
                time,
            );
        }
    }));
    // `renderTitleTextWithOffset(guiGraphics, 14)`: past the back button.
    title_from(screen, 14);

    // The configured filter can be disabled and still hold a blacklisted element.
    let blacklisted = std::sync::Arc::clone(&view.blacklisted);
    screen.track_warning(
        WarningType::FilterHasBlacklistedElement,
        std::sync::Arc::new(move || blacklisted()),
    );
}

/// A bordered digital field (`new GuiTextField(this, x, y, width, height)` with
/// `InputValidator.DIGIT` or `DIGIT_OR_NEGATIVE` and a maximum length).
fn field(x: i32, y: i32, width: i32, height: i32, max_length: usize, signed: bool) -> GuiTextField {
    let mut field = GuiTextField::new(Rect::new(x, y, width, height));
    field.set_input_validator(if signed {
        digit_or_negative
    } else {
        mekanism_util::text::input_validator::digit
    });
    field.set_max_length(max_length);
    field
}

/// `GuiDigitalMiner`'s elements for one menu opening, from the values its menu tracks
/// (`ScreenElements`): `plan` is the miner's layout (`MinerTile::menu_plan`) and the opening's
/// data slots and payloads are read through it.
///
/// The screen's blacklisted-element warning reads the filter list, which the menu still does not
/// carry (it has no writer and no host-free encoder, `docs/gaps/port-w27.md`), so the warning never
/// fires; the missing-block slot reads its payload.
pub fn digital_miner_elements(plan: MenuPlan) -> ScreenElements {
    Arc::new(
        move |screen: &mut MekanismScreen, sources: &ElementSources| {
            let Some(pos) = sources.pos else {
                // A miner's menu is a block's, so an opening without one cannot send a button.
                return;
            };
            let values = menu_values(plan.clone(), sources);
            let read = miner_readout_from_values(&values);
            let view = miner_view_from_values(&values, Arc::new(|| false));
            digital_miner(screen, &read, pos_of(pos), &view);
        },
    )
}

/// `GuiDigitalMinerConfig`'s elements for one menu opening: the same layout as the miner's own
/// menu, with its five tracked values read at the offset the plan gives them (after the base list
/// the miner's menu carries), because the configuration window is a second menu over the same
/// block entity.
///
/// `radius_length` is `minerMaxRadius`'s digit count and `height_length` the level's, as Java's
/// constructor computes them.
pub fn digital_miner_config_elements(
    plan: MenuPlan,
    radius_length: usize,
    height_length: usize,
) -> ScreenElements {
    Arc::new(
        move |screen: &mut MekanismScreen, sources: &ElementSources| {
            let Some(pos) = sources.pos else {
                return;
            };
            let pos = pos_of(pos);
            let values = menu_values(plan.clone(), sources);
            let view = miner_config_view_from_values(
                &values,
                Arc::new(|| 0),
                Arc::new(|| false),
                radius_length,
                height_length,
            );
            let queue = screen.window_queue();
            let menu = screen.menu();
            let width = screen.frame().image_width;
            digital_miner_config(
                screen,
                pos,
                &view,
                move |_host, _click| {
                    let next = queue.clone();
                    let chooser = mekanism_gui::window::filter::miner::chooser(
                        width,
                        pos,
                        menu,
                        move |spec| {
                            next.lock().expect("window queue poisoned").push(spec);
                        },
                    );
                    queue.lock().expect("window queue poisoned").push(chooser);
                    true
                },
                Box::new(move |host, extra_item| {
                    use mekanism_network::to_server::gui::{
                        GuiInteractionItem, TileGuiInteractItem, tile_gui_interact_item_channel,
                    };
                    if let Some(channel) = tile_gui_interact_item_channel()
                        && let Err(error) = channel.send(
                            host,
                            &TileGuiInteractItem {
                                item_interaction:
                                    GuiInteractionItem::DigitalMinerInverseReplaceItem,
                                pos,
                                extra_item,
                            },
                        )
                    {
                        log::error!("mekanism: could not send inverse replacement item: {error:?}");
                    }
                }),
                move |host, radius| {
                    mekanism_gui::packets::send_gui_interaction(
                        host,
                        pos,
                        GuiInteraction::SetRadius,
                        radius,
                    );
                },
                move |host, min_y| {
                    mekanism_gui::packets::send_gui_interaction(
                        host,
                        pos,
                        GuiInteraction::SetMinY,
                        min_y,
                    );
                },
                move |host, max_y| {
                    mekanism_gui::packets::send_gui_interaction(
                        host,
                        pos,
                        GuiInteraction::SetMaxY,
                        max_y,
                    );
                },
            );
        },
    )
}

/// `MenuScreenOpen`'s position as the block position a button names, which every screen in this
/// crate's builders passes on (`crate::assemblicator` uses this one).
pub(crate) fn pos_of(pos: [i32; 3]) -> BlockPos {
    BlockPos::new(pos[0], pos[1], pos[2])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{elements, energy, item, labels, readout, screen_for};
    use mekanism_screens::screen::registry::MenuData;
    use mekanism_tile::menu_data::{MenuShape, SlotSource};
    use std::sync::Arc;

    fn miner_view() -> MinerView {
        MinerView {
            running: Arc::new(|| true),
            search_state: Arc::new(|| SearchState::Idle),
            to_mine: Arc::new(|| 42),
            do_eject: Arc::new(|| true),
            do_pull: Arc::new(|| false),
            silk_touch: Arc::new(|| false),
            missing_stack: Arc::new(|| None),
            overflow: Arc::new(|| false),
            blacklisted: Arc::new(|| false),
        }
    }

    #[test]
    fn the_miners_energy_reads_are_its_energy_containers() {
        // `GuiDigitalMiner`'s energy tab is `MinerEnergyContainer`'s three reads
        // (`getCapacityAsLong`, `getEnergyPerTick`, `getNeededAsLong`); the inner screen's low-power
        // line fires while `getEnergyPerTick > getCapacityAsLong`, and `tile::getActive` is
        // `isRunning`.
        let miner = Arc::new(DigitalMiner::new());
        let read = miner_readout(&miner, energy(), Arc::new(|| 200));
        assert_eq!(read.energy_capacity(), 10_000);
        assert_eq!(read.energy_amount(), 5_000);
        assert_eq!(read.energy_needed(), 5_000);
        assert_eq!(read.per_tick(), 200);
        // A fresh miner has not been started.
        assert!(!read.is_active());
        assert_eq!(read.energy_in_use(), 0);
    }

    #[test]
    fn the_miner_buttons_are_checked_by_its_search_state() {
        // `setCheckActive`: start while `state == IDLE || !isRunning()`, stop while
        // `state != IDLE && isRunning()`, config while `state == IDLE`.
        let active = |state: SearchState, running: bool| {
            let mut view = miner_view();
            view.search_state = Arc::new(move || state);
            view.running = Arc::new(move || running);
            let mut screen = screen_for("mekanism:digital_miner");
            digital_miner(&mut screen, &readout(), BlockPos::new(0, 64, 0), &view);
            let buttons: Vec<bool> = screen
                .root()
                .state()
                .children()
                .iter()
                .filter(|child| child.element_type() == "translation_button")
                .map(|child| child.state().active)
                .collect();
            // The three checked buttons and the reset button that is always live.
            (buttons[0], buttons[1], buttons[2], buttons[3])
        };

        // Idle and stopped: the search can start and its filters can be edited.
        assert_eq!(active(SearchState::Idle, false), (true, false, true, true));
        // Searching: only stop is pressable.
        assert_eq!(
            active(SearchState::Searching, true),
            (false, true, false, true)
        );
        // Paused: the search is not idle, so it can only be stopped.
        assert_eq!(
            active(SearchState::Paused, true),
            (false, true, false, true)
        );
        // Finished: nothing to start, but the filters can be edited again.
        assert_eq!(
            active(SearchState::Finished, true),
            (false, true, false, true)
        );
    }

    #[test]
    fn the_miners_config_view_shows_the_inverse_replacement_its_filter_chose() {
        // `GuiDigitalMinerConfig`'s inverse slot is `new ItemStack(tile.getInverseReplaceTarget())`,
        // which `MinerFilter`'s replace target fills, and the two Y fields and radius are the tile's
        // own (`getMinY`, `getMaxY`, `getRadius`).
        let mut host = mod_api::testing::FakeHost::new();
        let stone = item(&mut host, "minecraft:stone");
        let stone_key = stone.item();
        let mut miner = DigitalMiner::new();
        miner.set_inverse_replace_target(Some(stone));
        miner.toggle_inverse_requires_replacement();
        let miner = Arc::new(miner);

        let view = miner_config_view(&miner, Arc::new(|| 4), Arc::new(|| false), 3, 4);
        assert_eq!(
            (view.inverse_replace_target)(),
            Some(mod_api::ItemStack::new(stone_key, 1).expect("one stone"))
        );
        // `inverseRequiresReplacement` starts false and the toggle turns it on.
        assert!(!(view.inverse)());
        assert!((view.inverse_requires_replacement)());
        assert_eq!((view.radius)(), 10);
        assert_eq!((view.min_y)(), 0);
        assert_eq!((view.max_y)(), 60);
        assert_eq!((view.filter_count)(), 4);
    }

    #[test]
    fn the_miners_status_switches_sit_under_its_inner_screen() {
        // `GuiDigitalMiner`: the inner screen at (7, 19) 77 by 69, three LOWER_ICON switches at
        // (19, 56), (38, 56) and (57, 56) — 15 wide and 31 tall — the 47-tall bar at (157, 39), the
        // visuals tab at (-26, 6), the missing-block slot at (64, 21), the energy tab and the four
        // 61 by 18 buttons from (87, 19).
        let read = readout();
        let mut screen = screen_for("mekanism:digital_miner");
        digital_miner(&mut screen, &read, BlockPos::new(0, 64, 0), &miner_view());
        assert_eq!(
            elements(&screen),
            [
                ("inner_screen", [7, 19, 77, 69]),
                ("digital_switch", [19, 56, 15, 31]),
                ("digital_switch", [38, 56, 15, 31]),
                ("digital_switch", [57, 56, 15, 31]),
                ("bar", [157, 39, 6, 49]),
                ("tab", [-26, 6, 26, 18]),
                ("gui_slot", [64, 21, 18, 18]),
                ("tab", [-26, 137, 26, 26]),
                ("translation_button", [87, 19, 61, 18]),
                ("translation_button", [87, 36, 61, 18]),
                ("translation_button", [87, 53, 61, 18]),
                ("translation_button", [87, 70, 61, 18]),
            ]
        );
        // The panel is 76 taller than vanilla's.
        assert_eq!(screen.frame().image_height, 242);
    }

    fn config_view() -> MinerConfigView {
        MinerConfigView {
            inverse: Arc::new(|| false),
            inverse_requires_replacement: Arc::new(|| true),
            inverse_replace_target: Arc::new(|| None),
            radius: Arc::new(|| 32),
            min_y: Arc::new(|| -64),
            max_y: Arc::new(|| 320),
            filter_count: Arc::new(|| 4),
            blacklisted: Arc::new(|| false),
            radius_length: 3,
            height_length: 4,
        }
    }

    #[test]
    fn the_miners_config_screen_adds_its_buttons_around_the_filter_list() {
        // `GuiDigitalMinerConfig`: the 156 by 20 new-filter button at (96, 136), the 11 by 11 back
        // button at (5, 5), the 30 by 16 inverse switch at (10, 115), the inverse slot at (13, 135),
        // the 14 by 14 requires-replacement toggle at (35, 137) and three 38 by 11 fields on x 13.
        let mut screen = screen_for("mekanism:digital_miner_config");
        digital_miner_config(
            &mut screen,
            BlockPos::new(0, 64, 0),
            &config_view(),
            |_host, _click| true,
            Box::new(|_host, _target| {}),
            |_host, _radius| {},
            |_host, _min| {},
            |_host, _max| {},
        );
        assert_eq!(
            elements(&screen),
            [
                ("translation_button", [96, 136, 156, 20]),
                ("image_button", [5, 5, 11, 11]),
                ("digital_switch", [10, 115, 30, 16]),
                ("gui_slot", [13, 135, 18, 18]),
                ("image_button", [35, 137, 14, 14]),
                ("text_field", [13, 45, 38, 11]),
                ("text_field", [13, 71, 38, 11]),
                ("text_field", [13, 98, 38, 11]),
            ]
        );
        // The panel is `GuiFilterHolder`'s and the title starts past the back button.
        let frame = screen.frame();
        assert_eq!([frame.image_width, frame.image_height], [276, 254]);
        assert_eq!(labels(&screen).0[0], 14);
    }

    // --- the menu's values (`mekanism_tile::menu_data`, wiring round 7) -------------------------

    /// The miner's layout, as its block type gives it: `TileEntityMekanism.addContainerTrackers`'
    /// base list over a machine that supports redstone and upgrades, then Java's own values in
    /// Java's order (`mekanism_miner::MINER_VALUES`).
    fn miner_plan() -> MenuPlan {
        MenuPlan::of(&MenuShape {
            redstone: true,
            energy: Some(true),
            active: true,
            extras: mekanism_miner::MINER_VALUES.to_vec(),
            payloads: mekanism_miner::MINER_PAYLOADS.to_vec(),
            ..MenuShape::default()
        })
    }

    /// The miner's data slots with `set` written at each named value's place.
    fn miner_values(set: &[(&str, i32)]) -> (MenuPlan, Vec<i32>) {
        let plan = miner_plan();
        let mut slots = vec![0; plan.width() as usize];
        for (name, value) in set {
            let slot = plan
                .extra(name)
                .unwrap_or_else(|| panic!("{name} is not one of the miner's values"))
                .slot as usize;
            slots[slot] = *value;
        }
        (plan, slots)
    }

    /// A client reading `slots` (`AbstractContainerMenu.getData`).
    fn slots_of(slots: Vec<i32>) -> SlotSource {
        Arc::new(move |slot: usize| slots.get(slot).copied())
    }

    /// The opening an element builder is handed: a block menu at `pos` whose data slots carry
    /// `slots`.
    fn sources_for(menu: &str, data_slots: usize, slots: &[i32]) -> ElementSources {
        let sources = ElementSources {
            window: 1,
            menu: menu.to_owned(),
            block: Some(menu.to_owned()),
            pos: Some([100, 64, -3]),
            backing_slots: 30,
            player_slots: 36,
            data_slots,
            extra: Vec::new(),
            data: MenuData::new(),
            opening: None,
            payloads: Default::default(),
        };
        sources.data.set(slots);
        sources
    }

    /// `GuiDigitalMiner`'s five reads are `TileEntityDigitalMiner.addContainerTrackers`' own:
    /// `isRunning`, `searcher.state`, `getToMine`, `getDoEject`/`getDoPull`, `getSilkTouch` and
    /// `hasOverflow` (`TileEntityDigitalMiner.java:1252-1267`).
    #[test]
    fn the_miners_view_reads_the_values_its_menu_tracks() {
        let (plan, slots) = miner_values(&[
            ("running", 1),
            ("search_state", SearchState::Finished.ordinal()),
            ("to_mine", 42),
            ("auto_eject", 1),
            ("silk_touch", 1),
            ("overflow", 1),
        ]);
        let values = MenuValues::new(plan, slots_of(slots));
        let view = miner_view_from_values(&values, Arc::new(|| false));
        assert!((view.running)());
        assert_eq!((view.search_state)(), SearchState::Finished);
        assert_eq!((view.to_mine)(), 42);
        assert!((view.do_eject)());
        assert!(!(view.do_pull)());
        assert!((view.silk_touch)());
        // `SyncableItemStack.create(() -> missingStack, …)`: a payload, and this menu opening has
        // none, so the slot keeps its check. The payload's own trip is
        // `the_miners_payload_values_reach_its_two_views`.
        assert_eq!((view.missing_stack)(), None);
        assert!((view.overflow)());
        assert!(!(view.blacklisted)());
    }

    /// The miner's two payload values reach the two views: the missing stack fills the status slot
    /// and the inverse replacement target fills the configuration window's slot.
    ///
    /// Java sends them as `SyncableItemStack.create(() -> missingStack, …)` and a
    /// `SyncableRegistryEntry` over `BuiltInRegistries.ITEM` (`TileEntityDigitalMiner.java:1262`,
    /// `:1274`); both take a property index and no data slot, so they follow the miner's own
    /// twenty entries.
    #[test]
    fn the_miners_payload_values_reach_its_two_views() {
        let mut host = mod_api::testing::FakeHost::new();
        let stone = item(&mut host, "minecraft:stone");
        let stone_stack = stone.as_stack().clone();

        let (plan, slots) = miner_values(&[]);
        let property = |name: &str| {
            plan.payloads
                .iter()
                .find(|slot| slot.name == Some(name))
                .unwrap_or_else(|| panic!("{name} is one of the miner's payloads"))
                .property
        };
        let target = property("inverse_target");
        let missing = property("missing_stack");
        assert_eq!(
            (target, missing),
            (20, 21),
            "the payloads take property indices after the miner's twenty entries"
        );
        assert_eq!(
            plan.next_property(),
            23,
            "twenty entries, two stack payloads and the filter list: 23 property indices"
        );
        assert_eq!(plan.width(), 22, "a payload takes no data slot");

        let mut writer = mod_api::wire::Writer::new();
        writer.put(&Some(stone_stack.clone()));
        let bytes = writer.into_bytes();
        let first = bytes.clone();
        let values = MenuValues::with_payloads(
            plan,
            slots_of(slots),
            Arc::new(move |index: i32| match index {
                index if index == target || index == missing => Some(first.clone()),
                _ => None,
            }),
        );
        let view = miner_view_from_values(&values, Arc::new(|| false));
        assert_eq!((view.missing_stack)(), Some(stone_stack.clone()));
        let config =
            miner_config_view_from_values(&values, Arc::new(|| 0), Arc::new(|| false), 3, 4);
        assert_eq!((config.inverse_replace_target)(), Some(stone_stack));
    }

    /// The configuration window's five values come out of the same vector, at the offset the base
    /// list ends at: `DigitalMinerConfigContainer.addContainerTrackers` tracks
    /// `tile.addConfigContainerTrackers` alone (`DigitalMinerConfigContainer.java:29-33`), and the
    /// window's `data_slots` is the offset plus those five.
    #[test]
    fn the_miners_config_window_reads_the_same_vector_at_its_offset() {
        let (plan, slots) = miner_values(&[
            ("radius", 7),
            ("min_y", -20),
            ("max_y", 40),
            ("inverse", 1),
            ("inverse_requires_replacement", 1),
        ]);
        let offset = plan.extra("radius").expect("radius").slot;
        assert_eq!(offset, 9, "the base list is nine slots");
        let declared = (offset + 5) as usize;
        // The engine sends indices `0..data_slots` of the block entity's vector.
        let window = MenuValues::new(plan, slots_of(slots[..declared].to_vec()));
        let view = miner_config_view_from_values(&window, Arc::new(|| 4), Arc::new(|| false), 3, 4);
        assert_eq!((view.radius)(), 7);
        assert_eq!((view.min_y)(), -20);
        assert_eq!((view.max_y)(), 40);
        assert!((view.inverse)());
        assert!((view.inverse_requires_replacement)());
        assert_eq!((view.filter_count)(), 4);
        // `SyncableRegistryEntry.create(BuiltInRegistries.ITEM, this::getInverseReplaceTarget, …)`:
        // a payload, and this opening has none, so the slot draws its ghost.
        assert_eq!((view.inverse_replace_target)(), None);
    }

    /// `GuiDigitalMiner.addGuiElements` over the menu's values: the same panel the tile-taking
    /// builder draws, from the sources alone.
    #[test]
    fn the_miners_screen_elements_are_its_panel() {
        let (plan, slots) = miner_values(&[("radius", 5), ("to_mine", 12), ("running", 1)]);
        let sources = sources_for("mekanism:digital_miner", plan.width() as usize, &slots);
        let mut screen = screen_for("mekanism:digital_miner");
        digital_miner_elements(plan)(&mut screen, &sources);
        assert_eq!(
            elements(&screen),
            [
                ("inner_screen", [7, 19, 77, 69]),
                ("digital_switch", [19, 56, 15, 31]),
                ("digital_switch", [38, 56, 15, 31]),
                ("digital_switch", [57, 56, 15, 31]),
                ("bar", [157, 39, 6, 49]),
                ("tab", [-26, 6, 26, 18]),
                ("gui_slot", [64, 21, 18, 18]),
                ("tab", [-26, 137, 26, 26]),
                ("translation_button", [87, 19, 61, 18]),
                ("translation_button", [87, 36, 61, 18]),
                ("translation_button", [87, 53, 61, 18]),
                ("translation_button", [87, 70, 61, 18]),
            ]
        );
    }

    /// `GuiDigitalMinerConfig.addGuiElements` over the same vector: the config window's five
    /// values, its switch, its slot and its three fields.
    #[test]
    fn the_miners_config_elements_are_its_window() {
        let (plan, slots) = miner_values(&[("radius", 7), ("min_y", -20), ("max_y", 40)]);
        let declared = (plan.extra("radius").expect("radius").slot + 5) as usize;
        let sources = sources_for(
            "mekanism:digital_miner_config",
            declared,
            &slots[..declared],
        );
        let mut screen = screen_for("mekanism:digital_miner_config");
        digital_miner_config_elements(plan, 3, 4)(&mut screen, &sources);
        assert_eq!(
            elements(&screen),
            [
                ("translation_button", [96, 136, 156, 20]),
                ("image_button", [5, 5, 11, 11]),
                ("digital_switch", [10, 115, 30, 16]),
                ("gui_slot", [13, 135, 18, 18]),
                ("image_button", [35, 137, 14, 14]),
                ("text_field", [13, 45, 38, 11]),
                ("text_field", [13, 71, 38, 11]),
                ("text_field", [13, 98, 38, 11]),
            ]
        );
    }
}
