// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Security for items (`mekanism.common.lib.security.ItemSecurityUtils`).
//!
//! Items carry their owner and security mode as data components (`mekanism:owner`,
//! `mekanism:security`), which both sides can read without a capability query — the client shows
//! them in a tooltip. On the server an item that exposes `mekanism:owner_object` and
//! `mekanism:security_object` as capabilities is reachable through [`ItemSecurityUtils`], and an
//! unowned one is claimed by whoever first uses it (`tryClaimItem`).

use super::{SecurityLang, SecurityUtils};
use crate::frequency::FrequencyType;
use crate::frequency::item::prune_invalid_trusted;
use crate::security::sync::{self, SyncSecurity};
use mekanism_api::security::{
    ItemSecurityUtils as ItemSecurityApi, OwnerObject, SecurityMode, SecurityObject,
    SecurityUtils as SecurityUtilsApi, TypedSecurityUtils,
};
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_components::registry::descriptors;
use mekanism_util::item_access::player_hand_access;
use mekanism_util::mekanism::log_format;
use mekanism_util::text::OwnerDisplay;
use mod_api::{
    Capability, Hand, Host, HostTransaction, InteractionResult, ItemPlace, ItemStack, PlayerRef,
    ServerHost, Text, TransactionContext, TransactionError,
};
use std::sync::LazyLock;

/// The item capability front-end of the security system (`ItemSecurityUtils`).
#[derive(Debug)]
pub struct ItemSecurityUtils {
    security_utils: SecurityUtils,
}

impl ItemSecurityUtils {
    /// A front-end reading its settings from `security_utils`.
    pub fn new(security_utils: SecurityUtils) -> Self {
        Self { security_utils }
    }

    /// The process-wide front-end the mod uses (`ItemSecurityUtils.get()`).
    pub fn get() -> &'static Self {
        static INSTANCE: LazyLock<ItemSecurityUtils> = LazyLock::new(|| {
            ItemSecurityUtils::new(SecurityUtils::new(super::SecuritySource::global()))
        });
        &INSTANCE
    }

    /// Claims an unowned item for `player`, announcing the new owner
    /// (`ItemSecurityUtils#tryClaimItem`). `true` when the item was unowned and is now theirs.
    pub fn try_claim_item(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        place: &ItemPlace,
        tx: &TransactionContext,
    ) -> bool {
        let Some(owner) = self.owner_capability(host, place) else {
            return false;
        };
        if owner.owner_uuid(host).is_some() {
            return false;
        }
        owner.set_owner_uuid(host, Some(player.uuid()), Some(tx));
        // Everyone updates their name cache for the new owner, as the packet does upstream.
        let payload = SyncSecurity::of_player(host, player);
        if let Some(sent) = sync::send_to_all(host, &payload)
            && let Err(error) = sent
        {
            log::debug!("mekanism: could not sync the new item owner: {error:?}");
        }
        if !matches!(
            player.tell(
                host,
                log_format(TextArg::from(SecurityLang::NowOwn.translate()))
            ),
            Ok(true)
        ) {
            log::debug!("mekanism: the claim message did not reach its player");
        }
        true
    }

    /// Claims an unowned item, or opens its screen after checking that the player may use it
    /// (`ItemSecurityUtils#claimOrOpenGui`).
    ///
    /// `open_gui` is Mekanism's `GuiItemOpener`: the item's own screen opens here, inside the
    /// transaction that may also have pruned a frequency it can no longer reach.
    ///
    /// A stacked item is not opened (`InteractionResult::Pass`): the player has to split it first,
    /// so only the stack they are holding loses its data.
    pub fn claim_or_open_gui(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        hand: Hand,
        open_gui: impl FnOnce(&mut dyn ServerHost, PlayerRef, Hand, &ItemPlace, &TransactionContext),
    ) -> InteractionResult {
        let Some(place) = player_hand_access(host, player, hand) else {
            return InteractionResult::Pass;
        };
        let outcome =
            host.transaction(|host, tx| -> Result<InteractionResult, InteractionResult> {
                if self.try_claim_item(host, player, &place, tx) {
                    return Ok(InteractionResult::SuccessServer);
                }
                if !self.can_access_or_display_error(host, player, Some(&place)) {
                    return Err(InteractionResult::Fail);
                }
                if place.amount(host) > 1 {
                    return Err(InteractionResult::Pass);
                }
                // An item that carries a frequency loses it here when its new owner cannot reach
                // it any more (IFrequencyItem#pruneInvalidTrusted).
                for kind in [
                    FrequencyType::Teleporter,
                    FrequencyType::Inventory,
                    FrequencyType::Qio,
                ] {
                    prune_invalid_trusted(kind, host, tx, &place);
                }
                open_gui(host, player, hand, &place, tx);
                Ok(InteractionResult::SuccessServer)
            });
        match outcome {
            Ok(result) => result,
            Err(TransactionError::Aborted(result)) => result,
            Err(error) => {
                log::debug!("mekanism: the item's screen transaction could not run: {error:?}");
                InteractionResult::Fail
            }
        }
    }

    /// The owner display line for `stack`, from the item's `mekanism:owner` component
    /// (`IItemSecurityUtils#addOwnerTooltip`).
    ///
    /// Sunrise capabilities are server-side only (`docs/gaps/port-a3.md`), so the tooltip reads the
    /// synced component, as the client's does.
    pub fn owner_tooltip(
        &self,
        host: &dyn Host,
        stack: &ItemStack,
        player: Option<PlayerRef>,
    ) -> Option<Text> {
        let owner = stack.get(&descriptors::OWNER)?;
        let name = sync::client_username(owner).or_else(|| {
            host.player(owner)
                .and_then(|owner| owner.name(host))
                .map(str::to_owned)
        });
        Some(
            OwnerDisplay::new(player.map(PlayerRef::uuid), Some(owner), name, true)
                .text_component(),
        )
    }
}

impl TypedSecurityUtils<ItemPlace> for ItemSecurityUtils {
    fn security_utils(&self) -> &dyn SecurityUtilsApi {
        &self.security_utils
    }

    fn owner_capability(
        &self,
        host: &mut dyn ServerHost,
        provider: &ItemPlace,
    ) -> Option<Capability<dyn OwnerObject>> {
        mekanism_api::security::item_owner(host, provider)
    }

    fn security_capability(
        &self,
        host: &mut dyn ServerHost,
        provider: &ItemPlace,
    ) -> Option<Capability<dyn SecurityObject>> {
        mekanism_api::security::item_security(host, provider)
    }
}

impl ItemSecurityApi for ItemSecurityUtils {
    fn add_owner_tooltip(
        &self,
        host: &dyn Host,
        stack: &ItemStack,
        player: Option<PlayerRef>,
        tooltips: &mut Vec<Text>,
    ) {
        if let Some(line) = self.owner_tooltip(host, stack, player) {
            tooltips.push(line);
        }
    }

    fn add_security_tooltip(
        &self,
        host: &dyn Host,
        stack: &ItemStack,
        player: Option<PlayerRef>,
        tooltips: &mut Vec<Text>,
    ) {
        self.add_owner_tooltip(host, stack, player, tooltips);
        // `mekanism:security` is only written on items that have one, so its presence is what
        // makes the item a security object (ISecurityObject on the item).
        let Some(mode) = stack.get(&descriptors::SECURITY) else {
            return;
        };
        let owner = stack.get(&descriptors::OWNER);
        // A tooltip is drawn on the client, which only has the synced settings
        // (SecurityUtils#getFinalData(security, level == null || level.isClientSide())).
        let data = self
            .security_utils
            .get_final_data(owner, from_component_mode(mode), true);
        tooltips.push(SecurityLang::Security.translate_colored_args(
            EnumColor::Gray,
            &[TextArg::from(security_mode_text(data.mode))],
        ));
        if data.overridden {
            tooltips.push(SecurityLang::SecurityOverridden.translate_colored(EnumColor::Red));
        }
    }
}

/// The API's [`SecurityMode`] for the mode an item's `mekanism:security` component names.
fn from_component_mode(mode: mekanism_components::data::SecurityModeName) -> SecurityMode {
    crate::frequency::identity::from_security_mode_name(mode)
}

/// The coloured mode text a security tooltip shows (`SecurityMode#getTextComponent`).
fn security_mode_text(mode: SecurityMode) -> Text {
    mode.text_component()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_modes_map_onto_the_api_security_mode() {
        use mekanism_components::data::SecurityModeName;
        assert_eq!(
            from_component_mode(SecurityModeName::Public),
            SecurityMode::Public
        );
        assert_eq!(
            from_component_mode(SecurityModeName::Private),
            SecurityMode::Private
        );
        assert_eq!(
            from_component_mode(SecurityModeName::Trusted),
            SecurityMode::Trusted
        );
    }
}
