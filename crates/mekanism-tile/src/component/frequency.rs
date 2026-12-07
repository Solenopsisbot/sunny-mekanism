// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The frequency component (`TileComponentFrequency`): which frequencies a tile tracks, the identity
//! it has selected for each, and the moment it asks the world whether that frequency still holds.
//!
//! A tile that owns a frequency — a teleporter, a quantum entangloporter, a QIO component, and every
//! machine with a security component (which tracks the security frequency) — registers it here once
//! with [`Track`] flags, selects an identity, and lets the component save it, load it and re-check it
//! every five ticks. On a change it tells the tile to invalidate its capabilities, marks itself dirty
//! and (for a security or QIO frequency) notifies the tile's neighbours.
//!
//! # Why the typed half is a trait
//!
//! Java's component is generic over `FrequencyType<FREQ>` and holds the concrete `Frequency` objects.
//! The port's [`FrequencyType`] is a plain enum (B3's `FrequencyTypes`), and a frequency's concrete
//! type is a Rust type parameter: `FrequencyLookup<F>`, `FrequencyManager::set_frequency_from_data::<F>`
//! and `Frequency::update` all name it. So this component owns what is not typed — the track table, the
//! selected identities, the flags, the save format — and asks a [`FrequencyBinding`] for the three
//! operations that are: select an identity in the manager, re-validate one, and release one. A machine
//! implements that trait over its own `F` with `FrequencyManager`; a test implements it in memory.
//!
//! Each menu opening registers its own selection and list trackers through
//! [`TileComponentFrequency::track_for_player`]. Private and trusted lookups belong to the opener.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::menu_data::MenuPlan;
use mekanism_api::security::SecurityMode;
use mekanism_api::serialization_constants;
use mekanism_components::data::SecurityModeName;
use mekanism_menus::sync::{SyncablePayload, TrackedList};
use mekanism_security::frequency::TypedIdentity;
use mekanism_security::frequency::identity::from_security_mode_name;
use mekanism_security::frequency::manager::{FrequencySelection, with_manager};
use mekanism_security::{
    Frequency, FrequencyIdentity, FrequencyKey, FrequencyType, IdentitySerializer,
};
use mod_api::{BlockEntityRef, ClientHost, Compound, JavaString, LevelRef, ServerHost, Tag};

use super::TileComponent;
use super::host::ComponentHost;

/// One frequency the selector shows: its identity, and the owner's last known name
/// (`Frequency#getOwnerName`), which Java sends with the frequency itself in the synced list.
///
/// The identity alone cannot name an offline owner on the client: its name comes from the server's
/// player list or, for a player who has left, the profile cache
/// (`MekanismUtils.getLastKnownUsername`, `OwnerDisplay.java:71-101`). Sending it with the row is
/// what makes the selector read `freq.getName() + " (" + freq.getOwnerName() + ")"`
/// (`GuiFrequencySelector.java:165-167`). `None` means incomplete data, and the screen falls back to
/// the client's own lookup exactly as `OwnerDisplay` does for a null name.
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct FrequencyRow {
    /// The frequency's identity (`Frequency#getIdentity`).
    pub identity: TypedIdentity,
    /// The owner's last known username (`Frequency#getOwnerName`), `None` for incomplete data.
    pub owner_name: Option<String>,
}

impl FrequencyRow {
    /// The row for `frequency` of `kind`, with the owner name the frequency cached when it was
    /// created or loaded (`new` from the synced `FREQ`).
    pub fn of<F: Frequency>(kind: FrequencyType, frequency: &F) -> Option<Self> {
        Some(Self {
            identity: TypedIdentity::new(kind, frequency.base().identity()?),
            owner_name: Some(frequency.base().owner_name().to_owned())
                .filter(|name| !name.is_empty()),
        })
    }

    /// The owner as a list row shows it (`Freq.getOwnerName` inside
    /// `GuiFrequencySelector.updateButtons`): the name the frequency carries, else the client's own
    /// answer (`OwnerDisplay.getOwnerName`'s client path, `OwnerDisplay.java:78-101`).
    pub fn owner_label(&self, host: Option<&dyn ClientHost>) -> String {
        if let Some(name) = &self.owner_name {
            return name.clone();
        }
        let Some(owner) = self.identity.identity.owner_uuid() else {
            // `MekanismUtils.getLastKnownUsername(null)`.
            return "<???>".to_owned();
        };
        if let Some(host) = host {
            if let Some(viewer) = host.local_player()
                && viewer.uuid() == owner
                && let Some(name) = viewer.name(host)
            {
                return name.to_owned();
            }
            if let Some(player) = host.player(owner)
                && let Some(name) = player.name(host)
            {
                return name.to_owned();
            }
        }
        format!("<{}>", mekanism_util::mekanism::format_uuid(owner))
    }
}

/// Spreads frequency updates over five ticks so not every machine re-checks its frequency on the same
/// tick (`TileComponentFrequency.OFFSET`).
static OFFSET: AtomicI32 = AtomicI32::new(0);

/// What a tracked frequency asks of the tile when it changes (`FrequencyData`'s constructor flags).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track {
    /// The GUI syncs the selected frequency (`needsContainerSync`).
    pub needs_sync: bool,
    /// The GUI caches the type's frequency list (`needsListCache`).
    pub needs_list_cache: bool,
    /// A change invalidates the tile's capabilities and tells its neighbours (`notifyNeighbors`).
    pub notify_neighbors: bool,
}

impl Track {
    /// A track with all three flags (`track(type, needsSync, needsListCache, notifyNeighbors)`).
    pub const fn new(needs_sync: bool, needs_list_cache: bool, notify_neighbors: bool) -> Self {
        Self {
            needs_sync,
            needs_list_cache,
            notify_neighbors,
        }
    }
}

/// The typed half of the frequency component: selecting, re-validating and releasing a frequency in
/// the world's [`FrequencyManager`](mekanism_security::FrequencyManager).
///
/// A machine implements this for its own frequency type; every method answers the identity the block
/// ends up using (or `None` when it no longer uses one), which is what the component stores and saves.
pub trait FrequencyBinding: Send + Sync {
    /// The placed tile whose neighbours receive the deferred change notice.
    fn placed_tile(&self) -> Option<(LevelRef, BlockEntityRef)> {
        None
    }

    /// `setFrequencyFromData`: select `identity` for `player`, creating it in the player's lookup when
    /// needed, and answer the identity the block ends up using.
    ///
    /// This is `FrequencyManager::set_frequency_from_data` with the machine's own `F`.
    fn select(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
        player: Option<u128>,
    ) -> Option<FrequencyIdentity>;

    /// The periodic re-check (`updateFrequency`): `Some(identity)` while the block still uses the
    /// frequency (validated and updated in its lookup), `None` when it must be released — invalid,
    /// removed, or a trusted frequency its owner no longer trusts.
    ///
    /// The implementation releases the block from the frequency before answering `None`.
    fn refresh(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
    ) -> Option<FrequencyIdentity>;

    /// `deactivate`: the block stopped using `identity`'s frequency (`Frequency#onDeactivate`).
    fn deactivate(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
    );

    /// `removeFrequencyFromData`: delete `identity`'s frequency from `player`'s lookup.
    fn remove(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
        player: Option<u128>,
    ) -> bool;
}

/// Reads the block's owner UUID (`tile.getOwnerUUID`, which is the security component's).
pub type OwnerLookup = Arc<dyn Fn() -> Option<u128> + Send + Sync>;

/// The typed half of [`FrequencyBinding`] over `FrequencyManager` and the machine's own frequency
/// type `F` (`TileComponentFrequency`'s generic operations).
///
/// It starts with no place, because the load hook has no level and no block entity handle
/// (`content/mod.rs` has the position and the state, not a [`LevelRef`]): the tile calls
/// [`Self::set_place`] at its first tick, and until then every operation answers the trait's
/// "nothing" — `select` and `refresh` `None`, `deactivate` and `remove` nothing. That is a
/// load→first-tick window of at most one tick.
pub struct ManagerBinding<F> {
    /// The block this binding answers for, once the tile knows it.
    place: Mutex<Option<(LevelRef, BlockEntityRef)>>,
    owner: OwnerLookup,
    /// The identity this binding last selected, which `select` deactivates when it changes.
    current: Mutex<Option<FrequencyIdentity>>,
    kind: PhantomData<fn() -> F>,
}

impl<F: Frequency> ManagerBinding<F> {
    /// A binding whose block's owner `owner` reads, with no place yet ([`Self::set_place`]).
    pub fn new(owner: OwnerLookup) -> Arc<Self> {
        Arc::new(Self {
            place: Mutex::new(None),
            owner,
            current: Mutex::new(None),
            kind: PhantomData,
        })
    }

    /// The block this binding answers for: the tile calls this at its first tick.
    pub fn set_place(&self, level: LevelRef, tile: BlockEntityRef) {
        *self
            .place
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some((level, tile));
    }

    /// Where the block is, `None` before [`Self::set_place`].
    fn place(&self) -> Option<(LevelRef, BlockEntityRef)> {
        *self
            .place
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// The identity this binding last selected (`getFrequency`'s identity).
    pub fn current(&self) -> Option<FrequencyIdentity> {
        self.current
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    fn set_current(&self, identity: Option<FrequencyIdentity>) {
        *self
            .current
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = identity;
    }

    /// The owner the block reports, for the trusted check `updateFrequency` makes.
    pub fn owner_uuid(&self) -> Option<u128> {
        (self.owner)()
    }
}

impl<F: Frequency> FrequencyBinding for ManagerBinding<F> {
    fn placed_tile(&self) -> Option<(LevelRef, BlockEntityRef)> {
        self.place()
    }

    fn select(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
        player: Option<u128>,
    ) -> Option<FrequencyIdentity> {
        let (level, tile) = self.place()?;
        let old = self.current();
        let selection = FrequencySelection {
            level,
            tile,
            old: old.as_ref(),
        };
        let used = with_manager(|manager| {
            manager.set_frequency_from_data::<F>(host, kind, selection, identity, player)
        })
        .flatten()?;
        self.set_current(Some(used.clone()));
        Some(used)
    }

    fn refresh(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
    ) -> Option<FrequencyIdentity> {
        let (level, tile) = self.place()?;
        let mode = from_security_mode_name(identity.security_mode());
        let owner = identity.owner_uuid();
        let key = FrequencyKey::of_identity(kind.identity_serializer(), identity)?;
        // `type.getFrequencyLookup(frequency)` and its `get(key)`.
        let stored = with_manager(|manager| {
            manager
                .lookup_for_frequency::<F>(host, kind, mode, owner)?
                .get(&key)
                .map(|frequency| (frequency.base().is_removed(), frequency.base().owner()))
        })
        .flatten();
        match stored {
            Some((false, frequency_owner)) => {
                // A trusted frequency whose owner no longer trusts the block's owner is released,
                // as `updateFrequency` does; public and private ones are not checked.
                if mode == SecurityMode::Trusted
                    && let (Some(frequency_owner), Some(block_owner)) =
                        (frequency_owner, self.owner_uuid())
                    && frequency_owner != block_owner
                {
                    let trusted = with_manager(|manager| {
                        manager.is_trusted(mode, Some(frequency_owner), block_owner)
                    })
                    .unwrap_or(false);
                    if !trusted {
                        self.release(host, kind, identity);
                        return None;
                    }
                }
                // Valid and still in use: Java does not update the frequency here, because the
                // block was recorded when it selected it.
                Some(identity.clone())
            }
            Some((true, _)) => {
                // Removed from its lookup: release and clear the selection.
                self.release(host, kind, identity);
                None
            }
            None => {
                // No longer in the manager (the world was reloaded): adopt the detached frequency
                // (`FrequencyLookup.validateAndUpdate`).
                let adopted = with_manager(|manager| {
                    let lookup = manager.lookup_for_frequency::<F>(host, kind, mode, owner)?;
                    let fresh = F::create(host, &key, owner, mode)?;
                    lookup
                        .validate_and_update(host, level, tile, fresh)
                        .base()
                        .identity()
                })
                .flatten();
                self.set_current(adopted.clone());
                adopted
            }
        }
    }

    fn deactivate(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
    ) {
        self.release(host, kind, identity);
    }

    fn remove(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
        player: Option<u128>,
    ) -> bool {
        let Some(_) = self.place() else {
            return false;
        };
        let mode = from_security_mode_name(identity.security_mode());
        let Some(player) = player else {
            return false;
        };
        // TileComponentFrequency.java:190–191 uses the owner for lookup and the caller for removal.
        let owner = identity.owner_uuid().or(Some(player));
        let Some(key) = FrequencyKey::of_identity(kind.identity_serializer(), identity) else {
            return false;
        };
        let removed = with_manager(|manager| {
            let Some(lookup) = manager.lookup_for_frequency::<F>(host, kind, mode, owner) else {
                return false;
            };
            lookup.remove(&key, player, host)
        })
        .unwrap_or(false);
        if removed {
            self.set_current(None);
        }
        removed
    }
}

impl<F: Frequency> ManagerBinding<F> {
    /// `deactivate(id)`: tell the frequency the block stopped using it and forget it.
    fn release(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
    ) {
        let Some((level, tile)) = self.place() else {
            self.set_current(None);
            return;
        };
        with_manager(|manager| manager.deactivate::<F>(host, level, tile, kind, identity));
        self.set_current(None);
    }
}

/// One tracked frequency's state (`FrequencyData`).
struct TrackedFrequency {
    track: Track,
    identity: Option<FrequencyIdentity>,
}

/// A tile's frequencies (`TileComponentFrequency`).
pub struct TileComponentFrequency {
    host: Arc<dyn ComponentHost>,
    binding: Arc<dyn FrequencyBinding>,
    tick_offset: i32,
    security: Mutex<Option<TrackedFrequency>>,
    others: Mutex<BTreeMap<FrequencyType, TrackedFrequency>>,
    flags: Mutex<FrequencyFlags>,
}

#[derive(Default)]
struct FrequencyFlags {
    needs_save: bool,
    needs_notify: bool,
}

impl Clone for TileComponentFrequency {
    fn clone(&self) -> Self {
        Self {
            host: Arc::clone(&self.host),
            binding: Arc::clone(&self.binding),
            tick_offset: self.tick_offset,
            security: Mutex::new(
                self.security
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .as_ref()
                    .map(|tracked| TrackedFrequency {
                        track: tracked.track,
                        identity: tracked.identity.clone(),
                    }),
            ),
            others: Mutex::new(
                self.others
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .iter()
                    .map(|(kind, tracked)| {
                        (
                            *kind,
                            TrackedFrequency {
                                track: tracked.track,
                                identity: tracked.identity.clone(),
                            },
                        )
                    })
                    .collect(),
            ),
            flags: Mutex::new(FrequencyFlags::default()),
        }
    }
}

impl TileComponentFrequency {
    /// A frequency component with no tracked types (`new(tile)`).
    pub fn new(host: Arc<dyn ComponentHost>, binding: Arc<dyn FrequencyBinding>) -> Self {
        Self {
            host,
            binding,
            tick_offset: OFFSET.fetch_add(1, Ordering::Relaxed) % 5,
            security: Mutex::new(None),
            others: Mutex::new(BTreeMap::new()),
            flags: Mutex::new(FrequencyFlags::default()),
        }
    }

    fn flags(&self) -> MutexGuard<'_, FrequencyFlags> {
        self.flags
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Tracks `kind` with `track` (`track(type, needsSync, needsListCache, notifyNeighbors)`).
    pub fn track(&self, kind: FrequencyType, track: Track) {
        let entry = TrackedFrequency {
            track,
            identity: None,
        };
        if kind == FrequencyType::Security {
            *self
                .security
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()) = Some(entry);
        } else {
            self.others
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .insert(kind, entry);
        }
    }

    /// The tracking flags registered for `kind`, or `None` if this component does not track `kind`.
    pub fn track_flags(&self, kind: FrequencyType) -> Option<Track> {
        self.with_entry(kind, |entry| entry.track)
    }

    /// Appends this tile's `FrequencyType::Security` sync trackers for `player`
    /// (`TileComponentFrequency.trackForMainContainer` security branch,
    /// `TileComponentFrequency.java:410-412`).
    pub fn track_security_for_player(
        self: &Arc<Self>,
        host: &dyn ServerHost,
        player: u128,
        plan: &mut MenuPlan,
        list: &mut TrackedList,
    ) {
        self.track_for_player::<mekanism_security::SecurityFrequency>(
            host,
            player,
            FrequencyType::Security,
            plan,
            list,
        );
    }

    /// Append this type's selected identity and supported lists to one opening's W39 payloads
    /// (`TileComponentFrequency.trackFrequencyForMainContainer`). Build a separate tracked list for
    /// each player: a private or trusted lookup is scoped to that opening's player UUID.
    pub fn track_for_player<F: Frequency>(
        self: &Arc<Self>,
        host: &dyn ServerHost,
        player: u128,
        kind: FrequencyType,
        plan: &mut MenuPlan,
        list: &mut TrackedList,
    ) {
        let Some(track) = self.with_entry(kind, |entry| entry.track) else {
            return;
        };
        if track.needs_sync {
            // Hydrate the currently selected frequency's lookup even when `needs_list_cache` is
            // false (e.g. security frequency sync) so broadcasts can read its cached owner name.
            if let Some(selected) = self.identity(kind) {
                let mode = from_security_mode_name(selected.security_mode());
                let lookup_owner = selected.owner_uuid().or(Some(player));
                with_manager(|manager| {
                    manager.lookup_for_frequency::<F>(host, kind, mode, lookup_owner);
                });
            }
            let component = Arc::clone(self);
            let name = if kind == FrequencyType::Security {
                "security_frequency"
            } else {
                "selected_frequency"
            };
            plan.track_payload_extra(
                list,
                name,
                SyncablePayload::create(
                    move || {
                        let identity = component.identity(kind)?;
                        // The selector shows the owner's saved name, which Java syncs with the
                        // frequency object. Query the owner's lookup first so another viewer
                        // inspecting a private/trusted frequency still sees the owner's name.
                        let mode = from_security_mode_name(identity.security_mode());
                        let owner_name = with_manager(|manager| {
                            let primary = identity.owner_uuid().or(Some(player));
                            let find_in = |who: Option<u128>| {
                                manager
                                    .frequencies::<F>(kind, who, mode)
                                    .into_iter()
                                    .find(|frequency| {
                                        frequency.base().identity() == Some(identity.clone())
                                    })
                                    .map(|frequency| frequency.base().owner_name().to_owned())
                            };
                            find_in(primary).or_else(|| {
                                if primary != Some(player) {
                                    find_in(Some(player))
                                } else {
                                    None
                                }
                            })
                        })
                        .flatten()
                        .filter(|name| !name.is_empty());
                        Some(FrequencyRow {
                            identity: TypedIdentity::new(kind, identity),
                            owner_name,
                        })
                    },
                    |_| {},
                ),
            );
        }
        if track.needs_list_cache {
            for (mode, name) in [
                (SecurityMode::Public, "public_frequencies"),
                (SecurityMode::Private, "private_frequencies"),
                (SecurityMode::Trusted, "trusted_frequencies"),
            ] {
                if !kind.controller_type().supports(mode) {
                    continue;
                }
                // Load the opener's saved lookup once. Broadcasts can then read it without a host.
                with_manager(|manager| {
                    manager.lookup_for_frequency::<F>(host, kind, mode, Some(player));
                });
                // Preserve the last good list if the frequency manager becomes unavailable so a
                // viewer never receives a fabricated empty list over its previous data.
                let last_good: Arc<Mutex<Option<Vec<FrequencyRow>>>> = Arc::new(Mutex::new(None));
                plan.track_payload_extra(
                    list,
                    name,
                    SyncablePayload::create(
                        move || {
                            if let Some(rows) = with_manager(|manager| {
                                manager
                                    .frequencies::<F>(kind, Some(player), mode)
                                    .into_iter()
                                    .filter_map(|frequency| FrequencyRow::of(kind, frequency))
                                    .collect::<Vec<_>>()
                            }) {
                                *last_good
                                    .lock()
                                    .unwrap_or_else(|poison| poison.into_inner()) =
                                    Some(rows.clone());
                                rows
                            } else {
                                last_good
                                    .lock()
                                    .unwrap_or_else(|poison| poison.into_inner())
                                    .clone()
                                    .unwrap_or_default()
                            }
                        },
                        |_| {},
                    ),
                );
            }
        }
    }

    /// Whether the tile tracks a frequency other than its security one (`hasCustomFrequencies`).
    pub fn has_custom_frequencies(&self) -> bool {
        !self
            .others
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .is_empty()
    }

    /// The non-security types this tile tracks (`getCustomFrequencies`).
    pub fn custom_frequencies(&self) -> Vec<FrequencyType> {
        self.others
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .keys()
            .copied()
            .collect()
    }

    /// The identity the tile has selected for `kind` (`getFrequency`).
    pub fn identity(&self, kind: FrequencyType) -> Option<FrequencyIdentity> {
        self.with_entry(kind, |tracked| tracked.identity.clone())
            .flatten()
    }

    /// Runs `f` on `kind`'s entry, if it has one.
    fn with_entry<R>(
        &self,
        kind: FrequencyType,
        f: impl FnOnce(&mut TrackedFrequency) -> R,
    ) -> Option<R> {
        if kind == FrequencyType::Security {
            let mut security = self
                .security
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            security.as_mut().map(f)
        } else {
            self.others
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .get_mut(&kind)
                .map(f)
        }
    }

    /// `setNeedsNotify`: remember that the tile must tell the world its frequency changed.
    fn set_needs_notify(&self, kind: FrequencyType) {
        let notify = self
            .with_entry(kind, |tracked| tracked.track.notify_neighbors)
            .unwrap_or(false);
        let mut flags = self.flags();
        if notify {
            flags.needs_notify = true;
        }
        flags.needs_save = true;
    }

    /// Selects `identity` (`setFrequencyFromData`), or does nothing when the tile does not track `kind`
    /// or has no player to select it for.
    pub fn set_frequency_from_data(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
        player: Option<u128>,
    ) {
        let Some(()) = self.with_entry(kind, |_| ()) else {
            return;
        };
        if player.is_none() {
            return;
        }
        if let Some(used) = self.binding.select(host, kind, identity, player) {
            let changed = self.with_entry(kind, |tracked| {
                let changed = tracked.identity.as_ref() != Some(&used);
                tracked.identity = Some(used);
                changed
            });
            if changed == Some(true) {
                self.set_needs_notify(kind);
            }
        }
    }

    /// Releases `kind`'s frequency (`unsetFrequency`).
    pub fn unset_frequency(&self, host: &mut dyn ServerHost, kind: FrequencyType) {
        let Some(identity) = self.identity(kind) else {
            return;
        };
        self.binding.deactivate(host, kind, &identity);
        self.with_entry(kind, |tracked| tracked.identity = None);
        self.set_needs_notify(kind);
    }

    /// Deletes `identity`'s frequency from its lookup (`removeFrequencyFromData`).
    pub fn remove_frequency_from_data(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
        player: Option<u128>,
    ) {
        if self.binding.remove(host, kind, identity, player)
            && self.with_entry(kind, |_| ()).is_some()
        {
            self.set_needs_notify(kind);
        }
    }

    /// `TileComponentFrequency.tickServer`: every five ticks (offset per tile) re-check the tracked
    /// frequencies, then act on a pending notify and a pending save.
    pub fn tick_server(&self, host: &mut dyn ServerHost, game_time: i64) {
        if game_time.rem_euclid(5) == i64::from(self.tick_offset) {
            let security = self.identity(FrequencyType::Security);
            if let Some(identity) = security {
                self.refresh(host, FrequencyType::Security, &identity);
            }
            let kinds = self.custom_frequencies();
            for kind in kinds {
                if let Some(identity) = self.identity(kind) {
                    self.refresh(host, kind, &identity);
                }
            }
        }
        let flags = std::mem::take(&mut *self.flags());
        if flags.needs_notify {
            self.host.invalidate_capabilities_full();
            if let Some((level, tile)) = self.binding.placed_tile()
                && let Some(pos) = tile.position(host)
                && let Err(error) =
                    mekanism_util::world::notify_loaded_neighbors_of_tile_change(host, level, pos)
            {
                log::error!("Failed to notify frequency neighbours at {pos:?}: {error:?}");
            }
        }
        if flags.needs_save {
            // The whole tile is marked dirty: a frequency change may change what a comparator reads.
            self.host.mark_for_save();
        }
    }

    /// `updateFrequency` for one tracked frequency.
    fn refresh(
        &self,
        host: &mut dyn ServerHost,
        kind: FrequencyType,
        identity: &FrequencyIdentity,
    ) {
        match self.binding.refresh(host, kind, identity) {
            Some(current) => {
                let changed = self.with_entry(kind, |tracked| {
                    let changed = tracked.identity.as_ref() != Some(&current);
                    tracked.identity = Some(current);
                    changed
                });
                if changed == Some(true) {
                    self.set_needs_notify(kind);
                }
            }
            None => {
                self.with_entry(kind, |tracked| tracked.identity = None);
                self.set_needs_notify(kind);
            }
        }
    }

    /// `invalidate`: release every frequency the tile holds.
    pub fn invalidate(&self, host: &mut dyn ServerHost) {
        if let Some(identity) = self.identity(FrequencyType::Security) {
            self.binding
                .deactivate(host, FrequencyType::Security, &identity);
        }
        let kinds = self.custom_frequencies();
        for kind in kinds {
            if let Some(identity) = self.identity(kind) {
                self.binding.deactivate(host, kind, &identity);
            }
        }
    }

    /// `readConfiguredFrequencies`: apply the identities a config card carries, for `player`.
    ///
    /// A public identity, or one the player owns, is selected; anything else (and a missing entry)
    /// unselects the type.
    pub fn read_configured_frequencies(
        &self,
        host: &mut dyn ServerHost,
        tag: &Compound,
        player: u128,
    ) {
        if !self.has_custom_frequencies() {
            return;
        }
        let Some(Tag::Compound(child)) = tag.get(&JavaString::from(
            serialization_constants::COMPONENT_FREQUENCY,
        )) else {
            return;
        };
        for kind in self.custom_frequencies() {
            if kind == FrequencyType::Security {
                continue;
            }
            let identity = child
                .get(&JavaString::from(kind.name()))
                .and_then(FrequencyIdentity::from_tag);
            match identity {
                Some(identity)
                    if identity.security_mode() == SecurityModeName::Public
                        || identity.owner_uuid() == Some(player) =>
                {
                    self.set_frequency_from_data(host, kind, &identity, identity.owner_uuid());
                }
                _ => self.unset_frequency(host, kind),
            }
        }
    }

    /// `writeConfiguredFrequencies`: the identities a config card carries, never the security one.
    pub fn write_configured_frequencies(&self, tag: &mut Compound) {
        let mut child = Compound::new();
        for kind in self.custom_frequencies() {
            if kind == FrequencyType::Security {
                continue;
            }
            if let Some(identity) = self.identity(kind) {
                child.insert(JavaString::from(kind.name()), identity.to_tag());
            }
        }
        if !child.is_empty() {
            tag.insert(
                JavaString::from(serialization_constants::COMPONENT_FREQUENCY),
                Tag::Compound(child),
            );
        }
    }

    /// `deserialize`: every tracked type's saved identity.
    ///
    /// Java's `type.create(identity)` builds a detached frequency that the next tick validates and
    /// updates against the manager; the port keeps the identity, and [`refresh`](Self::refresh) does
    /// the same on the same five-tick boundary.
    pub fn deserialize(&self, tag: &Compound) {
        let kinds = {
            let mut kinds = self.custom_frequencies();
            kinds.push(FrequencyType::Security);
            kinds
        };
        for kind in kinds {
            let Some(identity) = tag
                .get(&JavaString::from(kind.name()))
                .and_then(FrequencyIdentity::from_tag)
            else {
                continue;
            };
            self.with_entry(kind, |tracked| tracked.identity = Some(identity));
        }
    }

    /// `serialize`: every selected type's identity, under the type's name.
    pub fn serialize(&self, tag: &mut Compound) {
        let mut kinds = self.custom_frequencies();
        kinds.push(FrequencyType::Security);
        for kind in kinds {
            if let Some(identity) = self.identity(kind) {
                tag.insert(JavaString::from(kind.name()), identity.to_tag());
            }
        }
    }
}

impl TileComponent for TileComponentFrequency {
    fn component_key(&self) -> &str {
        serialization_constants::COMPONENT_FREQUENCY
    }

    fn save(&self, tag: &mut Compound) {
        self.serialize(tag);
    }

    fn load_tag(&mut self, tag: &Compound) {
        self.deserialize(tag);
    }
}

/// The identity a security frequency has for an owner (`new FrequencyIdentity(ownerUUID,
/// SecurityMode.PUBLIC, ownerUUID)`).
pub fn security_identity(owner: u128) -> FrequencyIdentity {
    FrequencyIdentity::uuid(owner, SecurityModeName::Public)
}

/// The key a security identity stores under (`FrequencyTypes.SECURITY`'s `IdentitySerializer.UUID`).
pub fn security_key(owner: u128) -> Option<FrequencyKey> {
    FrequencyKey::of_identity(IdentitySerializer::Uuid, &security_identity(owner))
}

/// The security mode an identity names, as a [`SecurityMode`].
pub fn identity_mode(identity: &FrequencyIdentity) -> SecurityMode {
    mekanism_security::frequency::identity::from_security_mode_name(identity.security_mode())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::host::DetachedHost;
    use crate::menu_data::MenuShape;
    use mekanism_security::SecurityFrequency;
    use mekanism_security::frequency::manager;
    use mod_api::prelude::BlockEntitiesHost;
    use mod_api::testing::FakeHost;
    use mod_api::wire::Reader;

    use mekanism_test_host::TestHost;

    static MANAGER_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn an_accepted_change_notifies_once_on_tick() {
        let _guard = MANAGER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        // TileComponentFrequency.java:75–90 consumes one pending tile change.
        let mut host = FakeHost::new();
        host.join(7, 1).name = "Owner".to_owned();
        manager::server_load(&host);
        let pos = [3, 64, -7];
        let level = host.level.level();
        host.level.block_entity(pos);
        let tile = host.block_entity(level, pos).unwrap();
        let binding = ManagerBinding::<SecurityFrequency>::new(Arc::new(|| Some(7)));
        binding.set_place(level, tile);
        let component = TileComponentFrequency::new(Arc::new(DetachedHost::default()), binding);
        component.track(FrequencyType::Security, Track::new(false, false, true));
        component.set_frequency_from_data(
            &mut host,
            FrequencyType::Security,
            &security_identity(7),
            Some(7),
        );
        let mut updates = TestHost::from(host);
        let tick = i64::from(component.tick_offset);
        component.tick_server(&mut updates, tick);
        assert_eq!(updates.notices.as_slice(), &[(level, pos)]);
        component.tick_server(&mut updates, tick + 1);
        assert_eq!(updates.notices.as_slice(), &[(level, pos)]);
        manager::reset();
    }

    /// `TileComponentFrequency.java:410-426`: tracking `Security` with `needs_sync = true` and
    /// `needs_list_cache = false` hydrates the owner's lookup and resolves the saved owner name
    /// even when a second viewer opens the menu; an unchanged selection emits no delta.
    #[test]
    fn security_sync_without_list_cache_resolves_owner_name_and_suppresses_unchanged() {
        let _guard = MANAGER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut host = FakeHost::new();
        host.join(7, 1).name = "OwnerSeven".to_owned();
        host.join(9, 2).name = "ViewerNine".to_owned();
        manager::server_load(&host);
        let pos = [4, 64, -7];
        let level = host.level.level();
        host.level.block_entity(pos);
        let tile = host.block_entity(level, pos).unwrap();
        let binding = ManagerBinding::<SecurityFrequency>::new(Arc::new(|| Some(7)));
        binding.set_place(level, tile);
        let component = Arc::new(TileComponentFrequency::new(
            Arc::new(DetachedHost::default()),
            binding,
        ));
        component.track(FrequencyType::Security, Track::new(true, false, false));
        assert_eq!(
            component.track_flags(FrequencyType::Security),
            Some(Track::new(true, false, false))
        );
        component.set_frequency_from_data(
            &mut host,
            FrequencyType::Security,
            &security_identity(7),
            Some(7),
        );

        let mut plan = MenuPlan::of(&MenuShape::default());
        let mut list = TrackedList::new();
        // Viewer 9 inspects owner 7's tile.
        component.track_security_for_player(&host, 9, &mut plan, &mut list);
        let initial = list.take_all();
        assert_eq!(initial.payloads.len(), 1);
        let row = Reader::new(&initial.payloads[0].1)
            .take::<Option<FrequencyRow>>()
            .unwrap()
            .expect("security frequency row");
        assert_eq!(row.owner_name.as_deref(), Some("OwnerSeven"));
        assert!(
            list.take_dirty().payloads.is_empty(),
            "unchanged selection emits no update"
        );
        manager::reset();
    }

    /// When the frequency manager becomes unavailable (e.g. during teardown), the list tracker
    /// preserves the last good list and emits no empty-list overwrite.
    #[test]
    fn unavailable_manager_preserves_last_good_frequency_list_without_emitting_empty() {
        let _guard = MANAGER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut host = FakeHost::new();
        host.join(7, 1).name = "OwnerSeven".to_owned();
        manager::server_load(&host);
        let pos = [5, 64, -7];
        let level = host.level.level();
        host.level.block_entity(pos);
        let tile = host.block_entity(level, pos).unwrap();
        let binding = ManagerBinding::<SecurityFrequency>::new(Arc::new(|| Some(7)));
        binding.set_place(level, tile);
        let component = Arc::new(TileComponentFrequency::new(
            Arc::new(DetachedHost::default()),
            binding,
        ));
        component.track(FrequencyType::Security, Track::new(false, true, false));
        component.set_frequency_from_data(
            &mut host,
            FrequencyType::Security,
            &security_identity(7),
            Some(7),
        );

        let mut plan = MenuPlan::of(&MenuShape::default());
        let mut list = TrackedList::new();
        component.track_security_for_player(&host, 7, &mut plan, &mut list);
        let initial = list.take_all();
        assert_eq!(initial.payloads.len(), 1);
        let rows = Reader::new(&initial.payloads[0].1)
            .take::<Vec<FrequencyRow>>()
            .unwrap();
        assert_eq!(rows.len(), 1);

        // Manager goes away: dirty check must emit nothing, and full replay keeps the last good row.
        manager::reset();
        assert!(
            list.take_dirty().payloads.is_empty(),
            "unavailable manager must not overwrite last good list with empty"
        );
        let replayed = list.take_all();
        let replayed_rows = Reader::new(&replayed.payloads[0].1)
            .take::<Vec<FrequencyRow>>()
            .unwrap();
        assert_eq!(replayed_rows, rows);
    }
}
