// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One stack of a resource kind, as the recipe layer handles it.
//!
//! Mekanism's recipe code is generic over `TypedInstance<HOLDER>`: an `ItemStack`, a NeoForge
//! `FluidStack` or a Mekanism `ChemicalStack`, each with an `EMPTY` constant, an amount
//! (`count` for items) and a resource identity without the amount (NeoForge's `ItemResource`,
//! `FluidResource`, `ChemicalResource`). Sunrise's item and fluid stacks have no empty value —
//! [`mod_api::ItemStack`] is non-empty and [`mod_api::FluidStack`] carries an amount that may be
//! zero — and the port's container API already hands everything over as
//! `LargeResourceStack<Resource>` (identity + amount, nothing for empty).
//!
//! [`ResourceStack`] is that one row of the table: the port's `TypedInstance`. It is written over
//! the API's own types, so a recipe input, a slot and a tank speak of the same identity
//! ([`mod_api::ItemResource`], [`mod_api::FluidResource`],
//! [`mekanism_api::chemical::ChemicalResource`]) and the same `long` amount the containers count
//! in (`IResourceContainer#getAmountAsLong`). The kinds:
//!
//! | Java | Port | [`ResourceStack::empty`] |
//! | --- | --- | --- |
//! | `ItemStack` | `Option<ItemStack>` | `None` |
//! | `FluidStack` | `Option<FluidStack>` | `None` |
//! | `ChemicalStack` | `ChemicalStack` | `ChemicalStack::empty()` |
//!
//! Amounts are `long` here and narrowed only where a recipe, an ingredient or a machine's own
//! buffer is an `int` (`Ints.saturatedCast`), because Mekanism's containers and `getNeededAmount`
//! do the same (`LargeResourceStack` keeps a `long`, `InputIngredient.getNeededAmount` returns an
//! `int`).

use mekanism_api::chemical::{ChemicalResource, ChemicalStack, SizedChemicalInstance};
use mod_api::{FluidResource, FluidStack, ItemResource, ItemStack};

/// A stack of one resource kind, with vanilla's empty stack and the amount the recipe layer reads
/// (`TypedInstance<HOLDER>`).
pub trait ResourceStack: Clone + Send + Sync {
    /// The resource identity without an amount (`ItemResource`, `FluidResource`,
    /// `ChemicalResource`), as the capability handlers exchange it.
    type Resource: Clone + PartialEq + Send + Sync + 'static;

    /// The empty stack: `ItemStack.EMPTY`, `FluidStack.EMPTY`, `ChemicalStack.EMPTY`.
    fn empty() -> Self;

    /// The amount: an item's `count`, a fluid's millibuckets, a chemical's units. `long`, as
    /// [`mekanism_api::resource::ResourceContainer::amount_as_long`] counts.
    fn amount_i64(&self) -> i64;

    /// The resource this stack holds, or `None` for the empty stack.
    fn resource(&self) -> Option<Self::Resource>;

    /// `resource.toStack(amount)`: `amount` of `resource`, the empty stack for `amount <= 0` and
    /// the kind's own maximum for anything above what it can hold.
    fn with_resource(resource: &Self::Resource, amount: i64) -> Self;

    /// Whether this is the empty stack: no resource, or none of it.
    fn is_empty(&self) -> bool {
        self.amount_i64() == 0
    }
}

// LargeResourceStack.java:68-69 exposes long amounts to stack APIs via Ints.saturatedCast.
fn stack_amount(amount: i64) -> i32 {
    amount.clamp(0, i64::from(i32::MAX)) as i32
}

impl ResourceStack for Option<ItemStack> {
    type Resource = ItemResource;

    fn empty() -> Self {
        None
    }

    fn amount_i64(&self) -> i64 {
        self.as_ref().map_or(0, |stack| i64::from(stack.count()))
    }

    fn resource(&self) -> Option<ItemResource> {
        self.as_ref().map(ItemResource::of)
    }

    fn with_resource(resource: &ItemResource, amount: i64) -> Self {
        resource.to_stack(stack_amount(amount) as u32)
    }
}

impl ResourceStack for Option<FluidStack> {
    type Resource = FluidResource;

    fn empty() -> Self {
        None
    }

    fn amount_i64(&self) -> i64 {
        self.as_ref().map_or(0, |stack| i64::from(stack.amount))
    }

    fn resource(&self) -> Option<FluidResource> {
        self.as_ref().map(FluidResource::of)
    }

    fn with_resource(resource: &FluidResource, amount: i64) -> Self {
        let amount = stack_amount(amount);
        (amount > 0).then(|| resource.to_stack(amount as u32))
    }
}

impl ResourceStack for ChemicalStack {
    type Resource = ChemicalResource;

    fn empty() -> Self {
        ChemicalStack::empty()
    }

    fn amount_i64(&self) -> i64 {
        i64::from(SizedChemicalInstance::amount(self))
    }

    fn resource(&self) -> Option<ChemicalResource> {
        ChemicalResource::from_stack(self)
    }

    fn with_resource(resource: &ChemicalResource, amount: i64) -> Self {
        ChemicalStack::new(resource.id().clone(), stack_amount(amount))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::stone;
    use mod_api::{FluidIdentity, Identifier};

    #[test]
    fn item_stacks_round_trip_through_their_resource() {
        let stack = stone(3);
        let value: Option<ItemStack> = Some(stack.clone());
        assert!(!value.is_empty());
        assert_eq!(value.amount_i64(), 3);
        let resource = value.resource().unwrap();
        assert!(resource.matches(&stack));
        // `resource.toStack(7)` keeps the components and takes the new count.
        let grown = <Option<ItemStack> as ResourceStack>::with_resource(&resource, 7).unwrap();
        assert_eq!(grown.count(), 7);
        assert_eq!(grown.item(), stack.item());
        // Zero or fewer is the empty stack, as `ItemResource.toStack(0)` has none to return.
        assert_eq!(
            <Option<ItemStack> as ResourceStack>::with_resource(&resource, 0),
            None
        );
        assert_eq!(<Option<ItemStack> as ResourceStack>::empty(), None);
    }

    #[test]
    fn chemical_stacks_keep_their_identity_and_empty_state() {
        let hydrogen = Identifier::parse("mekanism:hydrogen").unwrap();
        let stack = ChemicalStack::new(hydrogen.clone(), 250);
        assert_eq!(stack.amount_i64(), 250);
        let resource = stack.resource().unwrap();
        assert_eq!(resource.id(), &hydrogen);
        assert_eq!(
            <ChemicalStack as ResourceStack>::with_resource(&resource, 500),
            ChemicalStack::new(hydrogen.clone(), 500)
        );
        assert!(<ChemicalStack as ResourceStack>::with_resource(&resource, 0).is_empty());

        // `mekanism:empty` is not a resource, so an empty stack has none.
        let empty = <ChemicalStack as ResourceStack>::empty();
        assert!(empty.is_empty());
        assert_eq!(empty.resource(), None);
        assert_eq!(empty.amount_i64(), 0);
    }

    #[test]
    fn wide_amounts_use_the_java_stack_count() {
        let item = ItemResource::of(&stone(1));
        let fluid = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 1,
            components: None,
        });
        let chemical = ChemicalResource::parse("mekanism:hydrogen").unwrap();
        for (amount, expected) in [(i64::MIN, 0), (i64::MAX, i64::from(i32::MAX))] {
            assert_eq!(
                Option::<ItemStack>::with_resource(&item, amount).amount_i64(),
                expected
            );
            assert_eq!(
                Option::<FluidStack>::with_resource(&fluid, amount).amount_i64(),
                expected
            );
            assert_eq!(
                ChemicalStack::with_resource(&chemical, amount).amount_i64(),
                expected
            );
        }
    }

    #[test]
    fn fluid_stacks_use_millibuckets() {
        let water = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 1,
            components: None,
        });
        let stack = <Option<FluidStack> as ResourceStack>::with_resource(&water, 1_000).unwrap();
        assert_eq!(stack.amount, 1_000);
        assert_eq!(stack.amount, 1_000);
        assert_eq!(
            <Option<FluidStack> as ResourceStack>::with_resource(&water, 0),
            None
        );
        assert_eq!(
            <Option<FluidStack> as ResourceStack>::with_resource(&water, -1),
            None
        );
    }
}
