// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The five single-block generators' screens: `GuiBioGenerator` (47 Java lines), `GuiGasGenerator`
//! (47), `GuiHeatGenerator` (61), `GuiSolarGenerator` (47) and `GuiWindGenerator` (58).
//!
//! All five are the same shape: a left armour [`SideHolder`] before the slots, the standard tabs
//! and warning tab, an inner screen or tank gauge, the energy tab, and a vertical power bar on the
//! right. Two add a state icon (the solar and wind generators' [`StateTexture`]), and the heat
//! generator adds [`HeatTab`] on the left and moves its warning tab to the right edge.
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiBioGenerator` | side holder (-26, 6, 26, 98), inner screen (48, 23, 80, 40), energy tab (one `PRODUCING` line), power bar (164, 15, 52), fluid bar (7, 15, 4, 52), left warning tab |
//! | `GuiGasGenerator` | side holder (-26, 6, 26, 98), energy tab (`fuelDensity * used`), chemical gauge WIDE (55, 18), power bar (164, 15, 52), burn rate beside inventory label, left warning tab |
//! | `GuiHeatGenerator` | side holder (-26, 6, 26, 98), energy tab (production rate), fluid gauge WIDE (55, 18), power bar (164, 15, 52), heat tab (-26, 109, 26, 26), right warning tab (176, 109, 26, 26) |
//! | `GuiSolarGenerator` | side holder (-26, 6, 26, 98), inner screen (40, 23, 96, 40), energy tab, power bar (164, 15, 52), state icon (18, 35), left warning tab |
//! | `GuiWindGenerator` | side holder (-26, 6, 26, 98), inner screen (48, 21, 80, 44), energy tab, power bar (164, 15, 52), state icon (18, 35), left warning tab |
//!
//! Every one is `dynamicSlots`, so its slots are the menu's own (`frames::GENERATOR_FRAME`), and the
//! element order is Java's: the side holder before `super.addGuiElements()`, then the screen's own
//! elements in `addGuiElements` order.

use std::sync::Arc;

use mekanism_api::lang::MekanismLang;
use mekanism_api::math::clamp_to_long;
use mekanism_api::temperature::TemperatureUnit;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_gui::element::Element;
use mekanism_gui::gauge::{Gauge, GaugeType};
use mekanism_gui::geometry::Tooltip;
use mekanism_gui::tab::Tab;
use mekanism_gui::widgets::InnerScreen;
use mekanism_machine_screens::readout::{ScreenTabs, chemical_gauge, fluid_bar, fluid_gauge};
use mekanism_screens::screen::MekanismScreen;
use mekanism_util::text::energy_display::EnergyDisplay;
use mekanism_util::text::text_utils::{format_float, format_int};
use mod_api::Text;

use crate::element::{HeatTab, SideHolder, StateTexture};
use crate::lang;
use crate::readout::{
    GeneratorReadout, TankView, energy_container_text, energy_tab, energy_text, vertical_power_bar,
};

/// Where `GuiSideHolder` puts the armour column on these five screens: 26 wide and 98 tall at
/// (-26, 6) (`GuiSideHolder.create(this, -26, 6, 98, true, true, SpecialColors.TAB_ARMOR_SLOTS)`).
pub const SIDE_HOLDER: [i32; 4] = [-26, 6, 26, 98];

/// Where `GuiHeatTab` sits on the heat generator's panel: 26 by 26 at (-26, 109).
pub const HEAT_TAB: [i32; 4] = [-26, 109, 26, 26];

/// The y `GuiWarningTab` sits at when the heat tab pushed it off the left edge, and that it hangs
/// off the right one (`new GuiWarningTab(this, warningTracker, false)`).
pub const WARNING_TAB_RIGHT_Y: i32 = 109;

fn add_warning_tab(screen: &mut MekanismScreen, left: bool) {
    let tab = Tab::warnings(screen.warnings_shared(), left, screen.blueprint().width);
    screen.add_element(Box::new(tab));
}

/// `GuiBioGenerator.addGuiElements`: the side holder, standard tabs, inner screen of energy, bio
/// fuel and production, energy tab, power bar and fluid bar on the left.
pub fn bio_generator(screen: &mut MekanismScreen, read: Arc<GeneratorReadout>, tabs: &ScreenTabs) {
    screen.add_element(Box::new(SideHolder::armor_slots()));
    tabs.add(screen);
    add_warning_tab(screen, true);

    let inner_read = Arc::clone(&read);
    let mut inner = InnerScreen::with_text(48, 23, 80, 40, move || {
        vec![
            energy_text(inner_read.energy.amount_as_long()),
            translated(
                lang::STORED_BIO_FUEL,
                vec![Text::literal(format_int(inner_read.fuel().amount))],
            ),
            producing_text(inner_read.values.active(), inner_read.rate()),
        ]
    });
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    let tab_read = Arc::clone(&read);
    screen.add_element(Box::new(energy_tab(move || {
        vec![producing_text(tab_read.values.active(), tab_read.rate())]
    })));

    screen.add_element(Box::new(vertical_power_bar(
        read.energy.clone(),
        164,
        15,
        52,
    )));

    let bar_read = Arc::clone(&read);
    let view: TankView = Arc::new(move || bar_read.fuel());
    screen.add_element(Box::new(fluid_bar(&view, 7, 15, 4, 52, false)));
}

/// `GuiGasGenerator.addGuiElements`: the side holder, standard tabs, energy tab of the cached
/// fuel's rate, fuel gauge and power bar, plus the burn rate beside the inventory label.
pub fn gas_generator(screen: &mut MekanismScreen, read: Arc<GeneratorReadout>, tabs: &ScreenTabs) {
    screen.add_element(Box::new(SideHolder::armor_slots()));
    tabs.add(screen);
    add_warning_tab(screen, true);

    let tab_read = Arc::clone(&read);
    screen.add_element(Box::new(energy_tab(move || {
        // `MathUtils.clampToLong(fuelDensity * tile.getUsed())`: a double product truncated.
        let production =
            clamp_to_long(tab_read.rate() as f64 * f64::from(tab_read.values.i32_at("used")));
        vec![producing_text(true, production)]
    })));

    let gauge_read = Arc::clone(&read);
    let view: TankView = Arc::new(move || gauge_read.fuel());
    let gauge: Gauge = chemical_gauge(&view, GaugeType::WIDE, 55, 18);
    screen.add_element(Box::new(gauge));

    screen.add_element(Box::new(vertical_power_bar(
        read.energy.clone(),
        164,
        15,
        52,
    )));

    // `renderInventoryTextAndOther(g, GAS_BURN_RATE.translate(tile.getUsed()))`.
    let width = screen.blueprint().width;
    let labels = screen.root_mut().text_mut();
    if let Some(label) = labels.inventory.clone() {
        let [x, y] = labels.inventory_label;
        labels.draw_inventory = false;
        labels.extra = Some(Box::new(move |draw, time| {
            let rate = Text::translate(
                lang::GAS_BURN_RATE,
                vec![Text::literal(format_int(i64::from(
                    read.values.i32_at("used"),
                )))],
            );
            mekanism_screens::screen::text::draw_inventory_text_and_other(
                draw, &label, &rate, x, y, width, 0, time,
            );
        }));
    }
}

/// `GuiHeatGenerator.addGuiElements`: the side holder, standard tabs, energy tab of the production
/// rate, lava gauge, power bar, heat tab on the left and warning tab moved to the right edge.
pub fn heat_generator(
    screen: &mut MekanismScreen,
    read: Arc<GeneratorReadout>,
    tabs: &ScreenTabs,
    heat_unit: Arc<dyn Fn() -> TemperatureUnit + Send + Sync>,
    on_heat_tab_click: impl FnMut(bool) + Send + 'static,
) {
    screen.add_element(Box::new(SideHolder::armor_slots()));
    tabs.add(screen);
    // `GuiHeatGenerator.addWarningTab`: moved to the right edge so it clears the heat tab.
    add_warning_tab(screen, false);

    let tab_read = Arc::clone(&read);
    screen.add_element(Box::new(energy_tab(move || {
        vec![producing_text(true, tab_read.rate())]
    })));

    let gauge_read = Arc::clone(&read);
    let view: TankView = Arc::new(move || gauge_read.fuel());
    let gauge: Gauge = fluid_gauge(&view, GaugeType::WIDE, 55, 18);
    screen.add_element(Box::new(gauge));

    screen.add_element(Box::new(vertical_power_bar(
        read.energy.clone(),
        164,
        15,
        52,
    )));

    let tooltip_read = Arc::clone(&read);
    let tooltip_unit = Arc::clone(&heat_unit);
    let heat_tab = HeatTab::new(
        Arc::new(move || {
            let temp = mekanism_util::mekanism::get_temperature_display(
                tooltip_read.values.f64_at("temperature"),
                TemperatureUnit::Kelvin,
                true,
            );
            let transfer = mekanism_util::mekanism::get_temperature_display(
                tooltip_read.values.f64_at("transfer_loss"),
                TemperatureUnit::Kelvin,
                false,
            );
            let environment = mekanism_util::mekanism::get_temperature_display(
                tooltip_read.values.f64_at("environment_loss"),
                TemperatureUnit::Kelvin,
                false,
            );
            Tooltip::new(vec![
                MekanismLang::Temperature.translate_args(&[TextArg::from(temp)]),
                MekanismLang::TransferredRate.translate_args(&[TextArg::from(transfer)]),
                MekanismLang::DissipatedRate.translate_args(&[TextArg::from(environment)]),
                // `MekanismLang.UNIT.translate(MekanismConfig.local.tempUnit.get())`, whose
                // translation key is the unit's short one (`TemperatureUnit.getTranslationKey`).
                MekanismLang::Unit.translate_args(&[TextArg::from(
                    tooltip_unit().short_lang_entry().translate(),
                )]),
            ])
        }),
        heat_unit,
        on_heat_tab_click,
    );
    screen.add_element(Box::new(heat_tab));
}

/// `GuiSolarGenerator.addGuiElements`: the side holder, standard tabs, inner screen of energy and
/// production, energy tab, power bar and sun state.
pub fn solar_generator(
    screen: &mut MekanismScreen,
    read: Arc<GeneratorReadout>,
    tabs: &ScreenTabs,
) {
    screen.add_element(Box::new(SideHolder::armor_slots()));
    tabs.add(screen);
    add_warning_tab(screen, true);

    let inner_read = Arc::clone(&read);
    let mut inner = InnerScreen::with_text(40, 23, 96, 40, move || {
        vec![
            energy_container_text(&inner_read.energy),
            producing_text(true, inner_read.rate()),
        ]
    });
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    let tab_read = Arc::clone(&read);
    screen.add_element(Box::new(energy_tab(move || {
        vec![producing_text(true, tab_read.rate())]
    })));

    screen.add_element(Box::new(vertical_power_bar(
        read.energy.clone(),
        164,
        15,
        52,
    )));

    let state_read = Arc::clone(&read);
    screen.add_element(Box::new(StateTexture::new(
        18,
        35,
        Arc::new(move || state_read.values.bool_at("sees_sun")),
        "mekanismgenerators:state/sees_sun",
        "mekanismgenerators:state/no_sun",
    )));
}

/// `GuiWindGenerator.addGuiElements`: the side holder, standard tabs, inner screen of energy,
/// power and why the rotor stands still, energy tab, power bar and wind state.
pub fn wind_generator(screen: &mut MekanismScreen, read: Arc<GeneratorReadout>, tabs: &ScreenTabs) {
    screen.add_element(Box::new(SideHolder::armor_slots()));
    tabs.add(screen);
    add_warning_tab(screen, true);

    let inner_read = Arc::clone(&read);
    let mut inner = InnerScreen::with_text(48, 21, 80, 44, move || {
        let mut lines = vec![
            energy_container_text(&inner_read.energy),
            translated(lang::POWER, vec![energy_text(inner_read.rate())]),
        ];
        if !inner_read.values.active() {
            let reason = if inner_read.values.bool_at("blacklisted") {
                lang::NO_WIND
            } else {
                lang::SKY_BLOCKED
            };
            // `reason.translateColored(EnumColor.DARK_RED)`
            lines.push(mekanism_api::text::color(
                Text::translate(reason, Vec::new()),
                EnumColor::DarkRed.default_rgb(),
            ));
        }
        lines
    });
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    let tab_read = Arc::clone(&read);
    screen.add_element(Box::new(energy_tab(move || {
        vec![producing_text(tab_read.values.active(), tab_read.rate())]
    })));

    screen.add_element(Box::new(vertical_power_bar(
        read.energy.clone(),
        164,
        15,
        52,
    )));

    let state_read = Arc::clone(&read);
    screen.add_element(Box::new(StateTexture::new(
        18,
        35,
        Arc::new(move || state_read.values.active()),
        "mekanismgenerators:state/wind_on",
        "mekanismgenerators:state/wind_off",
    )));
}

/// `PRODUCING_AMOUNT.translate(active ? gui.energyDisplayOf(amount) : EnergyDisplay.ZERO)`: the
/// line every generator's energy tab and inner screen shows.
pub fn producing_text(active: bool, amount: i64) -> Text {
    let display = if active {
        energy_text(amount)
    } else {
        EnergyDisplay::ZERO.text_component()
    };
    Text::translate(lang::PRODUCING_AMOUNT, vec![display])
}

/// A translated key with arguments already built (`LangEntry.translate`'s one-argument form).
fn translated(key: &str, args: Vec<Text>) -> Text {
    Text::translate(key, args)
}

/// The float form of a turbine statistic (`TextUtils.format(double)`), for the two screens that
/// print a rate rather than a count.
pub fn format_rate(value: f64) -> Text {
    Text::literal(format_float(value))
}

/// Build only the elements belonging to the menu the server opened.
pub fn elements(
    path: &'static str,
    facts: mekanism_tile::TileFacts,
    temperature_unit: fn() -> TemperatureUnit,
    change_unit: fn(bool),
) -> mekanism_screens::screen::registry::ScreenElements {
    use mekanism_generators::ids;
    use mekanism_screens::tile::TileTabs;
    let plan = crate::readout::menu_plan(path);
    Arc::new(move |screen, sources| {
        let Some([x, y, z]) = sources.pos else { return };
        let tabs = ScreenTabs::new(mod_api::BlockPos::new(x, y, z), TileTabs::of(facts));
        let read = Arc::new(GeneratorReadout::new(plan.clone(), sources));
        match path {
            ids::BIO_GENERATOR_BLOCK => bio_generator(screen, read, &tabs),
            ids::GAS_BURNING_GENERATOR_BLOCK => gas_generator(screen, read, &tabs),
            ids::HEAT_GENERATOR_BLOCK => {
                heat_generator(screen, read, &tabs, Arc::new(temperature_unit), change_unit)
            }
            ids::WIND_GENERATOR_BLOCK => wind_generator(screen, read, &tabs),
            ids::SOLAR_GENERATOR_BLOCK | ids::ADVANCED_SOLAR_GENERATOR_BLOCK => {
                solar_generator(screen, read, &tabs)
            }
            _ => unreachable!("not a simple generator"),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_generators::{block_types, ids};
    use mekanism_gui::screen::ScreenFrame;
    use mekanism_screens::screen::registry::{ElementSources, MenuData};
    use mekanism_tile::TileFacts;

    fn build_screen(path: &'static str, slots: &[i32]) -> MekanismScreen {
        let blueprint = crate::frames::GENERATOR_FRAME.blueprint();
        let frame = ScreenFrame::new(0, 0, blueprint.width, blueprint.height, 320, 240, 0);
        let mut screen = MekanismScreen::new(
            frame,
            blueprint,
            Text::literal(path),
            Text::translate("container.inventory", Vec::new()),
        );
        let kind = block_types::simple_generators()
            .into_iter()
            .find(|k| k.id().split_once(':').is_some_and(|(_, p)| p == path))
            .expect("simple generator block type");
        let facts = TileFacts::of(&kind, false);
        let data = MenuData::new();
        data.set(slots);
        let menu_id = ids::menu_id(path);
        let sources = ElementSources {
            window: 1,
            menu: menu_id.clone(),
            block: Some(menu_id),
            pos: Some([10, 64, -3]),
            backing_slots: 0,
            player_slots: 36,
            data_slots: slots.len(),
            extra: Vec::new(),
            data,
            opening: None,
            payloads: Default::default(),
        };
        let builder = elements(path, facts, || TemperatureUnit::Kelvin, |_| {});
        builder(&mut screen, &sources);
        screen
    }

    fn child_layout(screen: &MekanismScreen) -> Vec<(&'static str, [i32; 4])> {
        screen
            .root()
            .state()
            .children()
            .iter()
            .map(|child| {
                let rect = child.rect();
                (
                    child.element_type(),
                    [rect.x, rect.y, rect.width, rect.height],
                )
            })
            .collect()
    }

    #[test]
    fn all_six_simple_generator_screens_mount_side_holder_warning_tab_and_java_elements() {
        // GuiBioGenerator.java:30-44, GuiGasGenerator.java:27-40, GuiHeatGenerator.java:32-60,
        // GuiSolarGenerator.java:27-39, GuiWindGenerator.java:31-51.
        // Every screen mounts SideHolder at (-26, 6, 26, 98) first, then the upgrade window tab
        // from `tabs.add(screen)` at (176, 6, 26, 18) (`AttributeUpgradeSupport.MUFFLING_ONLY`),
        // then the warning tab; HeatGenerator moves its warning tab to the right edge (176, 109)
        // to clear HeatTab at (-26, 109).
        const UPGRADE_TAB: [i32; 4] = [176, 6, 26, 18];

        let bio = build_screen(ids::BIO_GENERATOR_BLOCK, &[0; 10]);
        assert_eq!(
            child_layout(&bio),
            vec![
                ("side_holder", SIDE_HOLDER),
                ("tab", UPGRADE_TAB),
                ("tab", [-26, 109, 26, 26]),
                ("inner_screen", [48, 23, 80, 40]),
                ("tab", [-26, 137, 26, 26]),
                ("bar", [164, 15, 6, 54]),
                ("bar", [7, 15, 6, 54]),
            ]
        );

        let gas = build_screen(ids::GAS_BURNING_GENERATOR_BLOCK, &[0; 11]);
        assert_eq!(
            child_layout(&gas),
            vec![
                ("side_holder", SIDE_HOLDER),
                ("tab", UPGRADE_TAB),
                ("tab", [-26, 109, 26, 26]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [55, 18, 66, 50]),
                ("bar", [164, 15, 6, 54]),
            ]
        );

        let mut heat = build_screen(ids::HEAT_GENERATOR_BLOCK, &[0; 16]);
        assert_eq!(
            child_layout(&heat),
            vec![
                ("side_holder", SIDE_HOLDER),
                ("tab", UPGRADE_TAB),
                ("tab", [176, WARNING_TAB_RIGHT_Y, 26, 26]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [55, 18, 66, 50]),
                ("bar", [164, 15, 6, 54]),
                ("heat_tab", HEAT_TAB),
            ]
        );
        // Warning tab stays hidden while no warning is active, and becomes visible once a redstone
        // warning is tracked on the screen (`GuiWarningTab.java`).
        heat.tick();
        assert!(!heat.root().state().children()[2].state().visible);
        let redstone_tabs = ScreenTabs::new(
            mod_api::BlockPos::new(10, 64, -3),
            mekanism_screens::tile::TileTabs::of(TileFacts {
                supports_redstone: true,
                ..TileFacts::default()
            }),
        )
        .with_redstone(mekanism_screens::tile::RedstoneTabState {
            control: mekanism_tile::RedstoneControl::High,
            activated: false,
        });
        redstone_tabs.add(&mut heat);
        heat.tick();
        assert!(heat.root().state().children()[2].state().visible);

        for solar_id in [
            ids::SOLAR_GENERATOR_BLOCK,
            ids::ADVANCED_SOLAR_GENERATOR_BLOCK,
        ] {
            let solar = build_screen(solar_id, &[0; 7]);
            assert_eq!(
                child_layout(&solar),
                vec![
                    ("side_holder", SIDE_HOLDER),
                    ("tab", UPGRADE_TAB),
                    ("tab", [-26, 109, 26, 26]),
                    ("inner_screen", [40, 23, 96, 40]),
                    ("tab", [-26, 137, 26, 26]),
                    ("bar", [164, 15, 6, 54]),
                    ("state_texture", [18, 35, 16, 16]),
                ],
                "{solar_id}"
            );
        }

        let wind = build_screen(ids::WIND_GENERATOR_BLOCK, &[0; 7]);
        assert_eq!(
            child_layout(&wind),
            vec![
                ("side_holder", SIDE_HOLDER),
                ("tab", UPGRADE_TAB),
                ("tab", [-26, 109, 26, 26]),
                ("inner_screen", [48, 21, 80, 44]),
                ("tab", [-26, 137, 26, 26]),
                ("bar", [164, 15, 6, 54]),
                ("state_texture", [18, 35, 16, 16]),
            ]
        );
    }
}
