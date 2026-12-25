// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's custom advancement criteria triggers (`MekanismCriteriaTriggers.java:27-47`) and
//! server-side firing helpers.
//!
//! # How custom triggers bind in Sunrise
//!
//! Unlike NeoForge (`MekanismCriteriaTriggers.CRITERIA_TRIGGERS.register(modEventBus)`,
//! `Mekanism.java:235`), Sunrise has no startup `Registrar` registration method for advancement
//! triggers (`docs/modding/src/how-to/entities/advancement-progress.md:92-105`). Instead:
//!
//! - Carried advancement files under `data/mekanism/advancement/*.json` name the trigger id
//!   (for example `"trigger": "mekanism:change_robit_skin"`).
//! - The engine binds each open criterion's parsed JSON `conditions` when advancements load.
//! - Production server actions call [`PlayerRef::trigger_criterion`] through the typed helpers
//!   below, passing the matching [`mekanism_commands::advancements::triggers`] [`CriterionTest`].
//!
//! # Blocked vanilla trigger (B4)
//!
//! `ItemRobit.java:105` fires vanilla's `CriteriaTriggers.SUMMONED_ENTITY.trigger(player, robit)`
//! for `data/mekanism/advancement/robit.json`. Sunrise's `PlayerRef::trigger_criterion` explicitly
//! refuses built-in `minecraft:*` trigger keys with [`TriggerCriterionError::BuiltinTrigger`]
//! (`sunrise-gameplay/src/game/modding/native_criteria.rs:60`), and `PlayerProgressBackendMut`
//! currently exposes no `player_trigger_summoned_entity` helper (`docs/gaps/port-p37.md`).

use crate::LOG_TAG;
use mekanism_api::tier::BaseTier;
use mekanism_commands::advancements::triggers::{
    AlwaysTrue, ChangeRobitSkin, ConfigurationCard, MekanismDamage, SpsExperiment, Trigger,
    UseDropperAction, UseGaugeDropper, UseTierInstaller,
};
use mod_api::{
    CriterionTest, EntityTypeKey, Identifier, PlayerRef, Registrar, ServerHost,
    TriggerCriterionError,
};

/// All twelve custom advancement triggers declared by `MekanismCriteriaTriggers.java:35-46`.
pub const TRIGGERS: [Trigger; 12] = Trigger::ALL;

/// Vanilla's summoned-entity criterion id (`ItemRobit.java:105`, `robit.json:14`).
///
/// Refused by [`PlayerRef::trigger_criterion`] with [`TriggerCriterionError::BuiltinTrigger`]
/// until Sunrise exposes a dedicated `PlayerRef::trigger_summoned_entity` operation (B4).
pub const VANILLA_SUMMONED_ENTITY: &str = "minecraft:summoned_entity";

/// Startup registration entry point (`Mekanism.java:235`, `MekanismCriteriaTriggers.java:27-47`).
///
/// Sunrise binds custom advancement triggers directly from carried advancement JSONs with no
/// startup `Registrar` table, so this verifies every declared trigger id is well-formed and logs
/// the bound trigger table at debug level.
pub fn register(_registrar: &mut dyn Registrar) {
    for trigger in TRIGGERS {
        let _id = trigger.identifier();
    }
    log::debug!(
        "{LOG_TAG} custom advancement criteria ready ({} triggers; bound from advancement data)",
        TRIGGERS.len()
    );
}

fn fire(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    trigger: Trigger,
    test: &mut dyn CriterionTest,
) -> Result<(), TriggerCriterionError> {
    player.trigger_criterion(host, &trigger.identifier(), test)
}

fn log_if_err(trigger: Trigger, player: PlayerRef, result: Result<(), TriggerCriterionError>) {
    if let Err(error) = result {
        log::error!(
            "{LOG_TAG} advancement trigger {} for player {}: {error:?}",
            trigger.id(),
            player.uuid()
        );
    }
}

/// Fires `mekanism:alloy_upgrade` (`TileEntityTransmitter.java:389`).
pub fn alloy_upgrade(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Result<(), TriggerCriterionError> {
    fire(host, player, Trigger::AlloyUpgrade, &mut AlwaysTrue)
}

/// Fires `mekanism:block_laser` (`TileEntityBasicLaser.java:178`).
pub fn block_laser(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Result<(), TriggerCriterionError> {
    fire(host, player, Trigger::BlockLaser, &mut AlwaysTrue)
}

/// Fires `mekanism:configuration_card` (`ItemConfigurationCard.java:83, 105`).
pub fn configuration_card(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    copy: bool,
) -> Result<(), TriggerCriterionError> {
    fire(
        host,
        player,
        Trigger::ConfigurationCard,
        &mut ConfigurationCard { copy },
    )
}

/// Fires `mekanism:change_robit_skin` (`EntityRobit.java:750-752`).
pub fn change_robit_skin(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    skin: &str,
) -> Result<(), TriggerCriterionError> {
    fire(
        host,
        player,
        Trigger::ChangeRobitSkin,
        &mut ChangeRobitSkin { skin },
    )
}

/// Fires `mekanism:damage` (`RadiationEntity.java:69`, `TileEntityBasicLaser.java:265`).
pub fn damage(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    damage_type: &str,
    died: bool,
) -> Result<(), TriggerCriterionError> {
    fire(
        host,
        player,
        Trigger::Damage,
        &mut MekanismDamage { damage_type, died },
    )
}

/// Fires `mekanism:logged_in` (`CommonPlayerTracker.java:47`).
pub fn logged_in(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Result<(), TriggerCriterionError> {
    fire(host, player, Trigger::LoggedIn, &mut AlwaysTrue)
}

/// Fires `mekanism:sps_experiment` (`SPSMultiblockData.java:249`).
pub fn sps_experiment(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    entity_type: EntityTypeKey,
) -> Result<(), TriggerCriterionError> {
    fire(
        host,
        player,
        Trigger::SpsExperiment,
        &mut SpsExperiment { entity_type },
    )
}

/// Fires `mekanism:teleport` (`TileEntityTeleporter.java:109`).
pub fn teleport(host: &mut dyn ServerHost, player: PlayerRef) -> Result<(), TriggerCriterionError> {
    fire(host, player, Trigger::Teleport, &mut AlwaysTrue)
}

/// Fires `mekanism:unbox_cardboard_box` (`BlockCardboardBox.java:53`).
pub fn unbox_cardboard_box(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Result<(), TriggerCriterionError> {
    fire(host, player, Trigger::UnboxCardboardBox, &mut AlwaysTrue)
}

/// Fires `mekanism:use_gauge_dropper` (`PacketDropperUse.java:110, 156`).
pub fn use_gauge_dropper(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    action: UseDropperAction,
) -> Result<(), TriggerCriterionError> {
    fire(
        host,
        player,
        Trigger::UseGaugeDropper,
        &mut UseGaugeDropper { action },
    )
}

/// Fires `mekanism:use_gauge_dropper` and logs any backend refusal.
pub fn use_gauge_dropper_logged(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    action: UseDropperAction,
) {
    log_if_err(
        Trigger::UseGaugeDropper,
        player,
        use_gauge_dropper(host, player, action),
    );
}

/// Fires `mekanism:use_tier_installer` (`ItemTierInstaller.java:148`).
pub fn use_tier_installer(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    tier: BaseTier,
) -> Result<(), TriggerCriterionError> {
    fire(
        host,
        player,
        Trigger::UseTierInstaller,
        &mut UseTierInstaller { tier },
    )
}

/// Fires `mekanism:view_vibrations` (`ItemSeismicReader.java:38`).
pub fn view_vibrations(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Result<(), TriggerCriterionError> {
    fire(host, player, Trigger::ViewVibrations, &mut AlwaysTrue)
}

/// Fires `mekanism:view_vibrations` and logs any backend refusal.
pub fn view_vibrations_logged(host: &mut dyn ServerHost, player: PlayerRef) {
    log_if_err(
        Trigger::ViewVibrations,
        player,
        view_vibrations(host, player),
    );
}

/// Demonstrates Sunrise's B4 refusal for vanilla `minecraft:summoned_entity`
/// (`ItemRobit.java:105`, `robit.json`): `PlayerRef::trigger_criterion` returns
/// [`TriggerCriterionError::BuiltinTrigger`].
pub fn probe_summoned_entity(
    host: &mut dyn ServerHost,
    player: PlayerRef,
) -> Result<(), TriggerCriterionError> {
    let id = Identifier::parse(VANILLA_SUMMONED_ENTITY)
        .expect("minecraft:summoned_entity is a valid identifier");
    player.trigger_criterion(host, &id, &mut AlwaysTrue)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MODID, Mekanism};
    use mekanism_api::robit::BASIC_SERIALIZER_ID;
    use mekanism_network::to_server::robit::{RobitAction, robit_handler};
    use mekanism_robit::{ROBIT_ENTITY_ID, state::ROBIT_SKIN_REGISTRY};
    use mekanism_test_host::TestHost;
    use mekanism_tile::interfaces::TilePos;
    use mekanism_utility_machines::vibrator::active_vibrators;
    use mod_api::{
        DatapackEntry, DatapackValue, Hand, HostSide, InteractionResult, ItemStack, ModEntry, Mods,
        prelude::*, testing,
    };
    use std::collections::BTreeMap;

    fn basic_skin_entry(texture: &str) -> DatapackEntry {
        DatapackEntry {
            values: vec![
                (
                    "type".to_owned(),
                    DatapackValue::Text(BASIC_SERIALIZER_ID.to_owned()),
                ),
                (
                    "textures".to_owned(),
                    DatapackValue::List(vec![DatapackValue::Text(texture.to_owned())]),
                ),
            ],
        }
    }

    fn advancement_skin_entry(texture: &str, advancement: &str) -> DatapackEntry {
        DatapackEntry {
            values: vec![
                (
                    "type".to_owned(),
                    DatapackValue::Text("mekanism:advancement_based".to_owned()),
                ),
                (
                    "textures".to_owned(),
                    DatapackValue::List(vec![DatapackValue::Text(texture.to_owned())]),
                ),
                (
                    "advancement".to_owned(),
                    DatapackValue::Text(advancement.to_owned()),
                ),
            ],
        }
    }

    fn criterion_obtained(
        host: &TestHost,
        player: PlayerRef,
        advancement: &str,
        criterion: &str,
    ) -> bool {
        let id = Identifier::parse(advancement).unwrap();
        player
            .advancement_progress(host, &id)
            .unwrap()
            .criteria
            .iter()
            .find(|c| c.name == criterion)
            .unwrap()
            .obtained_at
            .is_some()
    }

    /// `EntityRobit.java:732-759`, `ChangeRobitSkinTrigger.java:26-34`, `robit_aesthetics.json`:
    /// changing a Robit's skin awards only matching criteria to the acting player; requesting the
    /// same skin, an unknown fallback to the current skin, or a locked skin fires no trigger.
    #[test]
    fn robit_skin_change_awards_only_matching_criterion_to_actor_and_ignores_same_skin() {
        let entries = || vec![ModEntry::new(MODID, Box::new(Mekanism))];
        testing::with_mods(Mods::from(entries()), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut host = TestHost::default();
            let level = host.fake.level.level();

            // Publish base, pride, trans, and an advancement-locked skin into the level's datapack.
            let mut skins = BTreeMap::new();
            skins.insert(
                "mekanism:robit".to_owned(),
                basic_skin_entry("mekanism:robit"),
            );
            skins.insert(
                "mekanism:pride".to_owned(),
                basic_skin_entry("mekanism:robit_pride"),
            );
            skins.insert(
                "mekanism:trans".to_owned(),
                basic_skin_entry("mekanism:robit_trans"),
            );
            skins.insert(
                "mekanism:allay".to_owned(),
                advancement_skin_entry(
                    "mekanism:robit_allay",
                    "minecraft:husbandry/allay_deliver_item_to_player",
                ),
            );
            host.datapacks
                .insert((level, ROBIT_SKIN_REGISTRY.to_owned()), skins);

            // Carried `robit_aesthetics.json` (no `skin` condition -> any changed skin) plus a
            // specific-skin advancement to prove only the matching criterion is awarded.
            host.load_advancement_json(
                "mekanism:robit_aesthetics",
                &serde_json::json!({
                    "criteria": {
                        "change_skin": { "trigger": "mekanism:change_robit_skin" }
                    },
                    "requirements": [["change_skin"]]
                }),
            )
            .unwrap();
            host.load_advancement_json(
                "mekanism:skin_probe",
                &serde_json::json!({
                    "criteria": {
                        "pride": {
                            "trigger": "mekanism:change_robit_skin",
                            "conditions": { "skin": "mekanism:pride" }
                        },
                        "trans": {
                            "trigger": "mekanism:change_robit_skin",
                            "conditions": { "skin": "mekanism:trans" }
                        }
                    },
                    "requirements": [["pride"], ["trans"]]
                }),
            )
            .unwrap();
            host.load_advancement_json(
                "minecraft:husbandry/allay_deliver_item_to_player",
                &serde_json::json!({
                    "criteria": { "deliver": { "trigger": "minecraft:impossible" } },
                    "requirements": [["deliver"]]
                }),
            )
            .unwrap();

            host.fake.join(101, 1);
            host.fake.join(202, 2);
            let actor = host.player(101).unwrap();
            let bystander = host.player(202).unwrap();

            host.fake.level.entity(50, ROBIT_ENTITY_ID);
            host.fake.resolve_entity_types().unwrap();
            let robit = host.entity(50).unwrap();
            let state = crate::robit::state_of(robit).expect("Mekanism::register installed Robit");
            state
                .edit(&mut host, |s| {
                    s.owner = Some(actor.uuid());
                    s.skin = mekanism_robit::base_skin();
                })
                .unwrap();

            let handler = robit_handler().expect("Mekanism::register installed Robit payload sink");

            // 1. Selecting the skin the Robit already wears (`mekanism:robit`) does not trigger.
            handler(
                &mut host,
                actor,
                level,
                robit,
                RobitAction::Skin(mekanism_robit::base_skin()),
            )
            .unwrap();
            assert!(
                host.triggered_criteria.is_empty(),
                "same skin must not fire change_robit_skin"
            );
            assert!(!criterion_obtained(
                &host,
                actor,
                "mekanism:robit_aesthetics",
                "change_skin"
            ));

            // 2. Requesting an unknown skin falls back to `mekanism:robit` (already active): no trigger.
            handler(
                &mut host,
                actor,
                level,
                robit,
                RobitAction::Skin(Identifier::parse("mekanism:nonexistent_skin").unwrap()),
            )
            .unwrap();
            assert!(
                host.triggered_criteria.is_empty(),
                "fallback to current base skin must not fire change_robit_skin"
            );

            // 3. Requesting a locked advancement-based skin refuses and fires no trigger.
            handler(
                &mut host,
                actor,
                level,
                robit,
                RobitAction::Skin(Identifier::parse("mekanism:allay").unwrap()),
            )
            .unwrap();
            assert!(
                host.triggered_criteria.is_empty(),
                "locked skin must not fire change_robit_skin"
            );

            // 4. Changing to an unlocked different skin (`mekanism:pride`) awards ONLY matching
            // criteria (`change_skin` and `pride`) to the actor, not `trans` and not the bystander.
            let pride = Identifier::parse("mekanism:pride").unwrap();
            handler(
                &mut host,
                actor,
                level,
                robit,
                RobitAction::Skin(pride.clone()),
            )
            .unwrap();
            assert_eq!(state.skin(&host), pride);
            assert_eq!(
                host.triggered_criteria,
                vec![(actor.uuid(), Trigger::ChangeRobitSkin.identifier())]
            );
            assert!(criterion_obtained(
                &host,
                actor,
                "mekanism:robit_aesthetics",
                "change_skin"
            ));
            assert!(criterion_obtained(
                &host,
                actor,
                "mekanism:skin_probe",
                "pride"
            ));
            assert!(!criterion_obtained(
                &host,
                actor,
                "mekanism:skin_probe",
                "trans"
            ));
            assert!(!criterion_obtained(
                &host,
                bystander,
                "mekanism:robit_aesthetics",
                "change_skin"
            ));
            assert!(!criterion_obtained(
                &host,
                bystander,
                "mekanism:skin_probe",
                "pride"
            ));

            // 5. Re-selecting `mekanism:pride` now that the Robit wears it fires no second trigger.
            handler(&mut host, actor, level, robit, RobitAction::Skin(pride)).unwrap();
            assert_eq!(
                host.triggered_criteria.len(),
                1,
                "re-selecting the current skin must not fire change_robit_skin again"
            );
        });
    }

    /// `CommonPlayerTracker.java:47`, `root.json`: the production `Hooks::player_logged_in`
    /// entry point awards `mekanism:root` (`mekanism:logged_in`) only to the joining player.
    #[test]
    fn player_logged_in_awards_root_advancement_to_joining_player_only() {
        let entries = || vec![ModEntry::new(MODID, Box::new(Mekanism))];
        testing::with_mods(Mods::from(entries()), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut host = TestHost::default();
            host.load_advancement_json(
                "mekanism:root",
                &serde_json::json!({
                    "criteria": {
                        "automatic": { "trigger": "mekanism:logged_in" }
                    },
                    "requirements": [["automatic"]]
                }),
            )
            .unwrap();
            host.fake.join(301, 11);
            host.fake.join(302, 12);
            let joining = host.player(301).unwrap();
            let other = host.player(302).unwrap();

            mod_api::dispatch_player_logged_in(&mut host, joining.uuid(), "Alex");

            assert!(
                joining
                    .advancement_progress(&host, &Identifier::parse("mekanism:root").unwrap())
                    .unwrap()
                    .done
            );
            assert!(
                !other
                    .advancement_progress(&host, &Identifier::parse("mekanism:root").unwrap())
                    .unwrap()
                    .done
            );
        });
    }

    /// `ItemSeismicReader.java:30-40`, `seismic_vibrations.json`: using the registered
    /// `mekanism:seismic_reader` ItemPart awards `view_vibrations` only when the actor's chunk
    /// has an active Seismic Vibrator, and only to the acting player.
    #[test]
    fn seismic_reader_awards_view_vibrations_only_in_vibrated_chunk() {
        struct SeismicMod;

        #[mod_api::__subscriptions]
        impl mod_api::Hooks for SeismicMod {
            fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                super::register(r);
                crate::items::register_capabilities(r);
            }

            fn items(
                &self,
                context: &mod_api::RegistrationContext,
                event: &mut mod_api::ItemsEvent<'_>,
            ) {
                crate::items::register(context, event);
            }
        }

        let entries = || vec![ModEntry::new(MODID, Box::new(SeismicMod))];
        testing::with_mods(Mods::from(entries()), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut host = TestHost::default();
            crate::test_items::resolve(&mut host.fake);
            let reader_id = Identifier::parse("mekanism:seismic_reader").unwrap();
            let stack = ItemStack::of(host.fake.item_key(&reader_id).unwrap());

            host.load_advancement_json(
                "mekanism:seismic_vibrations",
                &serde_json::json!({
                    "criteria": {
                        "view_vibrations": { "trigger": "mekanism:view_vibrations" }
                    },
                    "requirements": [["view_vibrations"]]
                }),
            )
            .unwrap();

            let level = host.fake.level.level();
            host.fake.join(401, 21).slots.insert(0, stack.clone());
            host.fake.join(402, 22);
            let actor = host.player(401).unwrap();
            let bystander = host.player(402).unwrap();
            // Place actor in chunk (12, -5) (blocks x=192..207, z=-80..-65) to isolate from other tests.
            host.entity_positions
                .insert(actor.body(&host).unwrap().entity(), [195.5, 64.0, -75.5]);

            // Unvibrated chunk: sends NO_VIBRATIONS and awards nothing.
            let mut result = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::__private::UseItemCall {
                    stack: &stack,
                    hand: Hand::Main,
                    player: actor.uuid(),
                    player_entity_id: 21,
                    result: &mut result,
                },
            );
            assert_eq!(result, Some(InteractionResult::SuccessServer));
            assert_eq!(host.player_messages.len(), 1);
            assert_eq!(host.player_messages[0].0, actor.uuid());
            assert!(host.triggered_criteria.is_empty());
            assert!(!criterion_obtained(
                &host,
                actor,
                "mekanism:seismic_vibrations",
                "view_vibrations"
            ));

            // Vibrated chunk: triggers `mekanism:view_vibrations` for actor only and yields None
            // so the reader menu Part opens the screen.
            let vibrator = TilePos {
                level,
                pos: [192, 64, -80],
            };
            active_vibrators()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(vibrator);

            let mut vibrated_result = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::__private::UseItemCall {
                    stack: &stack,
                    hand: Hand::Main,
                    player: actor.uuid(),
                    player_entity_id: 21,
                    result: &mut vibrated_result,
                },
            );

            active_vibrators()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&vibrator);

            assert_eq!(vibrated_result, None);
            assert_eq!(
                host.triggered_criteria,
                vec![(actor.uuid(), Trigger::ViewVibrations.identifier())]
            );
            assert!(criterion_obtained(
                &host,
                actor,
                "mekanism:seismic_vibrations",
                "view_vibrations"
            ));
            assert!(!criterion_obtained(
                &host,
                bystander,
                "mekanism:seismic_vibrations",
                "view_vibrations"
            ));
        });
    }

    /// `ItemRobit.java:105`, `robit.json`, and Blocked B4: Sunrise's `PlayerRef::trigger_criterion`
    /// refuses `minecraft:summoned_entity` with `BuiltinTrigger`, leaving `mekanism:robit`
    /// unobtained until Sunrise adds a dedicated `PlayerRef::trigger_summoned_entity` operation.
    #[test]
    fn vanilla_summoned_entity_criterion_is_refused_as_builtin_b4() {
        let mut host = TestHost::default();
        host.load_advancement_json(
            "mekanism:robit",
            &serde_json::json!({
                "criteria": {
                    "summon": {
                        "conditions": {
                            "entity": {
                                "type": "minecraft:entity_properties",
                                "entity": "this",
                                "predicate": { "minecraft:entity_type": "mekanism:robit" }
                            }
                        },
                        "trigger": "minecraft:summoned_entity"
                    }
                },
                "requirements": [["summon"]]
            }),
        )
        .unwrap();
        host.fake.join(501, 31);
        let actor = host.player(501).unwrap();

        assert_eq!(
            probe_summoned_entity(&mut host, actor),
            Err(TriggerCriterionError::BuiltinTrigger)
        );
        assert!(
            !actor
                .advancement_progress(&host, &Identifier::parse("mekanism:robit").unwrap())
                .unwrap()
                .done
        );
    }
}
