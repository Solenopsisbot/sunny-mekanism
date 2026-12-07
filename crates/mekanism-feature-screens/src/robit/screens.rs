// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiRobitInventory` (26), `GuiRobitCrafting` (38), `GuiRobitSmelting` (46) and `GuiRobitRepair`
//! (150): the Robit's other four screens.
//!
//! The first three are thin: the inventory screen is its slots and the base's column; the crafting
//! screen adds the arrow between its grid and its result (`GuiRobitCrafting.java:30-33`, a
//! `GuiTexturedElement.rightArrow(this, 90, 35)`) and a `VirtualCraftingRecipeBookComponent`; the
//! smelting screen adds a progress bar at `(78, 38)` and the experience tab at the left edge, y 34
//! (`GuiRobitSmelting.java:34-41`).
//!
//! The repair screen is the anvil's: a name field at `(60, 21)`, 103 by 12, immovable focus and
//! uneditable while the input slot is empty, and the cost line drawn right-aligned in a box from
//! `max(60, imageWidth - width - 10)` to `imageWidth - 8` at y 67..79, red while the player cannot
//! afford it (`GuiRobitRepair.java:37-150`).

use mekanism_gui::geometry::Rect;
use mekanism_gui::progress::Progress;
use mekanism_gui::tab::{Tab, TabKind};
use mekanism_gui::widgets::TexturedElement;
use mekanism_network::to_server::gui::GuiInteractionEntity;
use mekanism_screens::screen::MekanismScreen;
use mod_api::{ClientHost, Text};

use crate::lang;
use crate::robit::base::{RobitGuiType, add_robit_column, send_entity_gui_interaction};

/// The crafting arrow's place: `(90, 35)` (`GuiTexturedElement.rightArrow(this, 90, 35)`).
pub const CRAFTING_ARROW: Rect = Rect::new(90, 35, 8, 8);

/// The smelting screen's progress bar: `(78, 38)` (`new GuiProgress(robit::getScaledProgress,
/// ProgressType.BAR, this, 78, 38)`).
pub const SMELTING_PROGRESS: Rect = Rect::new(78, 38, 16, 8);

/// The experience tab's y on the smelting screen (`new GuiXpContainmentTab(this, robit, true, 34)`).
pub const XP_TAB_Y: i32 = 34;

/// The repair screen's name field: `(60, 21)`, 103 by 12 (`ITEM_NAME_X`/`ITEM_NAME_WIDTH`).
pub const REPAIR_NAME_FIELD: Rect = Rect::new(60, 21, 103, 12);

/// The repair cost line's box: y 67 to 79, from `ITEM_NAME_X` to `imageWidth - 8`
/// (`guiGraphics.fill(min, 67, max, 79, 0x4F000000)`).
pub const ROBIT_COST_FILL: [i32; 4] = [60, 67, 168, 79];

/// The colours the repair cost line is drawn in (`:74-90`): the affordable green,
/// `0xFF80FF20`, and the unaffordable red, `0xFFFF6060`.
pub const COST_AFFORDABLE: u32 = 0xFF80_FF20;
/// The red a cost too high to pay is drawn in.
pub const COST_TOO_EXPENSIVE: u32 = 0xFFFF_6060;

/// The cost line's left edge: `max(60, imageWidth - textWidth - 10)` (`:94`).
pub fn cost_line_left(image_width: i32, text_width: i32) -> i32 {
    (image_width - text_width - 10).max(REPAIR_NAME_FIELD.x)
}

/// The cost line's right edge: `imageWidth - 8` (`:95`).
pub fn cost_line_right(image_width: i32) -> i32 {
    image_width - 8
}

/// Whether the cost is too high to pay (`maximumCost >= 40 && !player.hasInfiniteMaterials()`),
/// and the colour the line takes (`:74-84`).
pub fn cost_colour(cost: i32, infinite_materials: bool, result_available: bool) -> u32 {
    if cost >= 40 && !infinite_materials {
        return COST_TOO_EXPENSIVE;
    }
    if !result_available {
        return COST_TOO_EXPENSIVE;
    }
    COST_AFFORDABLE
}

/// The repair screen's item name length limit (`AnvilMenu.MAX_NAME_LENGTH`).
pub const MAX_NAME_LENGTH: usize = 50;

/// Adds the crafting screen's arrow.
pub fn add_crafting_arrow(screen: &mut MekanismScreen) {
    screen.add_element(Box::new(TexturedElement::right_arrow(
        CRAFTING_ARROW.x,
        CRAFTING_ARROW.y,
    )));
}

/// Adds the smelting screen's progress bar and experience tab.
pub fn add_smelting_progress(
    screen: &mut MekanismScreen,
    progress: impl Fn() -> f32 + Send + 'static,
) {
    add_smelting_progress_inner(screen, None, progress);
}

/// Adds the smelting screen's progress bar, entity-targeted XP containment tab (`GuiRobitSmelting.java:29-31`,
/// `GuiXpContainmentTab.java:40-42`), and right-hand Robit tab column.
pub fn add_robit_smelting(
    screen: &mut MekanismScreen,
    entity_id: i32,
    progress: impl Fn() -> f32 + Send + 'static,
) {
    add_smelting_progress_inner(screen, Some(entity_id), progress);
    add_robit_column(screen, entity_id, RobitGuiType::Smelting);
}

fn add_smelting_progress_inner(
    screen: &mut MekanismScreen,
    entity_id: Option<i32>,
    progress: impl Fn() -> f32 + Send + 'static,
) {
    let level: mekanism_gui::progress::LevelSource = Box::new(progress);
    screen.add_element(Box::new(Progress::new(
        level,
        mekanism_gui::progress::ProgressType::Bar,
        SMELTING_PROGRESS.x,
        SMELTING_PROGRESS.y,
    )));
    let mut tab = Tab::at(TabKind::XpContainment, -26, XP_TAB_Y, 26, 18, true).tooltip(|| {
        mekanism_gui::geometry::Tooltip::line(Text::translate(
            "tab.mekanism.xp_containment",
            Vec::new(),
        ))
    });
    if let Some(entity_id) = entity_id {
        tab = tab.on_click(move |host: &mut dyn ClientHost, _click| {
            send_entity_gui_interaction(host, entity_id, GuiInteractionEntity::CollectXp, 0)
        });
    }
    screen.add_element(Box::new(tab));
}

/// Where each element of the repair screen goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RobitRepairGeometry;

impl RobitRepairGeometry {
    /// The name field: `(60, 21)`, 103 by 12.
    pub const fn name_field() -> Rect {
        REPAIR_NAME_FIELD
    }

    /// The cost line's box: y 67 to 79.
    pub const fn cost_fill() -> [i32; 4] {
        ROBIT_COST_FILL
    }

    /// The title's box: the item name's column centred over the field (`renderTitleTextWithOffset(
    /// guiGraphics, ITEM_NAME_X, ITEM_NAME_X + ITEM_NAME_WIDTH + 4, 0, CENTER)`).
    pub const fn title_box() -> [i32; 2] {
        [
            REPAIR_NAME_FIELD.x,
            REPAIR_NAME_FIELD.x + REPAIR_NAME_FIELD.width + 4,
        ]
    }

    /// The anvil's own background: vanilla's `textures/gui/container/anvil.png`, drawn over the
    /// panel at its origin (`extractBackground`'s second call).
    pub const ANVIL_BACKGROUND: &'static str = "minecraft:textures/gui/container/anvil.png";

    /// The anvil's text field sprite, `anvil_text_field`, and its disabled variant
    /// (`AnvilScreen.TEXT_FIELD_SPRITE`), drawn at `(leftPos + 59, topPos + 20)`, 110 by 16.
    pub const TEXT_FIELD_AT: [i32; 2] = [59, 20];
    /// The text field sprite's size.
    pub const TEXT_FIELD_SIZE: [i32; 2] = [110, 16];
    /// The error sprite's place, `(leftPos + 99, topPos + 45)`, 28 by 21.
    pub const ERROR_AT: [i32; 2] = [99, 45];
    /// The error sprite's size.
    pub const ERROR_SIZE: [i32; 2] = [28, 21];
}

/// The repair screen's cost line text: `REPAIR_COST(cost)`, or the anvil's "too expensive" line
/// (`AnvilScreen.TOO_EXPENSIVE_TEXT`) when the cost is over the limit (`:74-84`).
pub fn repair_cost_text(cost: i32, infinite_materials: bool) -> Option<Text> {
    if cost <= 0 {
        return None;
    }
    if cost >= 40 && !infinite_materials {
        return Some(Text::translate("container.repair.expensive", Vec::new()));
    }
    Some(Text::translate(
        lang::REPAIR_COST,
        vec![Text::literal(cost.to_string())],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_screens_put_their_own_elements_where_java_does() {
        // `GuiTexturedElement.rightArrow(this, 90, 35)`.
        assert_eq!(CRAFTING_ARROW, Rect::new(90, 35, 8, 8));
        // `new GuiProgress(robit::getScaledProgress, ProgressType.BAR, this, 78, 38)`.
        assert_eq!(SMELTING_PROGRESS.x, 78);
        assert_eq!(SMELTING_PROGRESS.y, 38);
        // `new GuiXpContainmentTab(this, robit, true, 34)`.
        assert_eq!(XP_TAB_Y, 34);
        // The repair screen's name field and cost box.
        assert_eq!(REPAIR_NAME_FIELD, Rect::new(60, 21, 103, 12));
        assert_eq!(ROBIT_COST_FILL, [60, 67, 168, 79]);
        assert_eq!(RobitRepairGeometry::title_box(), [60, 167]);
        // The anvil art it draws over the panel.
        assert_eq!(RobitRepairGeometry::TEXT_FIELD_AT, [59, 20]);
        assert_eq!(RobitRepairGeometry::TEXT_FIELD_SIZE, [110, 16]);
        assert_eq!(RobitRepairGeometry::ERROR_AT, [99, 45]);
    }

    #[test]
    fn the_cost_line_is_right_aligned_and_never_starts_left_of_the_name_field() {
        // `int min = Math.max(ITEM_NAME_X, imageWidth - font().width(component) - 10)`;
        // `int max = imageWidth - 8`.
        assert_eq!(cost_line_left(176, 30), 136);
        assert_eq!(cost_line_right(176), 168);
        // A wide line stops at the field's own left edge rather than going off the panel.
        assert_eq!(cost_line_left(176, 120), 60);
    }

    #[test]
    fn a_cost_of_forty_or_more_is_red_unless_the_player_can_pay_anything() {
        // `maximumCost >= 40 && !player.hasInfiniteMaterials()` → red and the "too expensive"
        // line; a missing result is red too; otherwise green.
        assert_eq!(cost_colour(39, false, true), COST_AFFORDABLE);
        assert_eq!(cost_colour(40, false, true), COST_TOO_EXPENSIVE);
        assert_eq!(cost_colour(40, true, true), COST_AFFORDABLE);
        assert_eq!(cost_colour(5, false, false), COST_TOO_EXPENSIVE);
        // The line's text follows the same rule: no cost is no line, over the limit is vanilla's
        // "too expensive", and anything else is the cost itself.
        assert!(repair_cost_text(0, false).is_none());
        let too_expensive = repair_cost_text(40, false).expect("a line");
        assert!(format!("{too_expensive:?}").contains("container.repair.expensive"));
        let normal = repair_cost_text(12, false).expect("a line");
        assert!(format!("{normal:?}").contains("container.repair.cost"));
    }

    #[test]
    fn smelting_xp_tab_sends_collect_xp_with_robit_entity_id() {
        // `GuiRobitSmelting.java:31` + `GuiXpContainmentTab.java:40-42`: clicking the XP tab
        // sends `PacketEntityGuiInteract(COLLECT_XP, robit)`.
        use mekanism_gui::screen::ScreenFrame;
        use mekanism_network::to_server::gui::{
            ENTITY_GUI_INTERACT_ID, EntityGuiInteract, GuiInteractionEntity,
        };
        use mekanism_screens::screen::Blueprint;
        use mod_api::wire::{Reader, Wire};
        use mod_api::{
            ClientHost, Hooks, Host, ModEntry, PayloadAccepted, PayloadBytes, PayloadId,
            PayloadSendError, PayloadToken, Registrar, RegistrationContext, testing,
        };

        #[derive(Default)]
        struct RecordingClientHost {
            sent: Vec<(PayloadId, Vec<u8>)>,
        }
        impl Host for RecordingClientHost {
            fn is_client_side(&self) -> bool {
                true
            }
        }
        impl ClientHost for RecordingClientHost {}
        mod_api::impl_host_areas!(RecordingClientHost, except(payload_tokens));
        mod_api::impl_client_host_areas!(RecordingClientHost, except(effects, payloads));
        impl mod_api::prelude::EffectsClientHost for RecordingClientHost {
            fn play_local_sound(
                &self,
                _: &mod_api::SoundPlay,
                _: u32,
            ) -> Option<mod_api::SoundRef> {
                None
            }
        }
        impl mod_api::prelude::PayloadTokensHost for RecordingClientHost {
            fn check_payload_token(&self, _: &PayloadToken) -> Result<(), PayloadSendError> {
                Ok(())
            }
        }
        impl mod_api::prelude::PayloadsClientHost for RecordingClientHost {
            fn send_payload_to_server(
                &mut self,
                id: &PayloadId,
                bytes: PayloadBytes,
            ) -> Result<PayloadAccepted, PayloadSendError> {
                self.sent.push((id.clone(), bytes.0));
                Ok(PayloadAccepted::Queued)
            }
            fn has_channel(&self, _: &PayloadId) -> bool {
                true
            }
        }

        struct NetMod;
        #[mod_api::__subscriptions]
        impl Hooks for NetMod {
            fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
                mekanism_network::register(registrar);
            }
        }

        let entries = || vec![ModEntry::new("mekanism", Box::new(NetMod))];
        testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let frame = ScreenFrame::new(40, 20, 176, 166, 320, 240, 0);
            let mut screen = MekanismScreen::new(
                frame,
                Blueprint::new(176, 166),
                Text::literal("Robit Smelting"),
                Text::literal("Inventory"),
            );
            const ROBIT_NET_ID: i32 = 91;
            add_robit_smelting(&mut screen, ROBIT_NET_ID, || 0.5);

            let mut host = RecordingClientHost::default();
            // Tab sits at panel-relative (-26, 34), size 26x18 -> absolute (40 - 13, 20 + 43).
            assert!(screen.mouse_clicked(&mut host, [27, 63], 0, 0, false));
            assert_eq!(host.sent.len(), 1);
            assert_eq!(host.sent[0].0.0, ENTITY_GUI_INTERACT_ID);
            let mut reader = Reader::new(&host.sent[0].1);
            let decoded = EntityGuiInteract::take(&mut reader).expect("valid payload");
            assert_eq!(
                decoded,
                EntityGuiInteract {
                    entity_interaction: GuiInteractionEntity::CollectXp,
                    entity_id: ROBIT_NET_ID,
                    extra: 0,
                }
            );
        });
    }
}
