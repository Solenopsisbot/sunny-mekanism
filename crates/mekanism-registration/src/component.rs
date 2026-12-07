// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Custom NBT data component type registration (`DataComponentDeferredRegister`).
//!
//! Maps `DataComponentDeferredRegister` onto Sunrise's `Hooks::component_types` and
//! [`mod_api::ComponentType`]. Every custom component in Sunrise stores validated NBT under its
//! canonical `namespace:path` ID; typed encode/decode logic lives in package A9 (`component/`).

use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use mod_api::{ComponentType, ComponentTypesEvent};

/// Compile-time handle for a custom NBT data component type (`DataComponentDeferredRegister`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ComponentEntry {
    id: RegistryId,
    per_stack_instance_identity: bool,
}

impl ComponentEntry {
    /// Creates an ordinary custom data component entry in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
            per_stack_instance_identity: false,
        }
    }

    /// Creates an ordinary custom data component entry in `"mekanism"`.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Marks this component as a per-stack instance identity
    /// (`ComponentType::per_stack_instance_identity`).
    pub const fn per_stack_instance_identity(mut self) -> Self {
        self.per_stack_instance_identity = true;
        self
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Whether this component uses per-stack instance identity semantics.
    pub const fn is_per_stack_instance_identity(self) -> bool {
        self.per_stack_instance_identity
    }

    /// Converts this handle into the [`mod_api::ComponentType`] submitted to
    /// `ComponentTypesEvent::register`.
    pub fn to_component_type(self) -> ComponentType {
        let ty = ComponentType::new(self.id_string());
        if self.per_stack_instance_identity {
            ty.per_stack_instance_identity()
        } else {
            ty
        }
    }
}

impl NamedEntry for ComponentEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Ergonomic data-component declaration helper wrapping [`ComponentTypesEvent`]
/// (`DataComponentDeferredRegister`).
pub struct ComponentRegister<'a, 'b> {
    event: &'a mut ComponentTypesEvent<'b>,
}

impl<'a, 'b> ComponentRegister<'a, 'b> {
    /// Wraps a [`ComponentTypesEvent`] borrowed from `Hooks::component_types`.
    pub fn new(event: &'a mut ComponentTypesEvent<'b>) -> Self {
        Self { event }
    }

    /// Registers one [`ComponentEntry`].
    pub fn register(&mut self, entry: ComponentEntry) {
        self.register_type(entry.to_component_type());
    }

    /// Register a component type with its configured Sunrise flags.
    pub fn register_type(&mut self, ty: ComponentType) {
        self.event.register(ty);
    }

    /// Registers a slice of [`ComponentEntry`] handles in order.
    pub fn register_all(&mut self, entries: &[ComponentEntry]) {
        for &entry in entries {
            self.register(entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_entry_preserves_id_and_identity_flag() {
        const SECURITY: ComponentEntry = ComponentEntry::mekanism("security");
        assert_eq!(
            SECURITY.to_component_type(),
            ComponentType::new("mekanism:security")
        );

        const DRIVE_ID: ComponentEntry =
            ComponentEntry::mekanism("drive_instance").per_stack_instance_identity();
        assert!(DRIVE_ID.is_per_stack_instance_identity());
        assert_eq!(
            DRIVE_ID.to_component_type(),
            ComponentType::new("mekanism:drive_instance").per_stack_instance_identity()
        );
    }
}
