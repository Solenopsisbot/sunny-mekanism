// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A frequency type and helpers the module tests share.
//!
//! Package B3 owns only [`SecurityFrequency`](crate::security::SecurityFrequency); the other
//! concrete types come with their features. This one stands in for them: it carries one counter
//! the lifecycle methods move, and persists the shared fields exactly as a name-keyed frequency
//! does (`Frequency.baseCodec`: name, owner, security mode).

use crate::frequency::{Frequency, FrequencyBase, FrequencyKey, FrequencyType};
use mekanism_api::security::SecurityMode;
use mod_api::testing::FakeHost;
use mod_api::{BlockEntityRef, LevelRef, ServerHost};
use serde::de::Error as _;
use serde::{Deserialize, Serialize};

/// A name-keyed frequency carrying a counter.
#[derive(Clone, Debug)]
pub struct Counted {
    /// Moved by the lifecycle methods so a test can see which ran.
    pub value: i32,
    base: FrequencyBase,
    /// Whether a tick reports a change (as `QIOFrequency#tick` returns its dirty flag).
    pub dirty_on_tick: bool,
    pub refuse_save: bool,
}

impl Counted {
    /// A frequency named `name` owned by `owner`.
    pub fn new(name: &str, owner: Option<u128>, security_mode: SecurityMode) -> Self {
        Self {
            value: 0,
            base: FrequencyBase::new(
                FrequencyType::Qio,
                name,
                owner,
                String::new(),
                security_mode,
            )
            .expect("tests use a non-empty name and a name-keyed type"),
            dirty_on_tick: false,
            refuse_save: false,
        }
    }
}

/// The shared fields as a name-keyed frequency writes them, plus the type's own value
/// (`Frequency.baseCodec` + the type's codec).
#[derive(Serialize, Deserialize)]
struct CountedStored {
    value: i32,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    security_mode: SecurityMode,
}

impl Serialize for Counted {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.refuse_save {
            return Err(serde::ser::Error::custom("refused test frequency"));
        }
        CountedStored {
            value: self.value,
            name: self.base.name().to_owned(),
            owner: self
                .base
                .owner()
                .map(mekanism_components::nbt_codec::format_uuid),
            security_mode: self.base.security_mode(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Counted {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = CountedStored::deserialize(deserializer)?;
        let owner = match stored.owner {
            Some(owner) => Some(
                mekanism_components::nbt_codec::parse_uuid_str(&owner)
                    .ok_or_else(|| D::Error::custom("invalid frequency owner UUID"))?,
            ),
            None => None,
        };
        let base = FrequencyBase::new(
            FrequencyType::Qio,
            stored.name,
            owner,
            String::new(),
            stored.security_mode,
        )
        .ok_or_else(|| D::Error::custom("frequency name must be non-empty"))?;
        Ok(Self {
            value: stored.value,
            base,
            dirty_on_tick: false,
            refuse_save: false,
        })
    }
}

impl Frequency for Counted {
    fn base(&self) -> &FrequencyBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut FrequencyBase {
        &mut self.base
    }

    fn create(
        _host: &dyn ServerHost,
        key: &FrequencyKey,
        owner: Option<u128>,
        security_mode: SecurityMode,
    ) -> Option<Self> {
        let name = key.name()?;
        Some(Self::new(name, owner, security_mode))
    }

    fn on_deactivate(
        &mut self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _tile: BlockEntityRef,
    ) -> bool {
        self.value -= 1;
        true
    }

    fn update(
        &mut self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _tile: BlockEntityRef,
    ) -> bool {
        self.value += 1;
        false
    }

    fn tick(&mut self, _host: &mut dyn ServerHost, _ticking_normally: bool) -> bool {
        self.value += 1;
        self.dirty_on_tick
    }
}

/// A block entity standing at the fake host's origin, with the level it is in.
pub fn standing_tile(host: &mut FakeHost) -> (LevelRef, BlockEntityRef) {
    use mod_api::prelude::BlockEntitiesHost;

    host.level.block_entity([0, 0, 0]);
    let level = host.level.level();
    let tile = host
        .block_entity(level, [0, 0, 0])
        .expect("the block entity put at the origin stands");
    (level, tile)
}

/// A unique, empty scratch folder for a test; the test removes it when it ends.
pub fn scratch_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mekanism-security-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the scratch folder can be created");
    dir
}
