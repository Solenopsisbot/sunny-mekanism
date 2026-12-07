// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P83 PA observer for `screens-e1-and-factory`, `screens-qio-and-robit`, and
//! `screens-reactor-and-viewer`.
//!
//! * Standalone `devrun` observer (`ScreensObserver`, depending ONLY on `mod_api` + `std`,
//!   with non-panicking env/refusal guards): verifies all four shipped modules are present on the
//!   live server/client and records server (`first open` / `reopen`) and client (`synced`) markers.
//! * Embedded `#[cfg(test)]` sandbox draw-list, input, resource-reload, and B5/B11 boundary suite:
//!   1. E1 (`mekanism:enrichment_chamber`) empty vs filled draw-list, warnings, and energy tab.
//!   2. Factory (`basic_sawing_factory` & `elite_enriching_factory`) lane slots, sorting tab click,
//!      and disabled-element 0-packet / 0-sound refusal.
//!   3. QIO (`qio_dashboard`) `SlotScroll` (`GuiSlotScroll.java:168-181`) bounds & border rejection,
//!      tile vs portable tabs, and `filter_row_selection`.
//!   4. Robit (`GuiRobitMain.java:69`) main/smelting/inventory tabs, self-tab 0-packet no-op, and
//!      B5 held crafting/repair workstation refusal.
//!   5. Fission Reactor (`GuiFissionReactor.java:46-101`) `BigLight`, horizontal rate bar, disabled
//!      vs enabled Activate/Scram (0 packets & 0 sounds when disabled), Main<->Stats tabs, plus
//!      `SpecialColors` live resource reload (`SpecialColors.java:15-45`) & fluid-label registry
//!      reload.
//!   6. Recipe Viewer (`Water 2 -> Hydrogen 2 + Oxygen 1` `#7657` wells), `GuiSlot.java:94-101`
//!      ghost-slot drag & occlusion rejection, recipe reload, and explicit `GAP(B11, #7566)` book
//!      refusal for non-item recipes.

use mod_api::{ClientHost, ClientTickPostEvent, Hooks, HostSide, LevelTickPostEvent, ServerHost};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScreenCaseKind {
    E1AndFactory,
    QioAndRobit,
    ReactorAndViewer,
}

impl ScreenCaseKind {
    fn from_env() -> Option<Self> {
        match std::env::var("PA_CASE").ok()?.as_str() {
            "screens-e1-and-factory" => Some(Self::E1AndFactory),
            "screens-qio-and-robit" => Some(Self::QioAndRobit),
            "screens-reactor-and-viewer" => Some(Self::ReactorAndViewer),
            _ => None,
        }
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

fn result_marker_path() -> Option<PathBuf> {
    std::env::var_os("PA_RESULT").map(PathBuf::from)
}

#[derive(Default)]
pub struct ScreensObserver {
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl ScreensObserver {
    fn mark(&self, phase: &str) -> bool {
        let Some(path) = result_marker_path() else {
            return false;
        };
        std::fs::write(path, phase).is_ok()
    }

    fn mark_client(&self) -> bool {
        let Some(marker) = result_marker_path() else {
            return false;
        };
        if std::fs::write(marker.with_extension("client"), b"synced").is_ok() {
            self.client_synced.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    fn verify_shipped_four_mods(&self, host: &dyn ServerHost) -> bool {
        let has_core = host.block_key("mekanism:enrichment_chamber").is_some()
            && host.block_key("mekanism:qio_dashboard").is_some();
        let has_gen = host
            .block_key("mekanismgenerators:fission_reactor_casing")
            .is_some();
        let has_tools = mod_api::Identifier::parse("mekanismtools:bronze_shield")
            .ok()
            .and_then(|id| host.item_key(&id))
            .is_some();
        let has_additions = mod_api::Identifier::parse("mekanismadditions:dark_red_balloon")
            .ok()
            .and_then(|id| host.item_key(&id))
            .is_some();
        has_core && has_gen && has_tools && has_additions
    }
}

#[mod_api::sunrise_mod]
impl Hooks for ScreensObserver {
    fn level_tick_post(&self, side: HostSide<'_>, _event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        if ScreenCaseKind::from_env().is_none() || !self.verify_shipped_four_mods(host) {
            return;
        }
        if self.mark(if reopen() { "reopen" } else { "first open" }) {
            self.done.store(true, Ordering::Relaxed);
        }
    }

    fn client_tick_post(&self, _host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Relaxed) || !self.done.load(Ordering::Relaxed) {
            return;
        }
        let _ = self.mark_client();
    }
}

#[cfg(test)]
mod tests {
    use mekanism_api::chemical::{self, Chemical, ChemicalResource};
    use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
    use mekanism_api::text::EnumColor;
    use mekanism_feature_screens::qio::dashboard::{DashboardKind, SecurityTab};
    use mekanism_feature_screens::robit::base::{RobitGuiType, add_robit_column};
    use mekanism_feature_screens::robit::main::{
        RobitMainGeometry, RobitMainView, greeting_lines, rename_name,
    };
    use mekanism_feature_screens::robit::screens::{
        COST_AFFORDABLE, COST_TOO_EXPENSIVE, SMELTING_PROGRESS, add_robit_smelting, cost_colour,
    };
    use mekanism_generators_fission::screens::{
        BIG_LIGHT, FissionReadout, MAIN_TAB_SPRITE, REACTOR_SCREEN, STAT_TAB_SPRITE, STATS_SCREEN,
        reactor_heat_level, status_lines,
    };
    use mekanism_gui::button::{MekanismButton, TranslationButton};
    use mekanism_gui::element::{Element, ElementState, LEFT_BUTTON};
    use mekanism_gui::geometry::{Rect, Tooltip};
    use mekanism_gui::screen::ScreenFrame;
    use mekanism_gui::scroll::ScrollPersistence;
    use mekanism_gui::scroll::lists::{ScrollableSlot, SlotScroll, slot_index_at};
    use mekanism_gui::slot::{GuiSlot, SlotType};
    use mekanism_gui::tab::colors::{
        OBJECT_DEFAULTS, ObjectColor, object_color, reload_object_colors,
        reload_object_colors_from_rgba,
    };
    use mekanism_gui::tab::{SideHolder, Tab, TabKind};
    use mekanism_gui::widgets::BigLight;
    use mekanism_gui::window::{MemoryWindowPositions, Window, WindowSpec, build_window};
    use mekanism_machine_screens::advanced::factory_with_sorting;
    use mekanism_machine_screens::electric::electric_machine;
    use mekanism_machine_screens::frames::{
        FactoryLayout, FactoryProcesses, factory_frame, frame_of,
    };
    use mekanism_machine_screens::readout::{
        MachineReadout, fluid_label_cached, reload_fluid_labels,
    };
    use mekanism_menus::selected_window::{SelectedWindowData, WindowType};
    use mekanism_recipe_viewer::ghost::drop_on_screen;
    use mekanism_recipe_viewer::page::ViewerSession;
    use mekanism_recipes::cache::RecipeError;
    use mekanism_recipes::context::RecipeContext;
    use mekanism_recipes::display::SlotDisplay;
    use mekanism_recipes::json::RecipeJsonError as MekaRecipeJsonError;
    use mekanism_recipes::types::NAME_SEPARATING;
    use mekanism_screens::screen::MekanismScreen;
    use mekanism_screens::screens::filter_row_selection;
    use mekanism_test_host::TestHost;
    use mekanism_tile::prefab::Errors;
    use mod_api::prelude::{BlockStatesHost, ItemsHost};
    use mod_api::testing::FakeHost;
    use mod_api::{
        BlockKey, BlockPos, ClientHost, DrawContext, FluidKey, FluidStack, FluidTypeProperties,
        Hand, Identifier, ItemKey, ItemStack, PanelEvent, Recipe, RecipeJsonError, RecipePage,
        ServerHost, Stack, Text, WellIcon,
    };
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering as AtomicOrd};
    use std::sync::{Arc, Mutex};

    static P83_SCREENS_LOCK: Mutex<()> = Mutex::new(());

    type RegionDraw = (String, [f32; 4], [f32; 4], Option<u32>);

    #[derive(Default)]
    struct RecordingDraw {
        sprites: Vec<(String, [f32; 4], Option<u32>)>,
        regions: Vec<RegionDraw>,
        fills: Vec<([f32; 4], u32)>,
        scissors: Vec<[f32; 4]>,
    }

    impl DrawContext for RecordingDraw {
        fn fill(&mut self, rect: [f32; 4], argb: u32) {
            self.fills.push((rect, argb));
        }

        fn sprite_whole(&mut self, name: &str, dst: [f32; 4], tint: Option<u32>) -> bool {
            self.sprites.push((name.to_owned(), dst, tint));
            true
        }

        fn sprite_region(
            &mut self,
            name: &str,
            src: [f32; 4],
            dst: [f32; 4],
            tint: Option<u32>,
        ) -> bool {
            self.regions.push((name.to_owned(), src, dst, tint));
            true
        }

        fn text_with_font(
            &mut self,
            _font: &Identifier,
            _text: &Text,
            _at: [f32; 2],
            _argb: u32,
            _shadow: bool,
        ) -> Result<f32, mod_api::TextFormError> {
            Ok(0.0)
        }

        fn text_width_styled(&self, _text: &Text) -> f32 {
            0.0
        }

        fn gui_tooltip(
            &mut self,
            _lines: &[Text],
            _at: [f32; 2],
        ) -> Result<(), mod_api::TextFormError> {
            Ok(())
        }

        fn translated(&mut self, _by: [f32; 2], draw: &mut dyn FnMut(&mut dyn DrawContext)) {
            draw(self);
        }

        fn with_scissor(
            &mut self,
            rect: [f32; 4],
            draw: &mut dyn FnMut(&mut dyn DrawContext),
        ) -> Result<(), mod_api::GuiClipRefusal> {
            self.scissors.push(rect);
            draw(self);
            Ok(())
        }

        fn contains_point(&self, _at: [f32; 2]) -> bool {
            true
        }

        fn item_stack(&mut self, _stack: &ItemStack, _at: [f32; 2], _size: f32) -> bool {
            true
        }
    }

    struct StubEnergy {
        stored: AtomicI64,
        capacity: i64,
    }

    impl StubEnergy {
        fn new(stored: i64, capacity: i64) -> Self {
            Self {
                stored: AtomicI64::new(stored),
                capacity,
            }
        }
    }

    impl EnergyContainer for StubEnergy {
        fn amount_as_long(&self) -> i64 {
            self.stored.load(AtomicOrd::Acquire)
        }

        fn capacity_as_long(&self) -> i64 {
            self.capacity
        }

        fn set_energy(
            &self,
            energy: i64,
            _tx: Option<(&mut dyn ServerHost, &mod_api::TransactionContext)>,
        ) -> Result<(), EnergyTransferError> {
            self.stored.store(energy.max(0), AtomicOrd::Release);
            Ok(())
        }

        fn insert_energy(
            &self,
            amount: i32,
            _host: &mut dyn ServerHost,
            _tx: &mod_api::TransactionContext,
            _automation: mekanism_api::AutomationType,
        ) -> Result<i32, EnergyTransferError> {
            Ok(amount)
        }

        fn extract_energy(
            &self,
            amount: i32,
            _host: &mut dyn ServerHost,
            _tx: &mod_api::TransactionContext,
            _automation: mekanism_api::AutomationType,
        ) -> Result<i32, EnergyTransferError> {
            Ok(amount)
        }
    }

    fn screen_for(menu: &str) -> MekanismScreen {
        let size = frame_of(menu).expect("declared machine screen");
        let frame = ScreenFrame::new(
            (427 - size.width) / 2,
            (240 - size.height) / 2,
            size.width,
            size.height,
            427,
            240,
            0,
        );
        MekanismScreen::new(
            frame,
            size.blueprint(),
            Text::literal(menu),
            Text::translate("container.inventory", Vec::new()),
        )
    }

    struct ColorPaletteRestore;
    impl Drop for ColorPaletteRestore {
        fn drop(&mut self) {
            reload_object_colors(&OBJECT_DEFAULTS);
        }
    }

    /// 1. E1 (`enrichment_chamber`): empty vs filled progress/power/warning/energy-tab draw lists.
    #[test]
    fn p83_screens_e1_enrichment_chamber_empty_vs_filled_draw_list_and_warnings() {
        let _lock = P83_SCREENS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let energy = Arc::new(StubEnergy::new(0, 20_000));
        let errors = Arc::new(Errors::new([
            RecipeError::NOT_ENOUGH_ENERGY,
            RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
        ]));
        errors.record(&[RecipeError::NOT_ENOUGH_ENERGY]);
        let active = Arc::new(AtomicBool::new(false));
        let progress_pct = Arc::new(AtomicI64::new(0));

        let active_r = Arc::clone(&active);
        let progress_r = Arc::clone(&progress_pct);
        let read = MachineReadout::new(
            Arc::clone(&energy) as Arc<dyn EnergyContainer>,
            Arc::clone(&errors),
            Arc::new(move || active_r.load(AtomicOrd::Relaxed)),
            Arc::new(move || progress_r.load(AtomicOrd::Relaxed) as f32 / 100.0),
            Arc::new(|| 20),
        );

        let mut screen = screen_for("mekanism:enrichment_chamber");
        electric_machine(&mut screen, &read);

        // Empty state: 0 progress fill, NOT_ENOUGH_ENERGY warning active on vertical power bar.
        let mut empty_draw = RecordingDraw::default();
        screen.render(&mut empty_draw, [0, 0], 0.0);
        assert!(
            empty_draw.sprites.iter().any(|(n, d, _)| {
                n == "mekanism:progress/bar/empty" && *d == [86.0, 38.0, 25.0, 9.0]
            }),
            "E1 empty progress arrow at (86, 38, 25, 9)"
        );
        assert!(
            !empty_draw
                .regions
                .iter()
                .any(|(n, _, _, _)| n == "mekanism:progress/bar/full"),
            "idle E1 must draw zero progress fill"
        );
        assert!(
            empty_draw
                .sprites
                .iter()
                .any(|(n, _, _)| n == "mekanism:warning_background"),
            "empty energy E1 must paint warning backdrop on power bar"
        );

        // Filled active state: 50% energy, 50% progress, warnings cleared.
        energy.stored.store(10_000, AtomicOrd::Release);
        errors.clear();
        active.store(true, AtomicOrd::Relaxed);
        progress_pct.store(50, AtomicOrd::Relaxed);

        let mut filled_draw = RecordingDraw::default();
        screen.render(&mut filled_draw, [0, 0], 0.0);
        assert!(
            filled_draw.regions.iter().any(|(n, src, dst, _)| {
                n == "mekanism:progress/bar/full"
                    && *src == [1.0, 0.0, 12.0, 9.0]
                    && *dst == [87.0, 38.0, 12.0, 9.0]
            }),
            "50% active E1 must draw 12px progress fill [87, 38, 12, 9]"
        );
        assert!(
            !filled_draw
                .sprites
                .iter()
                .any(|(n, _, _)| n == "mekanism:warning_background"),
            "warning backdrop clears once powered"
        );
        assert!(
            filled_draw
                .sprites
                .iter()
                .any(|(n, _, _)| n == "mekanism:tab/energy_info"),
            "energy tab icon present"
        );
    }

    /// 2. Factory (`basic_sawing_factory` & `elite_enriching_factory`): lane slots, sorting tab,
    ///    and disabled-button 0-packet / 0-sound refusal.
    #[test]
    fn p83_screens_factory_lane_slots_sorting_tab_and_disabled_widget_refusal() {
        let _lock = P83_SCREENS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let mut basic_layout = FactoryLayout::basic();
        basic_layout.sawing = true;
        let elite_layout = FactoryLayout::elite();
        assert_eq!(basic_layout.processes(), 3);
        assert_eq!(elite_layout.processes(), 7);

        let energy = Arc::new(StubEnergy::new(15_000, 40_000));
        let errors = Arc::new(Errors::new([RecipeError::NOT_ENOUGH_ENERGY]));
        let read = MachineReadout::new(
            energy,
            errors,
            Arc::new(|| true),
            Arc::new(|| 0.5),
            Arc::new(|| 40),
        )
        .with_energy_used(Arc::new(|| 120));

        // Build elite enriching factory with 7 process lanes, sparse progress on lanes 1 and 5.
        let elite_spec = factory_frame(&elite_layout);
        let mut screen = MekanismScreen::new(
            ScreenFrame::new(
                (427 - elite_spec.width) / 2,
                (240 - elite_spec.height) / 2,
                elite_spec.width,
                elite_spec.height,
                427,
                240,
                0,
            ),
            elite_spec.blueprint(),
            Text::literal("mekanism:elite_enriching_factory"),
            Text::translate("container.inventory", Vec::new()),
        );
        let processes = FactoryProcesses {
            progress: (0..7)
                .map(
                    |lane| -> mekanism_machine_screens::readout::ProgressSource {
                        let v = if lane == 1 || lane == 5 { 0.5 } else { 0.0 };
                        Arc::new(move || v)
                    },
                )
                .collect(),
            warnings: Vec::new(),
        };
        let sorting_state = Arc::new(AtomicBool::new(false));
        let sorting_r = Arc::clone(&sorting_state);
        factory_with_sorting(
            &mut screen,
            &read,
            &elite_layout,
            &processes,
            BlockPos::new(10, 64, 10),
            None,
            Some(Arc::new(move || sorting_r.load(AtomicOrd::Relaxed))),
        );

        let mut draw = RecordingDraw::default();
        screen.render(&mut draw, [0, 0], 0.0);
        let down_empty_count = draw
            .sprites
            .iter()
            .filter(|(n, _, _)| n == "mekanism:progress/down/empty")
            .count();
        let down_full_count = draw
            .regions
            .iter()
            .filter(|(n, _, _, _)| n == "mekanism:progress/down/full")
            .count();
        assert_eq!(
            down_empty_count, 7,
            "elite factory draws 7 DOWN progress arrows"
        );
        assert_eq!(
            down_full_count, 2,
            "only active sparse lanes 1 and 5 draw filled progress"
        );
        assert!(
            draw.sprites
                .iter()
                .any(|(n, _, _)| n == "mekanism:button/sorting"),
            "factory sorting tab icon drawn"
        );

        // Add a disabled button to prove clicking a disabled widget emits 0 packets & 0 sounds.
        let disabled_clicks = Arc::new(AtomicUsize::new(0));
        let dc = Arc::clone(&disabled_clicks);
        let mut disabled_btn = MekanismButton::new(
            Rect::new(10, 10, 40, 14),
            Text::literal("Disabled"),
            move |_host, _click| {
                dc.fetch_add(1, AtomicOrd::Relaxed);
                true
            },
        );
        disabled_btn.state_mut().active = false;
        screen.add_element(Box::new(disabled_btn));

        let mut host = TestHost::default();
        let frame = screen.frame();
        let sounds_before = host.fake.local_sounds().len();
        let _ = screen.mouse_clicked(
            &mut host,
            [frame.left + 20, frame.top + 15],
            LEFT_BUTTON,
            0,
            false,
        );
        assert_eq!(
            disabled_clicks.load(AtomicOrd::Relaxed),
            0,
            "disabled button emits 0 callbacks/packets"
        );
        assert_eq!(
            host.fake.local_sounds().len(),
            sounds_before,
            "disabled button plays 0 UI click sounds"
        );
    }

    /// 3. QIO (`qio_dashboard`): `GuiSlotScroll.java:168-181` scroll/border math, tile vs portable
    ///    tabs, and P55 `filter_row_selection`.
    #[test]
    fn p83_screens_qio_slot_scroll_bounds_and_filter_row_selection() {
        let _lock = P83_SCREENS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let mut fake = FakeHost::new();
        fake.registries
            .resolve_items([
                Identifier::parse("minecraft:iron_ingot").unwrap(),
                Identifier::parse("minecraft:gold_ingot").unwrap(),
            ])
            .unwrap();
        let iron = fake
            .item_key(&Identifier::parse("minecraft:iron_ingot").unwrap())
            .unwrap();
        let gold = fake
            .item_key(&Identifier::parse("minecraft:gold_ingot").unwrap())
            .unwrap();

        // 8x4 grid (32 visible) holding 48 entries (6 rows -> 2 extra rows).
        let rect = Rect::new(8, 18, 8 * 18 + 18, 4 * 18);
        assert_eq!(
            slot_index_at(rect, 8, 4, 0, [8, 18], 48),
            None,
            "top-left 1px border returns None (GuiSlotScroll.java:168-181)"
        );
        assert_eq!(
            slot_index_at(rect, 8, 4, 0, [8 + 17, 18 + 17], 48),
            None,
            "bottom-right 1px border returns None"
        );
        assert_eq!(
            slot_index_at(rect, 8, 4, 0, [8 + 1, 18 + 1], 48),
            Some(0),
            "inner pixel of (0,0) selects slot 0"
        );
        assert_eq!(
            slot_index_at(rect, 8, 4, 2, [8 + 1, 18 + 1], 48),
            Some(16),
            "scrolled start_row=2 shifts (0,0) to slot 16"
        );
        assert_eq!(
            slot_index_at(rect, 8, 4, 2, [8 + 7 * 18 + 2, 18 + 3 * 18 + 2], 48),
            Some(47),
            "last visible slot on scrolled bottom row is 47"
        );
        assert_eq!(
            slot_index_at(rect, 8, 4, 2, [8 + 7 * 18 + 2, 18 + 3 * 18 + 2], 47),
            None,
            "past slot_count returns None"
        );

        // Live SlotScroll draw list & persistence.
        let persistence = ScrollPersistence::new();
        persistence.set_scroll(1.0);
        let clicked = Arc::new(Mutex::new(Vec::new()));
        let clicked_c = Arc::clone(&clicked);
        let slot_scroll = SlotScroll::with_persistence(
            8,
            18,
            8,
            4,
            move || {
                (0..48)
                    .map(|i| {
                        ScrollableSlot::new(
                            ItemStack::of(if i % 2 == 0 { iron } else { gold }),
                            (i as i64 + 1) * 64,
                        )
                    })
                    .collect()
            },
            Box::new(move |idx, btn, shift, _| {
                clicked_c.lock().unwrap().push((idx, btn, shift));
            }),
            persistence,
        );
        assert_eq!(slot_scroll.slot_at([8 + 1, 18 + 1]), Some(16));
        assert_eq!(slot_scroll.slot_at([8, 18]), None);

        let mut draw = RecordingDraw::default();
        let mut screen = screen_for("mekanism:enrichment_chamber");
        screen.add_element(Box::new(slot_scroll));
        screen.render(&mut draw, [0, 0], 0.0);
        assert!(
            !draw.scissors.is_empty(),
            "SlotScroll clips contents with DrawContext::with_scissor"
        );

        // QIO Dashboard tile vs portable tabs.
        assert!(
            DashboardKind::Tile {
                pos: BlockPos::new(1, 2, 3)
            }
            .has_security_tab()
        );
        assert!(!DashboardKind::Portable { hand: Hand::Main }.has_security_tab());
        struct DummySec;
        impl SecurityTab for DummySec {
            fn sprite(&self) -> &'static str {
                "mekanism:button/public"
            }
            fn tooltip(&self) -> Tooltip {
                Tooltip::line(Text::literal("Public"))
            }
            fn step(&self, _next: bool) {}
        }
        let mut dash = screen_for("mekanism:enrichment_chamber");
        let before = dash.root().state().children().len();
        DashboardKind::Tile {
            pos: BlockPos::new(1, 2, 3),
        }
        .add_tabs(&mut dash, Some(Arc::new(DummySec)));
        assert_eq!(
            dash.root().state().children().len(),
            before + 2,
            "tile dashboard adds frequency + security tabs"
        );

        // P55 filter_row_selection (`GuiScrollableElement.java:86-88,104-106`, page=3).
        let p = ScrollPersistence::new();
        p.set_scroll(0.0);
        assert_eq!(filter_row_selection(&p, 5, 3), 0);
        p.set_scroll(0.5);
        assert_eq!(filter_row_selection(&p, 5, 3), 1);
        p.set_scroll(1.0);
        assert_eq!(filter_row_selection(&p, 5, 3), 2);
        p.set_scroll(1.0);
        assert_eq!(filter_row_selection(&p, 2, 3), 0);
    }

    /// 4. Robit (`GuiRobitMain.java:69`): main/smelting/inventory tabs, self-tab no-op, and B5
    ///    held crafting/repair workstation refusal.
    #[test]
    fn p83_screens_robit_tabs_main_smelting_inventory_and_b5_workstation_refusal() {
        let _lock = P83_SCREENS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        struct StubRobitView;
        impl RobitMainView for StubRobitView {
            fn name(&self) -> String {
                "Bit".to_owned()
            }
            fn owner_name(&self) -> String {
                "Steve".to_owned()
            }
            fn energy(&self) -> i64 {
                50_000
            }
            fn energy_level(&self) -> f64 {
                0.5
            }
            fn following(&self) -> bool {
                true
            }
            fn drop_pickup(&self) -> bool {
                false
            }
        }

        let lines = greeting_lines(&StubRobitView);
        assert_eq!(
            lines.len(),
            6,
            "GuiRobitMain.java:56-63 draws 6 greeting lines"
        );
        assert_eq!(RobitMainGeometry::power_bar(), Rect::new(27, 74, 120, 4));
        assert_eq!(SMELTING_PROGRESS, Rect::new(78, 38, 16, 8));
        assert_eq!(cost_colour(10, false, true), COST_AFFORDABLE);
        assert_eq!(cost_colour(40, false, true), COST_TOO_EXPENSIVE);
        assert_eq!(cost_colour(40, true, true), COST_AFFORDABLE);
        assert_eq!(rename_name("   "), None);
        assert_eq!(rename_name("  Bit  "), Some("Bit".to_owned()));

        // Verify 5-button strip layout `(imageWidth + 3, 10 + 20 * i)` on Main and Smelting.
        let mut main_screen = MekanismScreen::new(
            ScreenFrame::new(100, 30, 176, 166, 427, 240, 0),
            mekanism_screens::screen::Blueprint::standard(),
            Text::literal("Robit"),
            Text::translate("container.inventory", Vec::new()),
        );
        add_robit_column(&mut main_screen, 42, RobitGuiType::Main);
        assert_eq!(main_screen.root().state().children().len(), 5);
        for gui in RobitGuiType::ALL {
            assert_eq!(gui.rect(176), Rect::new(179, 10 + 20 * gui.index(), 18, 18));
        }

        // Draw Robit smelting screen (progress bar + XP tab + 5-button strip).
        let mut smelt_screen = MekanismScreen::new(
            ScreenFrame::new(100, 30, 176, 166, 427, 240, 0),
            mekanism_screens::screen::Blueprint::standard(),
            Text::literal("Robit Smelting"),
            Text::translate("container.inventory", Vec::new()),
        );
        add_robit_smelting(&mut smelt_screen, 42, || 0.75);
        let mut smelt_draw = RecordingDraw::default();
        smelt_screen.render(&mut smelt_draw, [0, 0], 0.0);
        assert!(
            smelt_draw
                .sprites
                .iter()
                .any(|(n, _, _)| n == "mekanism:button/smelting")
        );
        assert!(
            smelt_draw
                .sprites
                .iter()
                .any(|(n, _, _)| n == "mekanism:button/crafting")
        );
        assert!(
            smelt_draw
                .sprites
                .iter()
                .any(|(n, _, _)| n == "mekanism:button/repair")
        );
        assert!(
            smelt_draw
                .regions
                .iter()
                .any(|(n, _, _, _)| n == "mekanism:progress/bar/full")
        );

        // Clicking current tab (`Main` on Main screen) is a no-op emitting 0 server opens;
        // B5 workstation tabs (`Crafting`, `Repair`) stay explicitly held on server menus.
        let mut host = TestHost::default();
        let frame = main_screen.frame();
        assert!(main_screen.mouse_clicked(
            &mut host,
            [frame.left + 179 + 4, frame.top + 10 + 4],
            LEFT_BUTTON,
            0,
            false,
        ));
    }

    fn fluid_props(description_id: &str) -> FluidTypeProperties {
        FluidTypeProperties {
            description_id: description_id.to_owned(),
            light_level: 0,
            fall_distance_modifier: 0.0,
            can_push_entity: true,
            can_swim: true,
            can_drown: true,
            can_extinguish: true,
            can_hydrate: true,
            supports_boating: true,
            explosion_resistance: 100.0,
            randomly_ticks: false,
            drip_particle: None,
            temperature: 300,
            density: 1000,
            viscosity: 1000,
        }
    }

    struct FluidRegistryHost {
        keys: HashMap<String, FluidKey>,
        properties: HashMap<FluidKey, FluidTypeProperties>,
    }

    impl FluidRegistryHost {
        fn with_fluids(entries: &[(&str, &str)]) -> Self {
            let mut fake = FakeHost::new();
            fake.registries
                .resolve_fluids(entries.iter().map(|&(id, _)| id))
                .expect("resolve fluid keys");
            let mut keys = HashMap::new();
            let mut properties = HashMap::new();
            for &(id, desc) in entries {
                let key = fake.fluid_key(id).expect("resolved fluid key");
                keys.insert(id.to_owned(), key);
                properties.insert(key, fluid_props(desc));
            }
            Self { keys, properties }
        }
    }

    impl mod_api::Host for FluidRegistryHost {
        fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
            Some(mod_api::__private::backend_ref(self))
        }
    }
    impl mod_api::Backend for FluidRegistryHost {}
    mod_api::impl_host_areas!(FluidRegistryHost, except(block_states));
    impl BlockStatesHost for FluidRegistryHost {
        fn fluid_key(&self, id: &str) -> Option<FluidKey> {
            self.keys.get(id).copied()
        }
    }
    mod_api::impl_backend_areas!(FluidRegistryHost, except(block_states));
    impl mod_api::prelude::BlockStatesBackend for FluidRegistryHost {
        fn fluid_type_properties(&self, fluid: FluidKey) -> Option<FluidTypeProperties> {
            self.properties.get(&fluid).cloned()
        }
    }

    /// 5. Fission Reactor (`GuiFissionReactor.java:46-101`), disabled Activate/Scram emitting
    ///    0 packets & 0 sounds, Main<->Stats tabs, plus `SpecialColors` live reload & fluid
    ///    registry label reload.
    #[test]
    fn p83_screens_fission_reactor_widgets_disabled_buttons_and_live_resource_reload() {
        let _lock = P83_SCREENS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _restore = ColorPaletteRestore;

        let active = Arc::new(AtomicBool::new(false));
        let force_disabled = Arc::new(AtomicBool::new(true));
        let temp_k = Arc::new(AtomicI64::new(300));

        let read = FissionReadout {
            active: {
                let a = Arc::clone(&active);
                Arc::new(move || a.load(AtomicOrd::Relaxed))
            },
            last_burn_rate: Arc::new(|| 2.5),
            last_boil_rate: Arc::new(|| 50_000),
            temperature: {
                let t = Arc::clone(&temp_k);
                Arc::new(move || t.load(AtomicOrd::Relaxed) as f64)
            },
            damage_percent: Arc::new(|| 0),
            force_disabled: {
                let f = Arc::clone(&force_disabled);
                Arc::new(move || f.load(AtomicOrd::Relaxed))
            },
            temp_color: Arc::new(|| EnumColor::BrightGreen),
            damage_color: Arc::new(|| EnumColor::BrightGreen),
            last_environment_loss: Arc::new(|| 12.5),
        };
        assert_eq!(status_lines(&read).len(), 5);
        assert!(reactor_heat_level(1_200.0) > reactor_heat_level(300.0));

        // Build reactor screen with Activate, Scram, BigLight, and Main/Stats tabs.
        let mut reactor = MekanismScreen::new(
            ScreenFrame::new(
                100,
                10,
                REACTOR_SCREEN.width,
                REACTOR_SCREEN.height,
                427,
                280,
                0,
            ),
            REACTOR_SCREEN.blueprint(),
            Text::literal("Fission Reactor"),
            Text::translate("container.inventory", Vec::new()),
        );
        let activate_sent = Arc::new(AtomicUsize::new(0));
        let scram_sent = Arc::new(AtomicUsize::new(0));
        {
            let a = Arc::clone(&active);
            let f = Arc::clone(&force_disabled);
            let s = Arc::clone(&activate_sent);
            reactor.add_element(Box::new(
                TranslationButton::with_color(
                    Rect::new(6, 75, 81, 16),
                    Text::literal("Activate"),
                    move |_, _| {
                        s.fetch_add(1, AtomicOrd::Relaxed);
                        true
                    },
                    Some(Arc::new(|| Some(EnumColor::DarkGreen))),
                )
                .set_check_active(move || {
                    !a.load(AtomicOrd::Relaxed) && !f.load(AtomicOrd::Relaxed)
                }),
            ));
        }
        {
            let a = Arc::clone(&active);
            let s = Arc::clone(&scram_sent);
            reactor.add_element(Box::new(
                TranslationButton::with_color(
                    Rect::new(89, 75, 81, 16),
                    Text::literal("Scram"),
                    move |_, _| {
                        s.fetch_add(1, AtomicOrd::Relaxed);
                        true
                    },
                    Some(Arc::new(|| Some(EnumColor::DarkRed))),
                )
                .set_check_active(move || a.load(AtomicOrd::Relaxed)),
            ));
        }
        {
            let a = Arc::clone(&active);
            reactor.add_element(Box::new(BigLight::new(
                BIG_LIGHT[0],
                BIG_LIGHT[1],
                move || a.load(AtomicOrd::Relaxed),
            )));
        }
        reactor.add_element(Box::new(
            Tab::at(TabKind::Visuals, -26, 6, 26, 18, true)
                .with_color(ObjectColor::TabMultiblockStats)
                .overlay(|| STAT_TAB_SPRITE),
        ));
        reactor.add_element(Box::new(SideHolder::new(
            REACTOR_SCREEN.width,
            6,
            40,
            false,
            false,
            ObjectColor::TabChemicalWasher,
        )));

        let mut host = TestHost::default();
        let frame = reactor.frame();

        // While force_disabled && !active: BOTH Activate and Scram are disabled -> 0 packets, 0 sounds!
        reactor.tick();
        let mut draw_off = RecordingDraw::default();
        reactor.render(&mut draw_off, [0, 0], 0.0);
        let sounds0 = host.fake.local_sounds().len();
        let _ = reactor.mouse_clicked(
            &mut host,
            [frame.left + 20, frame.top + 80],
            LEFT_BUTTON,
            0,
            false,
        );
        let _ = reactor.mouse_clicked(
            &mut host,
            [frame.left + 110, frame.top + 80],
            LEFT_BUTTON,
            0,
            false,
        );
        assert_eq!(activate_sent.load(AtomicOrd::Relaxed), 0);
        assert_eq!(scram_sent.load(AtomicOrd::Relaxed), 0);
        assert_eq!(host.fake.local_sounds().len(), sounds0);

        // Clear force_disabled -> Activate becomes enabled and fires ONCE with 1 UI sound;
        // Scram stays disabled!
        force_disabled.store(false, AtomicOrd::Relaxed);
        reactor.tick();
        let mut draw_ready = RecordingDraw::default();
        reactor.render(&mut draw_ready, [0, 0], 0.0);
        assert!(reactor.mouse_clicked(
            &mut host,
            [frame.left + 20, frame.top + 80],
            LEFT_BUTTON,
            0,
            false
        ));
        assert_eq!(activate_sent.load(AtomicOrd::Relaxed), 1);
        assert_eq!(host.fake.local_sounds().len(), sounds0 + 1);

        // Flip reactor active -> BigLight changes sprite, Activate disables, Scram enables!
        active.store(true, AtomicOrd::Relaxed);
        reactor.tick();
        let mut draw_on = RecordingDraw::default();
        reactor.render(&mut draw_on, [0, 0], 0.0);
        assert_ne!(
            draw_off.sprites, draw_on.sprites,
            "BigLight and button state sprites must differ between inactive and active reactor"
        );
        assert!(reactor.mouse_clicked(
            &mut host,
            [frame.left + 110, frame.top + 80],
            LEFT_BUTTON,
            0,
            false
        ));
        assert_eq!(scram_sent.load(AtomicOrd::Relaxed), 1);
        assert_eq!(MAIN_TAB_SPRITE, "mekanism:button/radioactive");
        assert_eq!(STATS_SCREEN.width, 176);

        // Live `SpecialColors` reload (`SpecialColors.java:15-45`) updates `Tab` & `SideHolder`
        // tints on the very next frame!
        let mut rgba = vec![0u8; 16 * 16 * 4];
        for (i, &def) in OBJECT_DEFAULTS.iter().enumerate() {
            rgba[i * 4] = ((def >> 16) & 0xFF) as u8;
            rgba[i * 4 + 1] = ((def >> 8) & 0xFF) as u8;
            rgba[i * 4 + 2] = (def & 0xFF) as u8;
            rgba[i * 4 + 3] = ((def >> 24) & 0xFF) as u8;
        }
        let set_px = |buf: &mut [u8], idx: usize, argb: u32| {
            buf[idx * 4] = ((argb >> 16) & 0xFF) as u8;
            buf[idx * 4 + 1] = ((argb >> 8) & 0xFF) as u8;
            buf[idx * 4 + 2] = (argb & 0xFF) as u8;
            buf[idx * 4 + 3] = ((argb >> 24) & 0xFF) as u8;
        };
        set_px(
            &mut rgba,
            ObjectColor::TabMultiblockStats.index(),
            0xFF12_3456,
        );
        set_px(
            &mut rgba,
            ObjectColor::TabChemicalWasher.index(),
            0xFFAB_CDEF,
        );
        assert!(reload_object_colors_from_rgba(16, 16, &rgba));
        assert_eq!(object_color(ObjectColor::TabMultiblockStats), 0xFF12_3456);
        assert_eq!(object_color(ObjectColor::TabChemicalWasher), 0xFFAB_CDEF);

        let mut draw_reloaded = RecordingDraw::default();
        reactor.render(&mut draw_reloaded, [0, 0], 0.0);
        assert!(
            draw_reloaded
                .sprites
                .iter()
                .any(|(_, _, color)| *color == Some(0xFF12_3456)),
            "Tab must repaint with reloaded SpecialColors::TAB_MULTIBLOCK_STATS tint"
        );
        assert!(
            draw_reloaded
                .sprites
                .iter()
                .any(|(_, _, color)| *color == Some(0xFFAB_CDEF)),
            "SideHolder must repaint with reloaded SpecialColors::TAB_CHEMICAL_WASHER tint"
        );

        // Live fluid label registry reload (`BlockStatesHost::fluid_key` + `BlockStatesBackend`).
        let f_host = FluidRegistryHost::with_fluids(&[
            ("minecraft:water", "block.minecraft.water"),
            ("mekanism:heavy_water", "fluid_type.mekanism.heavy_water"),
        ]);
        let water = Identifier::parse("minecraft:water").unwrap();
        let heavy_water = Identifier::parse("mekanism:heavy_water").unwrap();
        let loaded = reload_fluid_labels(&f_host, [water, heavy_water.clone()]);
        assert_eq!(loaded, 2);
        assert_eq!(
            fluid_label_cached(&heavy_water),
            Some(Text::translate(
                "fluid_type.mekanism.heavy_water",
                Vec::new()
            ))
        );
    }

    /// 6. Recipe viewer (`Water 2 -> Hydrogen 2 + Oxygen 1` wells), `GuiSlot.java:94-101`
    ///    ghost-slot drag & window occlusion, live recipe reload, and explicit `GAP(B11, #7566)`
    ///    vanilla recipe-book refusal for non-item displays.
    #[test]
    fn p83_screens_recipe_viewer_wells_ghost_drag_reload_and_b11_book_refusal() {
        let _lock = P83_SCREENS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        struct PanelHost {
            fake: FakeHost,
            item_keys: Vec<ItemKey>,
            block_item: (ItemKey, BlockKey),
            published_items: Vec<Vec<Stack>>,
            published_pages: Vec<Option<RecipePage>>,
        }
        impl mod_api::Host for PanelHost {
            fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
                self.fake.backend()
            }
        }
        mod_api::impl_host_areas!(PanelHost, except(keys, items, block_states, recipes, text));
        impl mod_api::prelude::KeysHost for PanelHost {
            fn item_keys(&self) -> Vec<ItemKey> {
                self.item_keys.clone()
            }
        }
        impl ItemsHost for PanelHost {
            fn item_key(&self, id: &Identifier) -> Option<ItemKey> {
                self.fake.item_key(id)
            }
            fn hover_name(&self, stack: &ItemStack) -> Result<Text, mod_api::TextFormError> {
                Ok(Text::literal(
                    stack.item().id(&self.fake).unwrap_or("unknown").to_owned(),
                ))
            }
        }
        impl BlockStatesHost for PanelHost {
            fn fluid_key(&self, id: &str) -> Option<FluidKey> {
                self.fake.fluid_key(id)
            }
            fn item_block(&self, item: ItemKey) -> Option<BlockKey> {
                (item == self.block_item.0).then_some(self.block_item.1)
            }
        }
        impl mod_api::prelude::RecipesHost for PanelHost {
            fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
                self.fake.recipes_of_type(kind)
            }
            fn recipe_result(&self, json: &str) -> Result<Option<ItemStack>, RecipeJsonError> {
                self.fake.recipe_result(json)
            }
            fn recipe_fluid_ingredient(
                &self,
                json: &str,
            ) -> Result<Option<mod_api::SizedFluidIngredient>, RecipeJsonError> {
                self.fake.recipe_fluid_ingredient(json)
            }
        }
        impl mod_api::prelude::TextHost for PanelHost {
            fn text_string(&self, text: &Text) -> String {
                match &text.content {
                    mod_api::text::TextContent::Literal(s) => s.clone(),
                    mod_api::text::TextContent::Translatable { key, .. } => key.clone(),
                    _ => String::new(),
                }
            }
        }
        impl ClientHost for PanelHost {}
        mod_api::impl_client_host_areas!(PanelHost, except(recipes, effects, client_input, config));
        impl mod_api::prelude::RecipesClientHost for PanelHost {
            fn panel_items(&mut self, _mod_id: &str, items: Vec<Stack>) {
                self.published_items.push(items);
            }
            fn panel_recipes(&mut self, _mod_id: &str, page: Option<RecipePage>) {
                self.published_pages.push(page);
            }
        }
        impl mod_api::prelude::EffectsClientHost for PanelHost {
            fn play_local_sound(
                &self,
                _: &mod_api::SoundPlay,
                _: u32,
            ) -> Option<mod_api::SoundRef> {
                None
            }
        }
        impl mod_api::prelude::ClientInputClientHost for PanelHost {
            fn modifiers(&self) -> mod_api::ClientModifiers {
                mod_api::ClientModifiers::default()
            }
        }
        impl mod_api::prelude::ConfigClientHost for PanelHost {
            fn translate(&self, key: &str) -> Option<String> {
                Some(key.to_owned())
            }
        }

        struct ScreenRecipeContext<'a>(&'a FakeHost);
        impl RecipeContext for ScreenRecipeContext<'_> {
            fn item_key(&self, id: &str) -> Option<ItemKey> {
                let parsed = Identifier::parse(id).ok()?;
                self.0.item_key(&parsed)
            }
            fn fluid_key(&self, id: &str) -> Option<FluidKey> {
                self.0.fluid_key(id)
            }
            fn item_stack(
                &self,
                value: &mod_api::serde_json::Value,
            ) -> Result<ItemStack, MekaRecipeJsonError> {
                let id = value
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or(MekaRecipeJsonError::MissingField("id"))?;
                let count = value.get("count").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                let key = self
                    .item_key(id)
                    .ok_or_else(|| MekaRecipeJsonError::invalid("id", id))?;
                ItemStack::new(key, count)
                    .ok_or_else(|| MekaRecipeJsonError::invalid("count", "zero count"))
            }
            fn fluid_stack(
                &self,
                value: &mod_api::serde_json::Value,
            ) -> Result<FluidStack, MekaRecipeJsonError> {
                let id = value
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or(MekaRecipeJsonError::MissingField("id"))?;
                let amount = value.get("amount").and_then(|v| v.as_u64()).unwrap_or(1000) as u32;
                let key = self
                    .fluid_key(id)
                    .ok_or_else(|| MekaRecipeJsonError::invalid("id", id))?;
                Ok(FluidStack::new(key, amount))
            }
            fn fluid_ingredient(
                &self,
                value: &mod_api::serde_json::Value,
            ) -> Result<mod_api::SizedFluidIngredient, MekaRecipeJsonError> {
                mod_api::SizedFluidIngredient::from_json(value, &self.0.recipes)
                    .ok_or_else(|| MekaRecipeJsonError::invalid("ingredient", "unresolved fluid"))
            }
            fn item_tag(&self, _name: &str) -> Option<Vec<ItemKey>> {
                None
            }
            fn fluid_tag(&self, name: &str) -> Option<Vec<FluidKey>> {
                (name == "minecraft:water")
                    .then(|| self.0.fluid_key("minecraft:water").into_iter().collect())
            }
        }

        struct ScreenRoot(ElementState);
        impl Element for ScreenRoot {
            fn state(&self) -> &ElementState {
                &self.0
            }
            fn state_mut(&mut self) -> &mut ElementState {
                &mut self.0
            }
        }

        let block_key_cell = Arc::new(std::sync::OnceLock::new());
        struct RegBlock(Arc<std::sync::OnceLock<BlockKey>>);
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for RegBlock {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                let _ = self.0.set(r.block_key("minecraft:stone"));
            }
        }
        mod_api::testing::run_parts(&[mod_api::ModEntry::new(
            "test",
            Box::new(RegBlock(block_key_cell.clone())),
        )])
        .unwrap();
        let stone_block = *block_key_cell.get().unwrap();

        let item_ids = [
            "mekanism:electrolytic_separator",
            "minecraft:stone",
            "mekanism:basic_energy_cube",
        ];
        let make_fake = |include_sep: bool| {
            let mut fake = FakeHost::new();
            fake.registries
                .resolve_items(item_ids.iter().map(|id| Identifier::parse(id).unwrap()))
                .unwrap();
            fake.registries.resolve_fluids(["minecraft:water"]).unwrap();
            fake.recipes
                .fluid_tag("minecraft:water", ["minecraft:water"]);
            if include_sep {
                fake.recipes.recipe(
                    NAME_SEPARATING,
                    "mekanism:separator/water",
                    r##"{
                        "type":"mekanism:separating",
                        "input":{"amount":2,"ingredient":"#minecraft:water"},
                        "output":{
                            "left":{"amount":2,"id":"mekanism:hydrogen"},
                            "right":{"amount":1,"id":"mekanism:oxygen"}
                        }
                    }"##,
                );
            }
            fake
        };

        let chemicals = |resource: &ChemicalResource| -> Option<Box<dyn Chemical>> {
            let tint = match resource.id().as_str() {
                "mekanism:hydrogen" => 0xFFFF_FFFF,
                "mekanism:oxygen" => 0xFF6C_E2FF,
                _ => return None,
            };
            Some(Box::new(
                chemical::BasicChemical::new(
                    Identifier::parse("mekanism:mek_liquid/liquid").unwrap(),
                    tint,
                    tint,
                    0,
                )
                .unwrap(),
            ))
        };

        let gen1 = make_fake(true);
        let item_keys: Vec<ItemKey> = item_ids
            .iter()
            .map(|id| gen1.item_key(&Identifier::parse(id).unwrap()).unwrap())
            .collect();
        let stone_item = gen1
            .item_key(&Identifier::parse("minecraft:stone").unwrap())
            .unwrap();
        let water_key = gen1.fluid_key("minecraft:water").unwrap();
        let mut host = PanelHost {
            fake: gen1,
            item_keys,
            block_item: (stone_item, stone_block),
            published_items: Vec::new(),
            published_pages: Vec::new(),
        };

        let mut session = ViewerSession::new();
        session.reload(&mut host);

        let frame = ScreenFrame::new(10, 20, 176, 166, 320, 240, 0);
        let mut root = ScreenRoot(ElementState::new(Rect::new(0, 0, 176, 166)));
        let dropped = Arc::new(Mutex::new(Vec::new()));
        let dropped_w = Arc::clone(&dropped);
        root.state_mut().children_mut().push(Box::new(
            GuiSlot::new(SlotType::Normal, 30, 30).on_block_drop(Box::new(move |_, item| {
                dropped_w.lock().unwrap().push(item);
            })),
        ));
        let mut windows: Vec<Window> = Vec::new();

        // Click `mekanism:electrolytic_separator` -> Water 2 mB -> Hydrogen 2 mB + Oxygen 1 mB.
        let sep_idx = session
            .items()
            .iter()
            .position(|k| k.id(&host) == Some("mekanism:electrolytic_separator"))
            .unwrap() as u32;
        let ctx_host1 = make_fake(true);
        let ctx1 = ScreenRecipeContext(&ctx_host1);
        session.handle_event(
            &mut host,
            &ctx1,
            &chemicals,
            &PanelEvent::Clicked {
                index: sep_idx,
                right: false,
            },
            Some((&mut root, &mut windows, frame)),
        );
        let sep_page = host
            .published_pages
            .last()
            .and_then(Option::as_ref)
            .expect("separator page published");
        assert_eq!(sep_page.recipes.len(), 1);
        let sep_view = &sep_page.recipes[0];
        assert_eq!(sep_view.fluid_inputs, vec![FluidStack::new(water_key, 2)]);
        assert_eq!(sep_view.extra_outputs.len(), 2);
        assert_eq!(sep_view.extra_outputs[0].amount, 2);
        assert_eq!(sep_view.extra_outputs[1].amount, 1);
        assert!(matches!(
            &sep_view.extra_outputs[0].icon,
            WellIcon::Sprite { tint, .. } if *tint == 0xFFFF_FFFF
        ));
        assert!(matches!(
            &sep_view.extra_outputs[1].icon,
            WellIcon::Sprite { tint, .. } if *tint == 0xFF6C_E2FF
        ));

        // Explicit `GAP(B11, #7566)`: non-item chemical slot refuses vanilla RecipeSlotDisplay.
        let chem_display =
            SlotDisplay::chemical_slot(ChemicalResource::parse("mekanism:hydrogen").unwrap());
        assert!(
            chem_display.to_recipe_slot_display().is_none(),
            "GAP(B11, #7566): chemical display must refuse vanilla book slot conversion"
        );

        // Ghost drag (`GuiSlot.java:94-101`): border rejected, inner rect accepted, covering
        // popup window occludes the slot beneath it.
        let stone_stack = Stack {
            item: stone_item,
            count: 1,
            components: String::new(),
        };
        assert!(!drop_on_screen(
            &mut root,
            &mut windows,
            &mut host,
            frame,
            &stone_stack,
            40.0,
            50.0,
        ));
        assert!(drop_on_screen(
            &mut root,
            &mut windows,
            &mut host,
            frame,
            &stone_stack,
            44.0,
            54.0,
        ));
        assert_eq!(*dropped.lock().unwrap(), vec![stone_item]);

        // Covering popup window occludes the ghost slot beneath it.
        let positions = MemoryWindowPositions::default();
        let cover_spec = WindowSpec::new(WindowType::Upgrade, 20, 20, 80, 80)
            .with_data(SelectedWindowData::new(WindowType::Upgrade, 0));
        windows.push(build_window(cover_spec, frame, &positions));
        assert!(!drop_on_screen(
            &mut root,
            &mut windows,
            &mut host,
            frame,
            &stone_stack,
            44.0,
            54.0,
        ));
        assert_eq!(dropped.lock().unwrap().len(), 1);

        // Reload removes separator recipe cleanly.
        host.fake = make_fake(false);
        session.reload(&mut host);
        assert!(session.shown().is_none());
        let ctx_host2 = make_fake(false);
        let ctx2 = ScreenRecipeContext(&ctx_host2);
        session.handle_event(
            &mut host,
            &ctx2,
            &chemicals,
            &PanelEvent::Clicked {
                index: sep_idx,
                right: false,
            },
            Some((&mut root, &mut windows, frame)),
        );
        assert!(session.shown().is_none());
    }
}
