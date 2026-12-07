// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's four `/mek build` commands (`GeneratorsBuilders`).
//!
//! | Command | Block | Box | Interior |
//! |---|---|---|---|
//! | `turbine` | the industrial turbine | 17 × 18 × 17 | rotor column, dispersers, coils, condensers |
//! | `turbine-mini` | the industrial turbine | 5 × 5 × 5 | idem, without coils |
//! | `fission` | the fission reactor | 18 × 18 × 18 | alternating fuel assemblies and air |
//! | `fusion` | the fusion reactor | 5 × 5 × 5 | the controller at `(2, 4, 2)` |

use crate::lang::GeneratorsLang;
use crate::multiblocks::{MultiblockType, TURBINE};
use mekanism_api::text::LangEntry;
use mekanism_commands::command::build::{InitializeBlock, StructureWriter, register_structure};
use mod_api::{RegisterCommandsEvent, Text};

/// What a `/mek build` command lays out (`StructureBuilder`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildPlan {
    /// The command's name (`BuildCommand.register("turbine", …)`).
    pub command: &'static str,
    /// The multiblock it forms.
    pub multiblock: MultiblockType,
    /// The box, in blocks.
    pub size: (i32, i32, i32),
    /// The casing block of the walls, floor and ceiling (`getCasing()`).
    pub casing: &'static str,
    /// The block a wall position takes, which for the turbine's top three layers is a vent.
    pub wall_override: Option<(&'static str, i32)>,
    /// The roof block (`getRoofBlock()`).
    pub roof: Option<&'static str>,
}

impl BuildPlan {
    /// The block the wall at `y` takes (`getWallBlock(pos)`).
    pub fn wall_block(&self, y: i32) -> &'static str {
        match self.wall_override {
            Some((block, from_y)) if y >= from_y => block,
            _ if self.multiblock == TURBINE => "mekanism:structural_glass",
            _ => self.casing,
        }
    }

    /// The block the roof takes (`getRoofBlock()`), which defaults to the casing.
    pub fn roof_block(&self) -> &'static str {
        self.roof.unwrap_or(self.casing)
    }
}

/// `GeneratorsBuilders.TurbineBuilder`'s default box: `(MAX_BASE, MAX_SIZE, MAX_BASE)`.
pub const TURBINE_SIZE: (i32, i32, i32) = (17, 18, 17);

/// The interior layout of the turbine above the rotor (`TurbineBuilder.build`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurbineInterior {
    /// How many blades each rotor block of the built column already has (`rotor.blades = 2`).
    pub rotor_blades: i32,
    /// The interior block one layer below the roof: the pressure dispersers.
    pub disperser_layer: &'static str,
    /// The interior block two below: the saturating condensers.
    pub condenser_layer: &'static str,
    /// The electromagnetic coil block.
    pub coil: &'static str,
    /// The rotor block.
    pub rotor: &'static str,
    /// The rotational complex, at the rotor column's centre in the disperser layer.
    pub rotational_complex: &'static str,
}

/// `TileEntityTurbineRotor.blades` the built columns start with.
pub const BUILT_ROTOR_BLADES: i32 = 2;

/// The turbine's interior blocks.
pub const TURBINE_INTERIOR: TurbineInterior = TurbineInterior {
    rotor_blades: BUILT_ROTOR_BLADES,
    disperser_layer: "mekanism:pressure_disperser",
    condenser_layer: "mekanismgenerators:saturating_condenser",
    coil: "mekanismgenerators:electromagnetic_coil",
    rotor: "mekanismgenerators:turbine_rotor",
    rotational_complex: "mekanismgenerators:rotational_complex",
};

/// The industrial turbine's build command (`BuildCommand.register("turbine", …)`).
pub fn turbine() -> BuildPlan {
    BuildPlan {
        command: "turbine",
        multiblock: TURBINE,
        size: TURBINE_SIZE,
        casing: "mekanismgenerators:turbine_casing",
        wall_override: Some(("mekanismgenerators:turbine_vent", TURBINE_SIZE.1 - 3)),
        roof: Some("mekanismgenerators:turbine_vent"),
    }
}

/// The mini variant, five blocks on a side (`new TurbineBuilder(5, 5)`).
pub fn turbine_mini() -> BuildPlan {
    BuildPlan {
        command: "turbine-mini",
        multiblock: TURBINE,
        size: (5, 5, 5),
        casing: "mekanismgenerators:turbine_casing",
        wall_override: Some(("mekanismgenerators:turbine_vent", 2)),
        roof: Some("mekanismgenerators:turbine_vent"),
    }
}

/// The fission reactor's build command (`CuboidStructureValidator.MAX_SIZE` on every side).
pub fn fission() -> BuildPlan {
    BuildPlan {
        command: "fission",
        multiblock: crate::multiblocks::FISSION_REACTOR,
        size: (18, 18, 18),
        casing: "mekanismgenerators:fission_reactor_casing",
        wall_override: Some(("mekanismgenerators:reactor_glass", 0)),
        roof: Some("mekanismgenerators:reactor_glass"),
    }
}

/// The fusion reactor's build command (`new FusionReactorBuilder()`: 5 × 5 × 5).
pub fn fusion() -> BuildPlan {
    BuildPlan {
        command: "fusion",
        multiblock: crate::multiblocks::FUSION_REACTOR,
        size: (5, 5, 5),
        casing: "mekanismgenerators:fusion_reactor_frame",
        wall_override: None,
        roof: None,
    }
}

/// Every build command, in `MekanismGenerators.commonSetup`'s registration order.
pub fn all() -> [BuildPlan; 4] {
    [turbine(), turbine_mini(), fission(), fusion()]
}

/// The block a fission reactor's interior column at `(x, z)` holds, or `None` for air
/// (`FissionReactorBuilder.build`: `x % 2 == z % 2` gets a fuel assembly and a control rod on top).
pub fn fission_column_block(x: i32, z: i32) -> Option<(&'static str, &'static str)> {
    // (the column, the block above it, which sits on `sizeY - 2`)
    (x % 2 == z % 2).then_some((
        "mekanismgenerators:fission_fuel_assembly",
        "mekanismgenerators:control_rod_assembly",
    ))
}

/// The coil plane's horizontal extent for a box `size_x` wide and `size_z` deep
/// (`buildPlane(sizeX / 2 - coilRadiusX + 1, …)`, with `coilRadius = size / 4`).
pub fn turbine_coil_bounds(size_x: i32, size_z: i32) -> (i32, i32, i32, i32) {
    let radius_x = size_x / 2 / 2;
    let radius_z = size_z / 2 / 2;
    (
        size_x / 2 - radius_x + 1,
        size_z / 2 - radius_z + 1,
        size_x / 2 + radius_x + 1,
        size_z / 2 + radius_z + 1,
    )
}

/// The controller's position in the fusion reactor's box (`start.offset(2, 4, 2)`).
pub const FUSION_CONTROLLER_OFFSET: (i32, i32, i32) = (2, 4, 2);

/// Initialize the live rotor attachment in the same transaction as its block.
pub type InitializeRotor = InitializeBlock;

/// Register only when Mekanism Generators is loaded (MekanismGenerators.commonSetup).
pub fn register(event: &mut RegisterCommandsEvent<'_>, initialize_rotor: InitializeRotor) {
    for plan in all() {
        use crate::multiblocks::MultiblockOwner;
        let label = match plan.multiblock.owner {
            MultiblockOwner::Turbine => GeneratorsLang::Turbine,
            MultiblockOwner::Fission => GeneratorsLang::FissionReactor,
            MultiblockOwner::Fusion => GeneratorsLang::FusionReactor,
        };
        register_structure(
            event,
            plan.command,
            label.translate(),
            move |world, empty| plan.build(world, empty, initialize_rotor),
        );
    }
}

impl BuildPlan {
    fn build(
        &self,
        world: &mut dyn StructureWriter,
        empty: bool,
        initialize_rotor: InitializeRotor,
    ) -> Result<(), Box<Text>> {
        use crate::multiblocks::MultiblockOwner;
        const AIR: &str = "minecraft:air";
        let (w, h, d) = self.size;
        let cutoff = if self.multiblock.owner == MultiblockOwner::Fusion {
            1
        } else {
            -1
        };
        world.shell(
            [w, h, d],
            cutoff,
            self.casing,
            &|y| self.wall_block(y),
            self.roof_block(),
        )?;
        match self.multiblock.owner {
            MultiblockOwner::Turbine => {
                for y in 1..=h - 4 {
                    world.layer(w, y, AIR)?;
                }
                if empty {
                    world.layer(w, h - 3, AIR)?;
                    world.layer(w, h - 2, AIR)?;
                } else {
                    for y in 1..=h - 4 {
                        let rotor = [w / 2, y, d / 2];
                        world.set(rotor, TURBINE_INTERIOR.rotor)?;
                        world.initialize(rotor, initialize_rotor)?;
                    }
                    world.layer(w, h - 3, TURBINE_INTERIOR.disperser_layer)?;
                    world.set([w / 2, h - 3, d / 2], TURBINE_INTERIOR.rotational_complex)?;
                    world.layer(w, h - 2, TURBINE_INTERIOR.condenser_layer)?;
                    let (x1, z1, x2, z2) = turbine_coil_bounds(w, d);
                    for x in x1..x2 - 1 {
                        for z in z1..z2 - 1 {
                            world.set([x, h - 2, z], TURBINE_INTERIOR.coil)?;
                        }
                    }
                }
            }
            MultiblockOwner::Fission => {
                for x in 1..w - 1 {
                    for z in 1..d - 1 {
                        let (column, top) = if empty {
                            (AIR, AIR)
                        } else {
                            fission_column_block(x, z).unwrap_or((AIR, AIR))
                        };
                        for y in 1..h - 2 {
                            world.set([x, y, z], column)?;
                        }
                        world.set([x, h - 2, z], top)?;
                    }
                }
            }
            MultiblockOwner::Fusion => {
                for y in 1..h - 1 {
                    world.layer(w, y, AIR)?;
                }
                let (x, y, z) = FUSION_CONTROLLER_OFFSET;
                world.set([x, y, z], "mekanismgenerators:fusion_reactor_controller")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_commands_are_the_registered_ones() {
        let commands: Vec<&str> = all().iter().map(|plan| plan.command).collect();
        assert_eq!(commands, crate::ids::BUILD_COMMANDS);
    }

    #[test]
    fn the_turbines_top_three_wall_layers_are_vents() {
        let plan = turbine();
        // `getWallBlock`: `pos.getY() >= sizeY - 3` is a vent, and the roof is one too.
        assert_eq!(plan.wall_block(14), "mekanism:structural_glass");
        assert_eq!(plan.wall_block(15), "mekanismgenerators:turbine_vent");
        assert_eq!(plan.wall_block(17), "mekanismgenerators:turbine_vent");
        assert_eq!(plan.roof_block(), "mekanismgenerators:turbine_vent");
    }

    #[test]
    fn the_fission_reactor_walls_are_reactor_glass() {
        let plan = fission();
        assert_eq!(plan.size, (18, 18, 18));
        assert_eq!(plan.wall_block(9), "mekanismgenerators:reactor_glass");
        assert_eq!(plan.roof_block(), "mekanismgenerators:reactor_glass");
    }

    #[test]
    fn the_fission_columns_alternate_like_a_checkerboard() {
        assert_eq!(
            fission_column_block(1, 1),
            Some((
                "mekanismgenerators:fission_fuel_assembly",
                "mekanismgenerators:control_rod_assembly"
            ))
        );
        assert_eq!(fission_column_block(1, 2), None);
        assert_eq!(
            fission_column_block(2, 2),
            Some((
                "mekanismgenerators:fission_fuel_assembly",
                "mekanismgenerators:control_rod_assembly"
            ))
        );
    }

    #[test]
    fn the_turbine_coil_plane_is_centred() {
        // A 17 × 17 turbine: `sizeX / 2 / 2` is 4, so x and z run `17/2 - 4 + 1 = 5` to 13.
        assert_eq!(turbine_coil_bounds(17, 17), (5, 5, 13, 13));
        // A 5 × 5 mini turbine: radius 1, so 2..3
        assert_eq!(turbine_coil_bounds(5, 5), (2, 2, 4, 4));
    }

    #[test]
    fn the_fusion_box_puts_the_controller_in_its_roof_centre() {
        assert_eq!(fusion().size, (5, 5, 5));
        assert_eq!(FUSION_CONTROLLER_OFFSET, (2, 4, 2));
    }
}
