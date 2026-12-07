// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a buffered network holds: the identity of the fluid or chemical in it
//! (`DynamicBufferedResourceNetwork`'s `RESOURCE`).
//!
//! Energy has no identity (`Long`) and heat is a temperature per cell, so only pipes and tubes
//! carry a [`Res`]. A cell's `res` is set exactly when its share is non-empty, which is what
//! `LargeResourceStack.resource()` answers for Mekanism's empty stack.

use crate::kind::Kind;
use mekanism_api::chemical::{ChemicalInstance, ChemicalResource};
use mod_api::{FluidIdentity, FluidResource, FluidStack, Host};

/// The identity of one buffered network's contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Res {
    /// A fluid, as a mechanical pipe carries (`FluidResource`).
    Fluid(FluidResource),
    /// A Mekanism chemical, as a pressurized tube carries.
    Chemical(ChemicalResource),
}

impl Res {
    /// The family it belongs to: `Kind::Fluid` or `Kind::Chemical`.
    pub fn kind(&self) -> Kind {
        match self {
            Self::Fluid(_) => Kind::Fluid,
            Self::Chemical(_) => Kind::Chemical,
        }
    }

    /// Builds a fluid identity from its namespaced registry id (`minecraft:water`).
    pub fn from_fluid_name(id: &str) -> Option<Self> {
        let fluid = FluidIdentity::of_name(id)?;
        let stack = FluidStack {
            fluid,
            amount: 1,
            components: None,
        };
        Some(Self::Fluid(FluidResource::of(&stack)))
    }

    /// Builds a fluid identity resolved against `host`'s fluid registry (`FluidKey`).
    pub fn from_fluid_id(host: &dyn Host, id: &str) -> Option<Self> {
        let key = host.fluid_key(id)?;
        let stack = FluidStack {
            fluid: FluidIdentity::Resolved(key),
            amount: 1,
            components: None,
        };
        Some(Self::Fluid(FluidResource::of(&stack)))
    }

    /// Builds a chemical identity from its namespaced registry id (`mekanism:steam`).
    pub fn from_chemical_name(id: &str) -> Option<Self> {
        ChemicalResource::parse(id).map(Self::Chemical)
    }

    /// The fluid, if it is one.
    pub fn as_fluid(&self) -> Option<&FluidResource> {
        match self {
            Self::Fluid(fluid) => Some(fluid),
            Self::Chemical(_) => None,
        }
    }

    /// The chemical, if it is one.
    pub fn as_chemical(&self) -> Option<&ChemicalResource> {
        match self {
            Self::Chemical(chemical) => Some(chemical),
            Self::Fluid(_) => None,
        }
    }

    /// The registry id of this resource (`minecraft:water`, `mekanism:steam`), resolving a
    /// `FluidKey` through `host` when needed.
    pub fn registry_id(&self, host: &dyn Host) -> Option<String> {
        match self {
            Self::Chemical(chemical) => Some(chemical.chemical_id().as_str().to_owned()),
            Self::Fluid(fluid) => match fluid.fluid() {
                FluidIdentity::Resolved(key) => key.id(host).map(str::to_owned),
                FluidIdentity::Unresolved(name) => Some(name.id().as_str().to_owned()),
                _ => None,
            },
        }
    }

    /// Whether this is the same resource as `other`; different families never are.
    pub fn same(&self, other: &Self) -> bool {
        self == other
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    #[test]
    fn registry_id_resolves_host_fluid_keys_and_chemicals() {
        let mut host = FakeHost::new();
        host.registries
            .resolve_fluids(["minecraft:water", "minecraft:lava"])
            .expect("resolve fluids");
        let water = Res::from_fluid_id(&host, "minecraft:water").expect("water");
        assert_eq!(water.kind(), Kind::Fluid);
        assert_eq!(water.registry_id(&host).as_deref(), Some("minecraft:water"));
        let named_lava = Res::from_fluid_name("minecraft:lava").expect("lava");
        assert_eq!(
            named_lava.registry_id(&host).as_deref(),
            Some("minecraft:lava")
        );

        let steam = Res::from_chemical_name("mekanism:steam").expect("steam");
        assert_eq!(steam.kind(), Kind::Chemical);
        assert_eq!(steam.registry_id(&host).as_deref(), Some("mekanism:steam"));
        assert!(!water.same(&steam));
    }
}
