// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiRobitMain` (130 lines): the Robit's greeting screen.
//!
//! The panel is vanilla-sized and lays its slots out itself (`dynamicSlots = true`). Its elements,
//! from `GuiRobitMain.addGuiElements`:
//!
//! | Element | Place |
//! |---|---|
//! | the security tab | `(imageWidth, 120)` |
//! | the side holder | `(imageWidth, 6)`, 26 by 106 |
//! | the greeting screen | `(27, 16)`, 122 by 56, cleared of format and padding 2 |
//! | the horizontal power bar | `(27, 74)`, 120 wide |
//! | the home button | `(6, 16)`, 18 square |
//! | the rename and skin buttons | `(6, 35)` and `(6, 54)` |
//! | the drop-pickup and follow buttons | `(152, 35)` and `(152, 54)` |
//! | the five window buttons | `(imageWidth + 3, 10 + 20 * i)` |
//!
//! and its foreground is only the title (`:118-121`).
//!
//! The greeting screen's six lines are the Robit's own: a greeting with its name, an empty line,
//! its energy, whether it follows, whether it picks drops up, and its owner (`:56-63`).

use mekanism_gui::bar::Bar;
use mekanism_gui::bar::PowerContents;
use mekanism_gui::button::MekanismImageButton;
use mekanism_gui::geometry::{Rect, Tooltip};
use mekanism_gui::widgets::InnerScreen;
use mekanism_network::to_server::gui::GuiInteractionEntity;
use mekanism_screens::screen::MekanismScreen;
use mod_api::{ClientHost, Text};

use crate::lang;
use crate::robit::base::{add_robit_column, send_entity_gui_interaction};

/// Where each element of the Robit's main screen goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RobitMainGeometry;

impl RobitMainGeometry {
    /// The greeting screen: `(27, 16)`, 122 by 56.
    pub const fn greeting() -> Rect {
        Rect::new(27, 16, 122, 56)
    }

    /// The horizontal power bar: `(27, 74)`, 120 by 4.
    pub const fn power_bar() -> Rect {
        Rect::new(27, 74, 120, 4)
    }

    /// The home button: `(6, 16)`, 18 square.
    pub const fn home_button() -> Rect {
        Rect::new(6, 16, 18, 18)
    }

    /// The rename and skin buttons: `(6, 35)` and `(6, 54)`.
    pub const fn rename_button() -> Rect {
        Rect::new(6, 35, 18, 18)
    }

    /// The skin button.
    pub const fn skin_button() -> Rect {
        Rect::new(6, 54, 18, 18)
    }

    /// The drop-pickup and follow buttons: `(152, 35)` and `(152, 54)`.
    pub const fn drop_button() -> Rect {
        Rect::new(152, 35, 18, 18)
    }

    /// The follow button.
    pub const fn follow_button() -> Rect {
        Rect::new(152, 54, 18, 18)
    }
}

/// What the Robit's main screen reads (`EntityRobit`).
pub trait RobitMainView: Send + Sync {
    /// The Robit's name (`robit.getName()`), for the greeting.
    fn name(&self) -> String;

    /// Its owner's display name (`getOwnerName`).
    fn owner_name(&self) -> String;

    /// How much energy it holds (`getEnergyContainer().getAmountAsLong()`).
    fn energy(&self) -> i64;

    /// How full its energy container is, 0 to 1, for the bar.
    fn energy_level(&self) -> f64;

    /// Whether it follows its owner (`getFollowing`).
    fn following(&self) -> bool;

    /// Whether it picks drops up (`getDropPickup`).
    fn drop_pickup(&self) -> bool;
}

/// The yes/no line a boolean becomes (`MekanismLang.GENERIC_YES`/`GENERIC_NO`).
pub fn yes_no(value: bool) -> Text {
    Text::translate(
        if value {
            "generic.mekanism.yes"
        } else {
            "generic.mekanism.no"
        },
        Vec::new(),
    )
}

/// The greeting screen's six lines (`GuiRobitMain.java:56-63`):
/// `ROBIT_GREETING(name)`, an empty line, `ENERGY(energy)`, `ROBIT_FOLLOWING(yes/no)`,
/// `ROBIT_DROP_PICKUP(yes/no)` and `ROBIT_OWNER(owner)`.
pub fn greeting_lines(view: &dyn RobitMainView) -> Vec<Text> {
    vec![
        Text::translate(lang::ROBIT_GREETING, vec![Text::literal(view.name())]),
        Text::literal(""),
        Text::translate(lang::ENERGY, vec![Text::literal(view.energy().to_string())]),
        Text::translate(lang::ROBIT_FOLLOWING, vec![yes_no(view.following())]),
        Text::translate(lang::ROBIT_DROP_PICKUP, vec![yes_no(view.drop_pickup())]),
        Text::translate(lang::ROBIT_OWNER, vec![Text::literal(view.owner_name())]),
    ]
}

/// Where the rename window opens: `new GuiRobitRename(gui, 27, 16, robit)`
/// (`GuiRobitMain.java:89`).
pub const RENAME_WINDOW_AT: [i32; 2] = [27, 16];
/// Where the skin window opens: `new GuiRobitSkinSelect(gui, 4, -12, robit)`
/// (`GuiRobitMain.java:94`).
pub const SKIN_WINDOW_AT: [i32; 2] = [4, -12];

/// The longest name a robit rename carries (`PacketUtils.LAST_USERNAME_LENGTH`, 38).
///
/// Java's rename field itself allows `PacketRobitName.MAX_NAME_LENGTH` (50) characters, but the
/// longest string any payload of the mod carries is a username (`LAST_USERNAME_LENGTH`,
/// `PacketUtils.java:52`), so the port's window refuses longer than that.
pub const RENAME_MAX_LENGTH: usize = mekanism_network::utils::LAST_USERNAME_LENGTH;

/// The name a rename sends, or `None` when the field does not hold one
/// (`GuiRobitRename.changeName`: `PacketRobitName.hasContent(name)`).
///
/// The text is trimmed first, as the packet and the payload both trim it; a name that is only
/// colour codes shows nothing and is refused (`PacketRobitName.hasContent`,
/// `PacketRobitName.java:85-95`).
pub fn rename_name(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.chars().count() > RENAME_MAX_LENGTH {
        return None;
    }
    let name = mekanism_network::to_server::robit::RobitName::new(0, trimmed);
    (name.has_content() && !trimmed.is_empty()).then_some(name.name)
}

/// Adds the Robit main screen's elements.
///
/// The two windows a button opens are pushed onto the screen's window queue, exactly as Java's
/// `openWindow` adds them: the rename window at [`RENAME_WINDOW_AT`] and the skin window at
/// [`SKIN_WINDOW_AT`]. A second press while one is open is declined by the screen, which raises
/// Java's disabled button by refusing the opening instead of dimming it.
///
/// The skin window's contents (the unlocked skins, the one it wears and the press that sends the
/// choice) are the caller's: package E19 owns the robit's data.
pub fn add_robit_main(
    screen: &mut MekanismScreen,
    entity_id: i32,
    view: std::sync::Arc<dyn RobitMainView>,
    mut skin: impl FnMut() -> mekanism_gui::window::SkinInputs + Send + 'static,
) {
    let greeting = RobitMainGeometry::greeting();
    let greeting_view = std::sync::Arc::clone(&view);
    screen.add_element(Box::new(
        InnerScreen::with_text(
            greeting.x,
            greeting.y,
            greeting.width,
            greeting.height,
            move || greeting_lines(greeting_view.as_ref()),
        )
        .clear_format()
        .clear_spacing()
        .clear_scale()
        .padding(2),
    ));

    let bar = RobitMainGeometry::power_bar();
    let bar_view = std::sync::Arc::clone(&view);
    let level: mekanism_gui::bar::LevelSource = Box::new(move || bar_view.energy_level());
    let tooltip: mekanism_gui::bar::TextSource = Box::new(|| Text::literal(""));
    screen.add_element(Box::new(Bar::horizontal_power(
        PowerContents::handler(level, Some(tooltip), false),
        bar.x,
        bar.y,
        bar.width,
    )));

    // `GuiRobitMain.java:82-86`: sends `PacketEntityGuiInteract(GO_HOME, robit)` and closes screen.
    let teleport = RobitMainGeometry::home_button();
    screen.add_element(Box::new(image_button(
        teleport,
        "mekanism:button/home",
        lang::ROBIT_TELEPORT,
        move |host, _click| {
            // Delivery status is logged inside `send_entity_gui_interaction`; the click is still consumed.
            let _sent =
                send_entity_gui_interaction(host, entity_id, GuiInteractionEntity::GoHome, 0);
            // `close_screen` returns whether a screen was open to close.
            let _closed = host.close_screen();
            true
        },
    )));

    let rename_queue = screen.window_queue();
    let rename_rect = RobitMainGeometry::rename_button();
    screen.add_element(Box::new(image_button(
        rename_rect,
        "mekanism:button/rename",
        lang::ROBIT_RENAME,
        move |_host, _click| {
            let mut queue = rename_queue.lock().expect("window queue poisoned");
            queue.push(mekanism_gui::window::RobitRename::spec(
                RENAME_WINDOW_AT[0],
                RENAME_WINDOW_AT[1],
            ));
            true
        },
    )));

    let skin_queue = screen.window_queue();
    let skin_rect = RobitMainGeometry::skin_button();
    screen.add_element(Box::new(image_button(
        skin_rect,
        "mekanism:button/skin",
        lang::ROBIT_SKIN_SELECT,
        move |_host, _click| {
            let spec = mekanism_gui::window::RobitSkinSelect::with_inputs(
                SKIN_WINDOW_AT[0],
                SKIN_WINDOW_AT[1],
                skin(),
            );
            let mut queue = skin_queue.lock().expect("window queue poisoned");
            queue.push(spec);
            true
        },
    )));

    // `GuiRobitMain.java:97-102`: drop-pickup and follow buttons send entity GUI interactions.
    let drop = RobitMainGeometry::drop_button();
    screen.add_element(Box::new(image_button(
        drop,
        "mekanism:button/drop",
        lang::ROBIT_TOGGLE_PICKUP,
        move |host, _click| {
            send_entity_gui_interaction(host, entity_id, GuiInteractionEntity::PickupDrops, 0)
        },
    )));
    let follow = RobitMainGeometry::follow_button();
    screen.add_element(Box::new(image_button(
        follow,
        "mekanism:button/follow",
        lang::ROBIT_TOGGLE_FOLLOW,
        move |host, _click| {
            send_entity_gui_interaction(host, entity_id, GuiInteractionEntity::Follow, 0)
        },
    )));

    add_robit_column(screen, entity_id, crate::robit::base::RobitGuiType::Main);
}

/// An 18-pixel image button with a fixed tooltip.
fn image_button(
    rect: Rect,
    sprite: &'static str,
    tooltip: &'static str,
    press: impl FnMut(&mut dyn ClientHost, &mekanism_gui::element::ClickEvent) -> bool + Send + 'static,
) -> MekanismImageButton {
    MekanismImageButton::new(rect, Box::new(move || sprite), press, None).map_base(|base| {
        base.set_tooltip_source(Box::new(move || {
            Some(Tooltip::line(Text::translate(tooltip, Vec::new())))
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_screens_buttons_surround_its_greeting() {
        // `new GuiInnerScreen(this, 27, 16, 122, 56, ...)`, `GuiHorizontalPowerBar(this, ...,
        // 27, 74, 120)`, and the five image buttons.
        assert_eq!(RobitMainGeometry::greeting(), Rect::new(27, 16, 122, 56));
        assert_eq!(RobitMainGeometry::power_bar(), Rect::new(27, 74, 120, 4));
        assert_eq!(RobitMainGeometry::home_button(), Rect::new(6, 16, 18, 18));
        assert_eq!(RobitMainGeometry::rename_button(), Rect::new(6, 35, 18, 18));
        assert_eq!(RobitMainGeometry::skin_button(), Rect::new(6, 54, 18, 18));
        assert_eq!(RobitMainGeometry::drop_button(), Rect::new(152, 35, 18, 18));
        assert_eq!(
            RobitMainGeometry::follow_button(),
            Rect::new(152, 54, 18, 18)
        );
        // The greeting's left edge and the power bar's are the same, so they line up.
        assert_eq!(
            RobitMainGeometry::greeting().x,
            RobitMainGeometry::power_bar().x
        );
        // The right-hand buttons sit 152 pixels in, 24 from the panel's edge.
        assert_eq!(RobitMainGeometry::drop_button().right(), 170);
    }

    #[test]
    fn the_greeting_is_six_lines_with_an_empty_one_after_the_name() {
        struct Fake;
        impl RobitMainView for Fake {
            fn name(&self) -> String {
                String::from("Robit")
            }
            fn owner_name(&self) -> String {
                String::from("Player")
            }
            fn energy(&self) -> i64 {
                12_345
            }
            fn energy_level(&self) -> f64 {
                0.25
            }
            fn following(&self) -> bool {
                true
            }
            fn drop_pickup(&self) -> bool {
                false
            }
        }
        let lines = greeting_lines(&Fake);
        assert_eq!(lines.len(), 6);
        assert!(matches!(
            lines[1].content,
            mod_api::text::TextContent::Literal(ref value) if value.is_empty()
        ));
        assert_eq!(lang::ROBIT_GREETING, "robit.mekanism.greeting");
        assert_eq!(lang::ROBIT_OWNER, "robit.mekanism.owner");
    }

    #[test]
    fn a_rename_takes_at_most_the_username_length_and_refuses_a_name_with_no_content() {
        // `PacketUtils.java:52`: `Math.max(MAX_PLAYER_NAME_LENGTH, 38)` = 38.
        assert_eq!(RENAME_MAX_LENGTH, 38);
        let longest = "n".repeat(38);
        assert_eq!(rename_name(&longest).as_deref(), Some(longest.as_str()));
        assert_eq!(rename_name(&"n".repeat(39)), None);
        // The trim happens before the length, so trailing spaces do not count.
        assert_eq!(
            rename_name(&format!("{longest}   ")).as_deref(),
            Some(longest.as_str())
        );
        // `PacketRobitName.hasContent`: nothing, or only colour codes, shows nothing.
        assert_eq!(rename_name(""), None);
        assert_eq!(rename_name("   "), None);
        assert_eq!(rename_name("\u{00a7}a"), None);
        assert_eq!(rename_name("\u{00a7}aBob").as_deref(), Some("\u{00a7}aBob"));
        // The trim is the payload's (`PacketRobitName`'s compact constructor).
        assert_eq!(rename_name("  Robit  ").as_deref(), Some("Robit"));
    }

    #[test]
    fn the_two_window_buttons_open_their_windows_at_javas_places() {
        // `new GuiRobitRename(gui, 27, 16, robit)` and `new GuiRobitSkinSelect(gui, 4, -12, …)`.
        assert_eq!(RENAME_WINDOW_AT, [27, 16]);
        assert_eq!(SKIN_WINDOW_AT, [4, -12]);
        let rename = mekanism_gui::window::RobitRename::spec(27, 16);
        assert_eq!(
            [rename.x, rename.y, rename.width, rename.height],
            [27, 16, 172, 58]
        );
        let skin = mekanism_gui::window::RobitSkinSelect::spec(4, -12);
        assert_eq!(
            [skin.x, skin.y, skin.width, skin.height],
            [4, -12, 168, 190]
        );
    }

    #[test]
    fn home_drop_and_follow_buttons_send_entity_gui_interact_with_robit_entity_id() {
        // `GuiRobitMain.java:82-86, 97-102`: Home sends `PacketEntityGuiInteract(GO_HOME, robit)`
        // and closes the screen; Drop and Follow send `PICKUP_DROPS` and `FOLLOW` with the same id.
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
            closed: usize,
        }
        impl Host for RecordingClientHost {
            fn is_client_side(&self) -> bool {
                true
            }
        }
        impl ClientHost for RecordingClientHost {}
        mod_api::impl_host_areas!(RecordingClientHost, except(payload_tokens));
        mod_api::impl_client_host_areas!(RecordingClientHost, except(effects, payloads, screens));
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
        impl mod_api::prelude::ScreensClientHost for RecordingClientHost {
            fn close_screen(&mut self) -> bool {
                self.closed += 1;
                true
            }
        }

        struct FakeView;
        impl RobitMainView for FakeView {
            fn name(&self) -> String {
                String::from("Robit")
            }
            fn owner_name(&self) -> String {
                String::from("Player")
            }
            fn energy(&self) -> i64 {
                500
            }
            fn energy_level(&self) -> f64 {
                0.5
            }
            fn following(&self) -> bool {
                false
            }
            fn drop_pickup(&self) -> bool {
                false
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
            let frame = ScreenFrame::new(0, 0, 176, 166, 320, 240, 0);
            let mut screen = MekanismScreen::new(
                frame,
                Blueprint::new(176, 166),
                Text::literal("Robit"),
                Text::literal("Inventory"),
            );
            const ROBIT_NET_ID: i32 = 77;
            add_robit_main(
                &mut screen,
                ROBIT_NET_ID,
                std::sync::Arc::new(FakeView),
                mekanism_gui::window::SkinInputs::default,
            );

            let mut host = RecordingClientHost::default();
            let click_center = |rect: Rect| [rect.x + rect.width / 2, rect.y + rect.height / 2];

            assert!(screen.mouse_clicked(
                &mut host,
                click_center(RobitMainGeometry::home_button()),
                0,
                0,
                false,
            ));
            assert_eq!(host.closed, 1, "home button closes screen");

            assert!(screen.mouse_clicked(
                &mut host,
                click_center(RobitMainGeometry::drop_button()),
                0,
                0,
                false,
            ));
            assert!(screen.mouse_clicked(
                &mut host,
                click_center(RobitMainGeometry::follow_button()),
                0,
                0,
                false,
            ));
            assert_eq!(host.closed, 1, "drop and follow keep screen open");

            assert_eq!(host.sent.len(), 3);
            let expected = [
                GuiInteractionEntity::GoHome,
                GuiInteractionEntity::PickupDrops,
                GuiInteractionEntity::Follow,
            ];
            for ((id, bytes), interaction) in host.sent.iter().zip(expected) {
                assert_eq!(id.0, ENTITY_GUI_INTERACT_ID);
                let mut reader = Reader::new(bytes);
                let decoded = EntityGuiInteract::take(&mut reader).expect("valid payload");
                assert_eq!(
                    decoded,
                    EntityGuiInteract {
                        entity_interaction: interaction,
                        entity_id: ROBIT_NET_ID,
                        extra: 0,
                    }
                );
            }
        });
    }
}
