// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `IFluidItem`: an item a new stack is filled with a fixed fluid.

/// An item whose creative-tab variant carries a fixed fluid (`IFluidItem`).
///
/// Java's `IFluidItem` is a `@FunctionalInterface` over `getFluidType()` with a default
/// creative-tab filler (`addItems` → `ContainerType.FLUID.getFilledVariant`). The filler needs
/// package A9's fluid container type and the creative-tab hook, so the trait here carries only the
/// fluid's registry id.
pub trait FluidItem: Send + Sync {
    /// The fluid a new stack is filled with (`getFluidType`), as a registry id.
    fn fluid_type(&self) -> &'static str;
}
