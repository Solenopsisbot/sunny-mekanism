// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The reactor's formation rules (`common/content/fission/FissionReactorValidator`).
//!
//! A cuboid of casings, ports and logic adapters, with fuel assemblies and control rods inside. What
//! separates a reactor from a plain cuboid is its postcheck: every column of the same `(x, z)` must
//! be a connected run of fuel assemblies with exactly one control rod on top, and the surface area
//! those columns expose (`6` per block, minus `2` per touching pair) feeds the boil efficiency.
//!
//! Java casts each inner position's block entity to tell a fuel assembly from a control rod; the
//! port reads the block state against [`FissionBlocks`], which is the same answer without borrowing
//! a block entity.
//!
//! # The rules
//!
//! - a frame block must be the casing, a port (a valve) or the logic adapter (`OTHER`: a wall but
//!   not an edge);
//! - an inner block is air, a fuel assembly or a control rod;
//! - one control rod per column, at the top of a gapless fuel column, and at least one column.

use crate::blocks::{FissionBlock, FissionBlocks};
use crate::reactor::{FissionReactorMultiblockData, FormedAssembly};
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mekanism_generators::lang::GeneratorsLang;
use mekanism_multiblock::data::MultiblockData;
use mekanism_multiblock::formation::{FormationResult, text_of_pos};
use mekanism_multiblock::validator::{CasingType, CuboidRules};
use mekanism_multiblock::world::StructureWorld;
use mod_api::{BlockPos, BlockState, Direction};
use std::collections::{BTreeMap, HashSet};

/// The reactor's formation rules (`FissionReactorValidator`).
#[derive(Clone, Copy, Debug)]
pub struct FissionRules {
    blocks: FissionBlocks,
}

impl FissionRules {
    /// Rules over the mod's block table.
    pub const fn new(blocks: FissionBlocks) -> Self {
        Self { blocks }
    }

    /// The table.
    pub const fn blocks(&self) -> FissionBlocks {
        self.blocks
    }
}

impl CuboidRules for FissionRules {
    /// `getCasingType`: the casing is the frame, a port a valve, the logic adapter another casing.
    fn casing_type(&self, state: BlockState) -> CasingType {
        self.blocks
            .block_of(state)
            .map_or(CasingType::Invalid, FissionBlock::casing_type)
    }

    /// `validateInner`: air, or a fuel assembly, or a control rod.
    fn validate_inner(
        &self,
        state: BlockState,
        world: &dyn StructureWorld,
        _pos: BlockPos,
    ) -> bool {
        world.is_air(state) || self.blocks.is_assembly(state)
    }

    /// `postcheck`: the assemblies, their columns and their surface area.
    fn postcheck(
        &self,
        data: &mut dyn MultiblockData,
        world: &dyn StructureWorld,
    ) -> FormationResult {
        // Java walks `internalLocations`, a `HashSet`, so its order is unspecified; the port walks a
        // sorted copy so a failure names the same position every time.
        let mut internal: Vec<BlockPos> = data.base().internal_locations.iter().copied().collect();
        internal.sort_by_key(|pos| (pos.x, pos.y, pos.z));

        let mut assemblies: BTreeMap<(i32, i32), FuelAssembly> = BTreeMap::new();
        let mut fuel_positions: HashSet<BlockPos> = HashSet::new();
        let mut assembly_count = 0;
        let mut surface_area = 0;
        for coord in internal {
            let Some(state) = world.block_state(coord) else {
                continue;
            };
            let column = (coord.x, coord.z);
            if self.blocks.is(state, FissionBlock::FissionFuelAssembly) {
                match assemblies.get_mut(&column) {
                    Some(assembly) => {
                        assembly.fuel.push(coord);
                    }
                    None => {
                        assemblies.insert(column, FuelAssembly::fuel(coord));
                    }
                }
                assembly_count += 1;
                // Compute the surface area: six faces, less two for every fuel assembly it touches.
                surface_area += 6;
                for direction in Direction::ALL {
                    let [dx, dy, dz] = direction.normal();
                    if fuel_positions.contains(&coord.offset(dx, dy, dz)) {
                        surface_area -= 2;
                    }
                }
                fuel_positions.insert(coord);
            } else if self.blocks.is(state, FissionBlock::ControlRodAssembly) {
                match assemblies.get_mut(&column) {
                    Some(assembly) => {
                        if assembly.control_rod.is_some() {
                            // Only one control rod per assembly.
                            return formation_failure(
                                GeneratorsLang::FissionInvalidExtraControlRod,
                                coord,
                            );
                        }
                        assembly.control_rod = Some(coord);
                    }
                    None => {
                        assemblies.insert(column, FuelAssembly::control_rod(coord));
                    }
                }
            }
        }

        if assemblies.is_empty() {
            return formation_failure_text(GeneratorsLang::FissionInvalidMissingFuelAssembly);
        }

        let mut formed: Vec<FormedAssembly> = Vec::with_capacity(assemblies.len());
        for (column, assembly) in &assemblies {
            let result = assembly.validate(*column);
            if !result.is_formed() {
                return result;
            }
            let Some(column) = assembly.build() else {
                return FormationResult::FAIL;
            };
            formed.push(column);
        }

        let Some(reactor) = data
            .as_any_mut()
            .downcast_mut::<FissionReactorMultiblockData>()
        else {
            return FormationResult::FAIL;
        };
        reactor.set_assemblies(assembly_count);
        reactor.set_surface_area(surface_area);
        reactor.assemblies = formed;
        FormationResult::SUCCESS
    }
}

/// One column of fuel with the control rod on top (`FissionReactorValidator.FuelAssembly`).
#[derive(Clone, Debug, Default)]
struct FuelAssembly {
    /// The column's fuel positions, which [`Self::validate`] wants sorted by `y`.
    fuel: Vec<BlockPos>,
    /// The control rod's position, once one is found.
    control_rod: Option<BlockPos>,
}

impl FuelAssembly {
    /// A column that starts with a fuel block.
    fn fuel(pos: BlockPos) -> Self {
        Self {
            fuel: vec![pos],
            control_rod: None,
        }
    }

    /// A column that starts with a control rod.
    fn control_rod(pos: BlockPos) -> Self {
        Self {
            fuel: Vec::new(),
            control_rod: Some(pos),
        }
    }

    /// `validate`: a control rod on top of a gapless fuel column.
    ///
    /// The failure texts are Java's: the missing control rod names the column's `(x, z)` in
    /// parentheses, and the other three name a position.
    ///
    /// Java's shape: a `FormationResult`, `SUCCESS` when the column is a real one.
    fn validate(&self, column: (i32, i32)) -> FormationResult {
        let mut fuel = self.fuel.clone();
        fuel.sort_by_key(|pos| pos.y);
        let Some(control_rod) = self.control_rod else {
            return missing_control_rod(column);
        };
        if fuel.is_empty() {
            return formation_failure(GeneratorsLang::FissionInvalidBadFuelAssembly, control_rod);
        }
        let mut previous_y = -1;
        for coord in &fuel {
            if previous_y != -1 && coord.y != previous_y + 1 {
                return formation_failure(
                    GeneratorsLang::FissionInvalidMalformedFuelAssembly,
                    *coord,
                );
            }
            previous_y = coord.y;
        }
        if control_rod.y != previous_y + 1 {
            return formation_failure(GeneratorsLang::FissionInvalidBadControlRod, control_rod);
        }
        FormationResult::SUCCESS
    }

    /// `build`: the column's lowest fuel block and its height.
    fn build(&self) -> Option<FormedAssembly> {
        let mut fuel = self.fuel.clone();
        fuel.sort_by_key(|pos| pos.y);
        let base = *fuel.first()?;
        FormedAssembly::new(base, fuel.len() as i32)
    }
}

/// `FormationResult.fail(ILangEntry, BlockPos)`: the entry in gray with the position in indigo.
fn formation_failure(entry: GeneratorsLang, pos: BlockPos) -> FormationResult {
    FormationResult::fail_text(entry.translate_colored_args(
        EnumColor::Gray,
        &[EnumColor::Indigo.into(), text_of_pos(pos).into()],
    ))
}

/// `FormationResult.fail(ILangEntry)`: the entry in gray.
fn formation_failure_text(entry: GeneratorsLang) -> FormationResult {
    FormationResult::fail_text(entry.translate_colored(EnumColor::Gray))
}

/// `GENERIC_PARENTHESIS(GENERIC_WITH_COMMA(x, z))`, the column a missing control rod names.
fn missing_control_rod(column: (i32, i32)) -> FormationResult {
    use mekanism_api::lang::MekanismLang;
    let with_comma = MekanismLang::GenericWithComma
        .translate_args(&[TextArg::from(column.0), TextArg::from(column.1)]);
    let text = MekanismLang::GenericParenthesis.translate_args(&[TextArg::from(with_comma)]);
    // `FormationResult.fail(ILangEntry, BlockPos)`: gray text, the position in indigo.
    FormationResult::fail_text(
        GeneratorsLang::FissionInvalidMissingControlRod
            .translate_colored_args(EnumColor::Gray, &[EnumColor::Indigo.into(), text.into()]),
    )
}
