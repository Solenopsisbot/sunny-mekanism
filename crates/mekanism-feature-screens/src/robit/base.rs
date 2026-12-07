// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiRobit` (65 lines): the base every Robit screen is, and the five window buttons it hangs off
//! the panel's right edge.
//!
//! Java's base adds, in this order (`GuiRobit.java:36-64`):
//!
//! - the security tab at `(imageWidth, 120)`;
//! - the recipe book's tab, when the screen has a recipe book (`GuiRecipeBookWindowTab`);
//! - a side holder at `(imageWidth, 6)`, 106 tall;
//! - five 18-pixel image buttons at `(imageWidth + 3, 10 + 20 * i)`: main, crafting, inventory,
//!   smelting and repair.
//!
//! Each button asks the server to open its window (`PacketEntityButtonPress`), except for the one
//! the screen is already on: `shouldOpenGui` answers which presses the subclass ignores, so the
//! crafting screen's crafting button does nothing and its main button works.

use mekanism_gui::button::MekanismImageButton;
use mekanism_gui::geometry::Rect;
use mekanism_gui::tab::{Tab, TabKind};
use mekanism_network::to_server::gui::{
    EntityGuiInteract, GuiInteractionEntity, entity_gui_interact_channel,
};
use mekanism_screens::screen::MekanismScreen;
use mod_api::{ClientHost, Text};

use crate::lang;
use crate::packets;

/// Asks an entity's GUI for `interaction` (`PacketEntityGuiInteract`, `GuiRobitMain.java:83,98,101`,
/// `GuiXpContainmentTab.java:41`).
pub fn send_entity_gui_interaction(
    host: &mut dyn ClientHost,
    entity_id: i32,
    interaction: GuiInteractionEntity,
    extra: i32,
) -> bool {
    let Some(channel) = entity_gui_interact_channel() else {
        log::debug!("entity_gui_interact payload is not registered; {interaction:?} is dropped");
        return false;
    };
    match channel.send(
        host,
        &EntityGuiInteract {
            entity_interaction: interaction,
            entity_id,
            extra,
        },
    ) {
        Ok(_) => true,
        Err(error) => {
            log::debug!("could not send {interaction:?} for entity {entity_id}: {error:?}");
            false
        }
    }
}

/// The security tab's y on every Robit screen (`new GuiSecurityTab(this, robit, 120)`).
pub const ROBIT_TAB_Y: i32 = 120;

/// The side holder's rectangle: `(imageWidth, 6)`, 26 by 106 (`GuiSideHolder.create(this,
/// imageWidth, 6, 106, false, false, SpecialColors.TAB_ROBIT_MENU)`).
pub const SIDE_HOLDER_HEIGHT: i32 = 106;

/// The five windows' buttons, in their order down the strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RobitGuiType {
    /// The main screen.
    Main,
    /// The crafting screen.
    Crafting,
    /// The inventory screen.
    Inventory,
    /// The smelting screen.
    Smelting,
    /// The repair screen.
    Repair,
}

impl RobitGuiType {
    /// Every type, in the order the buttons go down.
    pub const ALL: [Self; 5] = [
        Self::Main,
        Self::Crafting,
        Self::Inventory,
        Self::Smelting,
        Self::Repair,
    ];

    /// The button's icon: `Mekanism.rl("button/<name>")`.
    pub const fn sprite(self) -> &'static str {
        match self {
            Self::Main => "mekanism:button/main",
            Self::Crafting => "mekanism:button/crafting",
            Self::Inventory => "mekanism:button/inventory",
            Self::Smelting => "mekanism:button/smelting",
            Self::Repair => "mekanism:button/repair",
        }
    }

    /// The button's tooltip (`GuiRobitMain.ROBIT_*`).
    pub const fn tooltip_key(self) -> &'static str {
        match self {
            Self::Main => lang::ROBIT,
            Self::Crafting => lang::ROBIT_CRAFTING,
            Self::Inventory => lang::ROBIT_INVENTORY,
            Self::Smelting => lang::ROBIT_SMELTING,
            Self::Repair => lang::ROBIT_REPAIR,
        }
    }

    /// The payload the press sends (`ClickedEntityButton.ROBIT_*`).
    pub const fn button(self) -> mekanism_network::to_server::button::ClickedEntityButton {
        use mekanism_network::to_server::button::ClickedEntityButton;
        match self {
            Self::Main => ClickedEntityButton::RobitMain,
            Self::Crafting => ClickedEntityButton::RobitCrafting,
            Self::Inventory => ClickedEntityButton::RobitInventory,
            Self::Smelting => ClickedEntityButton::RobitSmelting,
            Self::Repair => ClickedEntityButton::RobitRepair,
        }
    }

    /// The button's index down the strip.
    pub const fn index(self) -> i32 {
        match self {
            Self::Main => 0,
            Self::Crafting => 1,
            Self::Inventory => 2,
            Self::Smelting => 3,
            Self::Repair => 4,
        }
    }

    /// The button's rectangle for a panel `image_width` wide: `(imageWidth + 3, 10 + 20 * i)`, 18
    /// square.
    pub const fn rect(self, image_width: i32) -> Rect {
        Rect::new(image_width + 3, 10 + 20 * self.index(), 18, 18)
    }
}

/// The five buttons' holder: `(imageWidth, 6)`, 26 wide.
pub fn side_holder(image_width: i32) -> Rect {
    Rect::new(image_width, 6, 26, SIDE_HOLDER_HEIGHT)
}

/// Adds the Robit's button column: the five image buttons, each asking for its window unless the
/// screen already shows it.
///
/// `current` is the screen's own type, which its button ignores; `entity_id` is the Robit's network
/// id, which the payload names.
pub fn add_robit_column(screen: &mut MekanismScreen, entity_id: i32, current: RobitGuiType) {
    let image_width = screen.frame().image_width;
    for gui_type in RobitGuiType::ALL {
        let rect = gui_type.rect(image_width);
        screen.add_element(Box::new(
            MekanismImageButton::new(
                rect,
                Box::new(move || gui_type.sprite()),
                move |host, _click| {
                    if gui_type == current {
                        // `shouldOpenGui`: the screen's own button does nothing.
                        return true;
                    }
                    packets::send_entity_button(host, entity_id, gui_type.button());
                    true
                },
                None,
            )
            .map_base(|base| {
                base.set_tooltip_source(Box::new(move || {
                    Some(mekanism_gui::geometry::Tooltip::line(Text::translate(
                        gui_type.tooltip_key(),
                        Vec::new(),
                    )))
                }))
            }),
        ));
    }
}

/// Adds the security tab a Robit screen has, at `(imageWidth, 120)` — 120 rather than a machine's
/// 34, because the button column occupies the edge above it.
pub fn add_robit_security_tab(
    screen: &mut MekanismScreen,
    security: std::sync::Arc<dyn crate::qio::dashboard::SecurityTab>,
) {
    let image_width = screen.frame().image_width;
    let overlay_state = std::sync::Arc::clone(&security);
    let tooltip_state = std::sync::Arc::clone(&security);
    let press_state = std::sync::Arc::clone(&security);
    screen.add_element(Box::new(
        Tab::at(TabKind::Security, image_width, ROBIT_TAB_Y, 26, 18, false)
            .overlay(move || overlay_state.sprite())
            .tooltip(move || tooltip_state.tooltip())
            .on_click(move |_host: &mut dyn ClientHost, click| {
                press_state.step(click.is_left());
                true
            }),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_five_buttons_step_twenty_pixels_down_the_right_edge() {
        // `new MekanismImageButton(this, imageWidth + 3, 10 + i * 20, 18, ...)`.
        assert_eq!(RobitGuiType::Main.rect(176), Rect::new(179, 10, 18, 18));
        assert_eq!(RobitGuiType::Crafting.rect(176), Rect::new(179, 30, 18, 18));
        assert_eq!(
            RobitGuiType::Inventory.rect(176),
            Rect::new(179, 50, 18, 18)
        );
        assert_eq!(RobitGuiType::Smelting.rect(176), Rect::new(179, 70, 18, 18));
        assert_eq!(RobitGuiType::Repair.rect(176), Rect::new(179, 90, 18, 18));
        // The holder they sit in: 26 wide from the panel's own edge, 106 tall from y 6.
        assert_eq!(side_holder(176), Rect::new(176, 6, 26, 106));
        // The security tab is 86 pixels lower than a machine's, below the column.
        assert_eq!(ROBIT_TAB_Y, 120);
    }

    #[test]
    fn each_button_names_its_own_window_and_tooltip() {
        use mekanism_network::to_server::button::ClickedEntityButton;
        let expected = [
            (RobitGuiType::Main, "mekanism:button/main", lang::ROBIT),
            (
                RobitGuiType::Crafting,
                "mekanism:button/crafting",
                lang::ROBIT_CRAFTING,
            ),
            (
                RobitGuiType::Inventory,
                "mekanism:button/inventory",
                lang::ROBIT_INVENTORY,
            ),
            (
                RobitGuiType::Smelting,
                "mekanism:button/smelting",
                lang::ROBIT_SMELTING,
            ),
            (
                RobitGuiType::Repair,
                "mekanism:button/repair",
                lang::ROBIT_REPAIR,
            ),
        ];
        for (gui_type, sprite, tooltip) in expected {
            assert_eq!(gui_type.sprite(), sprite);
            assert_eq!(gui_type.tooltip_key(), tooltip);
        }
        assert_eq!(RobitGuiType::Main.button(), ClickedEntityButton::RobitMain);
        assert_eq!(
            RobitGuiType::Repair.button(),
            ClickedEntityButton::RobitRepair
        );
        // The tooltips are Mekanism's `robit.mekanism.*` keys.
        assert_eq!(lang::ROBIT, "robit.mekanism.robit");
        assert_eq!(lang::ROBIT_REPAIR, "robit.mekanism.repair");
    }
}
