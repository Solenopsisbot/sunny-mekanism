// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Frequencies carried by items (`mekanism.common.lib.frequency.IFrequencyItem`).
//!
//! A teleporter, an entangloporter and a portable QIO dashboard keep their frequency in an item
//! component (`mekanism:{teleporter,inventory,qio}_frequency`). When such an item changes hands,
//! the component can name a trusted frequency its new owner cannot reach any more, and
//! Mekanism clears it before opening the item's screen
//! (`FrequencyAware#pruneInvalidTrusted`).

use super::identity::from_security_mode_name;
use super::manager::with_manager;
use super::{Frequency, FrequencyKey, FrequencyManager, FrequencyType, TypedIdentity};
use mekanism_api::security::SecurityMode;
use mekanism_components::data::{FrequencyAware, FrequencyAwareComponent};
use mekanism_components::registry::descriptors;
use mod_api::{
    Component, ComponentId, HostTransaction, ItemPlace, ItemResource, ServerHost,
    TransactionContext,
};

/// An item that keeps a frequency (`IFrequencyItem`).
pub trait FrequencyItem {
    /// The frequency type the item's component holds (`IFrequencyItem#getFrequencyType`).
    fn frequency_type(&self) -> FrequencyType;

    /// Clears a trusted frequency the item's owner can no longer reach
    /// (`IFrequencyItem#pruneInvalidTrusted`), inside `tx`.
    ///
    /// The item is left alone when it carries no frequency, when the frequency is public or
    /// private, when the owner still reaches it, and when the frequency's owner has no security
    /// settings at all — Mekanism treats a missing security frequency as "do not prune".
    ///
    /// Mekanism reads the mode and owner from the component's resolved frequency
    /// (`FrequencyAware#frequency`); the port reads them from the identity the component carries,
    /// which is the same pair the frequency was created with. A QIO dashboard also loses its
    /// colour, as `IColoredItem`'s does upstream.
    fn prune_invalid_trusted(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        place: &ItemPlace,
    ) {
        prune_invalid_trusted(self.frequency_type(), host, tx, place);
    }
}

/// Clears `kind`'s frequency from the item at `place` when it is a trusted frequency its owner can
/// no longer reach (`FrequencyAware#pruneInvalidTrusted`).
pub fn prune_invalid_trusted(
    kind: FrequencyType,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    place: &ItemPlace,
) {
    let Some(component) = frequency_component(kind) else {
        return;
    };
    let Some(resource) = place.resource(host) else {
        return;
    };
    let Some(aware) = resource.as_stack().get(&component) else {
        return;
    };
    let Some(identity) = aware.identity else {
        return;
    };
    if from_security_mode_name(identity.security_mode()) != SecurityMode::Trusted {
        return;
    }
    let Some(frequency_owner) = identity.owner_uuid() else {
        return;
    };
    let Some(item_owner) = resource.as_stack().get(&descriptors::OWNER) else {
        return;
    };
    if item_owner == frequency_owner {
        return;
    }
    // A missing security frequency is treated as "keep", as upstream does.
    let reachable = with_manager(|manager| {
        manager
            .security_frequency(frequency_owner)
            .is_none_or(|security| security.is_trusted(item_owner))
    })
    .unwrap_or(true);
    if reachable {
        return;
    }
    let mut pruned = resource.without_component(host, &component_id(component.id()));
    if kind == FrequencyType::Qio {
        pruned = pruned.without_component(host, &component_id(descriptors::COLOR.id()));
    }
    let amount = place.amount(host);
    if let Err(error) = place.exchange(host, tx, &pruned, amount) {
        log::error!("mekanism: could not prune a frequency from a held item: {error:?}");
    }
}

/// Replace the held item's frequency, or remove a network owned by the sender
/// (`PacketSetItemFrequency.updateFrequency`, `FrequencyAware.create`).
/// The caller checks the item type and item access before entering the manager.
pub fn update_item_frequency<F: Frequency>(
    manager: &mut FrequencyManager,
    host: &mut dyn ServerHost,
    place: &ItemPlace,
    data: &TypedIdentity,
    player: u128,
    set: bool,
) -> Result<(), String> {
    let Some(component) = frequency_component(data.kind) else {
        return Ok(());
    };
    let Some(resource) = place.resource(host) else {
        return Ok(());
    };
    let Some(key) = FrequencyKey::of_identity(data.serializer(), &data.identity) else {
        return Ok(());
    };
    let id = component_id(component.id());
    if !set {
        let owner = data.identity.owner_uuid().unwrap_or(player);
        let Some(lookup) =
            manager.lookup_for_identity::<F>(host, data.kind, &data.identity, Some(owner))
        else {
            return Ok(());
        };
        if lookup
            .get(&key)
            .is_some_and(|frequency| frequency.base().owner_matches(player))
        {
            if resource
                .as_stack()
                .get(&component)
                .and_then(|aware| aware.identity)
                .as_ref()
                == Some(&data.identity)
            {
                let cleared = resource.without_component(host, &id);
                exchange_item(host, place, &cleared)?;
            }
            lookup.remove(&key, player, host);
        }
        return Ok(());
    }

    // An accessible public or trusted network keeps its actual owner. A missing network
    // (including one missing from a trusted owner's lookup) is created in the sender's scope.
    let bind = |host: &mut dyn ServerHost, frequency: &F| {
        let identity = frequency
            .base()
            .identity()
            .ok_or("frequency has no identity")?;
        let replacement = resource
            .with_component(
                host,
                &id,
                component.encode(FrequencyAware::from_identity(identity)),
            )
            .map_err(|error| format!("frequency component: {error:?}"))?;
        exchange_item(host, place, &replacement)
    };
    if let Some(frequency) = manager.frequency::<F>(host, data.kind, &data.identity, Some(player)) {
        return bind(host, frequency);
    }
    let Some(lookup) =
        manager.lookup_for_identity::<F>(host, data.kind, &data.identity, Some(player))
    else {
        return Ok(());
    };
    if let Some(frequency) = lookup.get(&key) {
        return bind(host, frequency);
    }
    let Some(fresh) = F::create(
        host,
        &key,
        Some(player),
        from_security_mode_name(data.identity.security_mode()),
    ) else {
        return Ok(());
    };
    bind(host, &fresh)?;
    lookup.add_frequency(fresh);
    Ok(())
}

fn exchange_item(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
    replacement: &ItemResource,
) -> Result<(), String> {
    host.transaction(|host, tx| {
        let amount = place.amount(host);
        let changed = place
            .exchange(host, tx, replacement, amount)
            .map_err(|error| format!("frequency item exchange: {error:?}"))?;
        if amount > 0 && changed == amount {
            Ok(())
        } else {
            Err(String::from("incomplete frequency item exchange"))
        }
    })
    .map_err(|error| format!("frequency item transaction: {error:?}"))
}

/// The item component a frequency type stores its identity in
/// (`MekanismDataComponents#getFrequencyComponent`), `None` for the security type, which no item
/// carries.
pub fn frequency_component(kind: FrequencyType) -> Option<FrequencyAwareComponent> {
    match kind {
        FrequencyType::Teleporter => Some(descriptors::TELEPORTER_FREQUENCY),
        FrequencyType::Inventory => Some(descriptors::INVENTORY_FREQUENCY),
        FrequencyType::Qio => Some(descriptors::QIO_FREQUENCY),
        FrequencyType::Security => None,
    }
}

/// A registered component id, for `ItemResource::without_component`. The ids here are Mekanism's
/// own registered ones, so they always parse.
fn component_id(id: &str) -> ComponentId {
    ComponentId::new(id).expect("a registered component id is a namespaced identifier")
}

/// Reads the frequency identity an item carries (`ItemStack#get` on the type's component).
pub fn item_identity(
    host: &mut dyn ServerHost,
    kind: FrequencyType,
    place: &ItemPlace,
) -> Option<FrequencyAware<()>> {
    let component = frequency_component(kind)?;
    let resource = place.resource(host)?;
    resource.as_stack().get(&component)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_name_keyed_types_have_item_components() {
        // MekanismDataComponents.getFrequencyComponent: teleporter, inventory and qio.
        assert!(frequency_component(FrequencyType::Teleporter).is_some());
        assert!(frequency_component(FrequencyType::Inventory).is_some());
        assert!(frequency_component(FrequencyType::Qio).is_some());
        // A security frequency is never carried by an item.
        assert!(frequency_component(FrequencyType::Security).is_none());

        assert_eq!(
            frequency_component(FrequencyType::Teleporter).unwrap().id(),
            "mekanism:teleporter_frequency"
        );
        assert_eq!(
            frequency_component(FrequencyType::Inventory).unwrap().id(),
            "mekanism:inventory_frequency"
        );
        assert_eq!(
            frequency_component(FrequencyType::Qio).unwrap().id(),
            "mekanism:qio_frequency"
        );
    }

    #[test]
    fn replacing_a_held_selection_uses_the_resolved_owner() {
        // FrequencyAware.java:128–148 and PacketSetItemFrequency.java:53–66.
        use crate::frequency::FrequencyIdentity;
        use crate::security::SecurityFrequency;
        use crate::test_support::Counted;
        use mekanism_components::data::SecurityModeName;
        use mod_api::{Identifier, ItemStack, prelude::ItemsHost, testing::FakeHost};

        let mut host = FakeHost::new();
        let id = Identifier::parse("mekanism:portable_qio_dashboard").unwrap();
        host.registries.resolve_items([id.clone()]).unwrap();
        let dashboard = host.item_key(&id).unwrap();
        host.join(9, 1).slots.insert(0, ItemStack::of(dashboard));
        let place = ItemPlace::PlayerSlot { player: 9, slot: 0 };
        let kind = FrequencyType::Qio;
        let mut manager = FrequencyManager::new(None, &host);
        manager.ensure::<Counted>(kind, &host);
        let mut security = SecurityFrequency::new(7, SecurityMode::Public);
        security.add_trusted(9, "guest");
        manager
            .lookup_for_frequency::<SecurityFrequency>(
                &host,
                FrequencyType::Security,
                SecurityMode::Public,
                Some(7),
            )
            .unwrap()
            .add_frequency(security);
        let shared = TypedIdentity::new(
            kind,
            FrequencyIdentity::named("storage", SecurityModeName::Trusted, Some(7)).unwrap(),
        );
        manager
            .lookup_for_identity::<Counted>(&host, kind, &shared.identity, Some(7))
            .unwrap()
            .get_or_create(&host, &shared.identity, Some(7))
            .unwrap()
            .value = 42;
        let private = TypedIdentity::new(
            kind,
            FrequencyIdentity::named("storage", SecurityModeName::Private, Some(7)).unwrap(),
        );
        update_item_frequency::<Counted>(&mut manager, &mut host, &place, &private, 9, true)
            .unwrap();
        let own = item_identity(&mut host, kind, &place)
            .unwrap()
            .identity
            .unwrap();
        assert_eq!(
            own,
            FrequencyIdentity::named("storage", SecurityModeName::Private, Some(9)).unwrap()
        );
        update_item_frequency::<Counted>(&mut manager, &mut host, &place, &shared, 9, true)
            .unwrap();
        assert_eq!(
            item_identity(&mut host, kind, &place)
                .unwrap()
                .identity
                .as_ref(),
            Some(&shared.identity)
        );
        // Removing another entry cannot clear the stack, and a guest cannot remove its owner's network.
        for data in [&TypedIdentity::new(kind, own), &shared] {
            update_item_frequency::<Counted>(&mut manager, &mut host, &place, data, 9, false)
                .unwrap();
            assert_eq!(
                item_identity(&mut host, kind, &place)
                    .unwrap()
                    .identity
                    .as_ref(),
                Some(&shared.identity)
            );
        }
        assert_eq!(
            manager
                .frequency::<Counted>(&host, kind, &shared.identity, Some(9))
                .unwrap()
                .value,
            42
        );
        update_item_frequency::<Counted>(&mut manager, &mut host, &place, &shared, 7, false)
            .unwrap();
        assert!(item_identity(&mut host, kind, &place).is_none());
        assert!(
            manager
                .frequency::<Counted>(&host, kind, &shared.identity, Some(7))
                .is_none()
        );
    }

    /// A stand-in item type, to exercise the trait's default through it.
    struct TeleporterItem;

    impl FrequencyItem for TeleporterItem {
        fn frequency_type(&self) -> FrequencyType {
            FrequencyType::Teleporter
        }
    }

    #[test]
    fn a_frequency_item_names_its_type() {
        assert_eq!(TeleporterItem.frequency_type(), FrequencyType::Teleporter);
    }
}
