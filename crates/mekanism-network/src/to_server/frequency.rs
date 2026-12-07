// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The three frequency payloads: choosing a frequency for an item or a machine, and stepping a
//! frequency's colour.
//!
//! Every one of them carries [`TypedIdentity`]: the frequency type's id and then that type's own
//! identity codec (`IdentitySerializer.{NAME,UUID}`), which is the dispatch
//! `FrequencyType.STREAM_CODEC.dispatch(...)`.

use crate::utils;
use mekanism_api::IncrementalEnum;
use mekanism_api::security::{SecurityMode, TypedSecurityUtils};
use mekanism_api::text::EnumColor;
#[cfg(test)]
use mekanism_components::data::SecurityModeName;
use mekanism_qio::{driver::QioKind, frequency::QioFrequency};
use mekanism_security::frequency::item::update_item_frequency;
use mekanism_security::frequency::manager::with_manager;
use mekanism_security::frequency::{FrequencyIdentity, FrequencyManager};
use mekanism_security::security::item::ItemSecurityUtils;
use mekanism_security::{Frequency, FrequencyKey, FrequencyType};
use mekanism_tile::gui_interaction;
use mekanism_util::item_access::player_hand_access;
use std::sync::OnceLock;

use mod_api::{
    BlockPos, Hand, IPayloadContext, ItemPlace, PayloadId, PayloadRegistrar, ServerHost,
};

pub use mekanism_security::frequency::{NamedIdentity, TypedIdentity};

/// Set or clear the frequency a held item uses (`PacketSetItemFrequency`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct SetItemFrequency {
    /// Whether to set the frequency (`true`) or remove it (`false`) (`set`).
    pub set: bool,
    /// The frequency (`data`).
    pub data: TypedIdentity,
    /// The hand holding the item (`currentHand`).
    pub current_hand: Hand,
}

/// The payload's channel (`PacketSetItemFrequency.TYPE`).
pub const SET_ITEM_FREQUENCY_ID: &str = "mekanism:set_item_frequency";

/// Set or clear the frequency a machine uses (`PacketSetTileFrequency`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct SetTileFrequency {
    /// Whether to set the frequency (`true`) or remove it (`false`) (`set`).
    pub set: bool,
    /// The frequency (`data`).
    pub data: TypedIdentity,
    /// The machine's position (`pos`).
    pub pos: BlockPos,
}

/// The payload's channel (`PacketSetTileFrequency.TYPE`).
pub const SET_TILE_FREQUENCY_ID: &str = "mekanism:set_tile_frequency";

/// Step a frequency's colour (`PacketSetFrequencyColor`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct SetFrequencyColor {
    /// Whether to step forward, `false` to step back (`next`).
    pub next: bool,
    /// The frequency (`data`).
    pub data: TypedIdentity,
}

/// The payload's channel (`PacketSetFrequencyColor.TYPE`).
pub const SET_FREQUENCY_COLOR_ID: &str = "mekanism:set_frequency_color";

payload_token!(
    SET_ITEM_FREQUENCY_CHANNEL,
    set_item_frequency_channel,
    SetItemFrequency,
    ToServer
);
payload_token!(
    SET_TILE_FREQUENCY_CHANNEL,
    set_tile_frequency_channel,
    SetTileFrequency,
    ToServer
);
payload_token!(
    SET_FREQUENCY_COLOR_CHANNEL,
    set_frequency_color_channel,
    SetFrequencyColor,
    ToServer
);

/// Registers the three frequency payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_server_typed::<SetItemFrequency>(
        PayloadId(SET_ITEM_FREQUENCY_ID.to_owned()),
        |value, context| handle_set_item_frequency(context, value),
    );
    install_once!(SET_ITEM_FREQUENCY_CHANNEL, channel);
    let channel = view.play_to_server_typed::<SetTileFrequency>(
        PayloadId(SET_TILE_FREQUENCY_ID.to_owned()),
        |value, context| handle_set_tile_frequency(context, value),
    );
    install_once!(SET_TILE_FREQUENCY_CHANNEL, channel);
    let channel = view.play_to_server_typed::<SetFrequencyColor>(
        PayloadId(SET_FREQUENCY_COLOR_ID.to_owned()),
        |value, context| handle_set_frequency_color(context, value),
    );
    install_once!(SET_FREQUENCY_COLOR_CHANNEL, channel);
}

type ItemAction = fn(
    &mut FrequencyManager,
    &mut dyn ServerHost,
    &ItemPlace,
    &TypedIdentity,
    u128,
    bool,
) -> Result<(), String>;
type ColorAction =
    dyn Fn(&mut FrequencyManager, &dyn ServerHost, &TypedIdentity, u128, bool) + Send + Sync;

struct TeleportActions {
    teleporter: ItemAction,
    inventory: ItemAction,
    color: Box<ColorAction>,
}

static TELEPORT: OnceLock<TeleportActions> = OnceLock::new();

/// Install the item and colour operations for the concrete frequencies in the teleporter crate.
/// Startup supplies the teleporter's colour accessors. Both packet directions are handled here.
pub fn install_teleport_frequency_actions<T: Frequency, I: Frequency>(
    get: fn(&T) -> EnumColor,
    set: fn(&mut T, EnumColor),
) {
    TELEPORT.get_or_init(|| TeleportActions {
        teleporter: update_item_frequency::<T>,
        inventory: update_item_frequency::<I>,
        color: Box::new(move |manager, host, data, player, next| {
            step_color(manager, host, data, player, next, get, set);
        }),
    });
}

/// The concrete items registered as `IFrequencyItem` in MekanismItems and MekanismBlocks.
fn item_kind(id: &str) -> Option<FrequencyType> {
    match id {
        "mekanism:portable_teleporter" | "mekanism:teleporter" => Some(FrequencyType::Teleporter),
        "mekanism:quantum_entangloporter" => Some(FrequencyType::Inventory),
        "mekanism:portable_qio_dashboard" => Some(FrequencyType::Qio),
        _ => QioKind::of(id).map(|_| FrequencyType::Qio),
    }
}

/// `PacketSetItemFrequency#handle`: resolve the sender's actual hand and check item access.
fn handle_set_item_frequency(
    context: &mut dyn IPayloadContext,
    value: SetItemFrequency,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("set_item_frequency outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("set_item_frequency: {error:?}"))?;
    let Some(place) = player_hand_access(host, player, value.current_hand) else {
        return Ok(());
    };
    let kind = place
        .resource(host)
        .and_then(|item| item.item().id(host).and_then(item_kind));
    if kind != Some(value.data.kind)
        || !value.data.accepts_identity()
        || !ItemSecurityUtils::get().can_access_player(host, player, Some(&place))
    {
        return Ok(());
    }
    let action: Option<ItemAction> = match value.data.kind {
        FrequencyType::Qio => Some(update_item_frequency::<QioFrequency>),
        FrequencyType::Teleporter => TELEPORT.get().map(|ops| ops.teleporter),
        FrequencyType::Inventory => TELEPORT.get().map(|ops| ops.inventory),
        FrequencyType::Security => None,
    };
    if let Some(action) = action {
        with_manager(|manager| {
            action(manager, host, &place, &value.data, player.uuid(), value.set)
        })
        .unwrap_or(Ok(()))?;
    }
    Ok(())
}

/// `PacketSetTileFrequency#handle`: `frequencyHandler.setFrequency`/`removeFrequency` for the tile
/// the player may access.
///
/// The handler is C3's frequency component, reached through the tile's
/// [`GuiInteraction`](mekanism_tile::gui_interaction::GuiInteraction); the lookups are B3's, and
/// the call passes the acting player's UUID, which is what decides whether the change is allowed
/// (`FrequencyLookup`).
fn handle_set_tile_frequency(
    context: &mut dyn IPayloadContext,
    value: SetTileFrequency,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("set_tile_frequency outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("set_tile_frequency: {error:?}"))?;
    let Some(tile) = utils::accessible_block_entity(host, player, value.pos) else {
        return Ok(());
    };
    if !value.data.accepts_identity() {
        return Ok(());
    }
    let Some(handler) = gui_interaction::handler(tile) else {
        log::debug!("mekanism: set_tile_frequency reached a tile with no handler");
        return Ok(());
    };
    let Some(frequency) = handler.frequency() else {
        log::debug!("mekanism: set_tile_frequency reached a tile with no frequency handler");
        return Ok(());
    };
    if value.set {
        frequency.set_frequency_from_data(
            host,
            value.data.kind,
            &value.data.identity,
            Some(player.uuid()),
        );
    } else {
        frequency.remove_frequency_from_data(
            host,
            value.data.kind,
            &value.data.identity,
            Some(player.uuid()),
        );
    }
    Ok(())
}

/// `PacketSetFrequencyColor#handle`: step the existing frequency's colour, for its owner only.
fn handle_set_frequency_color(
    context: &mut dyn IPayloadContext,
    value: SetFrequencyColor,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("set_frequency_color outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("set_frequency_color: {error:?}"))?;
    if value.data.accepts_identity() {
        with_manager(|manager| match value.data.kind {
            FrequencyType::Qio => step_color(
                manager,
                host,
                &value.data,
                player.uuid(),
                value.next,
                QioFrequency::color,
                QioFrequency::set_color,
            ),
            FrequencyType::Teleporter => {
                if let Some(ops) = TELEPORT.get() {
                    (ops.color)(manager, host, &value.data, player.uuid(), value.next);
                }
            }
            FrequencyType::Inventory | FrequencyType::Security => {}
        });
    }
    Ok(())
}

fn step_color<F: Frequency>(
    manager: &mut FrequencyManager,
    host: &dyn ServerHost,
    data: &TypedIdentity,
    player: u128,
    next: bool,
    get: fn(&F) -> EnumColor,
    set: fn(&mut F, EnumColor),
) {
    if data
        .identity
        .owner_uuid()
        .is_some_and(|owner| owner != player)
    {
        return;
    }
    let Some(key) = FrequencyKey::of_identity(data.serializer(), &data.identity) else {
        return;
    };
    let Some(lookup) =
        manager.lookup_for_identity::<F>(host, data.kind, &data.identity, Some(player))
    else {
        return;
    };
    if let Some(frequency) = lookup.get_mut(&key)
        && frequency.base().owner_matches(player)
    {
        let color = get(frequency);
        set(
            frequency,
            if next { color.next() } else { color.previous() },
        );
        lookup.set_dirty();
    }
}

/// The `SecurityMode` an identity carries, for a caller that has one in hand
/// (`FrequencyIdentity::securityMode`).
pub fn identity_security_mode(identity: &FrequencyIdentity) -> SecurityMode {
    mekanism_security::frequency::identity::from_security_mode_name(identity.security_mode())
}

#[cfg(test)]
mod handler_tests {
    use super::*;
    use crate::to_server::gui::fake::FakePayload;
    use mekanism_components::side_config::TransmissionType;
    use mekanism_security::FrequencyType;
    use mekanism_tile::component::config::TileComponentConfig;
    use mekanism_tile::component::ejector::TileComponentEjector;
    use mekanism_tile::component::frequency::{FrequencyBinding, TileComponentFrequency, Track};
    use mekanism_tile::component::host::{ComponentHost, DetachedHost};
    use mekanism_tile::gui_interaction::{self, TileInteraction};
    use mekanism_tile::state::SharedState;
    use mod_api::BlockPos;
    use std::sync::{Arc, Mutex};

    // These packet and tracker fixtures open the process-wide manager just as the game does.
    static WORLD: Mutex<()> = Mutex::new(());
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            mekanism_security::frequency::manager::reset();
        }
    }

    fn named(
        kind: FrequencyType,
        name: &str,
        mode: SecurityModeName,
        owner: u128,
    ) -> TypedIdentity {
        TypedIdentity::new(
            kind,
            FrequencyIdentity::named(name, mode, Some(owner)).unwrap(),
        )
    }

    #[test]
    fn installed_color_action_steps_the_same_owned_network_both_directions() {
        // PacketSetFrequencyColor.java:31–38 and EnumColor.java:37–40 (INDIGO, BRIGHT_GREEN).
        let _guard = WORLD.lock().unwrap();
        let (mut context, _) = FakePayload::with_tile([1, 64, 2]);
        mekanism_security::frequency::manager::server_load(&context.host);
        let _reset = Reset;
        // The teleporter crate is above network. Install its generic action with a real QIO
        // frequency so that replacing the network would also replace its live item store.
        install_teleport_frequency_actions::<QioFrequency, QioFrequency>(
            QioFrequency::color,
            QioFrequency::set_color,
        );
        let kind = FrequencyType::Teleporter;
        let data = named(kind, "depot", SecurityModeName::Private, 7);
        let store = with_manager(|manager| {
            manager.ensure::<QioFrequency>(kind, &context.host);
            let lookup = manager
                .lookup_for_identity::<QioFrequency>(&context.host, kind, &data.identity, Some(7))
                .unwrap();
            lookup
                .get_or_create(&context.host, &data.identity, Some(7))
                .unwrap()
                .store()
                .clone()
        })
        .unwrap();
        for (owner, next, expected) in [
            (9, true, EnumColor::Indigo),
            (7, true, EnumColor::BrightGreen),
            (7, false, EnumColor::Indigo),
        ] {
            let payload = SetFrequencyColor {
                next,
                data: named(kind, "depot", SecurityModeName::Private, owner),
            };
            handle_set_frequency_color(&mut context, payload).unwrap();
            with_manager(|manager| {
                let network = manager
                    .frequency::<QioFrequency>(&context.host, kind, &data.identity, Some(7))
                    .unwrap();
                assert_eq!(network.color(), expected);
                assert!(Arc::ptr_eq(&store, network.store()));
            })
            .unwrap();
        }
        let missing = named(kind, "deleted", SecurityModeName::Private, 7);
        handle_set_frequency_color(
            &mut context,
            SetFrequencyColor {
                next: true,
                data: missing.clone(),
            },
        )
        .unwrap();
        assert!(
            with_manager(|manager| manager
                .frequency::<QioFrequency>(&context.host, kind, &missing.identity, Some(7))
                .is_none())
            .unwrap()
        );
    }

    #[test]
    fn openings_track_selection_and_only_their_players_visible_lists() {
        // TileComponentFrequency.java:416–426,451–473 uses the opening player for private and trusted lists.
        use mekanism_menus::sync::TrackedList;
        use mekanism_tile::component::frequency::{FrequencyRow, ManagerBinding};
        use mekanism_tile::menu_data::{MenuPlan, MenuShape};
        use mod_api::wire::Reader;

        let _guard = WORLD.lock().unwrap();
        let (mut context, tile) = FakePayload::with_tile([4, 64, 2]);
        mekanism_security::frequency::manager::server_load(&context.host);
        let _reset = Reset;
        let kind = FrequencyType::Qio;
        let binding = ManagerBinding::<QioFrequency>::new(Arc::new(|| Some(7)));
        binding.set_place(context.host.level.level(), tile);
        let component = Arc::new(TileComponentFrequency::new(
            Arc::new(DetachedHost::default()),
            binding,
        ));
        component.track(kind, Track::new(true, true, false));
        let public = named(kind, "shared", SecurityModeName::Public, 7);
        let private = named(kind, "hidden", SecurityModeName::Private, 7);
        let trusted = named(kind, "friends", SecurityModeName::Trusted, 7);
        with_manager(|manager| {
            manager.ensure::<QioFrequency>(kind, &context.host);
            let mut security = mekanism_security::SecurityFrequency::new(7, SecurityMode::Public);
            security.add_trusted(9, "guest");
            manager
                .lookup_for_frequency::<mekanism_security::SecurityFrequency>(
                    &context.host,
                    FrequencyType::Security,
                    SecurityMode::Public,
                    Some(7),
                )
                .unwrap()
                .add_frequency(security);
        });
        for data in [&private, &trusted, &public] {
            component.set_frequency_from_data(&mut context.host, kind, &data.identity, Some(7));
        }
        for (player, sees_private, sees_trusted) in
            [(7, true, true), (9, false, true), (11, false, false)]
        {
            let mut plan = MenuPlan::of(&MenuShape::default());
            let mut list = TrackedList::new();
            component.track_for_player::<QioFrequency>(
                &context.host,
                player,
                kind,
                &mut plan,
                &mut list,
            );
            let update = list.take_all();
            assert_eq!(update.payloads.len(), 4);
            let rows = |i: usize| {
                Reader::new(&update.payloads[i].1)
                    .take::<Vec<FrequencyRow>>()
                    .unwrap()
            };
            let row = |identity: &TypedIdentity| FrequencyRow {
                identity: identity.clone(),
                owner_name: Some("Player1".into()),
            };
            let selection = &update.payloads[0].1;
            assert_eq!(
                Reader::new(selection)
                    .take::<Option<FrequencyRow>>()
                    .unwrap(),
                Some(row(&public))
            );
            let entries = rows;
            assert_eq!(entries(1), std::slice::from_ref(&row(&public)));
            assert_eq!(
                entries(2),
                if sees_private {
                    vec![row(&private)]
                } else {
                    vec![]
                }
            );
            assert_eq!(
                entries(3),
                if sees_trusted {
                    vec![row(&trusted)]
                } else {
                    vec![]
                }
            );
            if !sees_private {
                assert_ne!(selection, &update.payloads[2].1);
            }
            assert!(list.take_dirty().is_empty());
        }
    }

    /// The binding C4 asks for the typed operations; this one records and echoes.
    #[derive(Default)]
    struct Recording {
        selected: Mutex<Vec<FrequencyIdentity>>,
        removed: Mutex<Vec<FrequencyIdentity>>,
    }

    impl FrequencyBinding for Recording {
        fn select(
            &self,
            _host: &mut dyn mod_api::ServerHost,
            _kind: FrequencyType,
            identity: &FrequencyIdentity,
            player: Option<u128>,
        ) -> Option<FrequencyIdentity> {
            assert!(player.is_some(), "a payload always names its player");
            self.selected.lock().unwrap().push(identity.clone());
            Some(identity.clone())
        }

        fn refresh(
            &self,
            _host: &mut dyn mod_api::ServerHost,
            _kind: FrequencyType,
            identity: &FrequencyIdentity,
        ) -> Option<FrequencyIdentity> {
            Some(identity.clone())
        }

        fn deactivate(
            &self,
            _host: &mut dyn mod_api::ServerHost,
            _kind: FrequencyType,
            _identity: &FrequencyIdentity,
        ) {
        }

        fn remove(
            &self,
            _host: &mut dyn mod_api::ServerHost,
            _kind: FrequencyType,
            identity: &FrequencyIdentity,
            player: Option<u128>,
        ) -> bool {
            assert!(player.is_some(), "a payload always names its player");
            self.removed.lock().unwrap().push(identity.clone());
            true
        }
    }

    /// `PacketSetTileFrequency` over `TileComponentFrequency::set_frequency_from_data`, the
    /// `IFrequencyHandler.setFrequency` body: the tile's component selects the identity for the
    /// sending player, and `set = false` is `removeFrequency`'s deletion from that player's
    /// lookup (`removeFrequencyFromData`).
    #[test]
    fn a_tile_frequency_is_selected_and_released() {
        let (mut context, entity) = FakePayload::with_tile([9, 64, 9]);
        let host: Arc<dyn ComponentHost> = Arc::new(DetachedHost::default());
        let config = Arc::new(TileComponentConfig::new(
            Arc::clone(&host),
            &[TransmissionType::Energy],
        ));
        let ejector = Arc::new(TileComponentEjector::new(Arc::clone(&host)));
        let binding = Arc::new(Recording::default());
        let frequency = Arc::new(TileComponentFrequency::new(
            Arc::clone(&host),
            binding.clone(),
        ));
        frequency.track(FrequencyType::Teleporter, Track::new(false, false, false));
        let tile = TileInteraction::new(
            host,
            mekanism_tile::TileFacts::default(),
            SharedState::empty(),
            config,
            ejector,
        )
        .with_frequency(Arc::clone(&frequency));
        gui_interaction::install(entity, Arc::new(tile));

        let identity = FrequencyIdentity::named("base", SecurityModeName::Public, None)
            .expect("a non-empty name");
        let pos = BlockPos { x: 9, y: 64, z: 9 };
        let payload = SetTileFrequency {
            set: true,
            data: TypedIdentity::new(FrequencyType::Teleporter, identity.clone()),
            pos,
        };
        handle_set_tile_frequency(&mut context, payload).expect("the handler runs");
        assert_eq!(*binding.selected.lock().unwrap(), vec![identity.clone()]);
        assert_eq!(
            frequency.identity(FrequencyType::Teleporter),
            Some(identity.clone())
        );

        // `set = false` is `frequencyHandler.removeFrequency`: the identity is deleted from the
        // player's lookup, which is the binding's `remove` (`removeFrequencyFromData`).
        let payload = SetTileFrequency {
            set: false,
            data: TypedIdentity::new(FrequencyType::Teleporter, identity.clone()),
            pos,
        };
        handle_set_tile_frequency(&mut context, payload).expect("the handler runs");
        assert_eq!(*binding.removed.lock().unwrap(), vec![identity.clone()]);
        gui_interaction::remove(entity);
    }

    #[test]
    fn the_selector_rows_carry_the_name_an_offline_owner_saved() {
        // GuiFrequencySelector.java:165-167 shows "name (ownerName)" from the synced frequency.
        // Frequency.java:60 fills that name through MekanismUtils.getLastKnownUsername: the
        // player list first, then Host::profiles (`OwnerDisplay.java:71-101`).
        use mekanism_menus::sync::TrackedList;
        use mekanism_security::frequency::identity::FrequencyIdentityExt;
        use mekanism_test_host::TestHost;
        use mekanism_tile::component::frequency::{FrequencyRow, ManagerBinding};
        use mekanism_tile::menu_data::{MenuPlan, MenuShape};
        use mod_api::AccountProfile;
        use mod_api::wire::Reader;

        let _guard = WORLD.lock().unwrap();
        let mut host = TestHost::default();
        host.fake.join(7, 1);
        host.profiles.push(AccountProfile {
            uuid: 99,
            name: "OfflineOwner".into(),
            properties: vec![],
        });
        mekanism_security::frequency::manager::server_load(&host);
        let _reset = Reset;
        let kind = FrequencyType::Qio;

        // A network loaded from its file keeps the owner name the file saved.
        let mut saved = QioFrequency::new(
            "saved",
            Some(99),
            "",
            SecurityMode::Public,
            mekanism_qio::global_lookup::instance(),
        )
        .expect("the name is non-empty");
        saved.base_mut().set_owner_name("SavedOwner");
        // One created now resolves the offline owner through the profile cache.
        let resolved = QioFrequency::create(
            &host,
            &FrequencyKey::Name("resolved".into()),
            Some(99),
            SecurityMode::Public,
        )
        .expect("the name is non-empty");
        with_manager(|manager| {
            manager.ensure::<QioFrequency>(kind, &host);
            manager
                .lookup_for_frequency::<QioFrequency>(&host, kind, SecurityMode::Public, None)
                .expect("the public lookup")
                .add_frequency(saved);
            manager
                .lookup_for_frequency::<QioFrequency>(&host, kind, SecurityMode::Public, None)
                .expect("the public lookup")
                .add_frequency(resolved);
        });

        let binding = ManagerBinding::<QioFrequency>::new(Arc::new(|| None));
        let component = Arc::new(TileComponentFrequency::new(
            Arc::new(DetachedHost::default()),
            binding,
        ));
        component.track(kind, Track::new(false, true, false));
        let mut plan = MenuPlan::of(&MenuShape::default());
        let mut list = TrackedList::new();
        component.track_for_player::<QioFrequency>(&host, 7, kind, &mut plan, &mut list);
        let update = list.take_all();
        let public = Reader::new(&update.payloads[0].1)
            .take::<Vec<FrequencyRow>>()
            .expect("the public list");
        assert_eq!(public.len(), 2);
        assert_eq!(public[0].identity.identity.name(), Some("saved"));
        assert_eq!(public[0].owner_name.as_deref(), Some("SavedOwner"));
        assert_eq!(public[1].identity.identity.name(), Some("resolved"));
        assert_eq!(public[1].owner_name.as_deref(), Some("OfflineOwner"));

        // `OwnerDisplay.getOwnerName` lets a passed name suppress the client lookup, and falls
        // back to `<uuid>` when there is none.
        assert_eq!(public[0].owner_label(Some(&host)), "SavedOwner");
        let unnamed = FrequencyRow {
            identity: public[0].identity.clone(),
            owner_name: None,
        };
        assert_eq!(
            unnamed.owner_label(None),
            format!("<{}>", mekanism_util::mekanism::format_uuid(99))
        );
    }
}
