// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The recipe a machine's cache holds, owned by this crate.
//!
//! Package B7's table hands out `Arc`s to recipes from `mekanism-recipes`, and package E1's
//! [`MachineRecipe`](mekanism_machines::recipe::MachineRecipe) is a trait this crate must implement
//! for the recipe types these machines run. Rust's orphan rule forbids implementing a foreign trait
//! for a foreign type, so each machine's cache is typed over [`Held<R>`]: a one-field wrapper that
//! forwards every recipe trait to the recipe inside it.
//!
//! Java has no such wrapper because `TileEntityProgressMachine<RECIPE>` is generic over the recipe
//! and every `TileEntity*` names its own class; the port has the same shape, with the wrapper
//! standing in for "this crate's view of that recipe type". The forwarding impls are blanket ones,
//! so a new machine adds only its [`MachineRecipe`](mekanism_machines::recipe::MachineRecipe)
//! implementation: how to find its recipe and which cached-recipe shape runs it.

// The wrapper and its blanket forwarding impls live in `mekanism-machines` as a macro, because a
// shared *type* would be foreign here and the orphan rule would stop `MachineRecipe` being
// implemented for it.
mekanism_machines::held_recipe!();
