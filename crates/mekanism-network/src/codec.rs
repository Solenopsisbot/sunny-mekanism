// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Small codecs shared by several payloads: Mekanism's `ByIdMap` enums, optional doubles and the
//! `SecurityMode`/`WindowType` bridges that are not one-to-one derivations.

/// Declares an enum whose `StreamCodec` is
/// `ByteBufCodecs.idMapper(ByIdMap.continuous(T::ordinal, values(), WRAP))`.
///
/// The wire form is a `u32` tag, and a tag past the last variant wraps modulo the count exactly
/// as `ByIdMap.continuous(..., OutOfBoundsStrategy.WRAP)` does, so a value the sender could not
/// have meant still decodes to a variant instead of failing the whole payload.
macro_rules! wrap_id_enum {
    (
        $(#[$meta:meta])*
        $name:ident { $($(#[$vmeta:meta])* $variant:ident = $tag:literal),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
        }

        impl $name {
            /// Every variant, in ordinal order (`values()`).
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// The variant's ordinal, which is the id `ByIdMap` maps (`ordinal()`).
            pub const fn tag(self) -> u32 {
                match self {
                    $(Self::$variant => $tag,)+
                }
            }

            /// The variant for a tag, wrapping out-of-range ids like `ByIdMap.WRAP`.
            pub fn from_tag(tag: u32) -> Self {
                let all = Self::ALL;
                all[(tag % all.len() as u32) as usize]
            }
        }

        impl mod_api::wire::Wire for $name {
            const MIN: usize = <u32 as mod_api::wire::Wire>::MIN;

            fn describe(_: &mut mod_api::wire::WireSchema) -> u64 {
                mod_api::wire::WireSchema::leaf(concat!("mekanism:", stringify!($name), ":wrap-id"))
            }

            fn put(&self, out: &mut mod_api::wire::Writer) {
                out.put(&self.tag());
            }

            fn take(
                input: &mut mod_api::wire::Reader<'_>,
            ) -> Result<Self, mod_api::wire::WireError> {
                Ok(Self::from_tag(input.take::<u32>()?))
            }
        }
    };
}

pub(crate) use wrap_id_enum;

wrap_id_enum! {
    /// Which mouse button opened a side-configuration interaction
    /// (`mekanism.common.network.MekClickType`).
    MekClickType {
        /// A left click (`LEFT`).
        Left = 0,
        /// A right click (`RIGHT`).
        Right = 1,
        /// A shift-left click (`SHIFT_LEFT`).
        ShiftLeft = 2,
    }
}

impl MekClickType {
    /// The click type for a left click, shifted or not (`MekClickType.left`).
    pub const fn left(holding_shift: bool) -> Self {
        if holding_shift {
            Self::ShiftLeft
        } else {
            Self::Left
        }
    }
}

wrap_id_enum! {
    /// Which of a player's gear items a state update is about
    /// (`PacketGearStateUpdate.GearType`).
    GearType {
        /// The jetpack (`JETPACK`).
        Jetpack = 0,
        /// The scuba mask (`SCUBA_MASK`).
        ScubaMask = 1,
        /// The gravitational modulator (`GRAVITATIONAL_MODULATOR`).
        GravitationalModulator = 2,
    }
}

wrap_id_enum! {
    /// What a gauge dropper interaction moves (`PacketDropperUse.DropperAction`).
    DropperAction {
        /// Fill the held dropper from the tank (`FILL_DROPPER`).
        FillDropper = 0,
        /// Drain the held dropper into the tank (`DRAIN_DROPPER`).
        DrainDropper = 1,
        /// Empty the tank into the world (`DUMP_TANK`).
        DumpTank = 2,
    }
}

wrap_id_enum! {
    /// Which of a machine's tanks a dropper interaction targets
    /// (`PacketDropperUse.TankType`).
    TankType {
        /// A chemical tank (`CHEMICAL_TANK`).
        ChemicalTank = 0,
        /// A fluid tank (`FLUID_TANK`).
        FluidTank = 1,
    }
}

wrap_id_enum! {
    /// Which client-side bolt rendering a lightning payload asks for
    /// (`PacketLightningRender.LightningPreset`).
    LightningPreset {
        /// The magnetic attraction (repulsion unit) bolt (`MAGNETIC_ATTRACTION`).
        MagneticAttraction = 0,
        /// The tool's area-of-effect bolt (`TOOL_AOE`).
        ToolAoe = 1,
    }
}

wrap_id_enum! {
    /// The one menu a client can ask the server to open by itself
    /// (`PacketOpenGui.GuiType`).
    GuiType {
        /// The module tweaker, opened from a MekaSuit piece's module window
        /// (`MODULE_TWEAKER`).
        ModuleTweaker = 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::wire::Writer;

    #[test]
    fn a_wrap_id_enum_wraps_a_tag_past_its_last_variant() {
        // ByIdMap.continuous(..., WRAP): `Math.floorMod(id, values.length)`.
        assert_eq!(MekClickType::from_tag(0), MekClickType::Left);
        assert_eq!(MekClickType::from_tag(2), MekClickType::ShiftLeft);
        assert_eq!(MekClickType::from_tag(3), MekClickType::Left);
        assert_eq!(MekClickType::from_tag(5), MekClickType::ShiftLeft);
        assert_eq!(GearType::from_tag(4), GearType::ScubaMask);
        assert_eq!(MekClickType::left(true), MekClickType::ShiftLeft);
        assert_eq!(MekClickType::left(false), MekClickType::Left);
    }

    #[test]
    fn a_wrap_id_enum_is_one_u32_tag() {
        let mut writer = Writer::new();
        writer.put(&TankType::FluidTank);
        assert!(writer.error().is_none());
        assert_eq!(writer.into_bytes(), 1u32.to_le_bytes().to_vec());
    }
}
