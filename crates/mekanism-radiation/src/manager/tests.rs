// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;
use crate::{RadiationPackage, exposure::RadiationEntityHandler};
use mekanism_api::radiation::capability::RadiationEntity;
use mekanism_test_host::TestHost;
use mod_api::prelude::{LivingHost, ModStateHost, PlayersHost};
use mod_api::testing::{FakeHost, engine_platform, with_mods};
use mod_api::{
    AttachmentStore, AttachmentStoreRead, Attachments, DimensionKey, EntityId, Hooks, Incarnation,
    ModEntry, Mods, Registrar, RegistrationContext, WorldEpoch,
};

mod_api::__install_engine_test_platform!();

struct RadiationMod(Arc<RadiationPackage>);

#[mod_api::__subscriptions]
impl Hooks for RadiationMod {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        self.0.register(r).unwrap();
    }
}

fn with_manager(test: impl FnOnce(SharedRadiationManager)) {
    let package = Arc::new(RadiationPackage::with_seed(0));
    let mods: Mods = vec![ModEntry::new(
        "mekanism",
        Box::new(RadiationMod(package.clone())),
    )]
    .into();
    with_mods(mods.clone(), || {
        engine_platform::install_parts_fixture(&mods).unwrap();
        test(package.manager().unwrap());
    });
}

#[test]
fn a_refused_dose_attachment_returns_its_error_before_installing_the_manager() {
    // MekanismAttachmentTypes.java:26–31 registers the dose attachment before use.
    struct DuplicateDose;
    #[mod_api::__subscriptions]
    impl Hooks for DuplicateDose {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            r.register_attachment_type(mod_api::AttachmentDescriptor::new(
                crate::RADIATION_ATTACHMENT_ID,
                || 0.0_f64,
            ))
            .unwrap();
            let package = RadiationPackage::with_seed(0);
            let Err(error) = package.register(r) else {
                panic!("duplicate dose attachment accepted")
            };
            assert!(error.contains("radiation dose") && error.contains("already declared"));
            assert!(package.manager().is_none());
        }
    }
    let entries = || vec![ModEntry::new("mekanism", Box::new(DuplicateDose))];
    with_mods(entries().into(), || {
        assert!(engine_platform::install_parts_fixture(&entries()).is_err());
    });
}

#[test]
fn removing_a_source_only_changes_the_named_level() {
    // RadiationManager.java:63-69,120-141,153-160. Each Level owns its table.
    with_manager(|manager| {
        let mut host = TestHost::default();
        let overworld = host.fake.level.level();
        let nether = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
        let pos = BlockPos::new(2, 64, 3);
        manager.radiate_pos(&mut host, overworld, pos, 2.0);
        manager.radiate_pos(&mut host, nether, pos, 7.0);
        assert_eq!(manager.radiation_level_at(&host, overworld, pos), 2.0000001);
        assert_eq!(
            manager.radiation_level_in(&mut host, nether, pos),
            7.0000001
        );

        manager.remove_source(&mut host, nether, pos);
        assert_eq!(manager.radiation_level_in(&mut host, nether, pos), 1e-7);
        assert_eq!(manager.radiation_level_at(&host, overworld, pos), 2.0000001);
    });
}

struct EntityHost {
    living: EntityRef,
    attachments: Attachments,
}

impl Host for EntityHost {}
impl ServerHost for EntityHost {}
mod_api::impl_server_host_areas!(EntityHost);
mod_api::impl_host_areas!(EntityHost, except(living, mod_state));

impl LivingHost for EntityHost {
    fn living(&self, entity: EntityRef) -> Option<LivingRef> {
        (entity == self.living).then(|| LivingRef::new(entity))
    }
}

impl ModStateHost for EntityHost {
    fn attachments(&mut self) -> &mut dyn AttachmentStore {
        &mut self.attachments
    }
    fn attachments_read(&self) -> &dyn AttachmentStoreRead {
        &self.attachments
    }
}

#[test]
fn dose_is_live_for_a_living_entity_and_absent_for_a_nonliving_one() {
    // Capabilities.java:84-87 and RadiationEntity.java:27-35,81-89.
    with_manager(|manager| {
        let mob = EntityRef::new(
            WorldEpoch::new(1),
            EntityId::new(1).unwrap(),
            Incarnation::ENTITY,
        );
        let item = EntityRef::new(mob.epoch(), EntityId::new(2).unwrap(), Incarnation::ENTITY);
        let mut host = EntityHost {
            living: mob,
            attachments: Attachments::default(),
        };
        assert!(RadiationEntityHandler::open(manager.clone(), &host, item).is_none());
        manager.set_dose(&mut host, item, 3.0);
        assert_eq!(
            manager
                .dose_key()
                .read(&host, Holder::Entity(2), |dose| dose.copied()),
            Ok(None)
        );

        let capability = RadiationEntityHandler::open(manager.clone(), &host, mob).unwrap();
        manager
            .dose_key()
            .set(&mut host, Holder::Entity(1), 0.25)
            .unwrap();
        assert_eq!(capability.radiation(&host), 0.25);
        capability.radiate(&mut host, 0.5);
        assert_eq!(manager.dose(&host, mob), 0.75);
    });
}

#[test]
fn logout_makes_an_unchanged_reading_due_again() {
    // PlayerExposure.java:74-86: after resetPlayer, compareTo sees no previous reading.
    with_manager(|manager| {
        let mut host = FakeHost::new();
        host.join(42, 1);
        let player = host.player(42).unwrap();
        let reading = LevelAndMaxMagnitude {
            level: 0.05,
            max_magnitude: 0.25,
        };
        let mut delivered = Vec::new();
        let mut send = |_: &mut dyn ServerHost, player: PlayerRef, value| {
            delivered.push((player.uuid(), value));
            true
        };
        manager.send_reading(&mut host, player, reading, |_, _, _| false);
        manager.send_reading(&mut host, player, reading, &mut send);
        manager.send_reading(&mut host, player, reading, &mut send);
        manager.reset_player(&mut host, player.uuid());
        manager.send_reading(&mut host, player, reading, &mut send);
        assert_eq!(delivered, [(42, reading), (42, reading)]);
    });
}

#[test]
fn two_dimensions_at_the_same_coordinates_keep_independent_radiation_and_sources() {
    // RadiationManager.java:63-69, 97-112, 136-143: each Level owns its own RadiationLevelData.
    with_manager(|manager| {
        let mut host = FakeHost::new();
        let overworld = host.level.level();
        let nether = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
        let pos = BlockPos::new(10, 64, -5);

        manager.radiate_pos(&mut host, overworld, pos, 4.0);
        manager.radiate_pos(&mut host, nether, pos, 19.0);

        assert_eq!(
            manager.try_radiation_level_in(&mut host, overworld, pos),
            Ok(4.0 + BASELINE_RADIATION)
        );
        assert_eq!(
            manager.try_radiation_level_in(&mut host, nether, pos),
            Ok(19.0 + BASELINE_RADIATION)
        );
        assert_eq!(
            manager.try_radiation_sources_in(&mut host, overworld, pos.x >> 4, pos.z >> 4),
            Ok(vec![RadiationSourceData::new(pos, 4.0)])
        );
        assert_eq!(
            manager.try_radiation_sources_in(&mut host, nether, pos.x >> 4, pos.z >> 4),
            Ok(vec![RadiationSourceData::new(pos, 19.0)])
        );

        // Mutating one dimension never alters the other at identical coordinates.
        manager.remove_sources_in_chunk(&mut host, overworld, pos.x >> 4, pos.z >> 4);
        assert_eq!(
            manager.try_radiation_level_in(&mut host, overworld, pos),
            Ok(BASELINE_RADIATION)
        );
        assert_eq!(
            manager.try_radiation_level_in(&mut host, nether, pos),
            Ok(19.0 + BASELINE_RADIATION)
        );
    });
}

#[test]
fn immutable_read_refuses_parked_level_explicitly_under_b9() {
    // B9 (docs/gaps/port-p59.md): immutable AttachmentKey::read addresses only the level in place.
    with_manager(|manager| {
        let mut host = TestHost::default();
        let overworld = host.fake.level.level();
        let nether = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
        let pos = BlockPos::new(3, 64, 7);

        manager.radiate_pos(&mut host, overworld, pos, 1.5);
        manager.radiate_pos(&mut host, nether, pos, 9.5);

        // In-place dimension succeeds on `&dyn Host`.
        assert_eq!(
            manager.try_radiation_level_at(&host, overworld, pos),
            Ok(1.5 + BASELINE_RADIATION)
        );
        // Parked dimension returns a typed refusal rather than silently substituting baseline/empty.
        assert_eq!(
            manager.try_radiation_level_at(&host, nether, pos),
            Err(RadiationReadError::ParkedLevelImmutableReadUnavailable { level: nether })
        );
        assert_eq!(
            manager.try_radiation_sources(&host, nether, pos.x >> 4, pos.z >> 4),
            Err(RadiationReadError::ParkedLevelImmutableReadUnavailable { level: nether })
        );
    });
}

#[test]
fn dose_decays_by_javas_multiplier_and_refuses_private_sync_under_b9() {
    // RadiationEntity.java:82-90 + GeneralConfig.java:196 (targetDecayRate = 0.9995).
    with_manager(|manager| {
        let mob = EntityRef::new(
            WorldEpoch::new(1),
            EntityId::new(9).unwrap(),
            Incarnation::ENTITY,
        );
        let mut host = EntityHost {
            living: mob,
            attachments: Attachments::default(),
        };

        assert_eq!(manager.try_set_dose(&mut host, mob, 10.0), Ok(10.0));
        // Clear pending sync from the initial set so we observe only the decay sync.
        host.attachments.discard_sync_changes();

        let decayed = manager.try_decay_dose(&mut host, mob).unwrap();
        assert_eq!(decayed, 10.0 * 0.9995);
        assert_eq!(manager.try_dose(&host, mob), Ok(10.0 * 0.9995));
        assert!(
            host.attachments.has_pending_sync(),
            "RadiationEntity.set requests syncData after decay"
        );

        // Decaying from baseline clamps at baseline.
        assert_eq!(
            manager.try_set_dose(&mut host, mob, BASELINE_RADIATION),
            Ok(BASELINE_RADIATION)
        );
        assert_eq!(
            manager.try_decay_dose(&mut host, mob),
            Ok(BASELINE_RADIATION)
        );

        // Non-finite magnitudes are rejected cleanly.
        assert_eq!(
            manager.try_set_dose(&mut host, mob, f64::NAN),
            Err(DoseError::NonFiniteMagnitude)
        );

        // B9/#1212: owner-only attachment sync filtering is refused with a typed diagnostic.
        assert_eq!(
            manager.require_private_dose_sync(mob),
            Err(PrivateDoseSyncUnavailable { entity: mob })
        );
    });
}

#[test]
fn frozen_server_tick_skips_decay_rng_draw() {
    // RadiationManager.java:230-235: `isGlobalRadiationEnabled() && runsNormally() && RAND.nextInt(20) == 0`.
    with_manager(|manager| {
        let mut oracle = LegacyRandomSource::new(0);
        // Frozen tick must not consume from RAND.
        manager.tick_pre_with_running(false);
        assert!(!manager.decays_this_tick());

        // First running tick draws the exact first value from seed 0.
        let mut first_decay_tick = None;
        for step in 1..=200 {
            let expected = oracle.next_int_bound(TICKS_PER_SECOND) == 0;
            manager.tick_pre_with_running(true);
            assert_eq!(manager.decays_this_tick(), expected, "step {step}");
            if expected && first_decay_tick.is_none() {
                first_decay_tick = Some(step);
            }
        }
        assert!(first_decay_tick.is_some());
    });
}
