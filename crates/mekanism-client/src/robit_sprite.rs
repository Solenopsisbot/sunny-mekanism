// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.RobitSpriteUploader`: the Robit's own texture atlas.
//!
//! A Robit's skin is a sixteenth of a strip, uploaded into an atlas of its own rather than the
//! entity atlas, so a skin added by a resource pack or a `robit_skin` datapack entry has a place to
//! live. The atlas is registered at client setup and read back by id.

use mod_api::{AtlasRegion, Identifier, TextureAtlasRegistration};
use std::collections::BTreeMap;

/// `RobitSpriteUploader.ATLAS_LOCATION`: where the atlas image lives
/// (`mekanism:textures/atlas/robit.png`).
pub const ATLAS_LOCATION: &str = "mekanism:textures/atlas/robit.png";

/// `RobitSpriteUploader.ATLAS_ID`: the atlas's registry id (`mekanism:entity/robit`).
pub const ATLAS_ID: &str = "mekanism:entity/robit";

/// The render type a Robit's skin is drawn with (`RenderTypes.entityCutout(ATLAS_LOCATION)`).
pub const RENDER_TYPE: RenderTypeKind = RenderTypeKind::EntityCutout;

/// The render type a glinting Robit (the item form, with an enchantment) uses
/// (`RenderTypes.itemCutoutGlint(ATLAS_LOCATION)`).
pub const GLINT_RENDER_TYPE: RenderTypeKind = RenderTypeKind::ItemCutoutGlint;

/// Which of vanilla's cut-out render types a Robit atlas is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderTypeKind {
    /// `RenderTypes.entityCutout`: no culling, cut out by the sprite's alpha.
    EntityCutout,
    /// `RenderTypes.itemCutoutGlint`: the same, plus the enchantment glint.
    ItemCutoutGlint,
}

/// The texture both render types take: the atlas location.
pub const fn render_type_texture() -> &'static str {
    ATLAS_LOCATION
}

/// `RobitSpriteUploader.registerAtlases` (`RobitSpriteUploader.java:20-23`): Sunrise
/// [`TextureAtlasRegistration`] for `mekanism:entity/robit` (definition
/// `assets/mekanism/atlases/entity/robit.json`).
pub fn atlas_registration() -> TextureAtlasRegistration {
    let id = Identifier::parse(ATLAS_ID).expect("ATLAS_ID is a valid identifier");
    TextureAtlasRegistration {
        atlas: id.clone(),
        definition: id,
    }
}

/// Maps a Robit skin texture id (e.g. `mekanism:robit` or `mekanism:allay`) to its GUI-lookup
/// sprite name inside Sunrise's registered `mekanism:entity/robit` atlas
/// (`TextureAtlasRegistration::sprite_name`).
pub fn robit_sprite_name(texture: &Identifier) -> Identifier {
    atlas_registration().sprite_name(texture)
}

/// Maps a Robit skin texture id (e.g. `mekanism:robit` or `addon:custom`) to its texture file id
/// under `textures/` without `.png` (`mekanism:entity/robit/robit`), matching
/// `assets/mekanism/atlases/entity/robit.json` (`"source": "entity/robit", "prefix": ""`).
pub fn robit_texture_file(texture: &Identifier) -> String {
    format!("{}:entity/robit/{}", texture.namespace(), texture.path())
}

/// Cached stitched sprite regions for `mekanism:entity/robit`, replaced atomically on every
/// `TextureAtlas::Gui` stitch / client resource reload.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RobitSpriteCache {
    generation: u64,
    regions: BTreeMap<Identifier, AtlasRegion>,
}

impl RobitSpriteCache {
    /// An empty cache before the first atlas stitch.
    pub fn new() -> Self {
        Self::default()
    }

    /// Monotonic stitch generation that populated this cache.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Looks up a cached [`AtlasRegion`] by Robit skin texture id (e.g. `mekanism:robit`).
    pub fn get(&self, texture: &Identifier) -> Option<AtlasRegion> {
        self.regions.get(texture).copied()
    }

    /// Number of resolved sprites in the active generation.
    pub fn len(&self) -> usize {
        self.regions.len()
    }

    /// Whether no sprites resolved in the active generation.
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    /// Replaces the entire cache from `lookup` (typically `ClientHost::gui_sprite` /
    /// `ClientReloadHost::gui_sprite`), discarding every sprite from the previous resource load.
    pub fn reload(
        &mut self,
        textures: &[Identifier],
        lookup: impl Fn(&Identifier) -> Option<AtlasRegion>,
    ) {
        let registration = atlas_registration();
        let mut next = BTreeMap::new();
        for texture in textures {
            let stitched_id = registration.sprite_name(texture);
            if let Some(region) = lookup(&stitched_id) {
                next.insert(texture.clone(), region);
            }
        }
        self.regions = next;
        self.generation = self.generation.saturating_add(1);
    }

    /// Clears all cached sprites (e.g. when a reload leaves the atlas empty).
    pub fn clear(&mut self) {
        self.regions.clear();
        self.generation = self.generation.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_robit_atlas_is_its_own_and_named_for_the_entity() {
        assert_eq!(ATLAS_LOCATION, "mekanism:textures/atlas/robit.png");
        assert_eq!(ATLAS_ID, "mekanism:entity/robit");
        assert_eq!(render_type_texture(), ATLAS_LOCATION);
        let reg = atlas_registration();
        assert_eq!(reg.atlas.as_str(), "mekanism:entity/robit");
        assert_eq!(reg.definition.as_str(), "mekanism:entity/robit");
        let base = Identifier::parse("mekanism:robit").unwrap();
        assert_eq!(
            robit_sprite_name(&base).as_str(),
            "mekanism:gui/atlases/entity/robit/mekanism/robit"
        );
        assert_eq!(robit_texture_file(&base), "mekanism:entity/robit/robit");
    }

    #[test]
    fn the_skin_draws_cut_out_and_glints_as_an_item() {
        assert_eq!(RENDER_TYPE, RenderTypeKind::EntityCutout);
        assert_eq!(GLINT_RENDER_TYPE, RenderTypeKind::ItemCutoutGlint);
        assert_ne!(RENDER_TYPE, GLINT_RENDER_TYPE);
    }

    #[test]
    fn reload_replaces_cached_robit_sprites_and_drops_removed_entries() {
        let base = Identifier::parse("mekanism:robit").unwrap();
        let allay = Identifier::parse("mekanism:allay").unwrap();
        let old_base = AtlasRegion::new([0.0, 0.0, 0.5, 0.5], [32, 32]);
        let old_allay = AtlasRegion::new([0.5, 0.0, 1.0, 0.5], [32, 32]);
        let new_base = AtlasRegion::new([0.0, 0.0, 1.0, 1.0], [64, 64]);

        let mut cache = RobitSpriteCache::new();
        assert_eq!(cache.generation(), 0);
        cache.reload(&[base.clone(), allay.clone()], |id| match id.as_str() {
            "mekanism:gui/atlases/entity/robit/mekanism/robit" => Some(old_base),
            "mekanism:gui/atlases/entity/robit/mekanism/allay" => Some(old_allay),
            _ => None,
        });
        assert_eq!(cache.generation(), 1);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get(&base), Some(old_base));
        assert_eq!(cache.get(&allay), Some(old_allay));

        // Second reload: resource pack changes base sprite UVs and removes allay.
        cache.reload(&[base.clone(), allay.clone()], |id| {
            (id.as_str() == "mekanism:gui/atlases/entity/robit/mekanism/robit").then_some(new_base)
        });
        assert_eq!(cache.generation(), 2);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get(&base), Some(new_base));
        assert_eq!(cache.get(&allay), None);
    }
}
