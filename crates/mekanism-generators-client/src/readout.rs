// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Generator screens read the server's energy, fuel and production through the open menu.

use std::sync::Arc;

use mekanism_api::energy::EnergyContainer;
use mekanism_api::text::HasTextComponent;
use mekanism_gui::bar::{Bar, PowerContents};
use mekanism_gui::gauge::TankReadout;
use mekanism_gui::geometry::Tooltip;
use mekanism_gui::tab::{Tab, TabKind};
use mekanism_machine_screens::readout::MachineReadout;
use mekanism_util::text::energy_display::EnergyDisplay;
use mod_api::Text;

/// A tank's contents as a gauge or bar draws them, read every frame (package D2's `TankSource`).
pub type TankView = Arc<dyn Fn() -> TankReadout + Send + Sync>;

/// `gui.energyDisplayOf(long)`: the amount with a zero maximum
/// (`EnergyDisplay.of(energy, 0, hasShiftDown())`, whose shift branch a screen without a keyboard
/// cannot take).
pub fn energy_text(energy: i64) -> Text {
    EnergyDisplay::of(energy, false).text_component()
}

/// `gui.energyDisplayOf(EnergyHandler)`: the stored amount over the container's capacity.
pub fn energy_container_text(energy: &Arc<dyn EnergyContainer>) -> Text {
    EnergyDisplay::of_with_max(energy.amount_as_long(), energy.capacity_as_long(), false)
        .text_component()
}

/// A vertical power bar, 4 pixels wide and `height` tall inside its border
/// (`new GuiVerticalPowerBar(gui, container, x, y[, height])`), reading `energy`.
pub fn vertical_power_bar(energy: Arc<dyn EnergyContainer>, x: i32, y: i32, height: i32) -> Bar {
    Bar::vertical_power(PowerContents::container(energy, None, true), x, y, height)
}

/// The energy tab with the lines a generator builds itself (`new GuiEnergyTab(gui, gui -> List)`).
pub fn energy_tab(info: impl Fn() -> Vec<Text> + Send + 'static) -> Tab {
    MachineReadout::energy_tab_with(info)
}

/// A tab whose lines are rebuilt each frame (`Tab::tooltip`), for a tab whose kind's default
/// tooltip is not the one a generator shows.
pub fn tooltip_tab(kind: TabKind, tooltip: impl Fn() -> Tooltip + Send + 'static) -> Tab {
    Tab::left(kind).tooltip(tooltip)
}

use mekanism_generators::ids;
use mekanism_machine_screens::readout::{MenuEnergy, menu_values};
use mekanism_screens::screen::registry::ElementSources;
use mekanism_tile::menu_data::{MenuPlan, MenuShape, MenuValues};

/// Both ends use the same layout. Wide amounts and temperatures retain all their bits.
pub fn menu_plan(path: &str) -> MenuPlan {
    let mut shape = MenuShape {
        energy: Some(true),
        active: true,
        ..Default::default()
    };
    match path {
        ids::BIO_GENERATOR_BLOCK | ids::GAS_BURNING_GENERATOR_BLOCK | ids::HEAT_GENERATOR_BLOCK => {
            shape.extras.extend([("fuel", 2), ("tank_capacity", 2)]);
            shape.payloads.push("fuel_appearance");
            if path == ids::GAS_BURNING_GENERATOR_BLOCK {
                shape.extras.push(("used", 1));
            } else if path == ids::HEAT_GENERATOR_BLOCK {
                shape.extras.extend([
                    ("temperature", 2),
                    ("transfer_loss", 2),
                    ("environment_loss", 2),
                ]);
            }
        }
        ids::WIND_GENERATOR_BLOCK => shape.extras.push(("blacklisted", 1)),
        ids::SOLAR_GENERATOR_BLOCK | ids::ADVANCED_SOLAR_GENERATOR_BLOCK => {
            shape.extras.push(("sees_sun", 1))
        }
        _ => unreachable!("not a simple generator"),
    }
    MenuPlan::of(&shape)
}

/// The held resource's tooltip and fill. The tank's numeric contents travel as data slots.
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct FuelAppearance {
    pub translation: String,
    pub sprite: Option<String>,
    pub tint: u32,
}

pub struct GeneratorReadout {
    pub values: MenuValues,
    pub energy: Arc<dyn EnergyContainer>,
}

impl GeneratorReadout {
    pub fn new(plan: MenuPlan, sources: &ElementSources) -> Self {
        let values = menu_values(plan, sources);
        Self {
            energy: Arc::new(MenuEnergy::new(&values)),
            values,
        }
    }

    pub fn fuel(&self) -> TankReadout {
        let look = self
            .values
            .payload::<Option<FuelAppearance>>("fuel_appearance")
            .flatten();
        TankReadout {
            amount: self.values.i64_at("fuel"),
            capacity: self.values.i64_at("tank_capacity"),
            resource: look
                .as_ref()
                .map(|v| Text::translate(&v.translation, Vec::new())),
            tint: look.as_ref().map_or(u32::MAX, |v| v.tint),
            sprite: look.and_then(|v| v.sprite),
        }
    }

    pub fn rate(&self) -> i64 {
        i64::from(self.values.energy_per_tick())
    }
}
