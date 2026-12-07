// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's remaining client glue: sounds, particles, key bindings, picture-in-picture and the
//! `client` root files (package E12b).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `client/sound` (9 files) | [`sound`]: the player-sound state machine, its registry, the six item sounds and the Geiger click |
//! | `client/particle` (7 files) | [`particle`]: the five particle kinds' motion and light, and the laser group's two submits |
//! | `client/key` (6 files) | [`key`]: `MekKeyBinding`'s toggle/repeat rules, the eleven bindings and the radial conflict context |
//! | `client/pip` (3 files) | [`pip`]: the compass's and the Robit skin preview's layout |
//! | `ClientTickHandler` | [`tick`]: the per-tick decisions (jetpack, scuba, vision, teleport, fog, scroll) |
//! | `SparkleAnimation` | [`sparkle`]: the six-sided multiblock sparkle |
//! | `SpecialColors` | [`colors`]: the two colour atlases |
//! | `ClientModuleHelper` | [`module_helper`]: the HUD element colours a module reports |
//! | `ClientRegistration` and `ClientRegistrationUtil` | [`registration`]: what gets registered where, as a plan |
//! | `MekanismClient` | [`client`]: key sync and the reset obligations |
//! | `ModelUtil`, `RobitSpriteUploader`, `MekanismModDisplayInfo` | [`model_util`], [`robit_sprite`], [`mod_display`] |
//!
//! Nothing here draws a screen or a block: those are packages D1–D5 (`mekanism-gui`,
//! `mekanism-screens`, `mekanism-machine-screens`, `mekanism-feature-screens`) and E10/E11
//! (`mekanism-render`). [`registration`] names what each of their entries is, and calls into the
//! crates that own them rather than re-creating any of it.

pub mod client;
pub mod colors;
pub mod key;
pub mod mod_display;
pub mod model_util;
pub mod module_helper;
pub mod particle;
pub mod pip;
pub mod registration;
pub mod robit_sprite;
pub mod sound;
pub mod sparkle;
pub mod tick;
