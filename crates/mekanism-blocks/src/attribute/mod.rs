// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The attribute model (`mekanism.common.block.attribute.Attribute`).
//!
//! Mekanism keys attributes by their Java class and reads them back with
//! `Attribute.get(state, AttributeStateFacing.class)`. Rust has no class keys for trait values,
//! so [`AttributeSet`] keys the same objects by [`TypeId`] and hands them back typed. Every
//! accessor mirrors the Java helper it replaces:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `Attribute.has(block, X.class)` | [`AttributeSet::has`] |
//! | `Attribute.get(block, X.class)` | [`AttributeSet::get`] |
//! | `Attribute.getOrThrow(block, X.class)` | [`AttributeSet::get_or_throw`] |
//! | `Attribute.getAll(block)` | [`AttributeSet::all`] |
//! | `Attribute.matches(block, X.class, check)` | [`AttributeSet::matches`] |
//! | `BlockType.add` / `remove` | [`AttributeSet::add`] / [`AttributeSet::remove`] |

pub mod bounding;
pub mod constants;
pub mod features;
pub mod state;
pub mod types;

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;

use mod_api::{HostBlockStates, LevelHost};

/// One static fact about a block (`mekanism.common.block.attribute.Attribute`).
///
/// An attribute describes a *block type*, so it is shared, immutable and attached once at
/// startup. Attributes that change a block's declared properties or state container override
/// [`Attribute::adjust_declaration`]; the rest are read by the block's part, its block entity or
/// a later package.
pub trait Attribute: Any + Send + Sync {
    /// `Attribute.adjustProperties`: fold this attribute into the block's declaration.
    ///
    /// Mekanism patches `BlockBehaviour.Properties` here (light level, mob spawning, redstone
    /// conduction). Sunrise declares the same facts as data, so the values are written into the
    /// `mod_api::Block` draft that the calling package then registers.
    fn adjust_declaration(&self, _declaration: &mut mod_api::Block) {}

    /// This attribute as a state attribute (`instanceof AttributeState`), or `None`.
    fn state(&self) -> Option<&dyn state::AttributeState> {
        None
    }
}

impl dyn Attribute {
    /// Downcast to a concrete attribute (`Attribute.get(.., X.class)`).
    pub fn downcast_ref<T: Attribute>(&self) -> Option<&T> {
        (self as &dyn Any).downcast_ref::<T>()
    }
}

impl std::fmt::Debug for AttributeSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttributeSet")
            .field("attributes", &self.order.len())
            .finish()
    }
}

/// A block's attributes, keyed by type (`BlockType`'s `Map<Class, Attribute>`).
///
/// Adding an attribute of a kind that is already present replaces it, as Java's `HashMap.put`
/// does; `remove` deletes a kind. Order is insertion order, which no Mekanism behaviour depends
/// on (its map is unordered) but which keeps iteration and tests deterministic.
#[derive(Clone, Default)]
pub struct AttributeSet {
    order: Vec<Arc<dyn Attribute>>,
    by_type: HashMap<TypeId, usize>,
}

impl AttributeSet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether this set holds an attribute of kind `T` (`BlockType.has`).
    pub fn has<T: Attribute>(&self) -> bool {
        self.by_type.contains_key(&TypeId::of::<T>())
    }

    /// The attribute of kind `T`, if any (`BlockType.get`).
    pub fn get<T: Attribute>(&self) -> Option<&T> {
        self.by_type
            .get(&TypeId::of::<T>())
            .and_then(|index| self.order[*index].downcast_ref::<T>())
    }

    /// The attribute of kind `T`, panicking when the block type lacks it (`BlockType.getOrThrow`).
    ///
    /// # Panics
    /// When the set holds no attribute of kind `T`, exactly as upstream throws
    /// `IllegalStateException`.
    pub fn get_or_throw<T: Attribute>(&self) -> &T {
        self.get::<T>().unwrap_or_else(|| {
            panic!(
                "expected a block type to have an attribute of type {}",
                std::any::type_name::<T>()
            )
        })
    }

    /// Whether the attribute of kind `T` exists and `checker` accepts it (`Attribute.matches`).
    pub fn matches<T: Attribute>(&self, checker: impl FnOnce(&T) -> bool) -> bool {
        self.get::<T>().is_some_and(checker)
    }

    /// Every attribute, in insertion order (`BlockType.getAll`).
    pub fn all(&self) -> impl ExactSizeIterator<Item = &Arc<dyn Attribute>> {
        self.order.iter()
    }

    /// Whether the set has any attributes.
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The number of attributes.
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Adds an attribute, replacing one of the same kind (`BlockType.add`).
    pub fn add(&mut self, attribute: impl Attribute + 'static) -> &mut Self {
        self.add_shared(Arc::new(attribute))
    }

    /// Adds an already shared attribute.
    pub fn add_shared(&mut self, attribute: Arc<dyn Attribute>) -> &mut Self {
        match self.by_type.get(&attribute_type_id(attribute.as_ref())) {
            Some(index) => self.order[*index] = attribute,
            None => {
                self.by_type
                    .insert(attribute_type_id(attribute.as_ref()), self.order.len());
                self.order.push(attribute);
            }
        }
        self
    }

    /// Removes the attribute of kind `T` (`BlockType.remove`).
    pub fn remove<T: Attribute>(&mut self) -> Option<Arc<dyn Attribute>> {
        let index = self.by_type.remove(&TypeId::of::<T>())?;
        let removed = self.order.remove(index);
        for position in self.by_type.values_mut() {
            if *position > index {
                *position -= 1;
            }
        }
        Some(removed)
    }

    /// Whether a value of the attribute's concrete type is in this set.
    pub fn contains(&self, attribute: &dyn Attribute) -> bool {
        self.by_type.contains_key(&attribute_type_id(attribute))
    }
}

/// The `TypeId` of an attribute value's concrete type.
fn attribute_type_id(attribute: &dyn Attribute) -> TypeId {
    (attribute as &dyn Any).type_id()
}

impl AttributeSet {
    /// The state's facing direction (`Attribute.getFacing`), if the block has a facing attribute
    /// this state's value names.
    pub fn facing(
        &self,
        host: &dyn mod_api::Host,
        state: mod_api::BlockState,
    ) -> Option<mod_api::Direction> {
        let attribute = self.get::<StateFacing>()?;
        let states = host.block_states();
        let value = state
            .property(&states, attribute.property)
            .inspect_err(|error| log::error!("reading block facing: {error:?}"))
            .ok()??;
        attribute.direction(value)
    }

    /// [`Self::facing`] through a read-only level, for a callback whose host is a `LevelHost`
    /// rather than a `Host` (`docs/gaps/triage-port-14.md`).
    pub fn facing_in(
        &self,
        level: &dyn LevelHost,
        state: mod_api::BlockState,
    ) -> Option<mod_api::Direction> {
        self.get::<StateFacing>()?.facing_in(level, state)
    }

    /// The state with its facing set, if the block's property supports `direction`
    /// (`Attribute.setFacing`); `None` when there is no facing attribute or the direction is not
    /// one the property takes.
    pub fn set_facing(
        &self,
        level: &dyn LevelHost,
        state: mod_api::BlockState,
        direction: mod_api::Direction,
    ) -> Option<mod_api::BlockState> {
        let attribute = self.get::<StateFacing>()?;
        if !attribute.supports(direction) {
            return None;
        }
        level.state_with_property(state, attribute.property, direction_name(direction))
    }

    /// Whether the state is active (`Attribute.isActive`); false without the attribute.
    pub fn is_active(&self, host: &dyn mod_api::Host, state: mod_api::BlockState) -> bool {
        if !self.has::<Active>() {
            return false;
        }
        let states = host.block_states();
        state
            .property(&states, "active")
            .is_ok_and(|value| value == Some("true"))
    }

    /// The state with `active` set (`Attribute.setActive`); `None` without the attribute.
    pub fn set_active(
        &self,
        level: &dyn LevelHost,
        state: mod_api::BlockState,
        active: bool,
    ) -> Option<mod_api::BlockState> {
        self.has::<Active>()
            .then(|| {
                level.state_with_property(state, "active", if active { "true" } else { "false" })
            })
            .flatten()
    }

    /// The base tier of a tiered block (`Attribute.getBaseTier`), if it has one.
    pub fn base_tier(&self) -> Option<mekanism_api::tier::BaseTier> {
        self.get::<TierAttribute>().map(TierAttribute::base_tier)
    }

    /// The block's bounding cells (`Attribute.get(state, AttributeHasBounding.class)`).
    pub fn bounding(&self) -> Option<&bounding::AttributeHasBounding> {
        self.get()
    }
}

use state::AttributeStateFacing as StateFacing;
use state::direction_name;
use types::AttributeStateActive as Active;
use types::AttributeTier as TierAttribute;
