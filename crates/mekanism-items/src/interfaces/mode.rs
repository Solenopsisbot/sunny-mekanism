// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `IModeItem` and `IAttachmentBasedModeItem`: an item whose behaviour depends on a mode.
//!
//! The mode itself lives in a data component ([`mekanism_blocks::item::ModeItem`] names it), so
//! reading and writing one is a component read and write; what the item does around a change — the
//! shift direction, the overlay message, whether a hand may scroll it — is the trait below. The
//! moment is NeoForge's `IModeItem` call sites: `MekanismStatusOverlay` scrolling, the radial menu
//! and each item's own `changeMode`.

use mekanism_blocks::item::behaviour::ModeItem;
use mod_api::{
    Component, EquipmentSlot, ItemPlace, ItemPlaceEditError, ItemStack, JavaString, PlayerRef,
    ServerHost, StackError, Tag, Text, TransactionContext,
};
use std::marker::PhantomData;

/// Where the player sees a mode change (`IModeItem.DisplayChange`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayChange {
    /// Show nothing.
    None,
    /// Raise the mode-change overlay next to the crosshair, with no text of its own
    /// (`displayModeChange`: a packet to the client, or the client's own overlay timer).
    MainHand,
    /// Send the new mode's name as an overlay message (`player.sendOverlayMessage`).
    Other,
}

impl DisplayChange {
    /// Whether the change raises the mode-change overlay.
    pub const fn shows_mode_overlay(self) -> bool {
        matches!(self, Self::MainHand)
    }

    /// The overlay message to send, if this change sends one (`DisplayChange#sendMessage`).
    pub fn overlay_message(self, message: Text) -> Option<Text> {
        match self {
            Self::Other => Some(message),
            Self::None | Self::MainHand => None,
        }
    }
}

/// An item with a mode (`IModeItem`).
///
/// [`ModeItem`] says which component the mode lives in and what a new stack starts with; this says
/// how a change happens.
pub trait ModeChange: ModeItem {
    /// Steps the mode of the stack at `place` by `shift`, writing it through `tx`
    /// (`IModeItem.changeMode`).
    ///
    /// Java swaps the whole stack for one carrying the new mode (`ItemAccessUtils.exchange`), so the
    /// write is transactional and a refusal leaves the old mode in place: `Ok(())` when the mode
    /// changed and the stack was replaced, `Err` when the transaction refused it.
    fn change_mode(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        place: &ItemPlace,
        player: PlayerRef,
        shift: i32,
        display: DisplayChange,
    ) -> Result<(), ItemPlaceEditError>;

    /// Whether the mode can be scrolled in `slot` (`supportsSlotType`): the hands by default.
    fn supports_slot_type(&self, slot: EquipmentSlot) -> bool {
        matches!(slot, EquipmentSlot::MainHand | EquipmentSlot::OffHand)
    }

    /// The line the crosshair shows while scrolling this item's mode (`getScrollTextComponent`),
    /// by language key; `None` for an item that shows nothing.
    fn scroll_text_key(&self) -> Option<&'static str> {
        None
    }
}

/// Reads a stack's mode, falling back to the item's default (`IAttachmentBasedModeItem#getMode`).
pub fn mode_of<C: Component>(stack: &ItemStack, component: &C, default: C::Value) -> C::Value
where
    C::Value: Clone,
{
    stack.get(component).unwrap_or(default)
}

/// Writes a stack's mode (`IAttachmentBasedModeItem#setMode`).
///
/// Java's `setMode` exchanges the whole stack at its `ItemAccess`, so the caller holds the stack
/// only for the length of a transaction: [`ModeChange::change_mode`] is the transactional form.
pub fn set_mode<C: Component>(
    stack: &mut ItemStack,
    component: &C,
    mode: C::Value,
) -> Result<(), StackError> {
    stack.set(component, mode)
}

/// Edits the held stack in place, returning either its component refusal or its place refusal.
pub fn set_held_mode<C: Component>(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    place: &ItemPlace,
    component: &C,
    mode: C::Value,
) -> Result<(), ItemPlaceEditError> {
    let mut result = Ok(());
    place.edit(host, tx, |editor| result = editor.set(component, mode))?;
    result.map_err(|reason| {
        ItemPlaceEditError::Stack(mod_api::StackWriteError::InvalidComponents { reason })
    })
}

/// A mode that names itself (`StringRepresentable`), so it can live in a component.
///
/// Mekanism's mode components hold the mode's serialized name (`configurate_items`, `hover`,
/// `safety`), and package A9 registered them as plain component entries because each mode type
/// belongs to the item that uses it. This trait and [`ModeComponent`] are that typed descriptor, one
/// per mode enum, so a mode is read and written through `ItemStack::get`/`set` like any other value.
pub trait SerializedMode: Clone + PartialEq + Send + Sync + 'static {
    /// The mode's serialized name (`getSerializedName`).
    fn serialized_name(&self) -> &'static str;

    /// Parses [`Self::serialized_name`].
    fn from_serialized_name(name: &str) -> Option<Self>;
}

/// A mode's component descriptor (`DataComponentType<MODE>`), such as `mekanism:configurator_mode`.
pub struct ModeComponent<M>(&'static str, PhantomData<fn() -> M>);

impl<M> ModeComponent<M> {
    /// The descriptor for the component with this identifier and this mode type.
    pub const fn new(id: &'static str) -> Self {
        Self(id, PhantomData)
    }
}

impl<M> Clone for ModeComponent<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for ModeComponent<M> {}

impl<M: std::fmt::Debug> std::fmt::Debug for ModeComponent<M> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("ModeComponent")
            .field(&self.0)
            .finish()
    }
}

impl<M: SerializedMode> Component for ModeComponent<M> {
    type Value = M;

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        let Tag::String(name) = value else {
            return None;
        };
        M::from_serialized_name(&name.to_string_lossy())
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::String(JavaString::from(value.serialized_name()))
    }
}
