// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's two server-bound payloads (`GeneratorsPacketHandler` and its `to_server` package).
//!
//! | Java | Here |
//! |---|---|
//! | `PacketGeneratorsGuiInteract` (`mekanismgenerators:gui_interact`) | [`GeneratorsGuiInteract`] |
//! | `PacketGeneratorsTileButtonPress` (`mekanismgenerators:tile_button`) | [`GeneratorsTileButtonPress`] |
//! | `GeneratorsPacketHandler` | [`register`] |
//!
//! Both are `play` (play-phase) payloads with no server-to-client counterpart. Their handlers run
//! on a tile this module does not own — fission's casing, fusion's controller and logic adapters —
//! so the effect is a small enum the owning crate applies ([`GuiInteraction`] and
//! [`ClickedGeneratorsTileButton`]), which keeps the wire and the arithmetic apart.

use crate::menus::{self, MenuDecl};
use mod_api::wire::{Reader, Wire, WireError, WireSchema, Writer};
use mod_api::{BlockPos, IPayloadContext, PayloadId, PayloadRegistrar, Wire};

/// Declares one payload's sending token, which registration fills.
macro_rules! payload_token {
    ($token:ident, $accessor:ident, $ty:ty, $direction:ident) => {
        static $token: std::sync::OnceLock<mod_api::$direction<$ty>> = std::sync::OnceLock::new();

        /// The sending token, once this payload's registration ran.
        pub fn $accessor() -> Option<&'static mod_api::$direction<$ty>> {
            $token.get()
        }
    };
}

/// Declares an enum whose codec is `ByteBufCodecs.idMapper(ByIdMap.continuous(…, WRAP))`: a `u32`
/// tag, wrapping out of range exactly as `ByIdMap` does.
macro_rules! wrap_id_enum {
    (
        $(#[$meta:meta])*
        $name:ident { $($(#[$vmeta:meta])* $variant:ident = $tag:literal),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
        }

        impl $name {
            /// Every variant, in ordinal order (`values()`).
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// The variant's ordinal (`ordinal()`).
            pub const fn tag(self) -> u32 {
                match self {
                    $(Self::$variant => $tag,)+
                }
            }

            /// The variant for a tag, wrapping out-of-range ids like `ByIdMap.WRAP`.
            pub fn from_tag(tag: u32) -> Self {
                let all = Self::ALL;
                all[(tag % all.len() as u32) as usize]
            }
        }

        impl Wire for $name {
            const MIN: usize = <u32 as Wire>::MIN;

            fn describe(_: &mut WireSchema) -> u64 {
                WireSchema::leaf(concat!("mekanismgenerators:", stringify!($name), ":wrap-id"))
            }

            fn put(&self, out: &mut Writer) {
                out.put(&self.tag());
            }

            fn take(input: &mut Reader<'_>) -> Result<Self, WireError> {
                Ok(Self::from_tag(input.take::<u32>()?))
            }
        }
    };
}

/// The payload's channel (`PacketGeneratorsGuiInteract.TYPE`).
pub const GUI_INTERACT_ID: &str = "mekanismgenerators:gui_interact";

/// The payload's channel (`PacketGeneratorsTileButtonPress.TYPE`).
pub const TILE_BUTTON_ID: &str = "mekanismgenerators:tile_button";

/// The schema version both payloads register with.
pub const PAYLOAD_VERSION: &str = "1";

wrap_id_enum! {
    /// An action a screen asks the server to perform on its tile
    /// (`PacketGeneratorsGuiInteract.GeneratorsGuiInteraction`).
    GuiInteraction {
        /// A fusion reactor's or a fission reactor's injection/burn rate (`INJECTION_RATE`).
        InjectionRate = 0,
        /// A logic adapter's redstone mode (`LOGIC_TYPE`).
        LogicType = 1,
        /// A fission reactor's on/off state (`FISSION_ACTIVE`).
        FissionActive = 2,
    }
}

impl GuiInteraction {
    /// What the tile should do with `extra`, or `None` when the tile is not one this interaction
    /// applies to (`GeneratorsGuiInteraction.consume`).
    ///
    /// Java tests `extra` after rounding (`(int) Math.round(extra)`), which is what
    /// the returned effect carries to the tile.
    pub fn effect(self, tile: TileKind, extra: f64) -> Option<GuiEffect> {
        match (self, tile) {
            // `TileEntityFusionReactorBlock.setInjectionRateFromPacket((int) Math.round(extra))`.
            (
                Self::InjectionRate,
                TileKind::FusionReactorBlock | TileKind::FusionReactorLogicAdapter,
            ) => Some(GuiEffect::SetInjectionRate(round_to_int(extra))),
            // `TileEntityFissionReactorCasing.setRateLimitFromPacket(extra)` takes the double.
            (
                Self::InjectionRate,
                TileKind::FissionReactorCasing | TileKind::FissionReactorLogicAdapter,
            ) => Some(GuiEffect::SetRateLimit(extra)),
            // Both logic adapters map the rounded value through their own `BY_ID`.
            (Self::LogicType, TileKind::FissionReactorLogicAdapter) => {
                Some(GuiEffect::SetFissionLogicType(round_to_int(extra)))
            }
            (Self::LogicType, TileKind::FusionReactorLogicAdapter) => {
                Some(GuiEffect::SetFusionLogicType(round_to_int(extra)))
            }
            // `setReactorActive(Math.round(extra) == 1)`.
            (
                Self::FissionActive,
                TileKind::FissionReactorCasing | TileKind::FissionReactorLogicAdapter,
            ) => Some(GuiEffect::SetFissionActive(java_round(extra) == 1)),
            _ => None,
        }
    }
}

/// What a tile does when a [`GuiInteraction`] names it (the four `set…FromPacket` methods).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GuiEffect {
    /// `TileEntityFusionReactorBlock.setInjectionRateFromPacket`.
    SetInjectionRate(i32),
    /// `TileEntityFissionReactorCasing.setRateLimitFromPacket`.
    SetRateLimit(f64),
    /// `TileEntityFissionReactorLogicAdapter.setLogicTypeFromPacket` (`FissionReactorLogic.BY_ID`).
    SetFissionLogicType(i32),
    /// `TileEntityFusionReactorLogicAdapter.setLogicTypeFromPacket` (`FusionReactorLogic.BY_ID`).
    SetFusionLogicType(i32),
    /// `TileEntityFissionReactorCasing.setReactorActive`.
    SetFissionActive(bool),
}

/// Which kind of tile a payload arrived for, so the wiring can pick the crate that owns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileKind {
    /// `TileEntityFissionReactorCasing`.
    FissionReactorCasing,
    /// `TileEntityFissionReactorLogicAdapter`.
    FissionReactorLogicAdapter,
    /// `TileEntityFusionReactorBlock` (the controller and the frame).
    FusionReactorBlock,
    /// `TileEntityFusionReactorLogicAdapter`.
    FusionReactorLogicAdapter,
    /// Any other tile: the interaction does not apply.
    Other,
}

/// `(int) Math.round(extra)`: Java rounds half up, so `2.5` is `3` and `-2.5` is `-2`.
fn round_to_int(value: f64) -> i32 {
    java_round(value) as i32
}

fn java_round(value: f64) -> i64 {
    let floor = value.floor();
    (floor as i64).saturating_add(i64::from(value - floor >= 0.5))
}

/// A screen action for a tile (`PacketGeneratorsGuiInteract`).
#[derive(Clone, Copy, Debug, PartialEq, Wire)]
pub struct GeneratorsGuiInteract {
    /// Which action (`interaction`).
    pub interaction: GuiInteraction,
    /// The tile's position (`pos`).
    pub pos: BlockPos,
    /// The action's argument (`extra`).
    pub extra: f64,
}

wrap_id_enum! {
    /// A tab or window button in a generators screen
    /// (`PacketGeneratorsTileButtonPress.ClickedGeneratorsTileButton`).
    ClickedGeneratorsTileButton {
        /// The multiblock's main window (`TAB_MAIN`).
        TabMain = 0,
        /// The fusion reactor's heat window (`TAB_HEAT`).
        TabHeat = 1,
        /// The fusion reactor's fuel window (`TAB_FUEL`).
        TabFuel = 2,
        /// The multiblock's statistics window (`TAB_STATS`).
        TabStats = 3,
    }
}

impl ClickedGeneratorsTileButton {
    /// The menu this button opens for `tile` (`ClickedGeneratorsTileButton.getProvider`), or
    /// `None` when the button does not apply to that tile.
    pub fn menu(self, tile: TilePane) -> Option<&'static MenuDecl> {
        match (self, tile) {
            // `TAB_MAIN`: the turbine's casing or the fission reactor's casing.
            (Self::TabMain, TilePane::TurbineCasing) => Some(&menus::INDUSTRIAL_TURBINE),
            (Self::TabMain, TilePane::FissionReactorCasing) => Some(&menus::FISSION_REACTOR),
            // The empty providers require TileEntityFusionReactorController.
            (Self::TabHeat, TilePane::FusionReactorController) => Some(&menus::FUSION_REACTOR_HEAT),
            (Self::TabFuel, TilePane::FusionReactorController) => Some(&menus::FUSION_REACTOR_FUEL),
            // `TAB_STATS`: the turbine's, the fusion controller's or the fission casing's.
            (Self::TabStats, TilePane::TurbineCasing) => Some(&menus::TURBINE_STATS),
            (Self::TabStats, TilePane::FusionReactorController) => {
                Some(&menus::FUSION_REACTOR_STATS)
            }
            (Self::TabStats, TilePane::FissionReactorCasing) => Some(&menus::FISSION_REACTOR_STATS),
            _ => None,
        }
    }
}

/// Which tile a screen was opened from, as far as the tab buttons care
/// (`PacketGeneratorsTileButtonPress`'s `instanceof` chain).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TilePane {
    /// `TileEntityTurbineCasing`.
    TurbineCasing,
    /// `TileEntityFissionReactorCasing`.
    FissionReactorCasing,
    /// `TileEntityFusionReactorController`.
    FusionReactorController,
}

/// A click on a tab in a generators screen (`PacketGeneratorsTileButtonPress`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Wire)]
pub struct GeneratorsTileButtonPress {
    /// Which button (`buttonClicked`).
    pub button_clicked: ClickedGeneratorsTileButton,
    /// The tile's position (`pos`).
    pub pos: BlockPos,
}

payload_token!(
    GUI_INTERACT_CHANNEL,
    gui_interact_channel,
    GeneratorsGuiInteract,
    ToServer
);
payload_token!(
    TILE_BUTTON_CHANNEL,
    tile_button_channel,
    GeneratorsTileButtonPress,
    ToServer
);

/// The action a received [`GeneratorsGuiInteract`] applies, given the tile it arrived on.
///
/// Java's handler looks the tile up and calls `interaction.consume(tile, player, extra)`; here the
/// crate that owns the tile asks this for the effect, so the payload needs no host.
pub fn gui_interact_effect(
    interaction: GeneratorsGuiInteract,
    tile: TileKind,
) -> Option<GuiEffect> {
    interaction.interaction.effect(tile, interaction.extra)
}

/// The menu a received [`GeneratorsTileButtonPress`] opens, given the tile it arrived on.
pub fn tile_button_menu(
    press: GeneratorsTileButtonPress,
    tile: TilePane,
) -> Option<&'static MenuDecl> {
    press.button_clicked.menu(tile)
}

/// Send a screen interaction using the token from payload registration.
pub fn interact(
    host: &mut dyn mod_api::ClientHost,
    pos: BlockPos,
    interaction: GuiInteraction,
    extra: f64,
) {
    let Some(channel) = gui_interact_channel() else {
        log::error!("generator interaction channel unavailable");
        return;
    };
    if let Err(error) = channel.send(
        host,
        &GeneratorsGuiInteract {
            interaction,
            pos,
            extra,
        },
    ) {
        log::warn!("generator interaction refused: {error:?}");
    }
}

/// Send a tab request at the position assigned by the opening.
pub fn press(
    host: &mut dyn mod_api::ClientHost,
    pos: BlockPos,
    button_clicked: ClickedGeneratorsTileButton,
) {
    let Some(channel) = tile_button_channel() else {
        log::error!("generator tab channel unavailable");
        return;
    };
    if let Err(error) = channel.send(
        host,
        &GeneratorsTileButtonPress {
            button_clicked,
            pos,
        },
    ) {
        log::warn!("generator tab refused: {error:?}");
    }
}

/// Registers both payloads, once, from `Hooks::register`.
pub fn register(
    view: &mut PayloadRegistrar<'_>,
    interact: fn(GeneratorsGuiInteract, &mut dyn IPayloadContext) -> Result<(), String>,
    press: fn(GeneratorsTileButtonPress, &mut dyn IPayloadContext) -> Result<(), String>,
) -> bool {
    let gui = view.play_to_server_typed::<GeneratorsGuiInteract>(
        PayloadId(GUI_INTERACT_ID.to_owned()),
        interact,
    );
    let button = view.play_to_server_typed::<GeneratorsTileButtonPress>(
        PayloadId(TILE_BUTTON_ID.to_owned()),
        press,
    );
    let gui_installed = GUI_INTERACT_CHANNEL.set(gui).is_ok();
    let button_installed = TILE_BUTTON_CHANNEL.set(button).is_ok();
    gui_installed && button_installed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interaction_ordinals_are_the_java_ones() {
        assert_eq!(GuiInteraction::InjectionRate.tag(), 0);
        assert_eq!(GuiInteraction::LogicType.tag(), 1);
        assert_eq!(GuiInteraction::FissionActive.tag(), 2);
        assert_eq!(GuiInteraction::from_tag(3), GuiInteraction::InjectionRate);
        assert_eq!(ClickedGeneratorsTileButton::TabStats.tag(), 3);
    }

    #[test]
    fn each_interaction_only_touches_the_tiles_java_names() {
        // INJECTION_RATE goes to fusion's block or fission's casing, and nowhere else.
        assert_eq!(
            GuiInteraction::InjectionRate.effect(TileKind::FusionReactorBlock, 40.0),
            Some(GuiEffect::SetInjectionRate(40))
        );
        assert_eq!(
            GuiInteraction::InjectionRate.effect(TileKind::FissionReactorCasing, 0.75),
            Some(GuiEffect::SetRateLimit(0.75))
        );
        assert_eq!(
            GuiInteraction::InjectionRate.effect(TileKind::Other, 1.0),
            None
        );
        // LOGIC_TYPE picks the right adapter.
        assert_eq!(
            GuiInteraction::LogicType.effect(TileKind::FusionReactorLogicAdapter, 4.0),
            Some(GuiEffect::SetFusionLogicType(4))
        );
        assert_eq!(
            GuiInteraction::LogicType.effect(TileKind::FissionReactorLogicAdapter, 2.0),
            Some(GuiEffect::SetFissionLogicType(2))
        );
        // FISSION_ACTIVE is on/off by `round(extra) == 1`.
        assert_eq!(
            GuiInteraction::FissionActive.effect(TileKind::FissionReactorCasing, 1.0),
            Some(GuiEffect::SetFissionActive(true))
        );
        assert_eq!(
            GuiInteraction::FissionActive.effect(TileKind::FissionReactorCasing, 0.0),
            Some(GuiEffect::SetFissionActive(false))
        );
    }

    #[test]
    fn the_java_rounding_is_half_up() {
        assert_eq!(round_to_int(2.5), 3);
        assert_eq!(round_to_int(2.4), 2);
        assert_eq!(round_to_int(-2.5), -2);
        assert_eq!(round_to_int(4_294_967_297.0), 1);
        assert_eq!(java_round(0.49999999999999994), 0);
        assert_eq!(
            GuiInteraction::FissionActive
                .effect(TileKind::FissionReactorLogicAdapter, 4_294_967_297.0),
            Some(GuiEffect::SetFissionActive(false))
        );
        assert_eq!(
            GuiInteraction::InjectionRate.effect(TileKind::FusionReactorBlock, 39.5),
            Some(GuiEffect::SetInjectionRate(40))
        );
    }

    #[test]
    fn the_tab_buttons_open_the_menus_java_opens() {
        assert_eq!(
            ClickedGeneratorsTileButton::TabMain
                .menu(TilePane::TurbineCasing)
                .map(|menu| menu.name),
            Some("industrial_turbine")
        );
        assert_eq!(
            ClickedGeneratorsTileButton::TabMain
                .menu(TilePane::FissionReactorCasing)
                .map(|menu| menu.name),
            Some("fission_reactor")
        );
        assert_eq!(
            ClickedGeneratorsTileButton::TabMain.menu(TilePane::FusionReactorController),
            None
        );
        assert_eq!(
            ClickedGeneratorsTileButton::TabFuel.menu(TilePane::FissionReactorCasing),
            None
        );
        // GeneratorsContainerTypes.java:35–36 requires the fusion controller.
        assert_eq!(
            ClickedGeneratorsTileButton::TabHeat
                .menu(TilePane::FusionReactorController)
                .map(|menu| menu.name),
            Some("fusion_reactor_heat")
        );
        assert_eq!(
            ClickedGeneratorsTileButton::TabStats
                .menu(TilePane::FusionReactorController)
                .map(|menu| menu.name),
            Some("fusion_reactor_stats")
        );
    }
}
