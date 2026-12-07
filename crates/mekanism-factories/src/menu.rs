// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! FactoryContainer has one client frame and tracker order, with widths supplied by the factory.

use mekanism_api::resource::ResourceContainer;
use mekanism_blocks::content::blocktype::{FactoryTier, FactoryType};
use mekanism_machine_screens::advanced::ScreenElements;
use mekanism_machine_screens::frames::{FactoryLayout, FactoryProcesses};
use mekanism_machine_screens::readout::{MachineReadout, TankKind, menu_values, tracked_tank};
use mekanism_machines::{
    advanced::MAX_GAS, electric::ELECTRIC_ERRORS, infuser::MAX_INFUSE, sawmill::SAWMILL_ERRORS,
};
use mekanism_recipes::cache::RecipeError;
use mekanism_tile::menu_data::{MenuPlan, MenuShape, Syncable, TrackedList};
use mekanism_tile::prefab::{Errors, recipe::read_operating_ticks};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::{FactoryMachine, FactoryRecipe, FactoryScreen, factory::SHARED_SECOND_INPUT_ERRORS};

pub fn layout(tier: FactoryTier, kind: FactoryType) -> FactoryLayout {
    FactoryLayout {
        tier: tier.ordinal(),
        secondary_resource_bar: matches!(
            kind,
            FactoryType::Compressing
                | FactoryType::Injecting
                | FactoryType::Purifying
                | FactoryType::Infusing
        ),
        sawing: kind == FactoryType::Sawing,
    }
}

/// TileEntityFactory.addContainerTrackers (527–536): base, progress per process, the
/// row-major error matrix, lastUsage (long), sorting, ticksRequired and hasXpContainment.
pub struct FactoryMenu {
    base: MenuPlan,
    layout: FactoryLayout,
    types: &'static [RecipeError],
    chemical_capacity: i64,
}

impl FactoryMenu {
    pub fn new(tier: FactoryTier, kind: FactoryType) -> Self {
        let layout = layout(tier, kind);
        let types: &[_] = match kind {
            FactoryType::Smelting | FactoryType::Enriching | FactoryType::Crushing => {
                &ELECTRIC_ERRORS
            }
            FactoryType::Sawing => &SAWMILL_ERRORS,
            _ => &SHARED_SECOND_INPUT_ERRORS,
        };
        let base = MenuPlan::of(&MenuShape {
            redstone: true,
            chemical_tanks: usize::from(layout.secondary_resource_bar),
            energy: Some(true),
            active: true,
            ..MenuShape::default()
        });
        let chemical_capacity = tier.processes
            * if kind == FactoryType::Infusing {
                MAX_INFUSE
            } else {
                MAX_GAS
            };
        Self {
            base,
            layout,
            types,
            chemical_capacity,
        }
    }

    fn error_row(&self, process: i32) -> i32 {
        self.base.width() + self.layout.processes() + process * self.types.len() as i32
    }

    fn usage_slot(&self) -> i32 {
        self.error_row(self.layout.processes())
    }

    pub fn width(&self) -> i32 {
        self.usage_slot() + 5
    }

    pub fn elements(self) -> ScreenElements {
        Arc::new(move |screen, sources| {
            // TileEntityMekanism.getDisplayName (471–482) uses the block's container
            // translation for an unnamed factory. Keep a title supplied by the opener.
            let title = &mut screen.root_mut().text_mut().title;
            let block_key = sources.menu.replace(':', ".");
            if title.as_ref() == Some(&mod_api::Text::literal(&sources.menu))
                || title.as_ref()
                    == Some(&mod_api::Text::translate(
                        format!("block.{block_key}"),
                        Vec::new(),
                    ))
            {
                *title = Some(mod_api::Text::translate(
                    format!("container.{block_key}"),
                    Vec::new(),
                ));
            }
            let values = menu_values(self.base.clone(), sources);
            let usage = self.usage_slot();
            let mut read = MachineReadout::from_values(&values, []).with_energy_used({
                let values = values.clone();
                Arc::new(move || values.value(usage).unwrap_or(0))
            });
            let types = self.types;
            let first_row = self.error_row(0);
            let count = self.layout.processes();
            read.errors = Arc::new(Errors::new(types.iter().copied()).with_source({
                let values = values.clone();
                move |error| {
                    types.iter().position(|ty| *ty == error).is_some_and(|col| {
                        (0..count).any(|p| {
                            values
                                .value(first_row + p * types.len() as i32 + col as i32)
                                .unwrap_or(false)
                        })
                    })
                }
            }));
            let mut processes = FactoryProcesses {
                progress: Vec::new(),
                warnings: Vec::new(),
            };
            let warning = types
                .iter()
                .position(|ty| *ty == RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)
                .expect("factory error list");
            for process in 0..count {
                let progress = self.base.width() + process;
                let ticks = values.clone();
                processes.progress.push(Arc::new(move || {
                    ticks.value::<i32>(progress).unwrap_or(0) as f32
                        / ticks
                            .value::<i32>(usage + 3)
                            .unwrap_or(crate::factory::BASE_TICKS_REQUIRED)
                            .max(1) as f32
                }));
                let lamp = self.error_row(process) + warning as i32;
                let lamps = values.clone();
                processes
                    .warnings
                    .push(Arc::new(move || lamps.value(lamp).unwrap_or(false)));
            }
            let chemical = self
                .layout
                .secondary_resource_bar
                .then(|| tracked_tank(&values, 0, self.chemical_capacity, TankKind::Chemical));
            let view = FactoryScreen {
                layout: self.layout,
                read,
                processes,
                chemical,
                sorting: Arc::new(move || values.value(usage + 2).unwrap_or(false)),
            };
            view.elements()(screen, sources);
        })
    }
}

impl<R: FactoryRecipe> FactoryMachine<R> {
    pub(crate) fn track_container(&self, tracked: &mut TrackedList) {
        let mut base = self.machine.menu_values();
        // Factories extend TileEntityConfigurableMachine directly. They supply their own
        // per-process monitors and errors, and track the containment flag at the end.
        base.errors = None;
        base.progress = None;
        let xp = base
            .xp_containment
            .take()
            .expect("machine containment supplier");
        if let Some(tank) = self.chemical_tank() {
            base.chemical_types.push(Arc::new(move || {
                tank.resource().map(|res| res.id().clone())
            }));
        }
        mekanism_tile::menu_data::track(tracked, &base);
        for monitor in &self.monitors {
            let counter = monitor.handle();
            tracked.track(Syncable::create(
                0,
                move || read_operating_ticks(&counter),
                |_| {},
            ));
        }
        for process in 0..self.processes() {
            let row = self
                .errors
                .process(process as i32)
                .expect("factory error row");
            for &error in self.errors.types() {
                let row = row.clone();
                tracked.track(Syncable::create(
                    false,
                    move || row.warning_check(error),
                    |_| {},
                ));
            }
        }
        let usage = self.last_usage.clone();
        let sorting = self.sorting.clone();
        let ticks = self.machine.ticks.clone();
        tracked.track(Syncable::create(
            0,
            move || usage.load(Ordering::Relaxed),
            |_| {},
        ));
        tracked.track(Syncable::create(
            false,
            move || sorting.load(Ordering::Relaxed),
            |_| {},
        ));
        tracked.track(Syncable::create(0, move || ticks.ticks_required(), |_| {}));
        tracked.track(Syncable::create(false, move || xp(), |_| {}));
    }
}
