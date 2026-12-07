// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The paxel: a pickaxe, axe and shovel in one item, and its `useOn` fallback
//! (`ToolsItems.PaxelItem`).
//!
//! The three abilities come from vanilla components, so the game itself runs them: a paxel's
//! `minecraft:tool` mines `#c:mineable/paxel` at the material's speed, and its
//! `minecraft:block_transformer` is `minecraft:axe`, so stripping, scraping and waxing a log are
//! vanilla's `Item.useOn`. What Java adds is the *second* attempt: when the axe transformation
//! does not consume the click, `PaxelItem.useOn` applies the shovel's transformation instead
//! (`BlockTransformers.SHOVEL`), which is what lets a paxel path dirt and douse campfires.
//!
//! The client previews each pass. The server applies the first matching rule.

use mod_api::{Host, HostSide, InteractionResult, ItemPart, UseOnEvent};

use crate::items::ToolKind;
use crate::material::{MaterialType, VanillaMaterial};

/// What a paxel's material is: one of Mekanism's six, or a vanilla material's paxel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaxelMaterial {
    /// A Mekanism material's paxel (`<material>_paxel`).
    Mekanism(MaterialType),
    /// A vanilla material's paxel (`wood_paxel`, `netherite_paxel`, …).
    Vanilla(VanillaMaterial),
}

impl PaxelMaterial {
    /// Every paxel the module ships, in `ToolsItems`' registration order: the seven vanilla ones,
    /// then the six materials'.
    pub fn all() -> Vec<Self> {
        VanillaMaterial::ALL
            .into_iter()
            .map(Self::Vanilla)
            .chain(MaterialType::ALL.into_iter().map(Self::Mekanism))
            .collect()
    }
}

/// A paxel (`ToolsItems.PaxelItem`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Paxel {
    /// The material the paxel is made of.
    pub material: PaxelMaterial,
}

impl Paxel {
    /// A paxel of `material`.
    pub const fn new(material: PaxelMaterial) -> Self {
        Self { material }
    }

    /// The `minecraft:block_transformer` entries `useOn` tries, in order: the axe's, then the
    /// shovel's (`PaxelItem.useOn`: `super.useOn` first, `BlockTransformers.SHOVEL` when that did
    /// not consume the click).
    pub const fn transformers() -> [&'static str; 2] {
        ["minecraft:axe", "minecraft:shovel"]
    }

    /// The material's registry prefix, which is the item id's (`osmium_paxel`).
    pub fn registry_prefix(self) -> &'static str {
        match self.material {
            PaxelMaterial::Mekanism(material) => material.registry_prefix(),
            PaxelMaterial::Vanilla(material) => material.registry_prefix(),
        }
    }

    /// The item id.
    pub fn id(self) -> String {
        format!(
            "{}:{}_paxel",
            crate::items::NAMESPACE,
            self.registry_prefix()
        )
    }

    /// Whether this paxel is fire resistant (`registerPaxel`'s `material.isFireResistant()`
    /// before `burnsInFire`, via `setCommonProperties`).
    pub fn fire_resistant(self) -> bool {
        match self.material {
            PaxelMaterial::Mekanism(material) => !material.defaults().burns_in_fire,
            PaxelMaterial::Vanilla(material) => material.fire_resistant(),
        }
    }

    /// The tool kind every paxel is (`ToolKind::Paxel`).
    pub const fn kind(self) -> ToolKind {
        ToolKind::Paxel
    }
}

fn first_transform<T, E>(
    mut attempt: impl FnMut(&str) -> Result<Option<T>, E>,
) -> Result<Option<T>, E> {
    for name in Paxel::transformers() {
        if let Some(outcome) = attempt(name)? {
            return Ok(Some(outcome));
        }
    }
    Ok(None)
}

#[mod_api::sunrise_part]
impl ItemPart for Paxel {
    fn use_on(
        &self,
        mut host: HostSide<'_>,
        event: &mut UseOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let reader: &dyn Host = match &host {
            HostSide::Client(client) => &**client,
            HostSide::Server(server) => &**server,
        };
        let player = reader.player(event.player)?;
        let level = player.level(reader)?;
        let transformed = first_transform(|name| match &mut host {
            HostSide::Client(client) => level
                .block_transform_preview_with(
                    &**client,
                    player,
                    event.hand,
                    event.stack,
                    event.pos,
                    event.hit,
                    name,
                )
                .map(|outcome| outcome.map(|_| ())),
            HostSide::Server(server) => level
                .block_transform_with(
                    &mut **server,
                    player,
                    event.hand,
                    event.stack,
                    event.pos,
                    event.hit,
                    name,
                )
                .map(|outcome| outcome.map(|_| ())),
        });
        match transformed {
            Ok(applied) => applied.map(|()| InteractionResult::Success),
            Err(error) => {
                log::error!("applying paxel block transformation: {error:?}");
                Some(InteractionResult::Fail)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paxel_tries_the_axe_then_the_shovel() {
        // ToolsItems.java:91–99. A log consumes the first pass; only dirt reaches pathing.
        for (block, expected, attempts) in [("log", "stripped_log", 1), ("dirt", "dirt_path", 2)] {
            let mut calls = 0;
            let result = first_transform(|name| {
                calls += 1;
                Ok::<_, ()>(match (block, name) {
                    ("log", "minecraft:axe") => Some("stripped_log"),
                    ("dirt", "minecraft:shovel") => Some("dirt_path"),
                    _ => None,
                })
            });
            assert_eq!(result, Ok(Some(expected)));
            assert_eq!(calls, attempts);
        }
    }

    #[test]
    fn thirteen_paxels_and_their_ids() {
        // Seven vanilla paxels and six material ones (`ToolsItems`).
        assert_eq!(PaxelMaterial::all().len(), 13);
        assert_eq!(
            Paxel::new(PaxelMaterial::Mekanism(MaterialType::Osmium)).id(),
            "mekanismtools:osmium_paxel"
        );
        assert_eq!(
            Paxel::new(PaxelMaterial::Vanilla(VanillaMaterial::Netherite)).id(),
            "mekanismtools:netherite_paxel"
        );
    }

    #[test]
    fn only_refined_obsidian_and_netherite_paxels_do_not_burn() {
        // `RefinedObsidianMaterialDefaults.burnsInFire` is false and `isFireResistant` is
        // netherite's.
        assert!(
            Paxel::new(PaxelMaterial::Mekanism(MaterialType::RefinedObsidian)).fire_resistant()
        );
        assert!(!Paxel::new(PaxelMaterial::Mekanism(MaterialType::Osmium)).fire_resistant());
        assert!(Paxel::new(PaxelMaterial::Vanilla(VanillaMaterial::Netherite)).fire_resistant());
        assert!(!Paxel::new(PaxelMaterial::Vanilla(VanillaMaterial::Diamond)).fire_resistant());
    }
}
