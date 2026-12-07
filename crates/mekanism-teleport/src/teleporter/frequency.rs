// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A teleporter network (`mekanism.common.content.teleporter.TeleporterFrequency`): the blocks
//! currently in it, which is what decides where a teleporter sends an entity, and the colour its
//! portal is drawn in.
//!
//! Java's class is a B3 [`Frequency`] plus two pieces of state:
//!
//! - `activeCoords`, the `GlobalPos` of every teleporter standing on the network, added when a
//!   block selects the frequency and removed when it lets go. It is **not** saved: a block adds
//!   itself back at start-up, so the set is rebuilt from the blocks that load;
//! - `color`, an [`EnumColor`] saved with the frequency (`PURPLE` until set) and part of the sync
//!   hash, so the GUI and the portal of every teleporter on the network show it.
//!
//! [`TeleporterFrequency::closest_coords`] is the whole routing rule: from one block, the nearest
//! other teleporter, preferring one in the caller's own dimension over any other. Ties keep the
//! order the blocks joined in (Java's `ObjectOpenHashSet` has no order; see `PORTING.md` §4).

use mekanism_api::incremental_enum::IncrementalEnum;
use mekanism_api::security::SecurityMode;
use mekanism_api::text::EnumColor;
use mekanism_components::nbt_codec::{format_uuid, parse_uuid_str};
use mekanism_security::frequency::manager::with_manager;
use mekanism_security::frequency::{
    Frequency, FrequencyBase, FrequencyIdentity, FrequencyKey, FrequencyType,
};
use mekanism_tile::component::frequency::identity_mode;
use mod_api::{BlockEntityRef, BlockPos, GlobalPos, Host, Identifier, LevelRef, ServerHost};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::registry::{self, TeleporterKey};

/// The colour a teleporter network starts with (`TeleporterFrequency.color = EnumColor.PURPLE`).
pub const DEFAULT_COLOR: EnumColor = EnumColor::Purple;

/// The dimension-qualified position of a block (`GlobalPos.of(level.dimension(), pos)`).
pub fn global_pos(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<GlobalPos> {
    let dimension = Identifier::parse(level.dimension().id(host)?)
        .inspect_err(|error| log::error!("reading teleporter dimension: {error:?}"))
        .ok()?;
    Some(GlobalPos::new(
        dimension,
        BlockPos::new(pos[0], pos[1], pos[2]),
    ))
}

/// What one trip reads of its network: the destination this block would take and every block on
/// the network, copied out of the manager.
///
/// The resident copies these before it moves anything (`part.rs`), so the process-wide frequency
/// manager's lock is not held across a block entity callback, a mod event or the game's teleport
/// path. Java holds the `TeleporterFrequency` itself and reads it directly.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetworkView {
    /// The nearest other teleporter from the asking block (`getClosestCoords`), if any.
    pub closest: Option<GlobalPos>,
    /// Every teleporter on the network (`getActiveCoords`), in the order they joined.
    pub active: Vec<GlobalPos>,
}

/// Calls `read` with the selected network `identity` names, while it is valid.
///
/// `None` when the world has no manager, the identity names no frequency in the lookup its mode
/// and owner put it in, or the stored frequency was removed.
pub fn with_selected<T>(
    identity: &FrequencyIdentity,
    read: impl FnOnce(&TeleporterFrequency) -> T,
) -> Option<T> {
    with_manager(|manager| {
        let lookup = manager.lookup_existing::<TeleporterFrequency>(
            FrequencyType::Teleporter,
            identity.owner_uuid(),
            identity_mode(identity),
        )?;
        let key =
            FrequencyKey::of_identity(FrequencyType::Teleporter.identity_serializer(), identity)?;
        let frequency = lookup.get(&key)?;
        (frequency.base().is_valid()
            && !frequency.base().is_removed()
            && frequency.base().identity().as_ref() == Some(identity))
        .then(|| read(frequency))
    })
    .flatten()
}

/// The [`NetworkView`] of the network `identity` names, from `source`: the destination it routes to
/// and its blocks. `None` when the network is gone, as `getClosest(frequency)`'s null is
/// `NO_DESTINATION`.
///
/// The block set is filtered to the teleporters that are still resident (`registry`), which is the
/// set Java's `activeCoords` holds: a block that was broken without a server host to tell the
/// manager (`set_removed`, `part.rs`'s `retire`) leaves its coordinate behind, and a dead
/// coordinate must not be routed to.
pub fn network_view(identity: &FrequencyIdentity, source: &GlobalPos) -> Option<NetworkView> {
    with_selected(identity, |frequency| {
        let active: Vec<GlobalPos> = frequency
            .active_coords()
            .iter()
            .filter(|coords| {
                let pos = coords.pos();
                registry::at(&TeleporterKey::new(
                    coords.dimension().to_string(),
                    [pos.x, pos.y, pos.z],
                ))
                .is_some()
            })
            .cloned()
            .collect();
        NetworkView {
            closest: TeleporterFrequency::closest_in(source.dimension(), source.pos(), &active),
            active,
        }
    })
}

/// A teleporter network (`TeleporterFrequency`).
pub struct TeleporterFrequency {
    base: FrequencyBase,
    active_coords: Vec<GlobalPos>,
    color: EnumColor,
}

/// The fields `TeleporterFrequency.CODEC` writes: the shared identity fields and the colour.
#[derive(Serialize, Deserialize)]
struct TeleporterFrequencyStored {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    #[serde(default)]
    owner_name: String,
    security_mode: SecurityMode,
    color: String,
}

impl TeleporterFrequency {
    /// A network with this identity and no blocks on it yet
    /// (`TeleporterFrequency(String, UUID, SecurityMode)`).
    ///
    /// `owner` is `None` only for incomplete data being loaded, as Java's constructor orders.
    pub fn new(
        name: impl Into<String>,
        owner: Option<u128>,
        owner_name: impl Into<String>,
        security_mode: SecurityMode,
    ) -> Option<Self> {
        let base = FrequencyBase::new(
            FrequencyType::Teleporter,
            name,
            owner,
            owner_name,
            security_mode,
        )?;
        Some(Self {
            base,
            active_coords: Vec::new(),
            color: DEFAULT_COLOR,
        })
    }

    /// The teleporters on the network (`getActiveCoords`), in the order they joined.
    pub fn active_coords(&self) -> &[GlobalPos] {
        &self.active_coords
    }

    /// The colour the network's portals are drawn in (`getColor`).
    pub const fn color(&self) -> EnumColor {
        self.color
    }

    /// Sets the colour, marking the frequency dirty when it changed (`setColor`).
    pub fn set_color(&mut self, color: EnumColor) {
        if self.color != color {
            self.color = color;
            self.base.mark_dirty();
        }
    }

    /// The network's next colour (`IIncrementalEnum.getNext` over `EnumColor`, the GUI's
    /// increment button).
    pub fn next_color(&mut self) {
        self.set_color(self.color.next_matching(|_| true));
    }

    /// The network's previous colour (`IIncrementalEnum.getPrevious` over `EnumColor`).
    pub fn previous_color(&mut self) {
        self.set_color(self.color.previous_matching(|_| true));
    }

    /// Records the block at `level`/`pos` as standing on this network (`update`'s
    /// `activeCoords.add`). Answers whether the frequency's saved data changed, which for the
    /// coordinate set alone it did not.
    pub fn add_coord(&mut self, coords: GlobalPos) -> bool {
        if !self.active_coords.contains(&coords) {
            self.active_coords.push(coords);
        }
        false
    }

    /// Forgets the block at `coords` (`onDeactivate`'s `activeCoords.remove`).
    pub fn remove_coord(&mut self, coords: &GlobalPos) -> bool {
        self.active_coords.retain(|existing| existing != coords);
        false
    }

    /// The nearest other teleporter from `pos` (`getClosestCoords`), or `None` when this is the
    /// only one on the network.
    ///
    /// Java's loop, in its order: a block in the caller's own dimension is always preferred to one
    /// in another, and among equals the nearest wins, comparing `BlockPos.distSqr`.
    pub fn closest_coords(&self, pos: &GlobalPos) -> Option<GlobalPos> {
        self.closest_for(pos.dimension(), pos.pos())
    }

    /// [`closest_coords`](Self::closest_coords) over a dimension and a block.
    pub fn closest_for(&self, dimension: &Identifier, pos: BlockPos) -> Option<GlobalPos> {
        Self::closest_in(dimension, pos, &self.active_coords)
    }

    /// `getClosestCoords` over an explicit candidate list, which is how a trip prices only the
    /// blocks that are still resident ([`NetworkView`]).
    pub fn closest_in(
        dimension: &Identifier,
        pos: BlockPos,
        candidates: &[GlobalPos],
    ) -> Option<GlobalPos> {
        let mut closest: Option<GlobalPos> = None;
        for candidate in candidates {
            if candidate.dimension() == dimension && candidate.pos() == pos {
                continue;
            }
            let Some(current) = closest.clone() else {
                closest = Some(candidate.clone());
                continue;
            };
            let same_dimension = current.dimension() == dimension;
            let candidate_same = candidate.dimension() == dimension;
            if !same_dimension && candidate_same {
                closest = Some(candidate.clone());
            } else if !same_dimension || candidate_same {
                // `pos.distSqr(closest.pos()) > pos.distSqr(iterCoord.pos())`
                if dist_sqr(pos, current.pos()) > dist_sqr(pos, candidate.pos()) {
                    closest = Some(candidate.clone());
                }
            }
        }
        closest
    }
}

/// `BlockPos.distSqr(BlockPos)`: the squared distance between the centres of two blocks, whose
/// half-block offsets cancel out.
pub fn dist_sqr(from: BlockPos, to: BlockPos) -> f64 {
    let dx = f64::from(from.x - to.x);
    let dy = f64::from(from.y - to.y);
    let dz = f64::from(from.z - to.z);
    dx * dx + dy * dy + dz * dz
}

impl Serialize for TeleporterFrequency {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        TeleporterFrequencyStored {
            name: self.base.name().to_owned(),
            owner: self.base.owner().map(format_uuid),
            owner_name: self.base.owner_name().to_owned(),
            security_mode: self.base.security_mode(),
            color: self.color.registry_prefix().to_owned(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for TeleporterFrequency {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = TeleporterFrequencyStored::deserialize(deserializer)?;
        let owner = match stored.owner {
            Some(owner) => Some(parse_uuid_str(&owner).ok_or_else(|| {
                serde::de::Error::custom("invalid teleporter frequency owner UUID")
            })?),
            None => None,
        };
        let mut frequency = Self::new(stored.name, owner, stored.owner_name, stored.security_mode)
            .ok_or_else(|| serde::de::Error::custom("invalid teleporter frequency identity"))?;
        frequency.color = EnumColor::from_serialized_name(&stored.color).ok_or_else(|| {
            serde::de::Error::custom(format!("invalid teleporter color {}", stored.color))
        })?;
        Ok(frequency)
    }
}

impl Frequency for TeleporterFrequency {
    fn base(&self) -> &FrequencyBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut FrequencyBase {
        &mut self.base
    }

    fn create(
        host: &dyn ServerHost,
        key: &FrequencyKey,
        owner: Option<u128>,
        security_mode: SecurityMode,
    ) -> Option<Self> {
        // `FrequencyType#creationFunction`: a network is named by its key.
        let name = match key {
            FrequencyKey::Name(name) => name.clone(),
            FrequencyKey::Uuid(owner) => format_uuid(*owner),
        };
        let mut frequency = Self::new(name, owner, "", security_mode)?;
        frequency.resolve_owner_name(host);
        Some(frequency)
    }

    fn update(&mut self, host: &mut dyn ServerHost, level: LevelRef, tile: BlockEntityRef) -> bool {
        // `super.update` answers `false`; the coordinate is what this type adds.
        match tile
            .position(host)
            .and_then(|pos| global_pos(host, level, pos))
        {
            Some(coords) => self.add_coord(coords),
            None => false,
        }
    }

    fn on_deactivate(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        tile: BlockEntityRef,
    ) -> bool {
        match tile
            .position(host)
            .and_then(|pos| global_pos(host, level, pos))
        {
            Some(coords) => self.remove_coord(&coords),
            None => false,
        }
    }

    fn sync_hash(&self) -> i64 {
        // `getSyncHash`: 31 * super, then the colour's ordinal.
        let mut code = self.base.sync_hash();
        code = code
            .wrapping_mul(31)
            .wrapping_add(self.color.ordinal() as i32);
        i64::from(code)
    }

    fn decode(host: &dyn ServerHost, value: &serde_json::Value) -> serde_json::Result<Self> {
        let mut frequency: Self = serde_json::from_value(value.clone())?;
        frequency.resolve_names(host);
        Ok(frequency)
    }
}
