// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One frequency type's lookups (`mekanism.common.lib.frequency.FrequencyController`).
//!
//! A controller owns the public lookup a `PUBLIC_ONLY` or `PUBLIC_PRIVATE_TRUSTED` type has, plus
//! one private and one trusted lookup per owner, created on first use from that owner's file
//! (`FrequencyControllerManager#createLookup`). A type that does not support a security mode has
//! no lookup for it, and asking for one is refused — Mekanism logs and returns `null` there, and
//! so does this.

use super::lookup::FrequencyLookup;
use super::store;
use super::{ControllerType, Frequency, FrequencyType};
use mekanism_api::security::SecurityMode;
use mod_api::ServerHost;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The public, private and trusted lookups of one frequency type (`FrequencyController`).
pub struct FrequencyController<F> {
    frequency_type: FrequencyType,
    public: Option<FrequencyLookup<F>>,
    private: BTreeMap<u128, FrequencyLookup<F>>,
    trusted: BTreeMap<u128, FrequencyLookup<F>>,
    root: Option<PathBuf>,
}

impl<F: Frequency> FrequencyController<F> {
    /// Creates the controller a type needs, loading the public lookup's file if it has one
    /// (`FrequencyController#create`).
    pub fn create(
        frequency_type: FrequencyType,
        root: Option<PathBuf>,
        host: &dyn ServerHost,
    ) -> Self {
        let controller_type = frequency_type.controller_type();
        let public = controller_type.supports_public().then(|| {
            Self::load(
                root.as_deref(),
                frequency_type,
                None,
                SecurityMode::Public,
                host,
            )
        });
        Self {
            frequency_type,
            public,
            private: BTreeMap::new(),
            trusted: BTreeMap::new(),
            root,
        }
    }

    /// The type this controller serves.
    pub const fn frequency_type(&self) -> FrequencyType {
        self.frequency_type
    }

    /// The controller type it was built for (`frequency_type.controller_type()`).
    pub const fn controller_type(&self) -> ControllerType {
        self.frequency_type.controller_type()
    }

    /// The world's public lookup (`FrequencyController#getPublicLookup`); `None` for a type that
    /// has no public frequencies.
    pub fn public_lookup(&self) -> Option<&FrequencyLookup<F>> {
        if !self.controller_type().supports_public() {
            log::error!(
                "mekanism: attempted to access the public frequency lookup of {}",
                self.frequency_type.name()
            );
            return None;
        }
        self.public.as_ref()
    }

    /// The world's public lookup, to write.
    pub fn public_lookup_mut(&mut self) -> Option<&mut FrequencyLookup<F>> {
        if !self.controller_type().supports_public() {
            log::error!(
                "mekanism: attempted to access the public frequency lookup of {}",
                self.frequency_type.name()
            );
            return None;
        }
        self.public.as_mut()
    }

    /// `owner`'s private lookup, loaded on first use
    /// (`FrequencyController#getPrivateLookup`).
    pub fn private_lookup(
        &mut self,
        host: &dyn ServerHost,
        owner: Option<u128>,
    ) -> Option<&mut FrequencyLookup<F>> {
        Self::owner_lookup(
            host,
            self.root.as_deref(),
            self.frequency_type,
            SecurityMode::Private,
            owner,
            &mut self.private,
        )
    }

    /// `owner`'s trusted lookup, loaded on first use
    /// (`FrequencyController#getTrustedLookup`).
    pub fn trusted_lookup(
        &mut self,
        host: &dyn ServerHost,
        owner: Option<u128>,
    ) -> Option<&mut FrequencyLookup<F>> {
        Self::owner_lookup(
            host,
            self.root.as_deref(),
            self.frequency_type,
            SecurityMode::Trusted,
            owner,
            &mut self.trusted,
        )
    }

    /// Every owner's trusted lookup, in owner order (`FrequencyController#getTrustedLookups`).
    pub fn trusted_lookups(&self) -> impl Iterator<Item = &FrequencyLookup<F>> {
        self.trusted.values()
    }

    /// `owner`'s private lookup if it is already loaded, without loading it.
    pub fn private_lookup_of(&self, owner: Option<u128>) -> Option<&FrequencyLookup<F>> {
        self.private.get(&owner?)
    }

    /// `owner`'s trusted lookup if it is already loaded, without loading it.
    pub fn trusted_lookup_of(&self, owner: Option<u128>) -> Option<&FrequencyLookup<F>> {
        self.trusted.get(&owner?)
    }

    /// Forgets every per-owner lookup, keeping the public one
    /// (`FrequencyController#clear`).
    pub fn clear(&mut self) {
        self.private.clear();
        self.trusted.clear();
    }

    /// Every lookup this controller holds, for saving and ticking.
    pub(crate) fn lookups_mut(&mut self) -> Vec<&mut FrequencyLookup<F>> {
        let mut lookups = Vec::new();
        if let Some(public) = self.public.as_mut() {
            lookups.push(public);
        }
        lookups.extend(self.private.values_mut());
        lookups.extend(self.trusted.values_mut());
        lookups
    }

    fn owner_lookup<'a>(
        host: &dyn ServerHost,
        root: Option<&Path>,
        frequency_type: FrequencyType,
        security_mode: SecurityMode,
        owner: Option<u128>,
        lookups: &'a mut BTreeMap<u128, FrequencyLookup<F>>,
    ) -> Option<&'a mut FrequencyLookup<F>> {
        if !frequency_type.controller_type().supports(security_mode) {
            log::error!(
                "mekanism: attempted to access the {} frequency lookup of {}",
                security_mode.serialized_name(),
                frequency_type.name()
            );
            return None;
        }
        let Some(owner) = owner else {
            log::error!(
                "mekanism: attempted to access the {} frequency lookup of {} with no owner",
                security_mode.serialized_name(),
                frequency_type.name()
            );
            return None;
        };
        Some(
            lookups.entry(owner).or_insert_with(|| {
                Self::load(root, frequency_type, Some(owner), security_mode, host)
            }),
        )
    }

    fn load(
        root: Option<&Path>,
        frequency_type: FrequencyType,
        owner: Option<u128>,
        security_mode: SecurityMode,
        host: &dyn ServerHost,
    ) -> FrequencyLookup<F> {
        match root {
            Some(root) => store::load_lookup(host, root, frequency_type, owner, security_mode),
            // No world folder (a client, or a test with no store): a lookup that is never saved.
            None => FrequencyLookup::new(frequency_type, owner, security_mode),
        }
    }
}

impl<F: Frequency> std::fmt::Debug for FrequencyController<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrequencyController")
            .field("frequency_type", &self.frequency_type)
            .field(
                "public",
                &self
                    .public
                    .as_ref()
                    .map(|lookup| lookup.frequencies().len()),
            )
            .field("private_owners", &self.private.keys().collect::<Vec<_>>())
            .field("trusted_owners", &self.trusted.keys().collect::<Vec<_>>())
            .finish()
    }
}
