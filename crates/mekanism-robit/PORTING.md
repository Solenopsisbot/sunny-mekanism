# Porting ledger: `mekanism-robit` (package E19)

Upstream: `mekanism-src`, branch `26.3`, package E19 of
`docs/mekanism-map.md` §4: `common/entity` (1,410 Java lines) and `api/robit` (261).

The API half is package A3's `crates/mekanism-api/src/robit.rs`; this crate reuses it.
Screens are package D5; the item is package E13 (`mekanism-items/src/item/robit.rs`).

| Mekanism | Rust | State |
|---|---|---|
| `common/entity/EntityRobit.java` (809) | `src/entity.rs`, `src/state.rs`, `src/energy.rs`, `src/inventory.rs`, `src/smelting.rs` | `RobitPackage::register` declares a fire-immune PathfinderMob in MISC; see `docs/gaps/port-n14.md` for the summon flag |
| `EntityRobit.getDefaultAttributes` (143-145) | `entity::RobitDefaults::attributes` | ported + tested |
| `EntityRobit`'s constructor navigation wishes (200-202) | `entity::RobitNavigationSetup` | ported as data (the writes need a mob handle) |
| `EntityRobit.defineSynchedData` (268-278) | `state::RobitState::default`, `entity::RobitDefaults` | ported + tested |
| `EntityRobit.getRoundedTravelEnergy` (280-282) | `energy::travel_cost` | ported + tested (`Mth.ceil(1.5 * sqrt(d2))`) |
| `EntityRobit.onRemovedFromLevel` (284-293) | — | **not ported**: the chunk ticket needs `ServerLevel.getChunkSource` (gap row 6) |
| `EntityRobit.tick` home check (295-320) | `entity::home_check`, `entity::checks_home` | decision ported + tested; the block lookup and the discard need the entity |
| `EntityRobit.baseTick` (322-359) | `energy::RobitSpend::travel`, `inventory::collect_items`, `entity::home_check` | ported as decisions + tested |
| `EntityRobit.isItemValid` (361-363) | `entity::item_is_valid` | ported + tested |
| `EntityRobit.collectItems` (365-381) | `inventory::collect_items`, `entity::pickup_box`, `entity::pickup_sound_pitch` | ported + tested (1.5-block inflation, one pile a tick, the sound's two draws) |
| `EntityRobit.goHome` (383-403) | — | **not ported**: `MekanismTeleportEvent.Robit` exists in A3 (`mekanism-api/src/event.rs:52`), but `teleport`/`snapTo` and the chunk-loading dimension lookup are the entity's (gap rows 3, 6) |
| `EntityRobit.isOnChargepad` (405-407) | `entity::home_check`'s `chargepad` argument | the *rule* is ported; the chargepad block entity is package E17's and the lookup needs a level block-entity read in the entity's tick |
| `EntityRobit.mobInteract` (409-429) | `entity::interaction`, `entity::configurator_drops` | decision ported + tested; the menu opening is `mekanism-menus`' (`entity::open_entity_menu`) and needs the entity |
| `EntityRobit.getItemVariant` (431-446) | `entity::item_variant`, `entity::DropSecurity` | the Robit's own three components ported + tested; the energy and item containers are `ContainerType.ENERGY`/`ITEM`'s (`mekanism-components`) |
| `EntityRobit.drop` (448-456) | `entity::drop_position`, `entity::drop_motion`, `DROP_PICKUP_DELAY` | ported + tested; the spawn is `LevelRef::spawn_item_with_motion` |
| `EntityRobit.popExperience` (458-466) | — | B6's recipe monitor (`recipesUsed`); `mekanism-menus::recipes_used` owns the stored list |
| `EntityRobit.getScaledProgress` (468-470) | `smelting::smelting_progress` | ported + tested |
| `EntityRobit.addAdditionalSaveData`/`readAdditionalSaveData` (472-498) | `state::RobitState::to_compound`/`from_compound`, `state::robit_state_codec` | ported + tested under Mekanism's own NBT keys |
| `EntityRobit.actuallyHurt` (500-507) | `entity::refills_health` | ported + tested (`generic_kill` excepted) |
| `EntityRobit.onDamageTaken` (509-516) | `energy::damage_drain` | ported + tested (1,000 an operation per damage point) |
| `EntityRobit.setHome`/`getHome` (518-529) | `state::RobitStateHandle::set_home`/`home` | ported |
| `EntityRobit.isPushable` (531-534) | `entity::is_pushable` | ported + tested |
| `EntityRobit.getOwner`/`getOwnerName`/`getOwnerUUID`/`setOwnerUUID` (536-585) | `state::RobitStateHandle::owner`/`owner_name`/`owner_entity`/`set_owner`, `state::owner_update` | ported + tested |
| `EntityRobit.getSecurityMode`/`setSecurityMode` (551-565) | `state::RobitStateHandle::security_mode`/`set_security_mode` | the state change is ported; `EntitySecurityUtils.securityChanged` is `mekanism-security`'s and needs a server host |
| `EntityRobit.open`/`close` (567-573) | `mekanism-menus::entity::open_entity_menu`/`close_entity_menu` | B9 owns the `playersUsing` list |
| `EntityRobit.getFollowing`/`setFollowing`/`getDropPickup`/`setDropPickup` (587-601) | `state::RobitStateHandle::following`/`set_following`/`drop_pickup`/`set_drop_pickup` | ported |
| `EntityRobit.getInventorySlots`/`getContainerInventorySlots` (603-621) | `inventory::RobitSlotLayout`, `inventory::menu_slots` | ported + tested (30 slots, 3 menu slices) |
| `EntityRobit.getRecipeType`/`createNewCachedRecipe`/`getRecipeContainers` (623-675) | `smelting::tracked_recipe_errors`, `smelting::energy_per_tick`, `SMELTING_TICKS` | the numbers are ported; the cache is B6's `mekanism_recipes::cache::OneInputCachedRecipe` |
| `EntityRobit.getWarningCheck`/`addContainerTrackers` (677-694) | `smelting::SmeltingErrors`, `smelting::SmeltingWarnings` | ported + tested |
| `EntityRobit.getWorldPosCallable` (696-710) | `mekanism-menus`' `MenuOwner`/`Validity` | B9 owns the menu validity; the moving-position rule is `stillValid`'s |
| `EntityRobit.isDefaultSkinManuallySelected`/`set…` (712-718) | `state::RobitStateHandle::default_skin_manually_selected`/`set_…` | ported |
| `EntityRobit.getSkinId`/`getSkin`/`setSkin` (720-759) | `state::RobitStateHandle::skin`/`set_skin`, `skin::plan_skin_change`, `state::resolve_skin` | ported + tested (access, fallback, unlock, base-skin marking) |
| `EntityRobit.getModelTexture` (761-808) | `skin::AnimatedTextures`, `skin::RobitSkinLookup::model_texture` | ported + tested (every third tick of movement, wrap, the empty-textures cases) |
| `common/entity/ai/RobitAIBase.java` (101) | `ai::Movement`, `ai::hop`, `ai::squared_distance` | ported + tested (ten ticks between recalculations, the 144-squared hop, vanilla's draw order) |
| `common/entity/ai/RobitAIFollow.java` (60) | `ai::Follow`, `AttachmentKey::read` | ported + tested (4-block start, 2-block stop, energy, dimension, the look-at when idle) |
| `common/entity/ai/RobitAIPickup.java` (72) | `ai::Pickup`, `ai::nearest_reachable`, `PICKUP_SEARCH_RADIUS` | ported + tested (10-block search, energy, the flag); the level box query visits item entities and navigation probes their paths |
| `EntityRobit.registerGoals` (247-255) | `ai::RobitGoals` (`EntityPart::register_goals`) | pickup 1, follow 2, vanilla player look and random look 3, float 4 |
| `common/entity/RobitPrideSkinData.java` (38) | `skin::RobitPrideSkinData`, `skin::PRIDE_VALUES` | ported + tested (all 11 flags' colours, lower-case names) |
| `common/registries/MekanismRobitSkins.java` (90) | `skin::BASE`/`ALLAY`/`PRIDE_SKINS`/`base_skins`/`skin_lookup`, `state::resolve_skin` | ported + tested; the datapack registry declaration is A3's (`declare_robit_skin_datapack_registry`) |
| `common/network/to_server/robit/PacketRobitName.java` (100) | `packets::EASTER_EGGS`/`easter_egg_skins`/`random_easter_egg_skin`/`rename_changes_skin`; the payload itself is C5's (`mekanism-network/src/to_server/robit.rs`) | the Easter eggs are ported + tested; C5's handler keeps its `LATER(E19)` note (gap row 7) |
| `common/network/to_server/robit/PacketRobitSkin.java` (42) | `state::RobitStateHandle::set_skin`; the payload is C5's | the skin change is ported; the handler is C5's (gap row 7) |
| `api/robit/*.java` (261) | `mekanism-api/src/robit.rs` (package A3) | reused, not re-ported |
| `common/item/ItemRobit.java` (128) | `mekanism-items/src/item/robit.rs` (package E13) | reused; the spawn sequence's component copying is a gap row 5 |
| `common/inventory/container/entity/robit/*.java` (192) | `mekanism-menus/src/entity.rs` (package B9) + `inventory::menu_slots` | B9 owns the menus; E19 owns which slots each shows |
| `common/entity/EntityFlame.java`, `ArmorSpawnable.java` | — | not E19's: the flame is E14's (`docs/mekanism-map.md` §4) |

## Tests

Run `cargo test -p mekanism-robit` through the port workspace sandbox.
