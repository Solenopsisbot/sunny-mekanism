// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Structure validation for the industrial turbine (`TurbineValidator`).
//!
//! Java's `TurbineValidator extends CuboidStructureValidator`, so it answers the same three
//! questions and adds the turbine's own `postcheck`: the two horizontal sizes must be odd, the
//! rotational complex must sit on the middle column, the rotor column below it must be contiguous
//! and carry blades, the dispersers must cover the complex's whole plane, the coils must be
//! connected to the complex, and the condensers and vents must be above it.
//!
//! # The numbers
//!
//! - bounds `5 × 3 × 5` to `17 × 18 × 17`: the base must be odd, so `MAX_BASE` is 17 and the
//!   tallest a turbine can be is the framework's 18;
//! - `rotors = complex.y − min.y + 1` and `innerRadius = (min(length, width) − 3) / 2`; a turbine
//!   fails as too narrow when `innerRadius < rotors / 4`, i.e. the rotor column needs four blocks of
//!   radius per rotor above the first;
//! - the disperser plane is every position of the inside at the complex's height but the complex,
//!   `(length − 2) · (width − 2) − 1` of them;
//! - `lowerVolume = length · width · turbineHeight`, the volume the steam tank's capacity and the
//!   flow rate follow.

use crate::blocks::{TurbineBlock, TurbineBlocks};
use crate::turbine::{MAX_BASE, MAX_SIZE, RotorBlades, TurbineMultiblockData, VentData};
use mekanism_api::text::{EnumColor, LangEntry};
use mekanism_generators::GeneratorsConfig;
use mekanism_generators::lang::GeneratorsLang;
use mekanism_helpers::math::voxel::VoxelCuboid;
use mekanism_multiblock::data::MultiblockData;
use mekanism_multiblock::formation::{FormationResult, explore_default, text_of_pos};
use mekanism_multiblock::validator::{CasingType, CuboidRules};
use mekanism_multiblock::world::{StructureWorld, immutable, offset};
use mod_api::{BlockPos, Direction, Text};
use std::collections::HashSet;
use std::sync::Arc;

/// The smallest turbine (`new VoxelCuboid(5, 3, 5)`).
pub const MIN_BOUNDS: VoxelCuboid = VoxelCuboid::from_dimensions(5, 3, 5);

/// The largest turbine (`new VoxelCuboid(MAX_BASE, MAX_SIZE, MAX_BASE)`).
pub const MAX_BOUNDS: VoxelCuboid = VoxelCuboid::from_dimensions(MAX_BASE, MAX_SIZE, MAX_BASE);

/// The turbine's casing types (`TurbineValidator`).
pub struct TurbineRules {
    blocks: TurbineBlocks,
    /// Kept so the rules carry the module's settings, as Java's validator reads the static ones.
    config: Arc<GeneratorsConfig>,
    rotors: Arc<dyn RotorBlades>,
}

impl TurbineRules {
    /// Rules over the mod's block table, reading rotor blades through `rotors`.
    pub fn new(
        blocks: TurbineBlocks,
        config: Arc<GeneratorsConfig>,
        rotors: Arc<dyn RotorBlades>,
    ) -> Self {
        Self {
            blocks,
            config,
            rotors,
        }
    }

    /// The blocks the rules walk.
    pub const fn blocks(&self) -> TurbineBlocks {
        self.blocks
    }

    /// The module's live settings.
    pub fn config(&self) -> &GeneratorsConfig {
        &self.config
    }

    /// Whether `pos` holds `block` (`BlockType.is(state.getBlock(), …)`).
    fn is(&self, world: &dyn StructureWorld, pos: BlockPos, block: TurbineBlock) -> bool {
        world
            .block_state(pos)
            .is_some_and(|state| self.blocks.is(state, block))
    }

    /// Whether `pos` is a pressure disperser (`instanceof TileEntityPressureDisperser`).
    fn is_disperser(&self, world: &dyn StructureWorld, pos: BlockPos) -> bool {
        self.is(world, pos, TurbineBlock::PressureDisperser)
    }

    /// Whether `pos` is an electromagnetic coil (`instanceof TileEntityElectromagneticCoil`).
    fn is_coil(&self, world: &dyn StructureWorld, pos: BlockPos) -> bool {
        self.is(world, pos, TurbineBlock::ElectromagneticCoil)
    }
}

impl CuboidRules for TurbineRules {
    /// `getCasingType`: the casing is the frame, the valve is a valve, the vent is a casing that
    /// is neither.
    fn casing_type(&self, state: mod_api::BlockState) -> CasingType {
        match self.blocks.block_of(state) {
            Some(block) => block.casing_type(),
            None => CasingType::Invalid,
        }
    }

    /// `minBounds`: `new VoxelCuboid(5, 3, 5)`.
    fn min_bounds(&self) -> VoxelCuboid {
        MIN_BOUNDS
    }

    /// `maxBounds`: `new VoxelCuboid(MAX_BASE, MAX_SIZE, MAX_BASE)`.
    fn max_bounds(&self) -> VoxelCuboid {
        MAX_BOUNDS
    }

    /// `validateInner`: air, or any of the turbine's inner blocks (the rotational complex, a rotor,
    /// a coil, a condenser) or the core mod's pressure disperser.
    fn validate_inner(
        &self,
        state: mod_api::BlockState,
        world: &dyn StructureWorld,
        _pos: BlockPos,
    ) -> bool {
        if world.is_air(state) {
            return true;
        }
        matches!(
            self.blocks.block_of(state),
            Some(
                TurbineBlock::Rotor
                    | TurbineBlock::RotationalComplex
                    | TurbineBlock::ElectromagneticCoil
                    | TurbineBlock::SaturatingCondenser
                    | TurbineBlock::PressureDisperser
            )
        )
    }

    /// `postcheck`: the odd base, the complex on the middle column, the rotor column, the
    /// disperser plane, the coils and the vents.
    fn postcheck(
        &self,
        data: &mut dyn MultiblockData,
        world: &dyn StructureWorld,
    ) -> FormationResult {
        let length = data.base().length();
        let width = data.base().width();
        if length % 2 != 1 || width % 2 != 1 {
            return FormationResult::fail_text(fail(GeneratorsLang::TurbineInvalidEvenLength));
        }
        let min = data.base().min_pos();
        let center_x = min.x + (length - 1) / 2;
        let center_z = min.z + (width - 1) / 2;

        let internals: Vec<BlockPos> = data.base().internal_locations.iter().copied().collect();
        let mut complex: Option<BlockPos> = None;
        let mut rotors: HashSet<BlockPos> = HashSet::new();
        let mut dispersers: HashSet<BlockPos> = HashSet::new();
        let mut coils: HashSet<BlockPos> = HashSet::new();
        let mut condensers: HashSet<BlockPos> = HashSet::new();

        // Scan for the complex, and sort every inner block by what it is.
        for pos in internals {
            let Some(state) = world.block_state(pos) else {
                continue;
            };
            match self.blocks.block_of(state) {
                Some(TurbineBlock::RotationalComplex) => {
                    if complex.is_some() || pos.x != center_x || pos.z != center_z {
                        return FormationResult::fail_text(fail_at(
                            GeneratorsLang::TurbineInvalidBadComplex,
                            pos,
                        ));
                    }
                    complex = Some(pos);
                }
                Some(TurbineBlock::Rotor) => {
                    if pos.x != center_x || pos.z != center_z {
                        return FormationResult::fail_text(fail_at(
                            GeneratorsLang::TurbineInvalidBadRotor,
                            pos,
                        ));
                    }
                    rotors.insert(pos);
                }
                Some(TurbineBlock::PressureDisperser) => {
                    dispersers.insert(pos);
                }
                Some(TurbineBlock::ElectromagneticCoil) => {
                    coils.insert(pos);
                }
                Some(TurbineBlock::SaturatingCondenser) => {
                    condensers.insert(pos);
                }
                _ => {}
            }
        }

        // Terminate if the complex does not exist.
        let Some(complex) = complex else {
            return FormationResult::fail_text(fail(GeneratorsLang::TurbineInvalidMissingComplex));
        };

        let rotor_count = complex.y - min.y + 1;
        let inner_radius = (length.min(width) - 3) / 2;
        if inner_radius < rotor_count / 4 {
            return FormationResult::fail_text(fail(GeneratorsLang::TurbineInvalidTooNarrow));
        }
        if coils.is_empty() {
            return FormationResult::fail_text(fail(GeneratorsLang::TurbineInvalidMissingCoils));
        }
        if dispersers.is_empty() {
            return FormationResult::fail_text(fail(
                GeneratorsLang::TurbineInvalidMissingDispersers,
            ));
        }

        // A flat, horizontal plane of dispersers must exist within the multiblock around the
        // complex.
        let inner_radius_x = (length - 3) / 2;
        let inner_radius_z = (width - 3) / 2;
        for x in complex.x - inner_radius_x..=complex.x + inner_radius_x {
            for z in complex.z - inner_radius_z..=complex.z + inner_radius_z {
                if x == center_x && z == center_z {
                    continue;
                }
                let pos = BlockPos::new(x, complex.y, z);
                if !self.is_disperser(world, pos) {
                    return FormationResult::fail_text(fail_at(
                        GeneratorsLang::TurbineInvalidMissingDisperser,
                        pos,
                    ));
                }
                dispersers.remove(&pos);
            }
        }
        // A disperser left over is one outside the plane.
        if !dispersers.is_empty() {
            return FormationResult::fail_text(fail(
                GeneratorsLang::TurbineInvalidMalformedDispersers,
            ));
        }

        // Every condenser has to be above the complex.
        for coord in &condensers {
            if coord.y <= complex.y {
                return FormationResult::fail_text(fail_at(
                    GeneratorsLang::TurbineInvalidCondenserBelowComplex,
                    *coord,
                ));
            }
        }
        let condensers = condensers.len() as i32;

        // From the complex, walk down and count the rotors and their blades.
        let mut turbine_height = 0;
        let mut blades = 0;
        let mut y = complex.y - 1;
        while y > min.y {
            let pos = BlockPos::new(center_x, y, center_z);
            let Some(housed) = self.rotors.housed_blades(world, pos) else {
                // Not a contiguous set of rotors.
                return FormationResult::fail_text(fail(
                    GeneratorsLang::TurbineInvalidRotorsNotContiguous,
                ));
            };
            turbine_height += 1;
            blades += housed;
            rotors.remove(&pos);
            y -= 1;
        }
        // A rotor left over is in the wrong place in the structure.
        if !rotors.is_empty() {
            return FormationResult::fail_text(fail(GeneratorsLang::TurbineInvalidBadRotors));
        }
        if blades == 0 {
            return FormationResult::fail_text(fail(GeneratorsLang::TurbineInvalidNoBlades));
        }

        // The coils connected to the complex, up from the block above it.
        let connected_coils = explore_default(
            world,
            offset(complex, Direction::Up),
            &(),
            |world, _, _, pos| self.is_coil(world, pos),
        ) as i32;
        if coils.len() as i32 > connected_coils {
            return FormationResult::fail_text(fail(GeneratorsLang::TurbineInvalidMalformedCoils));
        }

        // The vents, from the structure's casings.
        let mut vent_data = Vec::new();
        let bounds = data.base().bounds();
        let locations: Vec<BlockPos> = data.base().locations.iter().copied().collect();
        for coord in locations {
            if !self.is(world, coord, TurbineBlock::Vent) {
                continue;
            }
            if coord.y < complex.y {
                return FormationResult::fail_text(fail_at(
                    GeneratorsLang::TurbineInvalidVentBelowComplex,
                    coord,
                ));
            }
            let Some(side) = bounds.side(coord) else {
                continue;
            };
            vent_data.push(VentData {
                location: immutable(coord),
                side,
            });
        }
        if vent_data.is_empty() {
            return FormationResult::fail_text(fail(GeneratorsLang::TurbineInvalidMissingVents));
        }

        let Some(turbine) = data.as_any_mut().downcast_mut::<TurbineMultiblockData>() else {
            return FormationResult::FAIL;
        };
        turbine.set_condensers(condensers);
        turbine.set_blades(blades);
        turbine.coils = connected_coils;
        turbine.update_vent_data(vent_data);
        turbine.set_lower_volume(i64::from(length) * i64::from(width) * i64::from(turbine_height));
        turbine.update_energy_capacity(turbine.base().volume());
        turbine.complex = Some(complex);
        FormationResult::SUCCESS
    }
}

/// `FormationResult.fail(ILangEntry, BlockPos)`: the entry in gray with the position in indigo.
fn fail_at(entry: GeneratorsLang, pos: BlockPos) -> Text {
    entry.translate_colored_args(
        EnumColor::Gray,
        &[EnumColor::Indigo.into(), text_of_pos(pos).into()],
    )
}

/// `FormationResult.fail(ILangEntry)`: the entry in gray.
fn fail(entry: GeneratorsLang) -> Text {
    entry.translate_colored(EnumColor::Gray)
}
