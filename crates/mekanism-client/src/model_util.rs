// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.ModelUtil`: the model plumbing a Mekanism model needs from vanilla.
//!
//! * [`resolve_texture_slot`] (`ModelUtil.makeTextureSlots`): walks a model's parent chain and
//!   applies Mekanism's slot override last.
//! * [`part_visibility`] (`ModelUtil.partVisibility`): composes a model's parent-chain visibility
//!   map with Mekanism's override map.
//! * [`compute_extents`] / [`compute_extents_from_positions`] (`ModelUtil.computeExtents`):
//!   collects unique vertex positions across unculled baked quads via Sunrise's
//!   [`RenderAssets::block_state_models`] / [`RenderAssets::baked_model`].

use mod_api::{BlockState, ModelError, RenderAssets};
use std::collections::HashSet;

/// `ModelUtil.makeTextureSlots(resolvedModel, slot, texture)`: the texture a slot resolves to,
/// with `texture` overriding it.
///
/// Vanilla resolves a model's texture slots by walking from the model up its parents, adding each
/// level's slots last, so a slot a child declares wins over its parent's. Mekanism adds its own
/// override after the whole chain, which is why a Mekanism model can take a texture the JSON does
/// not name.
///
/// `chain` is the model's own slots first and the root's last; `None` in a level means that level
/// declares nothing.
pub fn resolve_texture_slot<'a>(
    chain: &[Option<&'a str>],
    override_texture: Option<&'a str>,
) -> Option<&'a str> {
    override_texture.or_else(|| chain.iter().find_map(|level| *level))
}

/// `ModelUtil.partVisibility`: the properties a model resolves with, which is the parent chain's
/// own properties plus the part-visibility map Mekanism sets last.
///
/// A child's property replaces its parent's, as vanilla's `fillAdditionalProperties` walks from the
/// root down; `None` at a level contributes nothing.
pub fn part_visibility<'a>(
    chain: &[Option<&'a [(&'a str, bool)]>],
    visibility: &'a [(&'a str, bool)],
) -> Vec<(&'a str, bool)> {
    fn set<'a>(out: &mut Vec<(&'a str, bool)>, part: &'a str, visible: bool) {
        if let Some(entry) = out.iter_mut().find(|(name, _)| *name == part) {
            entry.1 = visible;
        } else {
            out.push((part, visible));
        }
    }
    let mut out: Vec<(&'a str, bool)> = Vec::new();
    // The chain is the model first and the root last; vanilla fills the parent first, so the
    // model's own value is applied last among the chain's.
    for level in chain.iter().rev().filter_map(|level| *level) {
        for (part, visible) in level {
            set(&mut out, part, *visible);
        }
    }
    for (part, visible) in visibility {
        set(&mut out, part, *visible);
    }
    out
}

/// `ModelUtil.IDENTITY`: the identity transform, as the sixteen floats a model's extents are
/// computed under (`Matrix4f`'s column-major order).
pub const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// `CuboidItemModelWrapper.computeExtents`: deduplicates vertex positions in encounter order
/// (using bit equality matching `Vector3f.equals`).
pub fn compute_extents_from_positions(
    positions: impl IntoIterator<Item = [f32; 3]>,
) -> Vec<[f32; 3]> {
    let mut seen: HashSet<[u32; 3]> = HashSet::new();
    let mut out = Vec::new();
    for pos in positions {
        let key = [pos[0].to_bits(), pos[1].to_bits(), pos[2].to_bits()];
        if seen.insert(key) {
            out.push(pos);
        }
    }
    out
}

/// `ModelUtil.computeExtents(BlockRegistryObject)` (`ModelUtil.java:30-35`): resolves `state`'s
/// published baked models from `assets` and collects unique vertex positions across all unculled
/// quads (`part.getQuads(null)`).
pub fn compute_extents(
    assets: &dyn RenderAssets,
    state: BlockState,
) -> Result<Vec<[f32; 3]>, ModelError> {
    let keys = assets.block_state_models(state)?;
    let mut seen: HashSet<[u32; 3]> = HashSet::new();
    let mut extents = Vec::new();
    for key in keys {
        let view = assets.baked_model(key)?;
        for quad in view.quads() {
            if quad.cull.is_some() {
                continue;
            }
            for &pos in quad.positions {
                let bits = [pos[0].to_bits(), pos[1].to_bits(), pos[2].to_bits()];
                if seen.insert(bits) {
                    extents.push(pos);
                }
            }
        }
    }
    Ok(extents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declared_texture_wins_over_the_chain() {
        // The model's own slot, then its parent's.
        let chain = [Some("mekanism:block/model"), Some("mekanism:block/base")];
        assert_eq!(
            resolve_texture_slot(&chain, Some("mekanism:block/special")),
            Some("mekanism:block/special")
        );
    }

    #[test]
    fn the_nearest_level_with_the_slot_wins() {
        let chain = [
            None,
            Some("mekanism:block/model"),
            Some("mekanism:block/base"),
        ];
        assert_eq!(
            resolve_texture_slot(&chain, None),
            Some("mekanism:block/model")
        );
        // Nothing declares it.
        assert_eq!(resolve_texture_slot(&[None, None], None), None);
    }

    #[test]
    fn the_part_visibility_map_is_applied_last() {
        // The root hides the arms, the model shows them, and Mekanism's own map hides the head.
        let root: &[(&str, bool)] = &[("arms", false), ("head", true)];
        let model: &[(&str, bool)] = &[("arms", true)];
        let overlay: &[(&str, bool)] = &[("head", false), ("jacket", false)];
        let visibility = part_visibility(&[Some(model), Some(root)], overlay);
        assert_eq!(
            visibility,
            vec![("arms", true), ("head", false), ("jacket", false)]
        );
    }

    #[test]
    fn a_level_that_declares_nothing_contributes_nothing() {
        let model: &[(&str, bool)] = &[("body", false)];
        let overlay: &[(&str, bool)] = &[];
        assert_eq!(
            part_visibility(&[Some(model), None], overlay),
            vec![("body", false)]
        );
    }

    #[test]
    fn the_identity_is_the_identity() {
        assert_eq!(IDENTITY[0], 1.0);
        assert_eq!(IDENTITY[5], 1.0);
        assert_eq!(IDENTITY[10], 1.0);
        assert_eq!(IDENTITY[15], 1.0);
        assert_eq!(
            IDENTITY.iter().filter(|value| **value == 1.0).count(),
            4,
            "only the diagonal is set"
        );
    }

    #[test]
    fn compute_extents_deduplicates_vertex_positions_in_order() {
        let extents = compute_extents_from_positions([
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [1.0, 0.0, 0.0],
        ]);
        assert_eq!(
            extents,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 1.0]]
        );
    }
}
