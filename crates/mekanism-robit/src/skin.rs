// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Robit skins (`MekanismRobitSkins`, `RobitPrideSkinData`) and the texture cycle.
//!
//! A skin is datapack data (`mekanism:robit_skin/*.json`), decoded by package A3's
//! [`mekanism_api::robit`]. This module owns what the Robit itself does with a skin: the ids of the
//! built-in skins, the pride colour lists, the fallback to the base skin when a key does not
//! resolve, the unlock check `EntityRobit.setSkin` performs, and the every-three-ticks texture
//! cycle a moving Robit runs.

use mekanism_api::robit::BASE_SKIN_ID;
use mekanism_api::security::SecurityMode;
use mod_api::Identifier;

/// `net.minecraft.util.CommonColors.WHITE`: the white a pride flag uses.
pub const COMMON_WHITE: u32 = 0xFFFF_FFFF;

/// `net.minecraft.util.CommonColors.BLACK`: the black a pride flag uses.
pub const COMMON_BLACK: u32 = 0xFF00_0000;

/// A pride flag a Robit skin can wear (`RobitPrideSkinData`), with its colours top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RobitPrideSkinData {
    /// The rainbow flag.
    Pride,
    /// The lesbian flag.
    Lesbian,
    /// The transgender flag.
    Trans,
    /// The aromantic flag.
    Aro,
    /// The asexual flag.
    Ace,
    /// The bisexual flag.
    Bi,
    /// The non-binary flag.
    Enby,
    /// The pansexual flag.
    Pan,
    /// The gay (vincian) flag.
    Gay,
    /// The agender flag.
    Agender,
    /// The genderfluid flag.
    Genderfluid,
}

/// `RobitPrideSkinData.VALUES`: every pride flag, in the enum's declaration order, which is also
/// the order the skins register in.
pub const PRIDE_VALUES: [RobitPrideSkinData; 11] = [
    RobitPrideSkinData::Pride,
    RobitPrideSkinData::Lesbian,
    RobitPrideSkinData::Trans,
    RobitPrideSkinData::Aro,
    RobitPrideSkinData::Ace,
    RobitPrideSkinData::Bi,
    RobitPrideSkinData::Enby,
    RobitPrideSkinData::Pan,
    RobitPrideSkinData::Gay,
    RobitPrideSkinData::Agender,
    RobitPrideSkinData::Genderfluid,
];

impl RobitPrideSkinData {
    /// The flag's colours, as opaque ARGB, in `RobitPrideSkinData`'s declaration order.
    pub const fn color(self) -> &'static [u32] {
        match self {
            Self::Pride => &[
                0xFFD1_2229,
                0xFFF6_8A1E,
                0xFFFD_E01A,
                0xFF00_7940,
                0xFF24_408E,
                0xFF73_2982,
            ],
            Self::Lesbian => &[
                0xFFD5_2D00,
                0xFFEA_6820,
                0xFFFA_8F47,
                0xFFFD_D1B3,
                0xFFE9_B8D6,
                0xFFC8_5E9E,
                0xFFB2_4687,
                0xFFA3_0262,
            ],
            Self::Trans => &[0xFF5B_CEFA, 0xFFF5_A9B8, COMMON_WHITE, 0xFFF5_A9B8],
            Self::Aro => &[
                0xFF3D_A745,
                0xFFA7_D37A,
                COMMON_WHITE,
                0xFFAB_ABAB,
                COMMON_BLACK,
            ],
            Self::Ace => &[COMMON_BLACK, 0xFFAB_ABAB, COMMON_WHITE, 0xFF7E_287F],
            Self::Bi => &[
                0xFFD5_1673,
                0xFFD5_1673,
                0xFF9B_4F97,
                0xFF1E_419B,
                0xFF1E_419B,
            ],
            Self::Enby => &[0xFFF7_EE37, COMMON_WHITE, 0xFF8A_5FA7, COMMON_BLACK],
            Self::Pan => &[
                0xFFED_1F8C,
                0xFFED_1F8C,
                0xFFFC_DB04,
                0xFFFC_DB04,
                0xFF48_ADE3,
                0xFF48_ADE3,
            ],
            Self::Gay => &[
                0xFF07_8D70,
                0xFF26_CEAA,
                0xFF99_E8C2,
                COMMON_WHITE,
                0xFF7B_ADE3,
                0xFF50_49CB,
                0xFF3E_1A78,
            ],
            Self::Agender => &[
                COMMON_BLACK,
                0xFF99_9999,
                COMMON_WHITE,
                0xFFA1_CF77,
                COMMON_WHITE,
                0xFF99_9999,
            ],
            Self::Genderfluid => &[
                0xFFFD_64B0,
                COMMON_WHITE,
                0xFF99_32CC,
                COMMON_BLACK,
                0xFF41_69E1,
            ],
        }
    }

    /// The flag's name lower-cased in the root locale (`lowerCaseName`), which is the skin's path.
    pub const fn lower_case_name(self) -> &'static str {
        match self {
            Self::Pride => "pride",
            Self::Lesbian => "lesbian",
            Self::Trans => "trans",
            Self::Aro => "aro",
            Self::Ace => "ace",
            Self::Bi => "bi",
            Self::Enby => "enby",
            Self::Pan => "pan",
            Self::Gay => "gay",
            Self::Agender => "agender",
            Self::Genderfluid => "genderfluid",
        }
    }

    /// The skin key this flag registers under (`mekanism:<lowerCaseName>`).
    pub fn skin_id(self) -> Identifier {
        Identifier::parse(&format!("mekanism:{}", self.lower_case_name()))
            .expect("a pride skin id is a valid identifier")
    }
}

/// `MekanismRobitSkins.BASE`: the skin every Robit starts with, and the registry's default key.
pub const BASE: &str = BASE_SKIN_ID;

/// `MekanismRobitSkins.ALLAY`: the allay skin, unlocked by an advancement.
pub const ALLAY: &str = "mekanism:allay";

/// `MekanismRobitSkins.BASE_SKIN_TEXTURE`: the atlas sprite a skin's `#robit` reference falls back
/// to (`Mekanism.rl("robit")`).
pub const BASE_SKIN_TEXTURE: &str = "mekanism:robit";

/// `MekanismRobitSkins.PRIDE_SKINS`: every pride flag's skin key, in `PRIDE_VALUES` order.
pub const PRIDE_SKINS: [(RobitPrideSkinData, &str); 11] = [
    (RobitPrideSkinData::Pride, "mekanism:pride"),
    (RobitPrideSkinData::Lesbian, "mekanism:lesbian"),
    (RobitPrideSkinData::Trans, "mekanism:trans"),
    (RobitPrideSkinData::Aro, "mekanism:aro"),
    (RobitPrideSkinData::Ace, "mekanism:ace"),
    (RobitPrideSkinData::Bi, "mekanism:bi"),
    (RobitPrideSkinData::Enby, "mekanism:enby"),
    (RobitPrideSkinData::Pan, "mekanism:pan"),
    (RobitPrideSkinData::Gay, "mekanism:gay"),
    (RobitPrideSkinData::Agender, "mekanism:agender"),
    (RobitPrideSkinData::Genderfluid, "mekanism:genderfluid"),
];

/// The skin key of `flag` (`MekanismRobitSkins.PRIDE_SKINS.get(flag)`).
pub fn pride_skin_id(flag: RobitPrideSkinData) -> Identifier {
    flag.skin_id()
}

/// The base skin's key, parsed once (`MekanismRobitSkins.BASE`).
pub fn base_skin() -> Identifier {
    Identifier::parse(BASE).expect("mekanism:robit is a valid identifier")
}

/// The skin keys the built-in datapack ships: the base skin, the allay skin and the pride skins,
/// in registration order (`MekanismRobitSkins`' datapack keys).
pub fn base_skins() -> Vec<Identifier> {
    let mut skins = vec![
        base_skin(),
        Identifier::parse(ALLAY).expect("mekanism:allay is a valid identifier"),
    ];
    skins.extend(PRIDE_VALUES.iter().map(|flag| flag.skin_id()));
    skins
}

/// A resolved skin (`MekanismRobitSkins.SkinLookup`): its key plus the datapack's textures and
/// custom model, or nothing when the key did not resolve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RobitSkinLookup {
    /// The key the skin resolved to: the requested one, or [`BASE`] when it did not exist.
    pub name: Identifier,
    /// The skin's textures, cycled while it moves. Empty means the base texture.
    pub textures: Vec<Identifier>,
    /// The skin's custom model (`models/<path>.json`), when it has one.
    pub custom_model: Option<Identifier>,
}

impl RobitSkinLookup {
    /// A lookup of the base skin with `textures`.
    pub fn base(textures: Vec<Identifier>) -> Self {
        Self {
            name: base_skin(),
            textures,
            custom_model: None,
        }
    }

    /// Whether this lookup fell back to the base skin because the requested key did not exist
    /// (`MekanismRobitSkins.lookup` answering `BASE`).
    pub fn fell_back(&self, requested: &Identifier) -> bool {
        self.name.as_str() == BASE && requested.as_str() != BASE
    }

    /// Whether the skin has no textures at all, so `getModelTexture` resets a non-base skin to base
    /// and throws for the base one.
    pub fn has_no_textures(&self) -> bool {
        self.textures.is_empty()
    }

    /// The texture this skin shows this tick (`getModelTexture`'s texture selection), or `None`
    /// when the base skin itself has no textures (`IllegalStateException`).
    pub fn model_texture(
        &self,
        cycle: &mut AnimatedTextures,
        tick_count: i32,
        moved: bool,
    ) -> Option<Identifier> {
        let index = cycle.texture_index(tick_count, moved, self.textures.len())?;
        self.textures.get(index).cloned()
    }
}

/// Resolves the skin `requested`, falling back to [`BASE`] when `exists` says it is not a
/// registered skin (`MekanismRobitSkins.lookup`).
///
/// `skin_of` returns the textures and custom model of a registered key.
pub fn skin_lookup(
    requested: &Identifier,
    exists: impl Fn(&Identifier) -> bool,
    skin_of: impl Fn(&Identifier) -> (Vec<Identifier>, Option<Identifier>),
) -> RobitSkinLookup {
    let name = if exists(requested) {
        requested.clone()
    } else {
        base_skin()
    };
    let (textures, custom_model) = skin_of(&name);
    RobitSkinLookup {
        name,
        textures,
        custom_model,
    }
}

/// The texture cycle a moving Robit runs (`EntityRobit.lastTextureUpdate`/`textureIndex`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnimatedTextures {
    last_update: i32,
    index: usize,
}

impl AnimatedTextures {
    /// A cycle that has never advanced, showing the first texture.
    pub const fn new() -> Self {
        Self {
            last_update: 0,
            index: 0,
        }
    }

    /// The index this tick's texture has.
    ///
    /// Java's rule: a skin with one texture always shows it; a skin with more advances one texture
    /// on every third tick (`tickCount % 3 == 0`) in which the Robit moved more than `0.001` on
    /// either the X or the Z axis, checked at most once a tick, and wraps at the end.
    ///
    /// `None` when there is no texture to show (a skin with none), which Java answers by resetting
    /// to the base skin or throwing.
    pub fn texture_index(
        &mut self,
        tick_count: i32,
        moved: bool,
        texture_count: usize,
    ) -> Option<usize> {
        if texture_count == 0 {
            return None;
        }
        if texture_count == 1 {
            self.index = 0;
        } else {
            if self.last_update < tick_count {
                self.last_update = tick_count;
                if moved && tick_count % 3 == 0 {
                    self.index = self.index.wrapping_add(1);
                }
            }
            if self.index >= texture_count {
                self.index %= texture_count;
            }
        }
        Some(self.index)
    }

    /// Whether the Robit moved enough this tick to animate (`Math.abs(getX() - xo) +
    /// Math.abs(getZ() - zo) > 0.001`).
    pub fn moved(delta_x: f64, delta_z: f64) -> bool {
        delta_x.abs() + delta_z.abs() > 0.001
    }

    /// The index the cycle is showing.
    pub const fn index(self) -> usize {
        self.index
    }
}

/// What `EntityRobit.setSkin` does for one request, so the decision can be tested without an
/// entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkinChange {
    /// The Robit already wears that skin, so nothing changes (`setSkin` answers `true` early).
    Unchanged {
        /// The skin it wears.
        skin: Identifier,
    },
    /// The change went through.
    Applied {
        /// The skin it now wears.
        skin: Identifier,
        /// Whether picking the base skin marks it as manually chosen
        /// (`setDefaultSkinManuallySelected(true)`).
        default_selected: bool,
        /// Whether the change came from an unknown key falling back to the base skin.
        fell_back: bool,
    },
    /// The player may not use the Robit, or has not unlocked the skin (`setSkin` answers `false`).
    Refused {
        /// Why it was refused.
        reason: SkinRefusal,
    },
}

/// Why `setSkin` refused a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkinRefusal {
    /// The player has no security clearance on this Robit.
    NoAccess,
    /// The player has not unlocked the skin.
    Locked,
}

/// `EntityRobit.setSkin`'s decision, without the entity.
///
/// `player` being `None` is the internal path (a holiday skin, an Easter egg, the datapack's own
/// reset): security and the unlock check are skipped, as Java skips them when its `player` argument
/// is null. `Some(can_access, unlocked)` is a player's request: security first, then the unlock
/// check on the key the lookup resolved to.
pub fn plan_skin_change(
    current: &Identifier,
    requested: &Identifier,
    player: Option<(bool, bool)>,
    exists: impl Fn(&Identifier) -> bool,
) -> SkinChange {
    if current == requested {
        return SkinChange::Unchanged {
            skin: current.clone(),
        };
    }
    let Some((can_access, unlocked)) = player else {
        // Internal path: the requested key is used as-is, without the fallback.
        return SkinChange::Applied {
            skin: requested.clone(),
            default_selected: requested.as_str() == BASE,
            fell_back: false,
        };
    };
    if !can_access {
        return SkinChange::Refused {
            reason: SkinRefusal::NoAccess,
        };
    }
    let fell_back = !exists(requested);
    let skin = if fell_back {
        base_skin()
    } else {
        requested.clone()
    };
    if current == &skin {
        return SkinChange::Unchanged { skin };
    }
    if !unlocked {
        return SkinChange::Refused {
            reason: SkinRefusal::Locked,
        };
    }
    SkinChange::Applied {
        skin: skin.clone(),
        default_selected: skin.as_str() == BASE,
        fell_back,
    }
}

/// The skin a Robit wears when it has none (`MekanismRobitSkins.BASE`, the registry's default).
pub const DEFAULT_SKIN: &str = BASE;

/// The security mode a new Robit starts with (`defineSynchedData`: `SecurityMode.PUBLIC`).
pub const DEFAULT_SECURITY_MODE: SecurityMode = SecurityMode::Public;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pride_flags_keep_mekanisms_colours_and_names() {
        // RobitPrideSkinData's values, read straight from its declaration.
        assert_eq!(
            RobitPrideSkinData::Pride.color(),
            &[
                0xFFD12229, 0xFFF68A1E, 0xFFFDE01A, 0xFF007940, 0xFF24408E, 0xFF732982
            ]
        );
        assert_eq!(
            RobitPrideSkinData::Trans.color(),
            &[0xFF5BCEFA, 0xFFF5A9B8, COMMON_WHITE, 0xFFF5A9B8]
        );
        assert_eq!(
            RobitPrideSkinData::Ace.color(),
            &[COMMON_BLACK, 0xFFABABAB, COMMON_WHITE, 0xFF7E287F]
        );
        assert_eq!(RobitPrideSkinData::Lesbian.color().len(), 8);
        assert_eq!(RobitPrideSkinData::Pan.color().len(), 6);
        assert_eq!(RobitPrideSkinData::Agender.color().len(), 6);
        assert_eq!(PRIDE_VALUES.len(), 11);
        assert_eq!(
            RobitPrideSkinData::Genderfluid.lower_case_name(),
            "genderfluid"
        );
        assert_eq!(RobitPrideSkinData::Enby.skin_id().as_str(), "mekanism:enby");
    }

    #[test]
    fn the_built_in_skins_are_the_base_the_allay_and_every_pride_skin() {
        let skins: Vec<String> = base_skins().iter().map(ToString::to_string).collect();
        assert_eq!(skins[0], "mekanism:robit");
        assert_eq!(skins[1], "mekanism:allay");
        assert_eq!(skins.len(), 2 + PRIDE_VALUES.len());
        assert_eq!(skins[2], "mekanism:pride");
        assert_eq!(skins[12], "mekanism:genderfluid");
        assert_eq!(
            PRIDE_SKINS[0],
            (RobitPrideSkinData::Pride, "mekanism:pride")
        );
        assert_eq!(
            pride_skin_id(RobitPrideSkinData::Lesbian).as_str(),
            "mekanism:lesbian"
        );
    }

    #[test]
    fn an_unknown_skin_key_falls_back_to_the_base_skin() {
        let allay = Identifier::parse("mekanism:allay").unwrap();
        let missing = Identifier::parse("addon:does_not_exist").unwrap();
        let textures = vec![Identifier::parse("mekanism:allay").unwrap()];

        let known = skin_lookup(
            &allay,
            |id| id.as_str() == "mekanism:allay",
            |_| (textures.clone(), None),
        );
        assert_eq!(known.name.as_str(), "mekanism:allay");
        assert!(!known.fell_back(&allay));

        let fell_back = skin_lookup(
            &missing,
            |id| id.as_str() == "mekanism:allay",
            |_| (textures.clone(), None),
        );
        assert_eq!(fell_back.name.as_str(), BASE);
        assert!(fell_back.fell_back(&missing));
        assert_eq!(fell_back.textures, textures);
    }

    #[test]
    fn set_skin_checks_access_then_the_fallback_then_the_unlock() {
        let base = base_skin();
        let allay = Identifier::parse("mekanism:allay").unwrap();
        let exists = |id: &Identifier| id.as_str() == "mekanism:allay";

        // Already wearing it: nothing to do, and no checks run.
        assert_eq!(
            plan_skin_change(&allay, &allay, Some((false, false)), exists),
            SkinChange::Unchanged {
                skin: allay.clone()
            }
        );
        // No clearance.
        assert_eq!(
            plan_skin_change(&base, &allay, Some((false, true)), exists),
            SkinChange::Refused {
                reason: SkinRefusal::NoAccess
            }
        );
        // Not unlocked.
        assert_eq!(
            plan_skin_change(&base, &allay, Some((true, false)), exists),
            SkinChange::Refused {
                reason: SkinRefusal::Locked
            }
        );
        // Unlocked: applied, and the base skin is never marked as chosen here.
        assert_eq!(
            plan_skin_change(&base, &allay, Some((true, true)), exists),
            SkinChange::Applied {
                skin: allay.clone(),
                default_selected: false,
                fell_back: false,
            }
        );
        // A missing key falls back to the base skin, which marks it as chosen by hand.
        let missing = Identifier::parse("addon:gone").unwrap();
        assert_eq!(
            plan_skin_change(&allay, &missing, Some((true, true)), exists),
            SkinChange::Applied {
                skin: base.clone(),
                default_selected: true,
                fell_back: true,
            }
        );
        // Falling back onto the skin it already wears changes nothing.
        assert_eq!(
            plan_skin_change(&base, &missing, Some((true, true)), exists),
            SkinChange::Unchanged { skin: base.clone() }
        );
        // The internal path (no player) skips both checks and does not fall back.
        assert_eq!(
            plan_skin_change(&allay, &missing, None, exists),
            SkinChange::Applied {
                skin: missing.clone(),
                default_selected: false,
                fell_back: false,
            }
        );
        // Choosing the base skin by hand is recorded.
        assert_eq!(
            plan_skin_change(&allay, &base, None, exists),
            SkinChange::Applied {
                skin: base.clone(),
                default_selected: true,
                fell_back: false,
            }
        );
    }

    #[test]
    fn a_moving_robit_advances_its_texture_every_third_tick() {
        let mut cycle = AnimatedTextures::new();
        // One texture: always the first, whatever the movement.
        for tick in 0..10 {
            assert_eq!(cycle.texture_index(tick, true, 1), Some(0));
        }
        // Three textures, standing still: no advance.
        assert_eq!(cycle.texture_index(3, false, 3), Some(0));
        assert_eq!(cycle.texture_index(6, false, 3), Some(0));
        // Moving: advance on ticks divisible by three only.
        assert_eq!(cycle.texture_index(7, true, 3), Some(0));
        assert_eq!(cycle.texture_index(8, true, 3), Some(0));
        assert_eq!(cycle.texture_index(9, true, 3), Some(1));
        assert_eq!(cycle.texture_index(11, true, 3), Some(1));
        assert_eq!(cycle.texture_index(12, true, 3), Some(2));
        // And wrap around at the end.
        assert_eq!(cycle.texture_index(15, true, 3), Some(0));
        assert_eq!(cycle.index(), 0);
        // No textures at all: nothing to show (the base skin's error case).
        assert_eq!(cycle.texture_index(18, true, 0), None);
    }

    #[test]
    fn the_movement_threshold_is_the_axis_sum_over_a_thousandth() {
        assert!(AnimatedTextures::moved(0.002, 0.0));
        assert!(AnimatedTextures::moved(0.0, -0.002));
        assert!(!AnimatedTextures::moved(0.001, 0.0));
        assert!(!AnimatedTextures::moved(0.0, 0.0));
        // The two axes add, so two half-threshold moves still move it.
        assert!(AnimatedTextures::moved(0.0006, 0.0006));
    }

    #[test]
    fn the_model_texture_is_the_cycles_texture_of_the_lookup() {
        let first = Identifier::parse("mekanism:robit").unwrap();
        let second = Identifier::parse("mekanism:robit2").unwrap();
        let lookup = RobitSkinLookup::base(vec![first.clone(), second.clone()]);
        let mut cycle = AnimatedTextures::new();
        assert_eq!(lookup.model_texture(&mut cycle, 0, true), Some(first));
        assert_eq!(lookup.model_texture(&mut cycle, 3, true), Some(second));
        assert!(!lookup.has_no_textures());
        assert_eq!(
            RobitSkinLookup::base(Vec::new()).model_texture(&mut cycle, 0, false),
            None
        );
    }
}
