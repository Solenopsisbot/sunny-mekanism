// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Fluid tank interface and [`FluidResource`] NBT codec (`mekanism.api.fluid`).

use crate::resource::{MekanismResourceHandler, ResourceContainer, ResourceTagCodec};
use crate::serialization_constants;
use mod_api::{Components, FluidIdentity, FluidStack, Host, JavaString, Tag};

pub use mod_api::{FLUIDS, FluidKey, FluidResource, ITEM_FLUIDS};

/// NBT tag codec for [`FluidResource`] matching NeoForge's `FluidResource.CODEC`
/// (`{ "id": "<fluid>", "components": { ... } }`).
#[derive(Clone, Copy, Debug, Default)]
pub struct FluidResourceCodec;

impl ResourceTagCodec<FluidResource> for FluidResourceCodec {
    fn encode_resource(&self, host: &dyn Host, resource: &FluidResource) -> Option<Tag> {
        let id = match resource.fluid() {
            FluidIdentity::Resolved(key) => key.id(host)?.to_owned(),
            FluidIdentity::Unresolved(unresolved) => unresolved.id().to_string(),
            _ => return None,
        };
        let stack = resource.to_stack(1);
        let mut entries = vec![(
            JavaString::from(serialization_constants::ID),
            Tag::String(JavaString::from(id.as_str())),
        )];
        if let Some(components) = stack.components
            && !components.as_nbt().is_empty()
        {
            entries.push((
                JavaString::from(serialization_constants::COMPONENTS),
                Tag::Compound(components.as_nbt().clone()),
            ));
        }
        Some(Tag::Compound(entries.into_iter().collect()))
    }

    fn decode_resource(&self, host: &dyn Host, tag: &Tag) -> Option<FluidResource> {
        let id = match tag {
            Tag::String(s) => s.to_string_lossy(),
            Tag::Compound(_) => match tag.get(serialization_constants::ID)? {
                Tag::String(s) => s.to_string_lossy(),
                _ => return None,
            },
            _ => return None,
        };
        let fluid = match host.fluid_key(&id) {
            Some(key) => FluidIdentity::Resolved(key),
            None => FluidIdentity::of_name(&id)?,
        };
        let components = match tag.get(serialization_constants::COMPONENTS) {
            Some(Tag::Compound(patch)) if !patch.is_empty() => {
                Some(Box::new(Components::from(patch.clone())))
            }
            _ => None,
        };
        let stack = FluidStack {
            fluid,
            amount: 1,
            components,
        };
        Some(FluidResource::of(&stack))
    }
}

/// Resource container storing [`FluidResource`]s (`mekanism.api.fluid.IFluidTank`).
pub trait FluidTank: ResourceContainer<FluidResource> {}

/// Multi-tank fluid handler (`IMekanismResourceHandler<FluidResource, IFluidTank>`).
pub trait MekanismFluidHandler: MekanismResourceHandler<FluidResource> {}

impl<T: MekanismResourceHandler<FluidResource>> MekanismFluidHandler for T {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::LargeResourceStack;
    use mod_api::Compound;
    use mod_api::testing::FakeHost;

    #[test]
    fn fluid_resource_codec_roundtrips_unresolved_and_resolved_fluids() {
        let host = FakeHost::new();
        let fluid = FluidIdentity::of_name("mekanism:heavy_water").unwrap();
        let resource = FluidResource::of(&FluidStack {
            fluid,
            amount: 1,
            components: None,
        });
        let stack = LargeResourceStack::of(resource.clone(), 4_000).unwrap();

        let mut compound = Compound::new();
        FluidResourceCodec.store_non_empty(
            &host,
            &mut compound,
            serialization_constants::STORED,
            &stack,
        );
        let decoded =
            FluidResourceCodec.read_or_empty(&host, &compound, serialization_constants::STORED);
        assert_eq!(decoded, stack);
    }
}
