// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Every frequency of every type, saved with the world (`FrequencyControllerManager`).
//!
//! Mekanism keeps the controllers in static state (`controllers`, `tickableLookups`,
//! `dataStorage`) and loads them from the server's `SavedDataStorage` in `serverLoad`. This port
//! keeps the same shape: one [`FrequencyManager`] with a controller per type, persisted through
//! [`store`](super::store) under the world folder, created by [`server_load`] when the world
//! opens, ticked and saved by the mod's `server_tick` and `world_save_start` listeners, and
//! dropped by [`reset`].
//!
//! Controllers are type-erased like Java's `IdentityHashMap<FrequencyType<?>, FrequencyController<?>>`:
//! each package registers its own concrete type with [`FrequencyManager::ensure`], and asking for
//! a controller with another Rust type logs a mismatch instead of the `ClassCastException` Java
//! would throw.

use super::controller::FrequencyController;
use super::identity::{FrequencyIdentity, FrequencyKey};
use super::lookup::FrequencyLookup;
use super::store;
use super::{Frequency, FrequencyType};
use crate::security::SecurityFrequency;
use mekanism_api::security::SecurityMode;
use mod_api::{BlockEntityRef, LevelRef, ServerHost};
use std::any::{Any, type_name};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// The global manager, `None` until a world opens (`FrequencyControllerManager`'s static fields).
static MANAGER: LazyLock<Mutex<Option<FrequencyManager>>> = LazyLock::new(|| Mutex::new(None));

/// Which block is making a selection, and which frequency it used before
/// (`TileComponentFrequency#setFrequencyFromData`'s `level`, `tile` and
/// `frequencyData.selectedFrequency`).
#[derive(Clone, Copy, Debug)]
pub struct FrequencySelection<'a> {
    /// The level the block entity is in.
    pub level: LevelRef,
    /// The block entity selecting the frequency.
    pub tile: BlockEntityRef,
    /// The identity the block used before, if any; its frequency is deactivated.
    pub old: Option<&'a FrequencyIdentity>,
}

/// The server's frequencies: a controller per registered type, and the world folder they are
/// saved in.
pub struct FrequencyManager {
    controllers: HashMap<FrequencyType, Box<dyn ControllerOps>>,
    root: Option<PathBuf>,
}

impl FrequencyManager {
    /// A manager with the controllers package B3 owns (Security) and `root` as its store
    /// (`FrequencyControllerManager#serverLoad`'s body).
    ///
    /// Later packages add their type by calling [`ensure`](Self::ensure) with their frequency
    /// type; a manager built without a world folder keeps every lookup in memory and saves
    /// nothing.
    pub fn new(root: Option<PathBuf>, host: &dyn ServerHost) -> Self {
        let mut manager = Self {
            controllers: HashMap::new(),
            root,
        };
        manager.ensure::<SecurityFrequency>(FrequencyType::Security, host);
        manager
    }

    /// The folder lookups are saved in; `None` for a manager with no world folder.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Registers `F` as the frequency type of `kind` (`FrequencyTypes.register`), creating its
    /// controller on first use. `false` when another Rust type already claimed `kind`.
    pub fn ensure<F: Frequency>(&mut self, kind: FrequencyType, host: &dyn ServerHost) -> bool {
        if let Some(existing) = self.controllers.get(&kind) {
            if existing.as_any().is::<FrequencyController<F>>() {
                return true;
            }
            log::error!(
                "mekanism: frequency type {} is already registered with another type, not {}",
                kind.name(),
                type_name::<F>()
            );
            return false;
        }
        let root = self.root.clone();
        self.controllers.insert(
            kind,
            Box::new(FrequencyController::<F>::create(kind, root, host)),
        );
        true
    }

    /// The controller of `kind`, if it was registered with `F`
    /// (`FrequencyControllerManager#getController`).
    pub fn controller<F: Frequency>(&self, kind: FrequencyType) -> Option<&FrequencyController<F>> {
        match self.controllers.get(&kind)?.as_any().downcast_ref() {
            Some(controller) => Some(controller),
            None => {
                log::error!(
                    "mekanism: frequency type {} is not registered as {}",
                    kind.name(),
                    type_name::<F>()
                );
                None
            }
        }
    }

    fn controller_mut<F: Frequency>(
        &mut self,
        kind: FrequencyType,
    ) -> Option<&mut FrequencyController<F>> {
        match self.controllers.get_mut(&kind)?.as_any_mut().downcast_mut() {
            Some(controller) => Some(controller),
            None => {
                log::error!(
                    "mekanism: frequency type {} is not registered as {}",
                    kind.name(),
                    type_name::<F>()
                );
                None
            }
        }
    }

    /// The world's security lookup (`FrequencyTypes.SECURITY.getLookup(null, PUBLIC)`), which
    /// every owner's default mode and trusted list live in.
    fn security_lookup(&self) -> Option<&FrequencyLookup<SecurityFrequency>> {
        self.controller::<SecurityFrequency>(FrequencyType::Security)?
            .public_lookup()
    }

    /// `owner`'s security settings (`FrequencyTypes.SECURITY.getFrequency(null, PUBLIC, owner)`),
    /// which hold their default mode and trusted list.
    pub fn security_frequency(&self, owner: u128) -> Option<&SecurityFrequency> {
        self.security_lookup()?.get(&FrequencyKey::Uuid(owner))
    }

    /// Edit the existing entry in the public security lookup and persist changes even if
    /// the world saves before the next tick.
    pub fn edit_security_frequency<R>(
        &mut self,
        owner: u128,
        edit: impl FnOnce(&mut SecurityFrequency) -> R,
    ) -> Option<R> {
        let lookup = self
            .controller_mut::<SecurityFrequency>(FrequencyType::Security)?
            .public_lookup_mut()?;
        let frequency = lookup.get_mut(&FrequencyKey::Uuid(owner))?;
        let result = edit(frequency);
        if frequency.base_mut().take_dirty() {
            lookup.set_dirty();
        }
        Some(result)
    }

    /// `SecurityUtils#isTrusted`: whether `player` is on `owner`'s trusted list, checked inside
    /// the manager so a frequency lookup does not re-enter the global state.
    pub fn is_trusted(&self, mode: SecurityMode, owner: Option<u128>, player: u128) -> bool {
        if mode != SecurityMode::Trusted {
            return false;
        }
        let Some(owner) = owner else {
            return false;
        };
        self.security_frequency(owner)
            .is_some_and(|frequency| frequency.is_trusted(player))
    }

    /// The lookup `identity` lives in for `owner`: the public one for a public identity, and
    /// `owner`'s private or trusted one otherwise (`FrequencyType#getLookup`).
    pub fn lookup_for_identity<F: Frequency>(
        &mut self,
        host: &dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
        owner: Option<u128>,
    ) -> Option<&mut FrequencyLookup<F>> {
        let controller = self.controller_mut::<F>(kind)?;
        match crate::frequency::identity::from_security_mode_name(identity.security_mode()) {
            SecurityMode::Public => controller.public_lookup_mut(),
            SecurityMode::Private => controller.private_lookup(host, owner),
            SecurityMode::Trusted => controller.trusted_lookup(host, owner),
        }
    }

    /// The lookup a frequency of `kind`, keyed `key` and stored in `mode` belongs to, with
    /// `owner` for the per-owner modes (`FrequencyType#getFrequencyLookup`). A security
    /// frequency is always looked up in the public one, whatever its mode means.
    pub fn lookup_for_frequency<F: Frequency>(
        &mut self,
        host: &dyn ServerHost,
        kind: FrequencyType,
        mode: SecurityMode,
        owner: Option<u128>,
    ) -> Option<&mut FrequencyLookup<F>> {
        let controller = self.controller_mut::<F>(kind)?;
        if kind == FrequencyType::Security {
            return controller.public_lookup_mut();
        }
        match mode {
            SecurityMode::Public => controller.public_lookup_mut(),
            SecurityMode::Private => controller.private_lookup(host, owner),
            SecurityMode::Trusted => controller.trusted_lookup(host, owner),
        }
    }

    /// A lookup that already exists, without creating one (`getLookup` without the lazy load).
    ///
    /// Reads that must not touch the disk use this: the public lookup exists from
    /// [`server_load`], and a per-owner one exists once something selected it.
    pub fn lookup_existing<F: Frequency>(
        &self,
        kind: FrequencyType,
        owner: Option<u128>,
        mode: SecurityMode,
    ) -> Option<&FrequencyLookup<F>> {
        let controller = self.controller::<F>(kind)?;
        match mode {
            SecurityMode::Public => controller.public_lookup(),
            SecurityMode::Private => controller.private_lookup_of(owner),
            SecurityMode::Trusted => controller.trusted_lookup_of(owner),
        }
    }

    /// The frequency `identity` names, as seen by `owner` (`FrequencyType#getFrequency`).
    ///
    /// A trusted frequency of someone else is looked up in its owner's lookup when `owner` is on
    /// that owner's trusted list, and in `owner`'s own lookup otherwise.
    pub fn frequency<F: Frequency>(
        &mut self,
        host: &dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
        owner: Option<u128>,
    ) -> Option<&F> {
        let key = FrequencyKey::of_identity(kind.identity_serializer(), identity)?;
        let identity_owner = identity.owner_uuid();
        let lookup_owner = if identity_owner != owner
            && self.is_trusted(
                crate::frequency::identity::from_security_mode_name(identity.security_mode()),
                identity_owner,
                owner?,
            ) {
            identity_owner
        } else {
            owner
        };
        self.lookup_for_identity::<F>(host, kind, identity, lookup_owner)?
            .get(&key)
    }

    /// The frequencies of `kind` a player sees in `mode`, in the order a selector lists them
    /// (`FrequencyLookup#getFrequencies`).
    ///
    /// For a trusted lookup this adds every frequency of an owner who has the player on their
    /// trusted list, as Mekanism does.
    pub fn frequencies<F: Frequency>(
        &self,
        kind: FrequencyType,
        owner: Option<u128>,
        mode: SecurityMode,
    ) -> Vec<&F> {
        let Some(lookup) = self.lookup_existing::<F>(kind, owner, mode) else {
            return Vec::new();
        };
        if mode != SecurityMode::Trusted {
            return lookup.frequencies().iter().collect();
        }
        let Some(owner) = owner else {
            return lookup.frequencies().iter().collect();
        };
        let Some(security) = self.security_lookup() else {
            // FrequencyLookup#getFrequencies returns an empty list when the security lookup is
            // gone.
            return Vec::new();
        };
        let Some(controller) = self.controller::<F>(kind) else {
            return Vec::new();
        };
        let mut frequencies: Vec<&F> = lookup.frequencies().iter().collect();
        for other in controller.trusted_lookups() {
            let Some(other_owner) = other.owner_uuid() else {
                continue;
            };
            if other_owner == owner {
                continue;
            }
            let Some(security) = security.get(&FrequencyKey::Uuid(other_owner)) else {
                continue;
            };
            if security.is_trusted(owner) {
                frequencies.extend(other.frequencies().iter());
            }
        }
        frequencies
    }

    /// Selects `identity` on a block entity, creating the frequency for `player` when it does not
    /// exist yet and telling the old and new frequencies which block uses them
    /// (`TileComponentFrequency#setFrequencyFromData`, without the tile's own bookkeeping).
    ///
    /// Returns the identity the block ends up using, or `None` when nothing was selected. A
    /// trusted frequency of another owner that the player is not trusted by is created for the
    /// player instead, exactly as upstream.
    pub fn set_frequency_from_data<F: Frequency>(
        &mut self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        selection: FrequencySelection<'_>,
        identity: &FrequencyIdentity,
        player: Option<u128>,
    ) -> Option<FrequencyIdentity> {
        let player = player?;
        let identity_mode =
            crate::frequency::identity::from_security_mode_name(identity.security_mode());
        let identity_owner = identity.owner_uuid();
        if identity_owner != Some(player) && self.is_trusted(identity_mode, identity_owner, player)
        {
            let key = FrequencyKey::of_identity(kind.identity_serializer(), identity)?;
            let exists = self
                .lookup_for_identity::<F>(host, kind, identity, identity_owner)
                .is_some_and(|lookup| lookup.contains(&key));
            if exists {
                return self.select::<F>(host, kind, selection, identity, identity_owner);
            }
            // The trusted frequency does not exist: create it for the player instead
            // (FrequencyIdentity with the player as owner).
            let reowned = crate::frequency::identity::reowned(identity, player)?;
            return self.select::<F>(host, kind, selection, &reowned, Some(player));
        }
        self.select::<F>(host, kind, selection, identity, Some(player))
    }

    /// Deactivates the block's old frequency and activates the frequency `identity` names in
    /// `lookup_owner`'s lookup, returning the identity the block ends up using.
    ///
    /// That identity is the stored frequency's own (`Frequency#getIdentity`), not the one the
    /// caller asked for: `FrequencyLookup#getOrCreateFrequency`
    /// (`FrequencyLookup.java:125`) creates the frequency with `ownerUUID` — the player — as its
    /// owner, so a trusted frequency of someone who does not trust the player becomes the
    /// player's own. `TileComponentFrequency#setFrequencyFromData`
    /// (`TileComponentFrequency.java:161-185`) keeps that object and saves
    /// `frequency.getIdentity()` (`TileComponentFrequency.java:346`), which is what a block reads
    /// back later.
    fn select<F: Frequency>(
        &mut self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        selection: FrequencySelection<'_>,
        identity: &FrequencyIdentity,
        lookup_owner: Option<u128>,
    ) -> Option<FrequencyIdentity> {
        let FrequencySelection { level, tile, old } = selection;
        let key = FrequencyKey::of_identity(kind.identity_serializer(), identity)?;
        // FrequencyLookup#getOrCreateFrequency: creates with `lookup_owner` as the owner, then
        // returns the stored frequency.
        let used = self
            .lookup_for_identity::<F>(host, kind, identity, lookup_owner)?
            .get_or_create(host, identity, lookup_owner)?
            .base()
            .identity()?;
        // `if (!freq.equals(oldFrequency))`: the new frequency's identity against the old one.
        if old != Some(&used) {
            if let Some(old) = old {
                self.deactivate::<F>(host, level, tile, kind, old);
            }
            self.lookup_for_identity::<F>(host, kind, identity, lookup_owner)?
                .get_mut(&key)?
                .update(host, level, tile);
        }
        Some(used)
    }

    /// Tells `identity`'s frequency that the block at `tile` stopped using it
    /// (`TileComponentFrequency#deactivate`).
    pub fn deactivate<F: Frequency>(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        tile: BlockEntityRef,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
    ) -> bool {
        let mode = crate::frequency::identity::from_security_mode_name(identity.security_mode());
        let owner = identity.owner_uuid();
        let Some(key) = FrequencyKey::of_identity(kind.identity_serializer(), identity) else {
            return false;
        };
        self.lookup_for_frequency::<F>(host, kind, mode, owner)
            .is_some_and(|lookup| lookup.deactivate(&key, host, level, tile))
    }

    /// Ticks every type that asks for it (`FrequencyControllerManager#tick`). `ticking_normally`
    /// is false while the server is frozen.
    pub fn tick(&mut self, host: &mut dyn ServerHost, ticking_normally: bool) {
        for kind in FrequencyType::ALL {
            if !kind.needs_tick() {
                continue;
            }
            if let Some(controller) = self.controllers.get_mut(&kind) {
                controller.tick_self(host, ticking_normally);
            }
        }
    }

    /// Writes every dirty lookup into the world folder, returning how many were written
    /// (`SavedDataStorage#save`'s dirty pass), on the server `host` that is saving.
    pub fn save_dirty(&mut self, host: &dyn ServerHost) -> usize {
        let root = self.root.clone();
        let mut saved = 0;
        for kind in FrequencyType::ALL {
            if let Some(controller) = self.controllers.get_mut(&kind) {
                saved += controller.save(root.as_deref(), host);
            }
        }
        saved
    }
}

/// What the manager does with a controller without knowing its frequency type.
trait ControllerOps: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    /// Ticks the type's lookups; `true` when a lookup changed data.
    fn tick_self(&mut self, host: &mut dyn ServerHost, ticking_normally: bool) -> bool;
    /// Saves the type's dirty lookups under `root`, returning how many were written.
    fn save(&mut self, root: Option<&Path>, host: &dyn ServerHost) -> usize;
}

impl<F: Frequency> ControllerOps for FrequencyController<F> {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn tick_self(&mut self, host: &mut dyn ServerHost, ticking_normally: bool) -> bool {
        let mut dirty = false;
        for lookup in self.lookups_mut() {
            dirty |= lookup.tick_self(host, ticking_normally);
        }
        dirty
    }

    fn save(&mut self, root: Option<&Path>, host: &dyn ServerHost) -> usize {
        let Some(root) = root else {
            return 0;
        };
        let mut saved = 0;
        for lookup in self.lookups_mut() {
            if !lookup.is_dirty() {
                continue;
            }
            let id_path = lookup.id_path();
            match store::save_lookup(&*lookup, root, host) {
                Ok(()) => {
                    lookup.clear_dirty();
                    saved += 1;
                }
                Err(error) => log::error!("mekanism: could not save {id_path}: {error}"),
            }
        }
        saved
    }
}

fn guard() -> MutexGuard<'static, Option<FrequencyManager>> {
    MANAGER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Opens the world's frequencies: reads the world folder and creates the controllers
/// (`FrequencyControllerManager#serverLoad`). Call it from `server_about_to_start`.
pub fn server_load(host: &dyn ServerHost) -> bool {
    let manager = FrequencyManager::new(store::world_root(host), host);
    *guard() = Some(manager);
    true
}

/// Drops every controller (`FrequencyControllerManager#reset`). Call it from `server_stopped`.
pub fn reset() {
    *guard() = None;
}

/// Runs `f` on the open manager; `None` before [`server_load`] and after [`reset`].
pub fn with_manager<R>(f: impl FnOnce(&mut FrequencyManager) -> R) -> Option<R> {
    guard().as_mut().map(f)
}

/// Ticks the tickable frequency types (`FrequencyControllerManager#tick`).
pub fn tick(host: &mut dyn ServerHost, ticking_normally: bool) {
    if let Some(manager) = guard().as_mut() {
        manager.tick(host, ticking_normally);
    }
}

/// Writes every dirty lookup, returning how many were written. Call it from `world_save_start`.
pub fn save_dirty(host: &dyn ServerHost) -> usize {
    guard()
        .as_mut()
        .map_or(0, |manager| manager.save_dirty(host))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Counted, scratch_dir, standing_tile};
    use mekanism_components::data::SecurityModeName;
    use mod_api::testing::FakeHost;

    fn manager(host: &mut FakeHost) -> FrequencyManager {
        let mut manager = FrequencyManager::new(None, host);
        assert!(manager.ensure::<Counted>(FrequencyType::Teleporter, host));
        manager
    }

    fn identity(name: &str, mode: SecurityModeName, owner: Option<u128>) -> FrequencyIdentity {
        FrequencyIdentity::named(name, mode, owner).unwrap()
    }

    #[test]
    fn a_manager_registers_one_rust_type_per_kind() {
        let mut host = FakeHost::default();
        let mut manager = manager(&mut host);
        // Registering the same type twice is fine; another type for the same kind is refused.
        assert!(manager.ensure::<Counted>(FrequencyType::Teleporter, &host));
        assert!(
            manager
                .controller::<Counted>(FrequencyType::Teleporter)
                .is_some()
        );
        assert!(
            manager
                .controller::<SecurityFrequency>(FrequencyType::Teleporter)
                .is_none()
        );
        // Security is B3's own type, registered by FrequencyManager::new.
        assert!(
            manager
                .controller::<SecurityFrequency>(FrequencyType::Security)
                .is_some()
        );
        // QIO's controller belongs to E16.
        assert!(manager.controller::<Counted>(FrequencyType::Qio).is_none());
    }

    #[test]
    fn select_creates_looks_up_and_deactivates() {
        let mut host = FakeHost::default();
        let (level, tile) = standing_tile(&mut host);
        let mut manager = manager(&mut host);
        let selected = identity("storage", SecurityModeName::Public, Some(1));

        let used = manager
            .set_frequency_from_data::<Counted>(
                &mut host,
                FrequencyType::Teleporter,
                FrequencySelection {
                    level,
                    tile,
                    old: None,
                },
                &selected,
                Some(1),
            )
            .expect("a public frequency is selected");
        assert_eq!(used, selected);
        // FrequencyType.getLookup(identity, player) for a public frequency is the public lookup.
        let frequency = manager
            .frequency::<Counted>(&host, FrequencyType::Teleporter, &selected, Some(1))
            .expect("the frequency was created");
        assert_eq!(frequency.value, 1);
        assert_eq!(
            manager
                .lookup_existing::<Counted>(FrequencyType::Teleporter, None, SecurityMode::Public)
                .map(FrequencyLookup::frequencies)
                .map(<[Counted]>::len),
            Some(1)
        );

        // Changing the block to a second frequency deactivates the first and updates the second.
        let second = identity("backup", SecurityModeName::Public, Some(1));
        manager
            .set_frequency_from_data::<Counted>(
                &mut host,
                FrequencyType::Teleporter,
                FrequencySelection {
                    level,
                    tile,
                    old: Some(&selected),
                },
                &second,
                Some(1),
            )
            .expect("a second frequency is selected");
        let public = manager
            .lookup_existing::<Counted>(FrequencyType::Teleporter, None, SecurityMode::Public)
            .expect("the public lookup exists");
        assert_eq!(
            public
                .get(&FrequencyKey::Name("storage".into()))
                .unwrap()
                .value,
            0
        );
        assert_eq!(
            public
                .get(&FrequencyKey::Name("backup".into()))
                .unwrap()
                .value,
            1
        );

        // Selecting the same frequency again neither deactivates nor re-activates it.
        let before = public
            .get(&FrequencyKey::Name("backup".into()))
            .unwrap()
            .value;
        manager
            .set_frequency_from_data::<Counted>(
                &mut host,
                FrequencyType::Teleporter,
                FrequencySelection {
                    level,
                    tile,
                    old: Some(&second),
                },
                &second,
                Some(1),
            )
            .expect("the same frequency stays selected");
        let public = manager
            .lookup_existing::<Counted>(FrequencyType::Teleporter, None, SecurityMode::Public)
            .unwrap();
        assert_eq!(
            public
                .get(&FrequencyKey::Name("backup".into()))
                .unwrap()
                .value,
            before
        );
    }

    #[test]
    fn a_trusted_frequency_needs_the_owners_trust() {
        let mut host = FakeHost::default();
        let (level, tile) = standing_tile(&mut host);
        let mut manager = manager(&mut host);
        // Owner 2 trusts player 1; owner 3 does not.
        for (owner, trusted) in [(2u128, Some(1u128)), (3, None)] {
            let mut frequency = SecurityFrequency::new(owner, SecurityMode::Trusted);
            if let Some(trusted) = trusted {
                frequency.add_trusted(trusted, String::from("Alice"));
            }
            manager
                .lookup_for_frequency::<SecurityFrequency>(
                    &host,
                    FrequencyType::Security,
                    SecurityMode::Public,
                    None,
                )
                .expect("the security lookup is public")
                .add_frequency(frequency);
        }
        assert!(manager.is_trusted(SecurityMode::Trusted, Some(2), 1));
        assert!(!manager.is_trusted(SecurityMode::Trusted, Some(3), 1));
        assert!(!manager.is_trusted(SecurityMode::Public, Some(2), 1));

        // Owner 2's trusted frequency, created by owner 2's own block first
        // (TileComponentFrequency#setFrequencyFromData creates it in the owner's lookup: `:167`
        // `type.getLookup(data, data.ownerUUID())`, `:168` `manager.getFrequency(key)`); player 1
        // may then select it because owner 2 trusts them, and the stored frequency keeps owner 2
        // as its owner (`FrequencyLookup.java:118`, `getFrequency`).
        manager
            .lookup_for_frequency::<Counted>(
                &host,
                FrequencyType::Teleporter,
                SecurityMode::Trusted,
                Some(2),
            )
            .expect("a trusted lookup exists for its owner")
            .add_frequency(Counted::new("shared", Some(2), SecurityMode::Trusted));
        let shared = identity("shared", SecurityModeName::Trusted, Some(2));
        let used = manager
            .set_frequency_from_data::<Counted>(
                &mut host,
                FrequencyType::Teleporter,
                FrequencySelection {
                    level,
                    tile,
                    old: None,
                },
                &shared,
                Some(1),
            )
            .unwrap();
        // The existing frequency keeps owner 2 as its owner; selecting it did not re-own it.
        assert_eq!(used, shared);
        assert!(
            manager
                .lookup_existing::<Counted>(
                    FrequencyType::Teleporter,
                    Some(2),
                    SecurityMode::Trusted
                )
                .is_some_and(|lookup| lookup.contains(&FrequencyKey::Name("shared".into())))
        );
        // ...and player 1 got no copy of their own.
        assert!(
            manager
                .lookup_existing::<Counted>(
                    FrequencyType::Teleporter,
                    Some(1),
                    SecurityMode::Trusted
                )
                .is_none_or(|lookup| !lookup.contains(&FrequencyKey::Name("shared".into())))
        );

        // Owner 3 does not trust player 1, so the player ends up with their own frequency, owned
        // by player 1 rather than by owner 3. Traced through
        // `TileComponentFrequency#setFrequencyFromData` (`TileComponentFrequency.java:161-185`):
        // 1. `:164` `data.ownerUUID()` (3) is not the player (1), and `:165`
        //    `isTrusted(TRUSTED, 3, 1)` is false — owner 3's `SecurityFrequency` does not list
        //    player 1 — so the trusted branch is skipped and `data` keeps owner 3.
        // 2. `:172-177` `freq` is still null, so `manager = type.getLookup(data, player)` is
        //    player 1's trusted lookup and `getOrCreateFrequency(data, player)`
        //    (`FrequencyLookup.java:122-128`) calls
        //    `frequencyType.create(key, ownerUUID = player, mode)` (`:125`): the new frequency's
        //    `ownerUUID` is the *player*, not the identity's owner.
        // 3. `:178` `!freq.equals(null)` is true, so the old (none) is deactivated and
        //    `freq.update(level, tile)` runs.
        // 4. The tile saves `frequency.getIdentity()` (`:346`), which is that frequency's:
        //    `("secret", TRUSTED, owner = 1)`.
        // So the identity a block reads back has owner 1, and owner 3 has no frequency.
        let private = identity("secret", SecurityModeName::Trusted, Some(3));
        let used = manager
            .set_frequency_from_data::<Counted>(
                &mut host,
                FrequencyType::Teleporter,
                FrequencySelection {
                    level,
                    tile,
                    old: None,
                },
                &private,
                Some(1),
            )
            .unwrap();
        assert_eq!(used.owner_uuid(), Some(1));
        assert!(
            manager
                .lookup_existing::<Counted>(
                    FrequencyType::Teleporter,
                    Some(3),
                    SecurityMode::Trusted
                )
                .is_none_or(|lookup| !lookup.contains(&FrequencyKey::Name("secret".into())))
        );
        assert!(
            manager
                .lookup_existing::<Counted>(
                    FrequencyType::Teleporter,
                    Some(1),
                    SecurityMode::Trusted
                )
                .is_some_and(|lookup| lookup.contains(&FrequencyKey::Name("secret".into())))
        );
    }

    #[test]
    fn trusted_lists_merge_every_frequency_their_owners_trust() {
        let mut host = FakeHost::default();
        let mut manager = manager(&mut host);
        let mut security = SecurityFrequency::new(2, SecurityMode::Trusted);
        security.add_trusted(1, String::from("Alice"));
        manager
            .lookup_for_frequency::<SecurityFrequency>(
                &host,
                FrequencyType::Security,
                SecurityMode::Public,
                None,
            )
            .unwrap()
            .add_frequency(security);
        for (owner, name) in [(1u128, "mine"), (2, "theirs"), (3, "strangers")] {
            manager
                .lookup_for_frequency::<Counted>(
                    &host,
                    FrequencyType::Teleporter,
                    SecurityMode::Trusted,
                    Some(owner),
                )
                .unwrap()
                .add_frequency(Counted::new(name, Some(owner), SecurityMode::Trusted));
        }
        let mut names: Vec<&str> = manager
            .frequencies::<Counted>(FrequencyType::Teleporter, Some(1), SecurityMode::Trusted)
            .into_iter()
            .map(|frequency| frequency.base().name())
            .collect();
        names.sort_unstable();
        // Player 1's own list plus owner 2's, who trusts them; not owner 3's.
        assert_eq!(names, ["mine", "theirs"]);
        // A public lookup never merges.
        assert_eq!(
            manager
                .frequencies::<Counted>(FrequencyType::Teleporter, None, SecurityMode::Public)
                .len(),
            0
        );
    }

    #[test]
    fn saving_writes_only_dirty_lookups() {
        let root = scratch_dir("manager-save");
        let host = FakeHost::default();
        let mut manager = FrequencyManager::new(Some(root.clone()), &host);
        manager.ensure::<Counted>(FrequencyType::Teleporter, &host);
        // Nothing changed yet, so nothing is written.
        assert_eq!(manager.save_dirty(&host), 0);
        manager
            .lookup_for_frequency::<Counted>(
                &host,
                FrequencyType::Teleporter,
                SecurityMode::Public,
                None,
            )
            .unwrap()
            .add_frequency(Counted::new("storage", Some(1), SecurityMode::Public));
        assert_eq!(manager.save_dirty(&host), 1);
        // The lookup is clean now, so a second save writes nothing.
        assert_eq!(manager.save_dirty(&host), 0);
        assert!(store::lookup_file(&root, "frequency/teleporter/public").exists());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn tick_reaches_only_the_types_that_ask_for_it() {
        let mut host = FakeHost::default();
        let mut manager = manager(&mut host);
        // Teleporter does not tick; QIO does.
        manager.ensure::<Counted>(FrequencyType::Qio, &host);
        let mut teleporter = Counted::new("storage", Some(1), SecurityMode::Public);
        teleporter.dirty_on_tick = true;
        manager
            .lookup_for_frequency::<Counted>(
                &host,
                FrequencyType::Teleporter,
                SecurityMode::Public,
                None,
            )
            .unwrap()
            .add_frequency(teleporter);
        manager
            .lookup_for_frequency::<Counted>(&host, FrequencyType::Qio, SecurityMode::Public, None)
            .unwrap()
            .add_frequency(Counted::new("storage", Some(1), SecurityMode::Public));
        manager.tick(&mut host, true);
        let teleporter = manager
            .lookup_existing::<Counted>(FrequencyType::Teleporter, None, SecurityMode::Public)
            .unwrap()
            .frequencies()[0]
            .value;
        assert_eq!(teleporter, 0);
        assert!(
            manager
                .lookup_existing::<Counted>(FrequencyType::Qio, None, SecurityMode::Public)
                .unwrap()
                .is_dirty()
        );
    }
}
