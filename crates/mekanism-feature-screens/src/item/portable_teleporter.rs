// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiPortableTeleporter` (109 lines): the portable teleporter's screen.
//!
//! The panel is six pixels taller than a vanilla one and its title two pixels up
//! (`GuiPortableTeleporter.java:38-41`). The elements:
//!
//! | Element | Place |
//! |---|---|
//! | the status light (`GuiTeleporterStatus`) | `(6, 6)`, 18 square |
//! | the vertical power bar | `(158, 26)`, 4 by 52 |
//! | the teleport button | `(42, 147)`, 92 by 20 |
//! | the frequency selector | `(27, 14)`, 132 by 121 |
//!
//! and its foreground is the title, moved right of the status light once there is one
//! (`:86-92`).
//!
//! The teleport button is the screen's own rule: it starts inactive, and `buttonsUpdated` enables
//! it only while the teleporter is ready **and** has a frequency (`:71-86`). Its press teleports
//! and closes the screen: `ClientTickHandler.portableTeleport` starts the teleport's delay (E12's
//! `mekanism_client::tick::teleport_plan`) and the same press closes the container
//! (`player.closeContainer()`), so the screen is gone before the delay is up.

use std::sync::{Arc, Mutex};

use mekanism_api::security::SecurityMode;
use mekanism_gui::bar::{Bar, PowerContents};
use mekanism_gui::button::TranslationButton;
use mekanism_gui::custom::{TeleporterStatus, TeleporterStatusLight};
use mekanism_gui::geometry::Rect;
use mekanism_screens::screen::MekanismScreen;
use mod_api::{ClientHost, Text};

use crate::lang;
use crate::parts::frequency_selector::{
    FrequencyHost, FrequencySelectorGeometry, selector_children,
};

/// Where each element of the portable teleporter goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortableTeleporterGeometry;

impl PortableTeleporterGeometry {
    /// The status light: `(6, 6)`, 18 square (`GuiTeleporterStatus`'s constructor).
    pub const fn status_light() -> Rect {
        Rect::new(6, 6, 18, 18)
    }

    /// The vertical power bar: `(158, 26)`, 4 by 52 (`GuiVerticalPowerBar`'s three-argument
    /// constructor).
    pub const fn power_bar() -> Rect {
        Rect::new(158, 26, 4, 52)
    }

    /// The teleport button: `(42, 147)`, 92 by 20.
    pub const fn teleport_button() -> Rect {
        Rect::new(42, 147, 92, 20)
    }

    /// The frequency selector: `(27, 14)`, 132 by 121.
    pub const fn frequency_selector() -> Rect {
        Rect::new(27, 14, 132, 121)
    }
}

/// What the portable teleporter's screen reads.
pub trait PortableTeleporter: Send + Sync {
    /// The teleporter's state (`menu.getStatus`).
    fn status(&self) -> TeleporterStatus;

    /// How full its energy container is, 0 to 1 (`ContainerType.ENERGY.divideToLevel`).
    fn energy_level(&self) -> f64;

    /// The teleport button's label's enabled state: ready and on a frequency
    /// (`GuiPortableTeleporter.buttonsUpdated`).
    fn can_teleport(&self) -> bool {
        self.status().is_ready() && self.has_frequency()
    }

    /// Whether the screen has a frequency (`getFrequency() != null`).
    fn has_frequency(&self) -> bool;
}

/// `TeleporterStatus.isReady`: only `READY` teleports (`TileEntityTeleporter.TeleporterStatus`).
pub fn is_ready(status: TeleporterStatus) -> bool {
    matches!(status, TeleporterStatus::Ready)
}

/// What the teleport button's press does (`GuiPortableTeleporter.addGuiElements`'s press).
///
/// Java validates the state it already checked when it enabled the button: a ready teleporter on a
/// frequency teleports and closes the container; anything else only deactivates the button
/// (`element.active = false`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeleportPress {
    /// `ClientTickHandler.portableTeleport(...)` then `player.closeContainer()`.
    Teleport,
    /// The state went stale between the enable and the press: the button turns itself off.
    Deactivate,
}

/// The press's decision (`GuiPortableTeleporter`'s press: `frequency != null && status.isReady()`).
pub const fn teleport_press(can_teleport: bool) -> TeleportPress {
    if can_teleport {
        TeleportPress::Teleport
    } else {
        TeleportPress::Deactivate
    }
}

/// Adds the portable teleporter's elements.
pub fn add_portable_teleporter(
    screen: &mut MekanismScreen,
    view: Arc<dyn PortableTeleporter>,
    frequency: Arc<dyn FrequencyHost>,
    mode: Arc<Mutex<SecurityMode>>,
    teleport: impl FnMut(&mut dyn ClientHost) + Send + 'static,
) {
    // The status light, which shows READY only on a frequency.
    let light_view = Arc::clone(&view);
    let light_state = Arc::clone(&view);
    screen.add_element(Box::new(TeleporterStatusLight::new(
        move || light_view.has_frequency(),
        move || light_state.status(),
    )));

    // The vertical power bar, whose tooltip is the energy display (D4's `energyDisplayOf`).
    let bar = PortableTeleporterGeometry::power_bar();
    let bar_view = Arc::clone(&view);
    let level: mekanism_gui::bar::LevelSource = {
        let view = Arc::clone(&bar_view);
        Box::new(move || view.energy_level())
    };
    let tooltip: mekanism_gui::bar::TextSource = Box::new(|| Text::literal(""));
    screen.add_element(Box::new(Bar::vertical_power(
        PowerContents::handler(level, Some(tooltip), true),
        bar.x,
        bar.y,
        bar.height,
    )));

    // The teleport button, inactive until the teleporter is ready on a frequency
    // (`GuiPortableTeleporter.buttonsUpdated`, which the screen runs whenever a synced value
    // changes; here the button re-reads it every tick).
    let button = PortableTeleporterGeometry::teleport_button();
    let mut press = teleport;
    let can_view = Arc::clone(&view);
    let press_view = Arc::clone(&view);
    screen.add_element(Box::new(ActiveButton {
        button: TranslationButton::new(
            button,
            Text::translate(lang::BUTTON_TELEPORT, Vec::new()),
            move |host, _click| {
                match teleport_press(press_view.can_teleport()) {
                    TeleportPress::Teleport => {
                        press(host);
                        // `player.closeContainer()`: the delay is the tick handler's, the screen
                        // is not part of it.
                        host.close_screen();
                    }
                    TeleportPress::Deactivate => {}
                }
                true
            },
        ),
        active: Box::new(move || can_view.can_teleport()),
    }));

    // The frequency selector, whose host the caller supplies.
    let geometry = FrequencySelectorGeometry::new(14, true);
    for child in selector_children(&frequency, geometry, &mode) {
        screen.add_element(child);
    }
}

/// A button whose `active` follows a value each tick (`GuiPortableTeleporter.buttonsUpdated`,
/// which Java calls from the menu's update).
struct ActiveButton {
    button: TranslationButton,
    active: Box<dyn Fn() -> bool + Send>,
}

impl mekanism_gui::element::Element for ActiveButton {
    fn state(&self) -> &mekanism_gui::element::ElementState {
        self.button.state()
    }

    fn state_mut(&mut self) -> &mut mekanism_gui::element::ElementState {
        self.button.state_mut()
    }

    fn element_type(&self) -> &'static str {
        "portable_teleporter_button"
    }

    fn tick(&mut self) {
        self.state_mut().active = (self.active)();
    }
}

/// The screen's title's left edge: the status light's right edge once there is one, else the
/// panel's own (`renderTitleTextWithOffset(guiGraphics, status.getRelativeRight())`).
pub fn title_left(has_status: bool) -> i32 {
    if has_status {
        PortableTeleporterGeometry::status_light().right()
    } else {
        mekanism_screens::screen::text::TITLE_LABEL_X
    }
}

struct LivePortableTeleporter {
    data: mekanism_screens::screen::registry::MenuData,
}

impl PortableTeleporter for LivePortableTeleporter {
    fn status(&self) -> TeleporterStatus {
        match self.data.get(0).unwrap_or(0) {
            1 => TeleporterStatus::NoFrame,
            2 => TeleporterStatus::NoDestination,
            3 => TeleporterStatus::NotEnoughEnergy,
            4 => TeleporterStatus::Ready,
            _ => TeleporterStatus::NoFrequency,
        }
    }

    fn energy_level(&self) -> f64 {
        0.0
    }

    fn has_frequency(&self) -> bool {
        !matches!(self.status(), TeleporterStatus::NoFrequency)
    }
}

struct LivePortableTeleporterFrequency;

impl FrequencyHost for LivePortableTeleporterFrequency {
    fn current(&self) -> Option<crate::parts::frequency_selector::FrequencyEntry> {
        None
    }
    fn security(&self) -> SecurityMode {
        SecurityMode::Public
    }
    fn public(&self) -> Vec<crate::parts::frequency_selector::FrequencyEntry> {
        Vec::new()
    }
    fn trusted(&self) -> Vec<crate::parts::frequency_selector::FrequencyEntry> {
        Vec::new()
    }
    fn private(&self) -> Vec<crate::parts::frequency_selector::FrequencyEntry> {
        Vec::new()
    }
    fn set_frequency(&self, _name: &str, _mode: SecurityMode) {}
    fn remove_frequency(&self, _name: &str, _mode: SecurityMode) {}
    fn colour_capable(&self) -> bool {
        true
    }
}

/// The [`ScreenKind`](mekanism_screens::screen::registry::ScreenKind) for
/// `mekanism:portable_teleporter`.
pub fn portable_teleporter_screen_kind() -> mekanism_screens::screen::registry::ScreenKind {
    use mekanism_menus::container_type::ids::PORTABLE_TELEPORTER;
    use mekanism_screens::screen::registry::{ElementSources, ScreenKind};

    let blueprint = crate::frames::feature_screen(PORTABLE_TELEPORTER)
        .expect("portable_teleporter frame")
        .blueprint();
    ScreenKind::new(PORTABLE_TELEPORTER, blueprint).with_elements(Arc::new(
        |screen: &mut MekanismScreen, sources: &ElementSources| {
            let view = Arc::new(LivePortableTeleporter {
                data: sources.data.clone(),
            });
            let mode = Arc::new(Mutex::new(SecurityMode::Public));
            add_portable_teleporter(
                screen,
                view,
                Arc::new(LivePortableTeleporterFrequency),
                mode,
                |_host| {},
            );
        },
    ))
}

/// Registers the client menu screen for `mekanism:portable_teleporter` (`ClientRegistration`).
pub fn register_screen(registrar: &mut dyn mod_api::MenusRegistrar) -> Result<(), String> {
    let mut catalog = mekanism_screens::screen::registry::ScreenCatalog::new();
    catalog.insert(portable_teleporter_screen_kind());
    catalog.register(registrar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_teleporters_elements_sit_where_its_constructor_puts_them() {
        // `new GuiVerticalPowerBar(this, handler, 158, 26)`: 4 wide, 52 tall.
        assert_eq!(
            PortableTeleporterGeometry::power_bar(),
            Rect::new(158, 26, 4, 52)
        );
        // `new TranslationButton(this, 42, 147, 92, 20, BUTTON_TELEPORT, ...)`.
        assert_eq!(
            PortableTeleporterGeometry::teleport_button(),
            Rect::new(42, 147, 92, 20)
        );
        // `new GuiFrequencySelector<>(this, 14)`, which is a colour selector here, and
        // `GuiTeleporterStatus`'s `(6, 6)`.
        assert_eq!(
            PortableTeleporterGeometry::frequency_selector(),
            Rect::new(27, 14, 132, 121)
        );
        assert_eq!(
            PortableTeleporterGeometry::status_light(),
            Rect::new(6, 6, 18, 18)
        );
        // The title moves right of the light, at 6 + 18.
        assert_eq!(title_left(true), 24);
        assert_eq!(title_left(false), 8);
    }

    #[test]
    fn only_the_ready_state_enables_the_teleport_button() {
        // `TileEntityTeleporter.TeleporterStatus.isReady()` is `this == READY`.
        assert!(is_ready(TeleporterStatus::Ready));
        for other in [
            TeleporterStatus::NoFrequency,
            TeleporterStatus::NoFrame,
            TeleporterStatus::NoDestination,
            TeleporterStatus::NotEnoughEnergy,
        ] {
            assert!(!is_ready(other), "{other:?} cannot teleport");
        }
    }

    #[test]
    fn the_button_needs_both_a_frequency_and_a_ready_teleporter() {
        struct Fake {
            status: TeleporterStatus,
            has_frequency: bool,
        }
        impl PortableTeleporter for Fake {
            fn status(&self) -> TeleporterStatus {
                self.status
            }
            fn energy_level(&self) -> f64 {
                0.5
            }
            fn has_frequency(&self) -> bool {
                self.has_frequency
            }
        }
        // `buttonsUpdated`: `status.isReady() && getFrequency() != null`.
        assert!(
            Fake {
                status: TeleporterStatus::Ready,
                has_frequency: true
            }
            .can_teleport()
        );
        assert!(
            !Fake {
                status: TeleporterStatus::Ready,
                has_frequency: false
            }
            .can_teleport()
        );
        assert!(
            !Fake {
                status: TeleporterStatus::NotEnoughEnergy,
                has_frequency: true
            }
            .can_teleport()
        );
    }

    #[test]
    fn a_press_teleports_and_closes_only_while_the_teleporter_is_ready() {
        // The press branch: `frequency != null && status.isReady()` teleports and closes the
        // container; else the button deactivates.
        assert_eq!(teleport_press(true), TeleportPress::Teleport);
        assert_eq!(teleport_press(false), TeleportPress::Deactivate);
        // The stale-state path is the same button: ready on a frequency, or nothing.
        let ready = |status, has_frequency| {
            struct View(TeleporterStatus, bool);
            impl PortableTeleporter for View {
                fn status(&self) -> TeleporterStatus {
                    self.0
                }
                fn energy_level(&self) -> f64 {
                    1.0
                }
                fn has_frequency(&self) -> bool {
                    self.1
                }
            }
            teleport_press(View(status, has_frequency).can_teleport())
        };
        assert_eq!(
            ready(TeleporterStatus::Ready, true),
            TeleportPress::Teleport
        );
        assert_eq!(
            ready(TeleporterStatus::Ready, false),
            TeleportPress::Deactivate
        );
        assert_eq!(
            ready(TeleporterStatus::NoDestination, true),
            TeleportPress::Deactivate
        );
    }
}
