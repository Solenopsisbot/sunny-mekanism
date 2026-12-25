// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Item registration (`ItemDeferredRegister` and `ItemRegistryObject`).
//!
//! [`ItemEntry`] is the compile-time handle, [`ResolvedItem`] wraps Sunrise's [`ItemKey`] with
//! stack/resource builders, [`ItemRegister`] wraps [`ItemsEvent`], and
//! [`apply_name_color_defaults`] implements `ItemDeferredRegister.java:58-67`'s colored item name
//! adjustment during `Hooks::modify_default_components`.

use crate::entity::EntityEntry;
use crate::entry::{NamedEntry, RegistryId};
use mod_api::{
    DeclarationError, Host, Item, ItemKey, ItemResource, ItemStack, ItemsEvent,
    ModifyDefaultComponentsEvent, Rarity, Registrar, Text,
};

/// Compile-time typed handle for a Mekanism item (`ItemRegistryObject`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ItemEntry {
    id: RegistryId,
    name_color: Option<u32>,
    use_block_description_prefix: bool,
}

impl ItemEntry {
    /// Creates an item handle in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self::from_id(RegistryId::new(namespace, path))
    }

    /// Creates an item handle in the `"mekanism"` namespace.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::from_id(RegistryId::mekanism(path))
    }

    /// Wraps an existing [`RegistryId`] as an item handle.
    pub const fn from_id(id: RegistryId) -> Self {
        Self {
            id,
            name_color: None,
            use_block_description_prefix: false,
        }
    }

    /// Sets a 24-bit RGB name color (`ItemRegistryObject.setNameColor`).
    pub const fn with_name_color(mut self, rgb: u32) -> Self {
        self.name_color = Some(rgb & 0x00FF_FFFF);
        self
    }

    /// Configures whether this item's default translation key uses the `block.` prefix.
    pub const fn with_block_description_prefix(mut self, use_block: bool) -> Self {
        self.use_block_description_prefix = use_block;
        self
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Returns the configured 24-bit RGB name color, if any (`ItemRegistryObject.getNameColor`).
    pub const fn name_color(self) -> Option<u32> {
        self.name_color
    }

    /// Starts a [`mod_api::Item`] declaration for this entry copying vanilla `template`.
    pub fn declaration(self, template: &str) -> Item {
        Item::new(self.id_string(), template)
    }

    /// Requests the startup-validated [`ItemKey`] in `Hooks::register`.
    pub fn request(self, r: &mut dyn Registrar) -> ResolvedItem {
        let key = r.item_key(&self.id_string());
        ResolvedItem {
            id: self.id,
            key,
            name_color: self.name_color,
        }
    }

    /// Resolves this item from a live [`Host`]'s completed registries.
    pub fn resolve(self, host: &dyn Host) -> Option<ResolvedItem> {
        let key = host.item_key(&self.identifier())?;
        Some(ResolvedItem {
            id: self.id,
            key,
            name_color: self.name_color,
        })
    }

    /// Owned translation key (`item.<ns>.<path>`, or `block.<ns>.<path>` for block items).
    pub fn item_translation_key(self) -> String {
        let prefix = if self.use_block_description_prefix {
            "block"
        } else {
            "item"
        };
        self.language_key(prefix)
    }

    /// Translatable display name (`ItemRegistryObject.getTextComponent`).
    pub fn translated_name(self) -> Text {
        Text::translate(self.item_translation_key(), Vec::new())
    }

    /// Returns the conventional spawn-egg item ID `<ns>:<entity_path>_spawn_egg`
    /// (`ItemDeferredRegister.registerSpawnEgg`).
    pub fn spawn_egg_id(entity: EntityEntry) -> String {
        format!("{}:{}_spawn_egg", entity.namespace(), entity.name())
    }
}

impl NamedEntry for ItemEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Startup-resolved item handle holding Sunrise's [`ItemKey`] (`ItemRegistryObject`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedItem {
    id: RegistryId,
    key: ItemKey,
    name_color: Option<u32>,
}

impl ResolvedItem {
    /// Creates a resolved handle from an [`ItemKey`].
    pub const fn new(id: RegistryId, key: ItemKey, name_color: Option<u32>) -> Self {
        Self {
            id,
            key,
            name_color,
        }
    }

    /// Returns the compile-time [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Returns the resolved Sunrise [`ItemKey`].
    pub const fn item_key(self) -> ItemKey {
        self.key
    }

    /// Returns the configured 24-bit RGB name color, if any.
    pub const fn name_color(self) -> Option<u32> {
        self.name_color
    }

    /// Creates a single-item [`ItemStack`] (`ItemRegistryObject.asStack()`).
    pub fn as_single_stack(self) -> ItemStack {
        ItemStack::new(self.key, 1).expect("count 1 is always a valid ItemStack count")
    }

    /// Creates an [`ItemStack`] of `count` (`ItemRegistryObject.asStack(int)`), or `None` when
    /// `count == 0`.
    pub fn as_stack(self, count: u32) -> Option<ItemStack> {
        ItemStack::new(self.key, count)
    }

    /// Creates an [`ItemResource`] representing this item (`ItemRegistryObject.asResource()`).
    pub fn as_resource(self) -> ItemResource {
        ItemResource::of(&self.as_single_stack())
    }

    /// Returns `true` if `resource` has this item's key (`ItemRegistryObject.is(ItemResource)`).
    pub fn is_resource(self, resource: &ItemResource) -> bool {
        resource.item() == self.key
    }

    /// Returns `true` if `other` equals this item's key (`MekanismDeferredHolder.is`).
    pub fn is_key(self, other: ItemKey) -> bool {
        self.key == other
    }
}

impl NamedEntry for ResolvedItem {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Ergonomic item declaration helper wrapping Sunrise's [`ItemsEvent`] (`ItemDeferredRegister`).
pub struct ItemRegister<'a, 'b> {
    event: &'a mut ItemsEvent<'b>,
}

impl<'a, 'b> ItemRegister<'a, 'b> {
    /// Wraps an [`ItemsEvent`] borrowed from `Hooks::items`.
    pub fn new(event: &'a mut ItemsEvent<'b>) -> Self {
        Self { event }
    }

    /// Registers a plain item copying `minecraft:stick` (or an explicit template).
    pub fn register_plain(&mut self, entry: ItemEntry) -> Result<(), DeclarationError> {
        self.event.register(entry.declaration("minecraft:stick"))
    }

    /// Registers an item copying vanilla `template` with custom overrides.
    pub fn register(
        &mut self,
        entry: ItemEntry,
        template: &str,
        configure: impl FnOnce(&mut Item),
    ) -> Result<(), DeclarationError> {
        let mut item = entry.declaration(template);
        configure(&mut item);
        self.event.register(item)
    }

    /// Registers a plain item with a specific [`Rarity`] (`ItemDeferredRegister.register(name, rarity)`).
    pub fn register_with_rarity(
        &mut self,
        entry: ItemEntry,
        rarity: Rarity,
    ) -> Result<(), DeclarationError> {
        self.register(entry, "minecraft:stick", |item| {
            item.rarity = Some(rarity);
        })
    }

    /// Submits a pre-built [`mod_api::Item`] declaration directly.
    pub fn register_decl(&mut self, item: Item) -> Result<(), DeclarationError> {
        self.event.register(item)
    }
}

/// Applies configured [`ItemEntry::name_color`] values to `minecraft:item_name` during
/// `Hooks::modify_default_components`, mirroring `ItemDeferredRegister.java:58-67`.
///
/// If the item already has a `minecraft:item_name` object in `event.components`, its `"color"`
/// field is set to `#RRGGBB`; if `minecraft:item_name` is absent, a translatable component for
/// `entry.item_translation_key()` with that color is inserted.
pub fn apply_name_color_defaults(
    event: &mut ModifyDefaultComponentsEvent<'_>,
    entries: &[ItemEntry],
) {
    for entry in entries {
        let Some(rgb) = entry.name_color() else {
            continue;
        };
        if event.item == entry.id_string() {
            apply_item_name_color(event.components, &entry.item_translation_key(), rgb);
            return;
        }
    }
}

/// Inserts or updates `"color": "#RRGGBB"` on `"minecraft:item_name"` inside a default-component
/// JSON map (`ItemDeferredRegister.java:58-67`).
pub fn apply_item_name_color(
    components: &mut mod_api::serde_json::Map<String, mod_api::serde_json::Value>,
    fallback_translation_key: &str,
    rgb: u32,
) {
    let hex = format!("#{:06x}", rgb & 0x00FF_FFFF);
    match components.get_mut("minecraft:item_name") {
        Some(mod_api::serde_json::Value::Object(obj)) => {
            obj.insert("color".into(), mod_api::serde_json::Value::String(hex));
        }
        Some(mod_api::serde_json::Value::String(text)) => {
            let owned = text.clone();
            components.insert(
                "minecraft:item_name".into(),
                mod_api::serde_json::json!({
                    "text": owned,
                    "color": hex,
                }),
            );
        }
        _ => {
            components.insert(
                "minecraft:item_name".into(),
                mod_api::serde_json::json!({
                    "translate": fallback_translation_key,
                    "color": hex,
                }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_entry_color_and_spawn_egg_naming() {
        let ingot = ItemEntry::mekanism("ingot_osmium").with_name_color(0xFF55_FFFF);
        assert_eq!(ingot.name_color(), Some(0x0055_FFFF));
        assert_eq!(ingot.item_translation_key(), "item.mekanism.ingot_osmium");

        let robit = EntityEntry::mekanism("robit");
        assert_eq!(ItemEntry::spawn_egg_id(robit), "mekanism:robit_spawn_egg");
    }

    #[test]
    fn apply_item_name_color_sets_hex_color_preserving_translate() {
        let mut map = mod_api::serde_json::Map::new();
        map.insert(
            "minecraft:item_name".into(),
            mod_api::serde_json::json!({ "translate": "item.mekanism.ingot_osmium" }),
        );
        apply_item_name_color(&mut map, "item.mekanism.ingot_osmium", 0x55FFFF);
        assert_eq!(
            map.get("minecraft:item_name"),
            Some(&mod_api::serde_json::json!({
                "translate": "item.mekanism.ingot_osmium",
                "color": "#55ffff"
            }))
        );
    }
}
