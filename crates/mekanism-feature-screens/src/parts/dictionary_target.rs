// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiDictionaryTarget` (254 lines): the 16-by-16 box at the top left of the dictionary's screen
//! that names what the tag list is about.
//!
//! The target is whatever the player put in the dictionary's slot — an item, a fluid or a chemical
//! — or one an ingredient list dropped on it (`IRecipeViewerGhostTarget`). Its tags are the game's,
//! so the element itself only draws the target and reports it; the lists come from a
//! [`TagSource`] the caller supplies (`TagCache`, package E21's).
//!
//! Java's `setTarget` also keeps a tooltip for anything that is not an item stack (a fluid's or a
//! chemical's name, which the item's hover tooltip gives for free). Here the tooltip is always
//! [`DictionaryTarget::tooltip`], which a target with no hover text fills itself.

use mekanism_gui::element::{DrawCtx, Element, ElementState};
use mekanism_gui::geometry::{Rect, Tooltip};
use mod_api::{ItemStack, Text};

use crate::item::dictionary::DictionaryTagType;

/// The three kinds of thing the dictionary can name.
#[derive(Clone, Debug, PartialEq)]
pub enum TargetStack {
    /// An item.
    Item(ItemStack),
    /// A fluid, with its display name, the sprite its texture is drawn from and its tint.
    Fluid {
        /// The fluid's display name (`FluidType.getDescription`).
        fluid: String,
        /// The sprite id the still texture is drawn with.
        sprite: String,
        /// The fluid's ARGB tint.
        tint: u32,
    },
    /// A chemical, with its sprite and tint (E16's `MekanismRenderer.getChemicalTexture`).
    Chemical {
        /// The chemical's id.
        chemical: String,
        /// The sprite id its texture is drawn with.
        sprite: String,
        /// The chemical's ARGB tint.
        tint: u32,
    },
}

impl TargetStack {
    /// The name the target's tooltip shows, when it is not an item (an item's own hover text is
    /// the engine's).
    pub fn tooltip(&self) -> Option<Tooltip> {
        match self {
            Self::Item(_) => None,
            Self::Fluid { fluid, .. } => Some(Tooltip::line(Text::literal(fluid.clone()))),
            Self::Chemical { chemical, .. } => Some(Tooltip::line(Text::literal(chemical.clone()))),
        }
    }
}

/// The dictionary's target: `(6, 6)`, 16 by 16.
pub struct DictionaryTarget {
    state: ElementState,
    target: Option<TargetStack>,
}

/// The target's place in the dictionary's panel (`new GuiDictionaryTarget(this, 6, 6, ...)`).
pub const TARGET_AT: [i32; 2] = [6, 6];

/// The target's size: 16 by 16, like a slot's inner square.
pub const TARGET_SIZE: i32 = 16;

impl DictionaryTarget {
    /// An empty target at `(6, 6)`.
    pub fn new() -> Self {
        let mut state = ElementState::new(Rect::new(
            TARGET_AT[0],
            TARGET_AT[1],
            TARGET_SIZE,
            TARGET_SIZE,
        ));
        state.active = false;
        Self {
            state,
            target: None,
        }
    }

    /// Whether a target is set (`hasTarget`).
    pub const fn has_target(&self) -> bool {
        self.target.is_some()
    }

    /// The target, if any.
    pub const fn target(&self) -> Option<&TargetStack> {
        self.target.as_ref()
    }

    /// Sets the target, or clears it (`setTarget`).
    pub fn set_target(&mut self, target: Option<TargetStack>) {
        self.target = target;
        self.state.active = self.target.is_some();
    }
}

impl Default for DictionaryTarget {
    fn default() -> Self {
        Self::new()
    }
}

impl Element for DictionaryTarget {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "dictionary_target"
    }

    /// The target in its box (`drawBackground`): an item at its own 16 pixels, a fluid or a
    /// chemical as a 16-pixel tiled sprite tinted by its colour.
    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        let at = [rect.x as f32, rect.y as f32];
        let size = rect.width as f32;
        match self.target.as_ref() {
            None => {}
            Some(TargetStack::Item(stack)) => {
                ctx.draw.item_stack(stack, at, size);
            }
            Some(TargetStack::Fluid { sprite, tint, .. })
            | Some(TargetStack::Chemical { sprite, tint, .. }) => {
                // `drawTiledSprite(..., DOWN_RIGHT, tint)`: the whole box is one tiled fill, so the
                // sprite is drawn into the target's own rectangle at its natural 16 pixels.
                ctx.draw.sprite(
                    sprite,
                    [0.0, 0.0, size, size],
                    [at[0], at[1], size, size],
                    Some(*tint),
                );
            }
        }
    }

    /// A non-item target carries its own tooltip; an item's is the engine's (`setTarget`).
    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.state.tooltip = self.target.as_ref().and_then(TargetStack::tooltip);
    }
}

/// Which tag types a target supports (`GuiDictionaryTarget.getSupportedTypes`), and the list rule
/// the dictionary applies when the type changes.
///
/// Java asks the game what the target is registered under — an item's block gives it block tags, a
/// spawn egg gives entity-type tags, and so on. The registries are the engine's, so a caller that
/// knows the answer passes it; the rule itself is here because the screen's behaviour depends on
/// it: when the current type is not among the supported ones the screen picks the first that is,
/// and an empty set leaves the type alone.
pub fn reconciled_tag_type(
    current: DictionaryTagType,
    supported: &[DictionaryTagType],
) -> DictionaryTagType {
    if !supported.contains(&current) && !supported.is_empty() {
        supported[0]
    } else {
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_target_sits_in_the_dictionary_six_pixels_in_and_is_sixteen_square() {
        // `new GuiDictionaryTarget(this, 6, 6, ...)`; `super(gui, x, y, 16, 16)`.
        let target = DictionaryTarget::new();
        assert_eq!(target.rect(), Rect::new(6, 6, 16, 16));
        assert!(!target.has_target());
        assert!(!target.state().active, "an empty target takes no input");
    }

    #[test]
    fn setting_and_clearing_a_target_follows_the_ghost_handler() {
        let mut target = DictionaryTarget::new();
        // A chemical, because an item needs the game's registry as its own crate sets it up.
        target.set_target(Some(TargetStack::Chemical {
            chemical: String::from("mekanism:hydrogen"),
            sprite: String::from("mekanism:liquid/hydrogen"),
            tint: 0xFFD8_FFFF,
        }));
        assert!(target.has_target());
        assert!(target.state().active);
        // A chemical carries its own tooltip; an item's would be the engine's hover text.
        assert!(target.target().and_then(TargetStack::tooltip).is_some());
        target.set_target(None);
        assert!(!target.has_target());
        assert!(!target.state().active);
    }

    #[test]
    fn a_fluid_target_carries_its_own_name() {
        // `setTarget` keeps a tooltip for anything that is not an item stack.
        let target = TargetStack::Fluid {
            fluid: String::from("Water"),
            sprite: String::from("minecraft:block/water_still"),
            tint: 0xFF3F76E4,
        };
        assert!(target.tooltip().is_some());
    }

    #[test]
    fn an_unsupported_tag_type_moves_to_the_first_that_is_supported() {
        // `GuiDictionary`: `if (!supportedTypes.contains(currentType) && !supportedTypes.isEmpty())
        // currentType = supportedTypes.stream().findFirst().orElse(currentType)`.
        use crate::item::dictionary::DictionaryTagType::{Block, Chemical, Fluid, Item};
        assert_eq!(
            reconciled_tag_type(Item, &[Block, Fluid]),
            Block,
            "an item type on a block target falls back to the first supported type"
        );
        // A supported type stays.
        assert_eq!(reconciled_tag_type(Fluid, &[Block, Fluid]), Fluid);
        // An unknown target leaves the current type alone.
        assert_eq!(reconciled_tag_type(Chemical, &[]), Chemical);
    }
}
