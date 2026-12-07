// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! This crate's recipe wrapper: the `Held<R>` type package E1's `held_recipe!` defines.
//!
//! Package B7's table hands out `Arc`s to `mekanism-recipes`' recipe types, and
//! [`MachineRecipe`](mekanism_machines::recipe::MachineRecipe) is implemented here for
//! `Held<ThatRecipe>` — the orphan rule needs the wrapper to be *this* crate's type, which is why
//! `mekanism-machines` exports it as a macro rather than a struct.

mekanism_machines::held_recipe!();
