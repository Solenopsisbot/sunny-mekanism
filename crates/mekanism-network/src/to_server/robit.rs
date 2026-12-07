// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two payloads a robit's windows send: renaming it and choosing its skin.

use super::{button::ClickedEntityButton, gui::GuiInteractionEntity};
use mod_api::{EntityRef, LevelRef, PlayerRef, ServerHost};
use mod_api::{IPayloadContext, Identifier, PayloadId, PayloadRegistrar};

/// A new name for a robit (`PacketRobitName`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct RobitName {
    /// The robit's network id (`entityId`).
    pub entity_id: i32,
    /// The name, trimmed and at most [`MAX_NAME_LENGTH`] characters (`name`).
    pub name: String,
}

/// The payload's channel (`PacketRobitName.TYPE`).
pub const ROBIT_NAME_ID: &str = "mekanism:robit_name";

/// The longest robit name (`PacketRobitName.MAX_NAME_LENGTH`).
pub const MAX_NAME_LENGTH: usize = 50;

impl RobitName {
    /// The value as the payload's constructor stores it: the name trimmed
    /// (`PacketRobitName`'s compact constructor).
    pub fn new(entity_id: i32, name: impl Into<String>) -> Self {
        Self {
            entity_id,
            name: name.into().trim_matches(|c| c <= '\u{20}').to_owned(),
        }
    }

    /// Whether the name shows anything at all (`PacketRobitName.hasContent`).
    ///
    /// A name of only colour codes shows nothing: `§` followed by any character is a formatting
    /// pair, so a name whose every character is part of one is empty on screen.
    pub fn has_content(&self) -> bool {
        let mut was_color_symbol = false;
        for character in self.name.chars() {
            if character == '\u{00a7}' {
                was_color_symbol = true;
            } else if !was_color_symbol {
                return true;
            } else {
                was_color_symbol = false;
            }
        }
        false
    }
}

/// A new skin for a robit (`PacketRobitSkin`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct RobitSkin {
    /// The robit's network id (`entityId`).
    pub entity_id: i32,
    /// The skin, by its registry id (`skin`, a `ResourceKey<RobitSkin>`).
    pub skin: Identifier,
}

/// The payload's channel (`PacketRobitSkin.TYPE`).
pub const ROBIT_SKIN_ID: &str = "mekanism:robit_skin";

payload_token!(ROBIT_NAME_CHANNEL, robit_name_channel, RobitName, ToServer);
payload_token!(ROBIT_SKIN_CHANNEL, robit_skin_channel, RobitSkin, ToServer);

/// Registers the two robit payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_server_typed::<RobitName>(
        PayloadId(ROBIT_NAME_ID.to_owned()),
        |value, context| handle_robit_name(context, value),
    );
    install_once!(ROBIT_NAME_CHANNEL, channel);
    let channel = view.play_to_server_typed::<RobitSkin>(
        PayloadId(ROBIT_SKIN_ID.to_owned()),
        |value, context| handle_robit_skin(context, value),
    );
    install_once!(ROBIT_SKIN_CHANNEL, channel);
}

/// The operation requested by a Robit payload, after resolving its level-local id.
pub enum RobitAction {
    Rename(String),
    Skin(Identifier),
    Open(ClickedEntityButton),
    Interact(GuiInteractionEntity, i32),
}

/// Installed with the entity and attachment in the core mod.
pub type RobitHandler =
    fn(&mut dyn ServerHost, PlayerRef, LevelRef, EntityRef, RobitAction) -> Result<(), String>;

installed_once!(
    HANDLER,
    RobitHandler,
    robit_handler,
    "The installed handler, once the core mod registered the entity and attachment."
);

/// Installs the one handler for this process (`Hooks::register`'s entity half).
pub fn install(handler: RobitHandler) {
    install_once!(HANDLER, handler);
}

pub(super) fn dispatch(
    context: &mut dyn IPayloadContext,
    id: i32,
    action: RobitAction,
) -> Result<(), String> {
    let player = context
        .player()
        .map_err(|e| format!("Robit payload: {e:?}"))?;
    let host = context
        .server_host()
        .map_err(|e| format!("Robit payload: {e:?}"))?;
    let (Some(level), Ok(id)) = (player.level(host), u32::try_from(id)) else {
        return Ok(());
    };
    if let Some(entity) = level.entity_by_network_id(host, id)
        && let Some(handler) = robit_handler()
    {
        handler(host, player, level, entity, action)?;
    }
    Ok(())
}

fn handle_robit_name(context: &mut dyn IPayloadContext, value: RobitName) -> Result<(), String> {
    if value.name.encode_utf16().count() > MAX_NAME_LENGTH {
        return Ok(());
    }
    let value = RobitName::new(value.entity_id, value.name);
    if value.has_content() {
        dispatch(context, value.entity_id, RobitAction::Rename(value.name))?;
    }
    Ok(())
}

fn handle_robit_skin(context: &mut dyn IPayloadContext, value: RobitSkin) -> Result<(), String> {
    dispatch(context, value.entity_id, RobitAction::Skin(value.skin))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_of_only_colour_codes_has_no_content() {
        assert!(RobitName::new(1, "Robit").has_content());
        assert!(RobitName::new(1, "\u{00a7}cRed").has_content());
        assert!(!RobitName::new(1, "").has_content());
        assert!(!RobitName::new(1, "\u{00a7}a\u{00a7}b").has_content());
        // A trailing colour code alone still shows nothing.
        assert!(!RobitName::new(1, "\u{00a7}").has_content());
    }

    #[test]
    fn a_name_is_trimmed_before_it_is_sent() {
        assert_eq!(RobitName::new(3, "  Robit  ").name, String::from("Robit"));
    }
}
