// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ComponentItemModel` (`client/model/item/ComponentItemModel.java`): derives a component-driven
//! item's texture and child model key from its `"mek_data"` registry identifier (e.g.
//! `mekanism:upgrade` -> component `mekanism:upgrade_type` -> texture `item/upgrade/<path>`, or
//! `mekanism:module` -> component `mekanism:module_type` -> texture `item/module/<path>`).

use mod_api::Identifier;
use std::collections::BTreeMap;

/// `ClientRegistration.registerItemModels` (`ClientRegistration.java:421`):
/// `"mekanism:component_item"`.
pub const COMPONENT_ITEM_MODEL_ID: &str = "mekanism:component_item";

/// Unbaked specification of one `mekanism:component_item` node (`ComponentItemModel.Unbaked`,
/// `ComponentItemModel.java:95-119`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentItemModelSpec {
    /// Base item model id from JSON `"model"` (e.g. `mekanism:item/upgrade` or
    /// `mekanism:item/module`).
    pub base_model: Identifier,
    /// Target registry id from JSON `"mek_data"` (e.g. `mekanism:upgrade` or `mekanism:module`).
    pub component_registry: Identifier,
}

impl ComponentItemModelSpec {
    /// Parses a [`ComponentItemModelSpec`] from `"model"` and `"mek_data"` strings.
    pub fn parse(base_model: &str, mek_data: &str) -> Result<Self, String> {
        let base_model = Identifier::parse(base_model)
            .map_err(|err| format!("invalid component_item model '{base_model}': {err}"))?;
        let component_registry = Identifier::parse(mek_data)
            .map_err(|err| format!("invalid component_item mek_data '{mek_data}': {err}"))?;
        Ok(Self {
            base_model,
            component_registry,
        })
    }

    /// Texture slot name and subfolder (`ComponentItemModel.java:64`):
    /// `this.componentRegistry.identifier().getPath()` (`"upgrade"` or `"module"`).
    pub fn component_name(&self) -> &str {
        self.component_registry.path()
    }

    /// Data component type identifier (`ComponentItemModel.java:65`):
    /// `this.componentRegistry.identifier().withSuffix("_type")`
    /// (`"mekanism:upgrade_type"` or `"mekanism:module_type"`).
    pub fn component_type_id(&self) -> Identifier {
        let path = format!("{}_type", self.component_registry.path());
        Identifier::from_parts(self.component_registry.namespace(), &path)
            .expect("component_type_id is a valid identifier")
    }

    /// Target texture sprite for a component entry key (`ComponentItemModel.java:88`):
    /// `key.identifier().withPrefix("item/" + componentName + "/")`.
    ///
    /// Example: `mekanism:speed` under `mekanism:upgrade` -> `mekanism:item/upgrade/speed`;
    /// `mekanismgenerators:solar_recharging_unit` under `mekanism:module` ->
    /// `mekanismgenerators:item/module/solar_recharging_unit`.
    pub fn texture_for_entry(&self, entry_id: &Identifier) -> Identifier {
        let path = format!("item/{}/{}", self.component_name(), entry_id.path());
        Identifier::from_parts(entry_id.namespace(), &path)
            .expect("component item texture id is a valid identifier")
    }

    /// Resolves the `layer0` texture slot of `models/item/{upgrade,module}.json` (`"#upgrade"` or
    /// `"#module"`) for `entry_id` (`ComponentItemModel.java:89`:
    /// `ModelUtil.makeTextureSlots(resolvedBaseModel, DEBUG_NAME, componentName, texture)`).
    pub fn resolve_layer0(&self, base_layer0: &str, entry_id: &Identifier) -> String {
        let slot_ref = format!("#{}", self.component_name());
        if base_layer0 == slot_ref {
            self.texture_for_entry(entry_id).to_string()
        } else {
            base_layer0.to_owned()
        }
    }
}

/// Per-reload cache mapping component entry identifiers to their resolved texture sprite ids
/// (`ComponentItemModel.cache`, `ComponentItemModel.java:44, 81`).
#[derive(Clone, Debug)]
pub struct ComponentItemModelCache {
    spec: ComponentItemModelSpec,
    resolved: BTreeMap<Identifier, Identifier>,
    generation: u64,
}

impl ComponentItemModelCache {
    /// Creates a fresh empty cache for `spec`.
    pub fn new(spec: ComponentItemModelSpec) -> Self {
        Self {
            spec,
            resolved: BTreeMap::new(),
            generation: 0,
        }
    }

    /// Borrows this cache's specification.
    pub fn spec(&self) -> &ComponentItemModelSpec {
        &self.spec
    }

    /// Resolves and caches the texture identifier for `entry_id` (`cache.computeIfAbsent`).
    pub fn texture_for(&mut self, entry_id: &Identifier) -> Identifier {
        if let Some(cached) = self.resolved.get(entry_id) {
            return cached.clone();
        }
        let texture = self.spec.texture_for_entry(entry_id);
        self.resolved.insert(entry_id.clone(), texture.clone());
        texture
    }

    /// Clears cached entries on client resource reload.
    pub fn clear(&mut self) {
        self.resolved.clear();
        self.generation = self.generation.saturating_add(1);
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn len(&self) -> usize {
        self.resolved.len()
    }

    pub fn is_empty(&self) -> bool {
        self.resolved.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_and_module_component_item_models_match_java_paths() {
        // `assets/mekanism/items/upgrade.json` & `models/item/upgrade.json`
        let upgrade = ComponentItemModelSpec::parse("mekanism:item/upgrade", "mekanism:upgrade")
            .expect("valid upgrade component_item");
        assert_eq!(upgrade.component_name(), "upgrade");
        assert_eq!(
            upgrade.component_type_id().as_str(),
            "mekanism:upgrade_type"
        );
        let speed = Identifier::parse("mekanism:speed").unwrap();
        assert_eq!(
            upgrade.texture_for_entry(&speed).as_str(),
            "mekanism:item/upgrade/speed"
        );
        assert_eq!(
            upgrade.resolve_layer0("#upgrade", &speed),
            "mekanism:item/upgrade/speed"
        );

        // `assets/mekanism/items/module.json` & `models/item/module.json`
        let module = ComponentItemModelSpec::parse("mekanism:item/module", "mekanism:module")
            .expect("valid module component_item");
        assert_eq!(module.component_name(), "module");
        assert_eq!(module.component_type_id().as_str(), "mekanism:module_type");
        // Addon module preserves its own namespace (`ComponentItemModel.java:88`).
        let solar = Identifier::parse("mekanismgenerators:solar_recharging_unit").unwrap();
        assert_eq!(
            module.texture_for_entry(&solar).as_str(),
            "mekanismgenerators:item/module/solar_recharging_unit"
        );
        assert_eq!(
            module.resolve_layer0("#module", &solar),
            "mekanismgenerators:item/module/solar_recharging_unit"
        );
    }

    #[test]
    fn cache_clears_on_reload() {
        let spec =
            ComponentItemModelSpec::parse("mekanism:item/upgrade", "mekanism:upgrade").unwrap();
        let mut cache = ComponentItemModelCache::new(spec);
        let energy = Identifier::parse("mekanism:energy").unwrap();
        assert_eq!(
            cache.texture_for(&energy).as_str(),
            "mekanism:item/upgrade/energy"
        );
        assert_eq!(cache.len(), 1);
        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.generation(), 1);
    }
}
