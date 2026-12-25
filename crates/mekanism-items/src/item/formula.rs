// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemCraftingFormula`: a saved crafting grid, shown in the item's own name.

use crate::item::{colored, declare};
use crate::lang;
use mekanism_api::text::EnumColor;
use mekanism_components::FormulaComponent;
use mekanism_components::HostComponentCodec;
use mod_api::{
    Compound, Host, InteractionResult, Item, ItemPlace, ItemResource, JavaString, ServerHost, Text,
    TransactionContext,
};

/// A crafting formula (`ItemCraftingFormula`).
///
/// The formula itself is package A9's `mekanism:formula` component ([`FormulaComponent`]); this item
/// adds the two things Java's class does around it: a sneak-use clears it, and the item's name says
/// whether it stores a valid recipe ([`Self::name`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemCraftingFormula;

impl ItemCraftingFormula {
    /// An empty formula has nine empty compound slots and needs no item registry lookup.
    pub fn declaration(&self, id: &str) -> Item {
        let items = mod_api::Tag::List(vec![mod_api::Tag::Compound(Compound::new()); 9]);
        let empty = mod_api::Tag::compound([("items", items)]);
        declare(
            id,
            "minecraft:stick",
            None,
            None,
            vec![("mekanism:formula".into(), Some(empty))],
        )
    }

    /// The stack's formula, or empty when it carries none
    /// (`getOrDefault(FORMULA_HOLDER, FormulaComponent.EMPTY)`).
    pub fn formula(host: &dyn Host, resource: &ItemResource) -> FormulaComponent {
        mekanism_components::FormulaComponentCodec
            .read_from_resource(host, resource)
            .unwrap_or_else(FormulaComponent::empty)
    }

    /// The item's name: the plain name, or the name plus "invalid"/"encoded"
    /// (`ItemCraftingFormula.getName`).
    ///
    /// An invalid formula is a recipe that no longer exists in this world's recipe set — the encoded
    /// grid kept its items but they no longer craft anything — and reads `§4invalid`; a valid one
    /// reads `§2encoded`. Mekanism appends the word after a space, so the name is
    /// `<name> <coloured word>`.
    pub fn name(&self, name: Text, formula: &FormulaComponent) -> Text {
        if !formula.has_items() {
            return name;
        }
        let (color, key) = if formula.invalid {
            (EnumColor::DarkRed, lang::INVALID)
        } else {
            (EnumColor::DarkGreen, lang::ENCODED)
        };
        name.append(Text::literal(" "))
            .append(colored(Text::translate(key, Vec::new()), color))
    }

    /// `ItemCraftingFormula.use`: sneaking wipes the stored formula, and the click is consumed.
    ///
    /// Java writes the component on the held stack and returns
    /// `SUCCESS_SERVER.heldItemTransformedTo(stack)`; the same thing here is a component write to the
    /// hand's slot inside `tx`. Without sneak the click falls through (`PASS`).
    pub fn use_item(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        place: &ItemPlace,
        sneaking: bool,
    ) -> InteractionResult {
        if !sneaking {
            return InteractionResult::Pass;
        }
        // `mekanism:formula` is a host-decoded component, so its empty value is encoded first and
        // written as a raw patch: the editor's closure cannot borrow the host.
        let Some(empty) =
            mekanism_components::FormulaComponentCodec.encode(host, &FormulaComponent::empty())
        else {
            return InteractionResult::Fail;
        };
        let mut patch = Compound::new();
        patch.insert(JavaString::from("mekanism:formula"), empty);
        let mut applied = Ok(());
        let written = place.edit(host, tx, |editor| {
            applied = editor.apply_components(&patch);
        });
        if written
            .inspect_err(|e| log::error!("clearing crafting formula: {e:?}"))
            .is_err()
            || applied
                .inspect_err(|e| log::error!("applying empty crafting formula: {e:?}"))
                .is_err()
        {
            return InteractionResult::Fail;
        }
        InteractionResult::SuccessServer
    }
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for ItemCraftingFormula {
    fn use_item(
        &self,
        side: mod_api::HostSide<'_>,
        event: &mut mod_api::UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        use mod_api::{HostSide, HostTransaction};
        let reader: &dyn Host = match &side {
            HostSide::Server(host) => &**host,
            HostSide::Client(host) => &**host,
        };
        let player = reader.player(event.player)?;
        if !player.body(reader)?.entity().is_shift_key_down(reader)? {
            return Some(InteractionResult::Pass);
        }
        if let HostSide::Server(host) = side {
            let Some(place) = crate::parts::clicked_hand(host, player, event.hand, event.stack)
            else {
                return Some(InteractionResult::Fail);
            };
            if let Err(error) =
                host.transaction(|host, tx| match self.use_item(host, tx, &place, true) {
                    InteractionResult::SuccessServer => Ok(()),
                    other => Err(other),
                })
            {
                log::warn!("crafting formula clear refused: {error:?}");
                return Some(InteractionResult::Fail);
            }
        }
        Some(InteractionResult::SuccessServer)
    }
}
