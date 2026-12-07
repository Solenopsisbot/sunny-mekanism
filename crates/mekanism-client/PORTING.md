# Porting ledger: package E12b — the rest of Mekanism's client glue

Upstream: `mekanism-src/src/main/java/mekanism/client/`, branch `26.3`
(Mekanism 10.8.0, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with
Mekanism's notice.

Package E12b of [../docs/mekanism-map.md](../docs/mekanism-map.md) §4, row E12, minus
`client/recipe_viewer/` (package E12a, its own crate). Crate `mekanism-client`.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/client
find sound particle key pip -name '*.java' | xargs wc -l            # 1593
wc -l ClientRegistration.java ClientRegistrationUtil.java ClientTickHandler.java \
      MekanismClient.java ClientModuleHelper.java ModelUtil.java RobitSpriteUploader.java \
      SparkleAnimation.java SpecialColors.java MekanismModDisplayInfo.java   # 1904
```

## What is ported, file by file

| Mekanism | Here | State |
|---|---|---|
| `sound/PlayerSound.java` (fade, subtitle cadence, position, volume rule) | `src/sound/mod.rs` (`PlayerSoundState`, `PlayerAudible`, `SoundTick`) | done, tested |
| `sound/SoundHandler.java` (the four maps, start/restart, the un-mute edge, tile sounds) | `src/sound/handler.rs` (`PlayerSounds`, `StartOutcome`, the tile-sound rules) | done, tested |
| `sound/JetpackSound`, `ScubaMaskSound`, `GravitationalModulationSound` | `src/sound/item.rs` (`jetpack_plays`, `scuba_mask_plays`, `gravitational_modulation_plays`) | done, tested |
| `sound/FlamethrowerSoundActive`, `FlamethrowerSoundIdle` | `src/sound/item.rs` (`active_plays`, `idle_plays`, `FlamethrowerUse`) | done, tested |
| `sound/GeigerSound.java` | `src/sound/geiger.rs` (`GeigerSound`, `subtitle_frequency`, `next_click`) | done, tested |
| `particle/LaserParticle.java` | `src/particle.rs` (`LaserParticle`, `direction_unit`, `bounds`) | done, tested; the quad is a gap (G1) |
| `particle/LaserParticleGroup.java` | `src/particle.rs` (`laser_submit_angles`, `laser_visible`) | done, tested |
| `particle/ScubaBubbleParticle.java` | `src/particle.rs` (`scuba_bubble_lifetime`, `scuba_bubble_age`) | done, tested |
| `particle/RadiationParticle.java` | `src/particle.rs` (`RADIATION_COLOUR`) | done, tested |
| `particle/JetpackFlameParticle.java`, `JetpackSmokeParticle.java` | `src/particle.rs` (`light_block_at_gamma`, `light_with_gamma`, `visible_at_age`) | done, tested |
| `key/MekKeyBinding.java` (toggle, repeat, `isDown`) | `src/key.rs` (`MekKeyBinding`, `KeyEvent`) | done, tested |
| `key/MekKeyBindingBuilder.java`, `MekanismKeyHandler.java` | `src/key.rs` (`bindings`, `Binding::registration`, `hand_mode_target`, `armour_mode_target`, `KeyAction`) | done, tested; the curios fallback is not ported (G4) |
| `key/MekKeyHandler.java` | `src/key.rs` (`is_key_pressed`, `is_radial_pressed`) | done, tested |
| `key/RadialConflictContext.java` | `src/key.rs` (`RadialContext`) | done, tested |
| `pip/CompassPiP.java` | `src/pip.rs` (`cardinals`, `cardinal_placement`, `coords_origin`, `compass_translate_y`) | done, tested; drawing is G2 |
| `pip/RobitSkinPreviewPiP.java` | `src/pip.rs` (`RobitSkinPreviewPiP`) | done, tested; drawing is G2 |
| `ClientTickHandler.java` | `src/tick.rs` (`is_jetpack_in_use`, `is_scuba_mask_on`, `teleport_plan`, `portal_particle_position`, `night_vision_step`, `scuba_speed_up`, `vision_fog_colour`, `vision_fog_planes`, `scale_far_plane`, `radial_selector_target`, `close_radial`, `scroll_mode_change`) | done, tested |
| `SparkleAnimation.java` | `src/sparkle.rs` (`SparkleAnimation`, `x_rot`, `y_rot`) | done, tested |
| `SpecialColors.java` | `src/colors.rs` (`SpecialColors`, `ObjectColour`, `TextColour`, both default tables) | done, tested |
| `ClientModuleHelper.java` | `src/module_helper.rs` (`ModuleHudLine`, `hud_element_enabled`, `hud_element_percent`, `hud_element`, `percent_colour`, `percent_text`, `default_module_specs`) | done, tested |
| `ClientRegistration.java`, `ClientRegistrationUtil.java` | `src/registration.rs` (the plan: 71 screens, 52 block entity renderers, 2 entity renderers, 5 particles, 4 HUD layers, 4 decoration sets, 6 models, 6 tints, 1 atlas, 10 keys, and the three colour/fog helpers) | done, tested |
| `MekanismClient.java` | `src/client.rs` (`ClientSession`, `key_update`, `KeySync`, `ResetScope::obligations`) | done, tested |
| `ModelUtil.java` | `src/model_util.rs` (`resolve_texture_slot`, `part_visibility`, `IDENTITY`) | partly; `computeExtents` is G3 |
| `RobitSpriteUploader.java` | `src/robit_sprite.rs` (the atlas id, location and two render types) | done, tested |
| `MekanismModDisplayInfo.java` | `src/mod_display.rs` (`DISPLAY_NAME_KEY`, `display_icon`) | done, tested |

## Decisions worth knowing

- **The registration class became a plan, not an event handler.** Mekanism's `ClientRegistration`
  is twenty `@SubscribeEvent` methods; a native mod answers one `Hooks` method each, and the wiring
  lives in the core crate. Every table here names the class that already exists in its own package
  (`mekanism-machine-screens`, `mekanism-feature-screens`, `mekanism-screens`, `mekanism-render`),
  and the ids are the ones Mekanism registers, so the wiring is one loop per table. Screen owners
  were derived from where each `Gui*` class actually lives in the port, not guessed.
- **A sound is state plus an engine handle.** `PlayerSound` extends vanilla's
  `AbstractTickableSoundInstance`, which follows a ticking sound for you; the mod API gives a
  `SoundRef` and `sound_fade`/`sound_move_to`/`sound_stop` instead. So the port keeps the part that
  is Mekanism's — the volume ramp, the subtitle cadence, the position fallback, the "may start
  silent" answer — as `PlayerSoundState::tick`, and the wiring applies its answer to the handle.
  `PlayerSounds.playing` is the engine's `instanceToChannel.containsKey`, which is what decides
  whether a sound needs replaying after the options are unmuted.
- **The un-mute replay is an edge, not a state.** `restartSounds` compares against the last value it
  saw (`hadPlayerSounds`), so the replay happens exactly once when the setting flips on; the port
  keeps that comparison in [`PlayerSounds::restart_sounds`] and the test pins "once, then never".
- **A muted engine still creates sounds.** Java consults `playerSoundsEnabled()` only for a sound
  that already exists, so a new one is created (silently) even while the option is at zero, and a
  sound is *not* restarted for a player who has gone (`isStopped`). Both are in
  `PlayerSounds::start` and both are tested.
- **`LightCoordsUtil.withBlock` is the API's packing.** E10 established that the API packs
  16 × sky in bits 0..8 and 16 × block in bits 8..16 (`FULL_BRIGHT = 0xF0F0`), so
  `light_with_gamma` replaces the high byte and keeps the low one. The 190/210 block level is
  Mekanism's own (`190 + (int) (20F * (1 - gamma))`), with Java's truncation.
- **`set_down`'s state is read back, not assumed.** A toggleable binding only flips when its context
  is active, and a non-toggleable one reports its press only once its context is; both branches ask
  `isDown()` after the write, as Java does, so a press that arrives in a screen is not lost — it
  reports when the context becomes active.
- **The mode key's two tests are different questions.** `isModeItem(player, slot, false)` excludes a
  radial item that has radial data, while `isModeItem(player, slot)` does not: the fall-through to
  the off hand needs the *second* on the main hand, so a radial item in the main hand blocks the off
  hand (the radial menu owns that press). `hand_mode_target` takes the three answers as facts,
  because a native mod cannot ask "does this stack's item implement a trait" (`ModeItem` is a trait,
  not a tag).
- **The jetpack's hover mode is not symmetric.** `if (!rising || descending) return
  !isOnGroundOrSleeping(player);` — so a hover jetpack with a screen open (which makes `rising`
  false) still lifts an airborne player. That is Mekanism's behaviour and the test pins it.
- **The fog's far plane has three regimes.** Below 20 blocks the enhancement stretches it — 24× for
  lava, an exponential for anything else, capped at 192 — and above 20 it is untouched. Then the
  module count scales it by `count^1.25 / maxStack`, which for a full stack of eight is about 2.4×,
  past vanilla's 192; that ordering (cap, then scale) is Java's.
- **`SparkleAnimation` keeps Java's turn order.** `pos.yRot(yaw).xRot(pitch)` turns about y first,
  so the port is `x_rot(y_rot(offset, yaw), pitch)`; reversing them moves every sparkle on the four
  side faces. The box's corners are inclusive (`size = corner2 - corner1 + 1`).
- **The colour atlas indices are the atlas pixels.** Entry *i* is the pixel at `(i % 16, i / 16)` of
  the carried `gui_objects.png`/`gui_text.png`, so the order in `OBJECT_COLOURS`/`TEXT_COLOURS` is a
  data contract with the shipped image and with any pack that recolours it. The atlas mechanics are
  E11's `lib_render::ColorAtlas`.
- **A module's HUD colour stays a `HudColor`.** The client config's three colours and the opacity are
  turned into ARGB by `mekanism_gear::mekasuit::hud_color_argb` (E15), so `ModuleHudLine` carries the
  colour *kind* and the wiring makes the one call; resolving it here would have meant a second copy
  of E15's darkening for `Faded`.

## Not ported in this package (with where the work goes)

| Mekanism | Why, and where |
|---|---|
| Drawing the compass's PiP and the Robit skin preview (`PictureInPictureRenderer`, `RegisterPictureInPictureRenderersEvent`) | The mod API has no picture-in-picture renderer: a `DrawContext` draws sprites, text and `GuiEntity` in the current screen's frame, and its `GuiEntityView`'s rect is documented as "what vanilla's picture-in-picture box is" but is drawn by the entity pipeline, not composited into a texture first. The compass's own layout is ported; the Robit preview needs a skin model submitted in a screen, which is `gui_entity`'s `Existing`/`Kind` route with the skin's block model — G2 |
| The laser's beam quad | `ParticleQuad.half_size` is one `f32` for both axes, so a beam (`energyScale` wide, `distance` long) cannot be expressed. The particle's state, bounds, life and light are ported; see G1 |
| `ClientRegistration`'s model events (`RegisterBlockStateModels`, `ModelEvent.RegisterLoaders/RegisterStandalone/BakingCompleted`) | A block's runtime model selection and a standalone model cache are E10's bake-time gaps (`docs/gaps/port-e10.md`). `MODELS` names the five models and the loader; the ids are unchanged |
| `registerBlockExtensions`, `registerClientExtensions` (armour render properties, the bounding block's particles, the fluid extensions) | The armour properties are E11's `armor/*`; the mod API's item/block extension surface (`register_client_item_extensions`) covers the item half but the fog and particle half needs the fluid extension points. `fluid_fog_colour`/`fluid_fog_render` keep the two decisions |
| `MekanismKeyHandler`'s curios fallback (`ICuriosHelper.findFirstCurioSlotTarget`) | The curios integration is Mekanism's own (`Mekanism.hooks.curios`), an optional mod bridge (port row F8). `armour_mode_target` takes the slot's answer as a fact |
| `ServerThread`-side pieces of `MekanismClient` (`PacketUtils.sendToServer`, the recipe map itself, `RVTransferUtils`) | The packet types are C5's, the recipe cache B7's, the recipe viewer's transfers E12a's. `ClientSession` keeps the rules (only a change is sent, an open screen releases a key, joining launches once) |
| `ModelUtil.computeExtents`, `makeTextureSlots`' model resolution | `computeExtents` needs the engine's block model resolver; `resolve_texture_slot` keeps the precedence rule. G3 |

## Wiring the core crate (LATER(E12b) notes to lift into `crates/mekanism/src/lib.rs`)

Nothing in this package is wired into `crates/mekanism`; each hook the core crate needs is here, so
the notes can be lifted one at a time:

| Where the note goes | What it does |
|---|---|
| `register` | `registrar.register_key_mapping(..)` for each of `registration::key_registrations()` (`MekanismKeyHandler.registerKeybindings`) |
| `client_setup` | `ClientRegistration.init`: `colors::SpecialColors::new()` into whatever keeps it, `module_helper::default_module_specs()` and `MEKASUIT_MODULE_MODELS_ID` (`addMekaSuitModuleModels`), and the tick handler's `PortableTeleports`/`ScrollIncrementer` state |
| `register_gui_layers` | `registration::HUD_LAYERS`, each calling `mekanism_render::hud::draw_*` with the values E11's ledger lists |
| `register_particle_providers`, `register_particle_groups` | `registration::PARTICLES` and the laser's group; the providers take this crate's `particle` maths |
| `register_menu_screen` | `registration::SCREENS`, through `MenuEntry::register_screen` (A8) with the factory from the owner crate |
| `register_entity_renderers`, `register_entity_layers`, item decorations, block tints, atlases | `registration::{ENTITY_RENDERERS, ITEM_DECORATIONS, TINTS, ATLASES, MODELS}` |
| `client_tick_pre` | `ClientTickHandler.onTick`: `tick::{is_jetpack_in_use, is_scuba_mask_on, night_vision_step, …}`, then `PlayerSounds::start`/`restart_sounds` and `GeigerSound` (`sound::handler`, `sound::geiger`) |
| `client_tick_post` | the same sounds' `tick`, applied to their `SoundRef`s through `sound_fade`/`sound_move_to`/`sound_stop`; `PlayerSounds::set_playing` from `sound_state` |
| `mouse_scrolling` | `tick::scroll_mode_change` with `mekanism_render::lib_render::ScrollIncrementer`, then C5's `ModeChange` packet and `MekanismStatusOverlay`'s timer |
| `compute_fog_color`, `render_fog` | `tick::{vision_fog_colour_for, vision_fog_planes, scale_far_plane}` |
| `client_player_clone`, `client_player_logging_in`, `client_player_logging_out`, `recipes_received` | `client::ClientSession::{join, leave, clone_respawn, recipes_received}` and `ResetScope::obligations` |
| `register_gui_layers`/`gui_layer_*` (the compass) | `pip::*` once the PiP gap lands (`docs/gaps/port-e12b.md` G2) |

## Checks

`cargo check -p mekanism-client --all-targets && cargo test -p mekanism-client && cargo clippy
-p mekanism-client --all-targets -- -D warnings -A clippy::needless_bool`.

124 tests.

The tests (one per behaviour) cover: the fade ramp and its cap, the fade down to silence, the
subtitle cadence (ticks 1, 61, 121), the counter reset after a silent tick, a paused tick rate, a
dead player, the config-scaled volume, the silent-player answer, the kept position, the Geiger
cadence per scale, the click's 0.05 factor, one click per new scale, the registry's create/keep/
restart/mute/no-player outcomes, the un-mute edge, the stopped sound, the clearing, the flamethrower
pair, the players' source and zero start volume, both volumes for `playerSoundsEnabled`, the UI
sound's master source, the tile volume's factor chain, the check interval, the hearing distance
(including the volume-scaled and relative cases), the muffling outcomes, the laser's placement,
bounds and two submits, the gamma's truncation and the API's light packing, the first-frame
hide, the scuba bubble's doubled life, the radiation colour, the ten bindings' keys and contexts,
the registration's translation of a binding, the toggle/repeat/context rules, the radial context, the
main-hand/off-hand decision and its radial block, the armour slot, the physical fallbacks, the
compass's four cardinals and their upright turns, the tilt, the coordinates' centring, the compass's
placement, the Robit preview's box, the jetpack's four cases, the scuba mask's four facts, the
teleport delay, the portal particle, the night-vision top-up/remove/keep rules, the scuba speed-up,
the fog colour and planes, the module scaling, the radial target and close, the scroll step and its
swallow, the sparkle's six faces and rotation order, the two atlases' 30 + 6 entries and their
fallback, a resource pack recolouring an entry, the HUD line colours and thresholds, the percentage
rounding, the three module specs, the texture-slot precedence, the part-visibility order, the
identity, the Robit atlas, the mod display's holiday icon, the key sync's change-only rule, the
join/leave edges, the respawn's dimension change, and the two reset scopes.
