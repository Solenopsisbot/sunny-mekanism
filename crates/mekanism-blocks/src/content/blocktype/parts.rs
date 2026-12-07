// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The facts a block type's part needs that only exist once the registries do: the particle kinds
//! a machine's active effect draws, the radiation particle, the wrench predicate and the bounding
//! block's key.
//!
//! A particle kind is a load-owned identity (`mod_api::ParticleKey`): a mod asks for one in its
//! `register` callback, and the game resolves it when particle providers load. So a declaration
//! cannot hold `AttributeParticleFX` values; it holds the attribute-free type and the part builder
//! here adds the effect from [`MachineParts`], which owns the requested keys.

use crate::attribute::bounding::BoundingTiles;
use crate::attribute::state::AttributeStateFacing;
use crate::attribute::types::{AttributeParticleFX, ParticlePosFn};
use crate::content::blocktype::{BlockType, TypeKind};
use crate::prefab::MekanismBlockPart;
use crate::tile::TileBehaviour;
use mod_api::{
    BlockKey, BlockPos, Direction, Host, ItemStack, LevelRef, ParticleKey, ParticleOptions,
    Registrar, ServerHost,
};
use std::sync::Arc;

/// The radiation particle's id (`MekanismParticleTypes.RADIATION`).
pub const RADIATION_PARTICLE: &str = "mekanism:radiation";

/// The item-less block every machine's extra cells are made of (`MekanismBlocks.BOUNDING_BLOCK`).
pub const BOUNDING_BLOCK: &str = "mekanism:bounding_block";

/// The item tag that lists the mod's wrenches (`MekanismTags.Items.CONFIGURATORS`).
pub const CONFIGURATORS_TAG: &str = "mekanism:configurators";

/// `MekanismUtils.canUseAsWrench`: whether a held stack dismantles machines.
pub type WrenchCheck = Arc<dyn Fn(&dyn Host, &ItemStack) -> bool + Send + Sync>;

/// The particle kinds and block keys every machine part needs, requested once at registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineParts {
    /// `ParticleTypes.SMOKE`.
    pub smoke: ParticleKey,
    /// `DustParticleOptions.REDSTONE`: `minecraft:dust` with a colour and a scale.
    pub redstone: ParticleKey,
    /// `MekanismParticleTypes.RADIATION`.
    pub radiation: ParticleKey,
    /// `MekanismBlocks.BOUNDING_BLOCK`'s key.
    pub bounding_block: BlockKey,
}

impl MachineParts {
    /// Requests the three particle kinds this crate draws (`ParticleTypes.SMOKE`,
    /// `DustParticleOptions.REDSTONE`, `MekanismParticleTypes.RADIATION`) and the bounding block's
    /// key, in `register`.
    ///
    /// One receiver: `Hooks::register` hands a mod a `&mut dyn Registrar`, which is also a
    /// `ParticlesRegistrar` (`particle_key`), so a caller never holds two registrars at once.
    pub fn request(r: &mut dyn Registrar) -> Self {
        Self {
            smoke: r.particle_key("minecraft:smoke"),
            redstone: r.particle_key("minecraft:dust"),
            radiation: r.particle_key(RADIATION_PARTICLE),
            bounding_block: r.block_key(BOUNDING_BLOCK),
        }
    }

    /// `ParticleTypes.SMOKE` as an option.
    pub fn smoke(&self) -> ParticleOptions {
        ParticleOptions::simple(self.smoke)
    }

    /// `DustParticleOptions.REDSTONE` as an option: dust coloured `(1, 0, 0)` at scale 1.
    pub fn redstone(&self) -> ParticleOptions {
        ParticleOptions::dust(self.redstone, [1.0, 0.0, 0.0], 1.0)
    }

    /// The radiation particle as an option (`MekanismParticleTypes.RADIATION`).
    pub fn radiation(&self) -> ParticleOptions {
        ParticleOptions::simple(self.radiation)
    }

    /// A [`Machine`](crate::content::blocktype::BlockType::machine)'s default effect
    /// (`Machine`'s constructor): smoke and redstone dust at the given offset each tick.
    pub fn machine_effect(&self) -> AttributeParticleFX {
        AttributeParticleFX::default()
            .add(self.smoke(), machine_offset())
            .add(self.redstone(), machine_offset())
    }

    /// A factory's effect (`FactoryBuilder`): five dense smoke draws per tick.
    pub fn factory_effect(&self) -> AttributeParticleFX {
        AttributeParticleFX::default().add_dense(self.smoke(), 5, factory_offset())
    }
}

/// `rand -> new Vec3(rand * 0.6 - 0.3, rand * 6 / 16, 0.52)`: a machine's particle origin.
fn machine_offset() -> ParticlePosFn {
    Arc::new(|random| {
        [
            random.next_double() * 0.6 - 0.3,
            random.next_double() * 6.0 / 16.0,
            0.52,
        ]
    })
}

/// `rand -> new Vec3(rand * 0.7 - 0.3, rand * 0.1 + 0.7, rand * 0.7 - 0.3)`: a factory's particle
/// origin, which sits above the machine.
fn factory_offset() -> ParticlePosFn {
    Arc::new(|random| {
        [
            random.next_double() * 0.7 - 0.3,
            random.next_double() * 0.1 + 0.7,
            random.next_double() * 0.7 - 0.3,
        ]
    })
}

/// A machine's block part: the type's attributes, its default particle effect, its radiation
/// particle, the wrench predicate and (when it declares one) its bounding cells.
pub fn machine_part(
    block_type: &BlockType,
    parts: &MachineParts,
    tile: Arc<dyn TileBehaviour>,
) -> MekanismBlockPart {
    let mut attributes = block_type.attributes().clone();
    if block_type.has_default_effects() {
        match block_type.kind() {
            TypeKind::Factory | TypeKind::FactoryMachine => {
                attributes.add(parts.factory_effect());
            }
            TypeKind::Machine => {
                attributes.add(parts.machine_effect());
            }
            TypeKind::Plain | TypeKind::Tile => {}
        }
    }
    let part = MekanismBlockPart::new(Arc::new(attributes), block_type.prefab())
        .with_tile(tile)
        .with_radiation_particle(parts.radiation())
        .with_wrench_check(wrench_check());
    match block_type.get::<crate::attribute::bounding::AttributeHasBounding>() {
        Some(_) => part.with_bounding(Arc::new(BoundingBlockKey::new(parts.bounding_block))),
        None => part,
    }
}

/// A tile block's part without the machine defaults (`BlockTypeTile`): its attributes and
/// radiation particle, and no active effect of its own.
pub fn tile_part(
    block_type: &BlockType,
    parts: &MachineParts,
    tile: Arc<dyn TileBehaviour>,
) -> MekanismBlockPart {
    MekanismBlockPart::new(
        Arc::new(block_type.attributes().clone()),
        block_type.prefab(),
    )
    .with_tile(tile)
    .with_radiation_particle(parts.radiation())
    .with_wrench_check(wrench_check())
}

/// `MekanismUtils.canUseAsWrench`: whether a held stack dismantles machines.
///
/// Mekanism asks two things: the stack performs `mekanism:wrench_dismantle`, or it is in the
/// configurators tag without performing any of the other wrench actions. The second half is a tag
/// read, which the host serves; the first is an item ability, which no host query answers for an
/// arbitrary stack (`can_perform_action` is a hook a stack's own parts answer, not a query), so
/// this port answers from the tag alone and records the gap (`docs/gaps/port-c2.md`): a
/// configurator whose mode does not grant dismantling is treated as a wrench here.
pub fn can_use_as_wrench(host: &dyn Host, stack: &ItemStack) -> bool {
    if stack.count() == 0 {
        return false;
    }
    let Some(tag) = host
        .tags()
        .key(&mod_api::Identifier::parse(CONFIGURATORS_TAG).expect("a valid tag id"))
    else {
        return false;
    };
    host.tags()
        .is_in_tag(stack.item(), tag.typed())
        .unwrap_or(false)
}

/// The wrench predicate a machine part answers with
/// ([`MekanismBlockPart::with_wrench_check`]).
pub fn wrench_check() -> WrenchCheck {
    Arc::new(can_use_as_wrench)
}

/// The bounding block's key on this host (`MekanismBlocks.BOUNDING_BLOCK`).
pub fn bounding_block_key(host: &dyn Host) -> Option<BlockKey> {
    host.block_key(BOUNDING_BLOCK)
}

/// Places the main position in the bounding resident's own saved payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundingBlockKey {
    key: BlockKey,
}

impl BoundingBlockKey {
    /// A bounding owner naming `key`.
    pub const fn new(key: BlockKey) -> Self {
        Self { key }
    }

    fn resident(
        &self,
        host: &dyn Host,
        level: LevelRef,
        pos: BlockPos,
    ) -> Option<mod_api::BlockEntityRef> {
        let pos = [pos.x, pos.y, pos.z];
        if level.block_state(host, pos)?.block() != self.key {
            return None;
        }
        host.block_entity(level, pos)
    }
}

impl BoundingTiles for BoundingBlockKey {
    fn bounding_block(&self) -> BlockKey {
        self.key
    }

    fn set_main_offset(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        main: BlockPos,
    ) -> Result<(), mod_api::BlockEntityError> {
        let entity = self
            .resident(host, level, pos)
            .ok_or(mod_api::BlockEntityError::Stale)?;
        let mut data = mod_api::Compound::new();
        data.insert(
            mekanism_api::serialization_constants::OFFSET.into(),
            mod_api::Tag::IntArray(crate::attribute::bounding::main_offset(pos, main).to_vec()),
        );
        // An unchanged offset needs no second write. merge_data also synchronizes changed data.
        entity.merge_data(host, data)?;
        Ok(())
    }

    fn sync_main_offset(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
    ) -> Result<(), mod_api::LevelWriteError> {
        self.resident(host, level, pos)
            .ok_or(mod_api::LevelWriteError::Stale)?
            .sync(host)
    }
}

/// The facing a machine's particle effect is rotated by (`BlockTile.animateTick` turns the offset
/// with the block's facing); `None` for a block without a facing attribute.
pub fn effect_facing(
    host: &dyn Host,
    block_type: &BlockType,
    state: mod_api::BlockState,
) -> Option<Direction> {
    block_type
        .get::<AttributeStateFacing>()
        .and_then(|_| block_type.attributes().facing(host, state))
}
