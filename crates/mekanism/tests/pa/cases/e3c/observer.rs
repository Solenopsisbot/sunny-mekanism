// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E3c on the PA runner: Electric Pump, reversible Rotary Condensentrator, and all eight transfer
//! machine layout variants (`crates/mekanism/src/content/e3c.rs`).
//!
//! * `e3c-pump` is the live canary for `mekanism:electric_pump`
//!   (`TileEntityElectricPump.java:83,136-141,427-433`): menu slot 3 maps to engine handler 1
//!   (`outputSlot` at `(28, 51)`), while upgrade output stays at independent
//!   `component_upgrade.items` index 1 (`TileComponentUpgrade.java:257-262`). Between real pump
//!   ticks, a hopper supplies `minecraft:bucket` through the `Top` (`Direction::Up`) sided `ITEMS`
//!   projection (handler 0, `FluidInventorySlot.drain`) — first in an aborted transaction (proving
//!   rollback), then committed. An aborted tick proves bucket-fill and tank-drain rollback; the
//!   committed pump tick drains 1 000 mB from `fluidTank` and produces `minecraft:water_bucket` × 1
//!   at handler 1, verified through `Bottom` (`Direction::Down`) `ITEMS`, menu slot 3, and reopen.
//! * `e3c-rotary` is the live canary for `mekanism:rotary_condensentrator`
//!   (`TileEntityRotaryCondensentrator.java:132,192-201,223-245`): occupies both output indices `1`
//!   (`gasOutputSlot`, menu slot 3) and `3` (`fluidOutputSlot`, menu slot 5) with distinct
//!   `minecraft:custom_data` patches, plus independent upgrade output at component index `1` with
//!   its own patch; flips mode (`false -> true -> false -> true`) through `gui_arms()`, exercises
//!   sided `ITEMS` projection and aborted extraction rollback, and persists mode + all component
//!   patches across save/reopen.
//! * The eight `e3c-<block>` cases cover every shipped E3c row from `e3c.rs::MACHINE_TILES`
//!   (`electric_pump`, `rotary_condensentrator`, `electrolytic_separator`,
//!   `pressurized_reaction_chamber`, `fluidic_plenisher`, `solar_neutron_activator`,
//!   `antiprotonic_nucleosynthesizer`, `dimensional_stabilizer`).

use mekanism::content::{self, MachineAttachment};
use mekanism_api::AutomationType;
use mekanism_api::chemical::ChemicalResource;
use mekanism_api::fluid::FluidResource;
use mekanism_api::resource::LargeResourceStack;
use mod_api::{
    ClientHost, ClientTickPostEvent, Compound, Direction, FluidIdentity, FluidStack, Hooks, Host,
    HostSide, HostTransaction, ITEMS, Identifier, ItemPlace, ItemResource, ItemStack, JavaString,
    LevelRef, LevelTickPostEvent, LevelTickPreEvent, MenuRef, MenuSlotBacking,
    PlayerContainerOpenEvent, ServerHost, Tag, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// `PacketGuiInteract.GuiInteraction` ordinals (`mekanism_tile::gui_interaction::ordinal`).
const NEXT_MODE: u16 = 32;
const PREVIOUS_MODE: u16 = 33;

/// Wait this many server ticks after open before supplying the bucket between real pump ticks.
const PUMP_BETWEEN_TICKS: u32 = 4;

/// Which behaviour this case drives once the shipped menu has synced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Electric Pump canary: real pump ticks, hopper supplies a bucket between ticks via `Top`
    /// sided `ITEMS`, aborted tx rollback + commit, bucket filling, independent upgrade index 1.
    PumpCanary,
    /// Rotary Condensentrator canary: mode switch (`false <-> true`) with occupied output indices
    /// 1 and 3, independent upgrade index 1, and component patches preserved across save/reopen.
    RotaryCanary,
    /// Sunlight drives the 10:1 activating recipe until the output is full.
    Solar,
    /// Layout variant: seeds every non-charging handler and tanks, verifies menu and reopen.
    Layout,
}

/// Optional component patch template applied to a seeded or expected stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PatchKind {
    None,
    RotaryGasOut,
    RotaryFluidOut,
    RotaryUpgradeOut,
}

impl PatchKind {
    fn build(self) -> Option<Compound> {
        match self {
            Self::None => None,
            Self::RotaryGasOut => {
                let mut inner = Compound::new();
                inner.insert(JavaString::from("rotary"), Tag::String("gas_out".into()));
                inner.insert(JavaString::from("rev"), Tag::Int(1));
                let mut root = Compound::new();
                root.insert(
                    JavaString::from("minecraft:custom_data"),
                    Tag::Compound(inner),
                );
                Some(root)
            }
            Self::RotaryFluidOut => {
                let mut inner = Compound::new();
                inner.insert(JavaString::from("rotary"), Tag::String("fluid_out".into()));
                inner.insert(JavaString::from("rev"), Tag::Int(3));
                let mut root = Compound::new();
                root.insert(
                    JavaString::from("minecraft:custom_data"),
                    Tag::Compound(inner),
                );
                Some(root)
            }
            Self::RotaryUpgradeOut => {
                let mut inner = Compound::new();
                inner.insert(
                    JavaString::from("window"),
                    Tag::String("upgrade_out".into()),
                );
                inner.insert(JavaString::from("slot"), Tag::Byte(1));
                let mut root = Compound::new();
                root.insert(
                    JavaString::from("minecraft:custom_data"),
                    Tag::Compound(inner),
                );
                Some(root)
            }
        }
    }
}

/// A single handler or upgrade slot specification: `(index, item_id, count, patch)`.
type SlotSpec = (usize, &'static str, i32, PatchKind);

/// One E3c case: its block, container width, seeded rows, post-case disk rows, and tank seeds.
struct Plan {
    block: &'static str,
    /// The persistent container slots Java's `getInitialInventory` declares.
    width: usize,
    seeds: &'static [SlotSpec],
    handlers: &'static [SlotSpec],
    upgrade_seeds: &'static [SlotSpec],
    upgrades: &'static [SlotSpec],
    chemical_tanks: &'static [(&'static str, i64)],
    fluid_tanks: &'static [(&'static str, i64)],
    mode: Mode,
}

/// `TileComponentUpgrade.java:257-262`'s two rows: input (index 0) and output (index 1).
const UPGRADE_SEEDS: &[SlotSpec] = &[
    (0, "minecraft:iron_ingot", 2, PatchKind::None),
    (1, "minecraft:iron_ingot", 4, PatchKind::None),
];

/// Rotary canary upgrade seeds: index 1 carries a `minecraft:custom_data` patch.
const ROTARY_UPGRADE_SEEDS: &[SlotSpec] = &[
    (0, "minecraft:iron_ingot", 2, PatchKind::None),
    (1, "minecraft:iron_ingot", 4, PatchKind::RotaryUpgradeOut),
];

static PLANS: [(&str, Plan); 10] = [
    (
        "e3c-pump",
        Plan {
            block: "mekanism:electric_pump",
            width: 3,
            seeds: &[],
            handlers: &[(1, "minecraft:water_bucket", 1, PatchKind::None)],
            upgrade_seeds: UPGRADE_SEEDS,
            upgrades: &[(1, "minecraft:iron_ingot", 3, PatchKind::None)],
            chemical_tanks: &[],
            fluid_tanks: &[("minecraft:water", 2_500)],
            mode: Mode::PumpCanary,
        },
    ),
    (
        "e3c-rotary",
        Plan {
            block: "mekanism:rotary_condensentrator",
            width: 5,
            seeds: &[
                (1, "minecraft:iron_ingot", 2, PatchKind::RotaryGasOut),
                (3, "minecraft:bucket", 2, PatchKind::RotaryFluidOut),
            ],
            handlers: &[
                (1, "minecraft:iron_ingot", 2, PatchKind::RotaryGasOut),
                (3, "minecraft:bucket", 2, PatchKind::RotaryFluidOut),
            ],
            upgrade_seeds: ROTARY_UPGRADE_SEEDS,
            upgrades: &[(1, "minecraft:iron_ingot", 3, PatchKind::RotaryUpgradeOut)],
            chemical_tanks: &[("mekanism:hydrogen", 4_000)],
            fluid_tanks: &[("minecraft:water", 2_500)],
            mode: Mode::RotaryCanary,
        },
    ),
    (
        "e3c-electric_pump",
        Plan {
            block: "mekanism:electric_pump",
            width: 3,
            seeds: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:iron_ingot", 2, PatchKind::None),
            ],
            handlers: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:iron_ingot", 2, PatchKind::None),
            ],
            upgrade_seeds: UPGRADE_SEEDS,
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[],
            fluid_tanks: &[("minecraft:water", 2_000)],
            mode: Mode::Layout,
        },
    ),
    (
        "e3c-rotary_condensentrator",
        Plan {
            block: "mekanism:rotary_condensentrator",
            width: 5,
            seeds: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:iron_ingot", 2, PatchKind::None),
                (2, "minecraft:dirt", 3, PatchKind::None),
                (3, "minecraft:bucket", 4, PatchKind::None),
            ],
            handlers: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:iron_ingot", 2, PatchKind::None),
                (2, "minecraft:dirt", 3, PatchKind::None),
                (3, "minecraft:bucket", 4, PatchKind::None),
            ],
            upgrade_seeds: UPGRADE_SEEDS,
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:hydrogen", 3_000)],
            fluid_tanks: &[("minecraft:water", 1_500)],
            mode: Mode::Layout,
        },
    ),
    (
        "e3c-electrolytic_separator",
        Plan {
            block: "mekanism:electrolytic_separator",
            width: 4,
            seeds: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:coal", 2, PatchKind::None),
                (2, "minecraft:iron_ingot", 3, PatchKind::None),
            ],
            handlers: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:coal", 2, PatchKind::None),
                (2, "minecraft:iron_ingot", 3, PatchKind::None),
            ],
            upgrade_seeds: UPGRADE_SEEDS,
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:hydrogen", 1_200), ("mekanism:oxygen", 600)],
            fluid_tanks: &[("minecraft:water", 8_000)],
            mode: Mode::Layout,
        },
    ),
    (
        "e3c-pressurized_reaction_chamber",
        Plan {
            block: "mekanism:pressurized_reaction_chamber",
            width: 3,
            seeds: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:iron_ingot", 2, PatchKind::None),
            ],
            handlers: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:iron_ingot", 2, PatchKind::None),
            ],
            upgrade_seeds: UPGRADE_SEEDS,
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:hydrogen", 1_000), ("mekanism:ethene", 500)],
            fluid_tanks: &[("minecraft:water", 4_000)],
            mode: Mode::Layout,
        },
    ),
    (
        "e3c-fluidic_plenisher",
        Plan {
            block: "mekanism:fluidic_plenisher",
            width: 3,
            seeds: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:bucket", 2, PatchKind::None),
            ],
            handlers: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:bucket", 2, PatchKind::None),
            ],
            upgrade_seeds: UPGRADE_SEEDS,
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[],
            fluid_tanks: &[("minecraft:water", 3_000)],
            mode: Mode::Layout,
        },
    ),
    (
        "e3c-solar_neutron_activator",
        Plan {
            block: "mekanism:solar_neutron_activator",
            width: 2,
            seeds: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:iron_ingot", 2, PatchKind::None),
            ],
            handlers: &[
                (0, "minecraft:stone", 1, PatchKind::None),
                (1, "minecraft:iron_ingot", 2, PatchKind::None),
            ],
            upgrade_seeds: UPGRADE_SEEDS,
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[
                ("mekanism:nuclear_waste", 2_000),
                ("mekanism:polonium", 9_990),
            ],
            fluid_tanks: &[],
            mode: Mode::Solar,
        },
    ),
    (
        "e3c-antiprotonic_nucleosynthesizer",
        Plan {
            block: "mekanism:antiprotonic_nucleosynthesizer",
            width: 4,
            seeds: &[
                (0, "minecraft:coal", 1, PatchKind::None),
                (1, "minecraft:iron_ore", 2, PatchKind::None),
                (2, "minecraft:iron_ingot", 3, PatchKind::None),
            ],
            handlers: &[
                (0, "minecraft:coal", 1, PatchKind::None),
                (1, "minecraft:iron_ore", 2, PatchKind::None),
                (2, "minecraft:iron_ingot", 3, PatchKind::None),
            ],
            upgrade_seeds: UPGRADE_SEEDS,
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:antimatter", 500)],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e3c-dimensional_stabilizer",
        Plan {
            block: "mekanism:dimensional_stabilizer",
            width: 1,
            seeds: &[],
            handlers: &[],
            upgrade_seeds: UPGRADE_SEEDS,
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
];

/// The case this executable was built for (`PA_CASE`).
fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    match PLANS.iter().find(|(case, _)| *case == name) {
        Some((_, plan)) => plan,
        None => panic!("{name} is not an E3c case"),
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

/// The registry stack `count` of `id`, with optional component patch, resolved through `host`.
fn stack_with_patch(host: &dyn Host, id: &str, count: i32, patch: PatchKind) -> ItemStack {
    let id = Identifier::parse(id).unwrap_or_else(|error| panic!("{id}: {error:?}"));
    let key = host
        .item_key(&id)
        .unwrap_or_else(|| panic!("{id:?} is not a registry item"));
    let count = u32::try_from(count).unwrap_or_else(|_| panic!("{count} is not a stack count"));
    let mut item =
        ItemStack::new(key, count).unwrap_or_else(|| panic!("{id:?} × {count}: an empty stack"));
    if let Some(components) = patch.build() {
        item.apply_components(&components)
            .unwrap_or_else(|error| panic!("{id:?} apply {patch:?}: {error:?}"));
    }
    item
}

fn stack(host: &dyn Host, id: &str, count: i32) -> ItemStack {
    stack_with_patch(host, id, count, PatchKind::None)
}

/// Resolves a fluid identifier into a `FluidResource` for tank writes.
fn fluid_resource(host: &dyn Host, id: &str) -> FluidResource {
    let fluid = match host.fluid_key(id) {
        Some(key) => FluidIdentity::Resolved(key),
        None => FluidIdentity::of_name(id)
            .unwrap_or_else(|| panic!("{id} is not a valid fluid identifier")),
    };
    FluidResource::of(&FluidStack {
        fluid,
        amount: 1,
        components: None,
    })
}

/// Resolves a chemical identifier into a `ChemicalResource` for tank writes.
fn chemical_resource(id: &str) -> ChemicalResource {
    ChemicalResource::parse(id).unwrap_or_else(|| panic!("{id} is not a valid chemical identifier"))
}

type Row = (usize, LargeResourceStack<ItemResource>);

struct Open {
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
}

#[derive(Default)]
pub struct Fixture {
    open: Mutex<Option<Open>>,
    seeded: AtomicBool,
    synced: AtomicBool,
    ticks_since_open: AtomicU32,
    bucket_supplied: AtomicBool,
    aborted: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl Fixture {
    /// The case's opening and the production `MachinePart`'s resident machine value.
    fn machine(&self, host: &mut dyn ServerHost) -> Option<(Open, MachineAttachment)> {
        let (menu, level, pos) = {
            let open = self.open.lock().unwrap();
            let open = open.as_ref()?;
            (open.menu, open.level, open.pos)
        };
        let entity = host.block_entity(level, pos)?;
        Some((
            Open { menu, level, pos },
            content::machine_of(host, entity)?,
        ))
    }

    fn rows(&self, host: &dyn Host, rows: &[SlotSpec]) -> Vec<Row> {
        rows.iter()
            .map(|&(index, id, count, patch)| {
                let resource = ItemResource::of(&stack_with_patch(host, id, 1, patch));
                let contents = LargeResourceStack::of(resource, i64::from(count))
                    .unwrap_or_else(|error| panic!("{id} × {count}: {error:?}"));
                (index, contents)
            })
            .collect()
    }

    /// Seeds handler slots, upgrade window rows, and initial chemical/fluid tank quantities in one
    /// transaction.
    fn seed(&self, host: &mut dyn ServerHost, value: &MachineAttachment, plan: &Plan) {
        let seeds = self.rows(host, plan.seeds);
        let upgrades = self.rows(host, plan.upgrade_seeds);
        let fluids: Vec<(usize, LargeResourceStack<FluidResource>)> = plan
            .fluid_tanks
            .iter()
            .enumerate()
            .map(|(index, &(id, amount))| {
                let res = fluid_resource(host, id);
                let contents = LargeResourceStack::of(res, amount)
                    .unwrap_or_else(|error| panic!("{id} × {amount}: {error:?}"));
                (index, contents)
            })
            .collect();
        let chemicals: Vec<(usize, LargeResourceStack<ChemicalResource>)> = plan
            .chemical_tanks
            .iter()
            .enumerate()
            .map(|(index, &(id, amount))| {
                let res = chemical_resource(id);
                let contents = LargeResourceStack::of(res, amount)
                    .unwrap_or_else(|error| panic!("{id} × {amount}: {error:?}"));
                (index, contents)
            })
            .collect();
        host.transaction(|host, tx| -> Result<(), ()> {
            let (handlers, window, fluid_tanks, chemical_tanks, energy) = {
                let machine = content::lock_machine(value);
                (
                    machine.container_slots(),
                    machine
                        .upgrades()
                        .unwrap_or_else(|| panic!("{} has no upgrade window", plan.block)),
                    machine.fluid_tanks(),
                    machine.chemical_tanks(),
                    machine.energy_container(),
                )
            };
            assert_eq!(handlers.len(), plan.width, "{}: handler width", plan.block);
            for (index, contents) in seeds {
                handlers[index]
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| panic!("{} handler {index}: {error:?}", plan.block));
            }
            for (row, contents) in upgrades {
                let slot = if row == 0 {
                    window.input_slot()
                } else {
                    window.output_slot()
                };
                slot.base()
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| panic!("{} upgrade row {row}: {error:?}", plan.block));
            }
            assert_eq!(
                fluid_tanks.len(),
                fluids.len(),
                "{}: fluid tank count",
                plan.block
            );
            for (index, contents) in fluids {
                fluid_tanks[index]
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| panic!("{} fluid tank {index}: {error:?}", plan.block));
            }
            assert_eq!(
                chemical_tanks.len(),
                chemicals.len(),
                "{}: chemical tank count",
                plan.block
            );
            for (index, contents) in chemicals {
                chemical_tanks[index]
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| {
                        panic!("{} chemical tank {index}: {error:?}", plan.block)
                    });
            }
            if plan.mode == Mode::PumpCanary
                && let Some(buffer) = energy
            {
                let room = buffer
                    .capacity_as_long()
                    .saturating_sub(buffer.amount_as_long());
                if room > 0 {
                    let amount = i32::try_from(room).unwrap_or(i32::MAX);
                    buffer
                        .insert_energy(amount, host, tx, AutomationType::Internal)
                        .unwrap_or_else(|error| panic!("{} energy: {error:?}", plan.block));
                }
            }
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} first-open seed: {error:?}", plan.block));
    }

    fn expected(&self, plan: &'static Plan) -> (&'static [SlotSpec], &'static [SlotSpec]) {
        if reopen() {
            (plan.handlers, plan.upgrades)
        } else {
            (plan.seeds, plan.upgrade_seeds)
        }
    }

    /// Detects an engine-refused opening (e.g. `MissingHolder` on `port-integration@8d3bb1e17ab`):
    /// records the refusal reason into `PA_RESULT` instead of panicking in the hook.
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        let missing = (0..plan.width)
            .map(|index| 2 + index)
            .chain(0..2)
            .find(|&slot| menu.slot_backing(host, slot).is_none());
        missing.map(|slot| {
            format!(
                "menu refused: {} slot {slot} has no place, so the opening has no live server state",
                plan.block
            )
        })
    }

    /// Verifies that every expected handler and upgrade slot is backed by a live `Place`.
    fn check_open(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &'static Plan) {
        let (rows, upgrades) = self.expected(plan);
        for &(index, _, count, _) in rows {
            let slot = 2 + index;
            let backing = menu.slot_backing(host, slot);
            assert!(
                matches!(
                    backing,
                    Some(MenuSlotBacking::Place(_) | MenuSlotBacking::BlockEntity { .. })
                ),
                "{}: shipped menu slot {slot} is not backed: {backing:?}",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot { menu, slot }.amount(host),
                count as u32,
                "{}: handler {index} through the shipped menu",
                plan.block
            );
        }
        for &(row, _, count, _) in upgrades {
            assert!(
                matches!(
                    menu.slot_backing(host, row),
                    Some(MenuSlotBacking::Place(_))
                ),
                "{}: upgrade row {row} is not a place",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot { menu, slot: row }.amount(host),
                count as u32,
                "{}: upgrade row {row} through the shipped menu",
                plan.block
            );
        }
    }

    fn rows_match(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        width: usize,
        rows: &[SlotSpec],
        upgrades: &[SlotSpec],
    ) -> bool {
        let mut matched = true;
        for index in 0..width {
            let expected = rows
                .iter()
                .find(|&&(row, _, _, _)| row == index)
                .map(|&(_, id, count, patch)| stack_with_patch(&*host, id, count, patch));
            matched &= menu.slot(host, 2 + index).flatten() == expected;
        }
        for row in 0..2 {
            let expected = upgrades
                .iter()
                .find(|&&(at, _, _, _)| at == row)
                .map(|&(_, id, count, patch)| stack_with_patch(&*host, id, count, patch));
            matched &= menu.slot(host, row).flatten() == expected;
        }
        matched
    }

    /// processing/lategame/polonium.json consumes ten waste per polonium. The rate
    /// varies with sunlight, but ten operations fill the output and stop further
    /// processing between the marker, world save and the next menu open.
    fn solar_complete(&self, value: &MachineAttachment, plan: &Plan) -> bool {
        let tanks = content::lock_machine(value).chemical_tanks();
        assert_eq!(tanks.len(), 2);
        let output = tanks[1].as_stack().amount();
        assert!((9_990..=10_000).contains(&output), "polonium: {output}");
        let expected = [
            ("mekanism:nuclear_waste", 2_000 - 10 * (output - 9_990)),
            ("mekanism:polonium", output),
        ];
        self.check_tanks(value, plan, &expected, &[]);
        if output != 10_000 {
            return false;
        }

        let mut saved = Compound::new();
        content::lock_machine(value).save(&mut saved);
        let rows = expected
            .into_iter()
            .enumerate()
            .map(|(index, (id, amount))| {
                Tag::compound([
                    ("container", Tag::Byte(index as i8)),
                    (
                        "stored",
                        Tag::compound([
                            ("type", Tag::String(JavaString::from(id))),
                            ("amount", Tag::Long(amount)),
                        ]),
                    ),
                ])
            })
            .collect();
        assert_eq!(
            saved.get(&JavaString::from("chemical_tanks")),
            Some(&Tag::List(rows))
        );
        true
    }

    /// Verifies exact chemical and fluid tank quantities on the resident machine.
    fn check_tanks(
        &self,
        value: &MachineAttachment,
        plan: &Plan,
        expected_chemicals: &[(&str, i64)],
        expected_fluids: &[(&str, i64)],
    ) {
        let (fluid_tanks, chemical_tanks) = {
            let machine = content::lock_machine(value);
            (machine.fluid_tanks(), machine.chemical_tanks())
        };
        assert_eq!(
            chemical_tanks.len(),
            expected_chemicals.len(),
            "{}: chemical tank count",
            plan.block
        );
        for (index, &(id, amount)) in expected_chemicals.iter().enumerate() {
            let expected = chemical_resource(id);
            let stored = chemical_tanks[index].as_stack();
            assert_eq!(
                stored.resource(),
                Some(&expected),
                "{}: chemical tank {index} resource",
                plan.block
            );
            assert_eq!(
                stored.amount(),
                amount,
                "{}: chemical tank {index} amount",
                plan.block
            );
        }
        assert_eq!(
            fluid_tanks.len(),
            expected_fluids.len(),
            "{}: fluid tank count",
            plan.block
        );
        for (index, &(_, amount)) in expected_fluids.iter().enumerate() {
            assert_eq!(
                fluid_tanks[index].amount_as_long(),
                amount,
                "{}: fluid tank {index} amount",
                plan.block
            );
        }
    }

    /// Electric Pump canary: verifies sided `ITEMS` projection and simulates a hopper supplying
    /// `minecraft:bucket` to `Top` (`Direction::Up`, handler 0) between real pump ticks — first
    /// inside an aborted transaction (rollback), then committed.
    fn supply_pump_bucket_between_ticks(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        plan: &Plan,
    ) {
        let bucket = ItemResource::of(&stack(host, "minecraft:bucket", 1));
        let stone = ItemResource::of(&stack(host, "minecraft:stone", 1));

        // Closed flanks expose no ITEMS handler (`TileEntityElectricPump.java:136-141`).
        for closed in [Direction::North, Direction::East, Direction::West] {
            assert!(
                open.level
                    .capability(host, &ITEMS, open.pos, Some(closed))
                    .is_none(),
                "{}: closed face {closed:?} must not offer ITEMS",
                plan.block
            );
        }
        let top = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Up))
            .unwrap_or_else(|| panic!("{}: top (Up) ITEMS handler", plan.block));
        let bottom = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Down))
            .unwrap_or_else(|| panic!("{}: bottom (Down) ITEMS handler", plan.block));
        let back = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::South))
            .unwrap_or_else(|| panic!("{}: back (South) ITEMS handler", plan.block));
        let unsided = open
            .level
            .capability(host, &ITEMS, open.pos, None)
            .unwrap_or_else(|| panic!("{}: unsided ITEMS handler", plan.block));

        assert_eq!(top.size(host), 1);
        assert_eq!(top.backing(host, 0).map(|s| s.slot), Some(0));
        assert_eq!(bottom.size(host), 1);
        assert_eq!(bottom.backing(host, 0).map(|s| s.slot), Some(1));
        assert_eq!(back.size(host), 1);
        assert_eq!(back.backing(host, 0).map(|s| s.slot), Some(2));
        assert_eq!(unsided.size(host), 3);

        // Aborted hopper supply: verifies non-fluid stone is refused on Top, external insert is
        // refused on Bottom/unsided, and an accepted bucket insert rolls back on abort.
        let aborted = host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(top.insert_at(host, tx, 0, &stone, 1), Ok(0));
            assert_eq!(bottom.insert_at(host, tx, 0, &bucket, 1), Ok(0));
            assert_eq!(unsided.insert_at(host, tx, 0, &bucket, 1), Ok(0));
            assert_eq!(
                top.insert_at(host, tx, 0, &bucket, 1),
                Ok(1),
                "{}: hopper inserts bucket into Top (handler 0)",
                plan.block
            );
            assert_eq!(top.amount(host, 0), 1);
            Err(())
        });
        assert!(
            matches!(aborted, Err(TransactionError::Aborted(()))),
            "{}: aborted hopper supply rollback: {aborted:?}",
            plan.block
        );
        assert_eq!(
            top.amount(host, 0),
            0,
            "{}: aborted bucket insert rolled back",
            plan.block
        );

        // Committed hopper supply between real pump ticks.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                top.insert_at(host, tx, 0, &bucket, 1),
                Ok(1),
                "{}: committed hopper bucket supply into Top",
                plan.block
            );
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{}: commit hopper bucket: {error:?}", plan.block));
        assert_eq!(top.amount(host, 0), 1);
    }

    /// Empties upgrade input (menu slot 0) and takes 1 from upgrade output (menu slot 1), leaving
    /// independent `component_upgrade.items` index 1 with count 3 (preserving any patch).
    fn trim_upgrades(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) {
        let input_res = ItemResource::of(&stack_with_patch(
            host,
            plan.upgrade_seeds[0].1,
            1,
            plan.upgrade_seeds[0].3,
        ));
        let output_res = ItemResource::of(&stack_with_patch(
            host,
            plan.upgrade_seeds[1].1,
            1,
            plan.upgrade_seeds[1].3,
        ));
        host.transaction(|host, tx| -> Result<(), ()> {
            let input = ItemPlace::MenuSlot { menu, slot: 0 }
                .extract(host, tx, &input_res, 2)
                .unwrap_or_else(|error| panic!("{} upgrade input take: {error:?}", plan.block));
            assert_eq!(input, 2, "{}: empty upgrade input slot 0", plan.block);
            let output = ItemPlace::MenuSlot { menu, slot: 1 }
                .extract(host, tx, &output_res, 1)
                .unwrap_or_else(|error| panic!("{} upgrade output take: {error:?}", plan.block));
            assert_eq!(
                output, 1,
                "{}: take 1 from upgrade output slot 1",
                plan.block
            );
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} upgrade trim commits: {error:?}", plan.block));
    }

    /// Exercises the Rotary Condensentrator canary: flips mode (`false -> true -> false -> true`)
    /// with occupied patched output indices 1 and 3 and independent patched upgrade index 1, plus
    /// sided `ITEMS` projection and aborted extraction rollback.
    fn exercise_rotary(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        // Default mode is `false` (condensentrating: chemical -> fluid).
        assert_eq!(
            format!("{:?}", content::lock_machine(value).menu_value("mode")),
            "Some(Bool(false))",
            "{}: initial mode is false",
            plan.block
        );
        // Flip mode false -> true -> false -> true through `gui_arms()`.
        for (interaction, expected) in [
            (NEXT_MODE, "Some(Bool(true))"),
            (PREVIOUS_MODE, "Some(Bool(false))"),
            (NEXT_MODE, "Some(Bool(true))"),
        ] {
            let outcome = {
                let mut machine = content::lock_machine(value);
                let arms = machine
                    .gui_arms()
                    .unwrap_or_else(|| panic!("{}: missing gui_arms", plan.block));
                arms.consume(host, interaction, 0)
            };
            assert_eq!(
                format!("{outcome:?}"),
                "Handled",
                "{}: mode interaction {interaction} handled",
                plan.block
            );
            assert_eq!(
                format!("{:?}", content::lock_machine(value).menu_value("mode")),
                expected,
                "{}: mode after interaction {interaction}",
                plan.block
            );
        }

        // Verify sided ITEMS projection (`ROTARY_FACES`: inputs [0,2], right [1,3], back [4]).
        let gas_out = ItemResource::of(&stack_with_patch(
            host,
            "minecraft:iron_ingot",
            1,
            PatchKind::RotaryGasOut,
        ));
        let fluid_out = ItemResource::of(&stack_with_patch(
            host,
            "minecraft:bucket",
            1,
            PatchKind::RotaryFluidOut,
        ));
        let top = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Up))
            .unwrap_or_else(|| panic!("{}: top (Up) ITEMS", plan.block));
        let right = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::West))
            .unwrap_or_else(|| panic!("{}: right (West) ITEMS", plan.block));
        let back = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::South))
            .unwrap_or_else(|| panic!("{}: back (South) ITEMS", plan.block));
        let unsided = open
            .level
            .capability(host, &ITEMS, open.pos, None)
            .unwrap_or_else(|| panic!("{}: unsided ITEMS", plan.block));
        assert_eq!(top.size(host), 2);
        assert_eq!(top.backing(host, 0).map(|s| s.slot), Some(0));
        assert_eq!(top.backing(host, 1).map(|s| s.slot), Some(2));
        assert_eq!(right.size(host), 2);
        assert_eq!(right.backing(host, 0).map(|s| s.slot), Some(1));
        assert_eq!(right.backing(host, 1).map(|s| s.slot), Some(3));
        assert_eq!(right.resource(host, 0), Some(gas_out.clone()));
        assert_eq!(right.resource(host, 1), Some(fluid_out.clone()));
        assert_eq!(back.size(host), 1);
        assert_eq!(back.backing(host, 0).map(|s| s.slot), Some(4));
        assert_eq!(unsided.size(host), 5);

        // Output slots 1 and 3 refuse external insert; aborted extraction rolls back cleanly.
        let aborted = host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(right.insert_at(host, tx, 0, &gas_out, 1), Ok(0));
            assert_eq!(right.insert_at(host, tx, 1, &fluid_out, 1), Ok(0));
            assert_eq!(unsided.extract_at(host, tx, 1, &gas_out, 1), Ok(0));
            assert_eq!(right.extract_at(host, tx, 0, &gas_out, 1), Ok(1));
            assert_eq!(right.extract_at(host, tx, 1, &fluid_out, 1), Ok(1));
            Err(())
        });
        assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
        assert_eq!(right.amount(host, 0), 2);
        assert_eq!(right.amount(host, 1), 2);
        assert_eq!(right.resource(host, 0), Some(gas_out));
        assert_eq!(right.resource(host, 1), Some(fluid_out));

        self.trim_upgrades(host, open.menu, plan);
        self.check_tanks(value, plan, plan.chemical_tanks, plan.fluid_tanks);
    }

    /// Asserts exact post-case handler slots, menu places, and upgrade component rows (including
    /// component patches).
    fn check_rows(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        plan: &Plan,
        value: &MachineAttachment,
    ) {
        let handlers = content::lock_machine(value).container_slots();
        assert_eq!(handlers.len(), plan.width, "{}: handler width", plan.block);
        for (index, handler) in handlers.iter().enumerate() {
            let expected = plan
                .handlers
                .iter()
                .find(|&&(row, _, _, _)| row == index)
                .map(|&(_, id, count, patch)| stack_with_patch(&*host, id, count, patch));
            assert_eq!(
                handler.as_item_stack(),
                expected,
                "{}: handler {index} after the case",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu,
                    slot: 2 + index,
                }
                .amount(host),
                expected.map_or(0, |stack| stack.count()),
                "{}: handler {index} through the shipped menu",
                plan.block
            );
        }
        let window = content::lock_machine(value)
            .upgrades()
            .unwrap_or_else(|| panic!("{} has no upgrade window", plan.block));
        for (row, slot) in [
            (0usize, window.input_slot()),
            (1usize, window.output_slot()),
        ] {
            let expected = plan
                .upgrades
                .iter()
                .find(|&&(at, _, _, _)| at == row)
                .map(|&(_, id, count, patch)| stack_with_patch(&*host, id, count, patch));
            assert_eq!(
                slot.base().as_item_stack(),
                expected,
                "{}: upgrade row {row} after the case",
                plan.block
            );
        }
    }

    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("the process marker");
    }
}

#[mod_api::sunrise_mod]
impl Hooks for Fixture {
    fn player_container_open(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerOpenEvent<'_>,
    ) {
        let plan = plan();
        if event.menu_type != plan.block {
            return;
        }
        let (Some(menu), Some(pos)) = (event.menu, event.pos) else {
            return;
        };
        let level = host
            .level(event.dimension)
            .unwrap_or_else(|| panic!("{}'s level {}", plan.block, event.dimension));
        let entity = host
            .block_entity(level, pos)
            .unwrap_or_else(|| panic!("{} is resident at {pos:?}", plan.block));
        let value = content::machine_of(host, entity)
            .unwrap_or_else(|| panic!("{} has a machine value", plan.block));
        if let Some(reason) = self.refused(host, menu, plan) {
            eprintln!("{}: {reason}", plan.block);
            self.mark(&reason);
            return;
        }
        if !reopen() {
            assert!(
                !self.seeded.swap(true, Ordering::Relaxed),
                "{} opened a second time in one process",
                plan.block
            );
            self.seed(host, &value, plan);
            if plan.mode == Mode::Solar {
                self.check_tanks(&value, plan, plan.chemical_tanks, plan.fluid_tanks);
            }
        } else if plan.mode == Mode::Solar {
            assert!(self.solar_complete(&value, plan), "incomplete solar save");
        }
        self.check_open(host, menu, plan);
        *self.open.lock().unwrap() = Some(Open { menu, level, pos });
    }

    /// For `e3c-pump`, once the hopper has supplied a bucket between real pump ticks, runs one
    /// aborted pump tick (proving bucket-fill handler 0 -> handler 1 and 1 000 mB tank drain roll
    /// back together) before the engine's own `block_entity_tick` commits the fill in this pass.
    fn level_tick_pre(&self, side: HostSide<'_>, event: &mut LevelTickPreEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        let plan = plan();
        if plan.mode != Mode::PumpCanary || reopen() || self.aborted.load(Ordering::Relaxed) {
            return;
        }
        if !self.bucket_supplied.load(Ordering::Relaxed) {
            return;
        }
        let Some((open, value)) = self.machine(host) else {
            return;
        };
        if event.level != open.level {
            return;
        }
        let state = open
            .level
            .block_state(&*host, open.pos)
            .unwrap_or_else(|| panic!("{}'s block state", plan.block));
        let (handlers, fluid_tanks) = {
            let machine = content::lock_machine(&value);
            (machine.container_slots(), machine.fluid_tanks())
        };
        let before_tank = fluid_tanks[0].amount_as_long();
        assert!(
            before_tank >= 1_000,
            "{}: pump tank must hold >= 1000 mB before fill tick, got {before_tank}",
            plan.block
        );
        let outcome = host.transaction(|host, _| -> Result<(), ()> {
            content::lock_machine(&value).tick_server(host, open.level, open.pos, state);
            assert!(
                handlers[0].is_empty(),
                "{}: aborted pump tick did not consume empty bucket from handler 0",
                plan.block
            );
            assert_eq!(
                handlers[1].as_item_stack(),
                Some(stack(host, "minecraft:water_bucket", 1)),
                "{}: aborted pump tick did not place water_bucket at handler 1",
                plan.block
            );
            assert_eq!(
                fluid_tanks[0].amount_as_long(),
                before_tank - 1_000,
                "{}: aborted pump tick did not drain 1000 mB from fluidTank",
                plan.block
            );
            Err(())
        });
        assert!(
            matches!(outcome, Err(TransactionError::Aborted(()))),
            "{}: aborted fill tick outcome: {outcome:?}",
            plan.block
        );
        assert_eq!(
            handlers[0].as_item_stack(),
            Some(stack(host, "minecraft:bucket", 1)),
            "{}: aborted tick restored empty bucket at handler 0",
            plan.block
        );
        assert!(
            handlers[1].is_empty(),
            "{}: aborted tick restored empty handler 1",
            plan.block
        );
        assert_eq!(
            fluid_tanks[0].amount_as_long(),
            before_tank,
            "{}: aborted tick restored fluidTank amount",
            plan.block
        );
        self.aborted.store(true, Ordering::Relaxed);
    }

    fn level_tick_post(&self, side: HostSide<'_>, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        let plan = plan();
        let Some((open, value)) = self.machine(host) else {
            return;
        };
        if event.level != open.level {
            return;
        }
        let ticks = self.ticks_since_open.fetch_add(1, Ordering::Relaxed) + 1;
        if !self.synced.load(Ordering::Relaxed) {
            let (rows, upgrades) = self.expected(plan);
            if !self.rows_match(host, open.menu, plan.width, rows, upgrades) {
                return;
            }
            self.synced.store(true, Ordering::Relaxed);
            eprintln!(
                "{}: {} rows read through the shipped menu",
                plan.block,
                if reopen() { "reopened" } else { "seeded" }
            );
        }
        if reopen() {
            if plan.mode == Mode::RotaryCanary {
                assert_eq!(
                    format!("{:?}", content::lock_machine(&value).menu_value("mode")),
                    "Some(Bool(true))",
                    "{}: rotary mode persisted across reopen",
                    plan.block
                );
            }
            self.check_rows(host, open.menu, plan, &value);
            self.done.store(true, Ordering::Relaxed);
            self.mark("reopen");
            return;
        }
        match plan.mode {
            Mode::Layout | Mode::Solar => {
                if plan.mode == Mode::Layout {
                    self.check_tanks(&value, plan, plan.chemical_tanks, plan.fluid_tanks);
                } else if !self.solar_complete(&value, plan) {
                    return;
                }
                self.check_rows(host, open.menu, plan, &value);
                self.done.store(true, Ordering::Relaxed);
                self.mark("first open");
            }
            Mode::RotaryCanary => {
                self.exercise_rotary(host, &open, &value, plan);
                self.check_rows(host, open.menu, plan, &value);
                self.done.store(true, Ordering::Relaxed);
                self.mark("first open");
            }
            Mode::PumpCanary => {
                if !self.bucket_supplied.load(Ordering::Relaxed) {
                    if ticks < PUMP_BETWEEN_TICKS {
                        return;
                    }
                    // Supply the empty bucket via Top ITEMS *between* real pump ticks.
                    self.supply_pump_bucket_between_ticks(host, &open, plan);
                    self.bucket_supplied.store(true, Ordering::Relaxed);
                    return;
                }
                if !self.aborted.load(Ordering::Relaxed) {
                    return;
                }
                let handlers = content::lock_machine(&value).container_slots();
                let filled = handlers[0].is_empty()
                    && handlers[1].as_item_stack()
                        == Some(stack(host, "minecraft:water_bucket", 1));
                if !filled {
                    return;
                }
                // Verify Bottom ITEMS sees the filled water bucket and rolls back aborted extract.
                let water_bucket = ItemResource::of(&stack(host, "minecraft:water_bucket", 1));
                let bottom = open
                    .level
                    .capability(host, &ITEMS, open.pos, Some(Direction::Down))
                    .unwrap_or_else(|| panic!("{}: bottom (Down) ITEMS", plan.block));
                assert_eq!(bottom.resource(host, 0), Some(water_bucket.clone()));
                assert_eq!(bottom.amount(host, 0), 1);
                let aborted_extract = host.transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(bottom.extract_at(host, tx, 0, &water_bucket, 1), Ok(1));
                    Err(())
                });
                assert!(matches!(
                    aborted_extract,
                    Err(TransactionError::Aborted(()))
                ));
                assert_eq!(bottom.amount(host, 0), 1);

                self.trim_upgrades(host, open.menu, plan);
                self.check_rows(host, open.menu, plan, &value);
                self.done.store(true, Ordering::Relaxed);
                self.mark("first open");
            }
        }
    }

    /// Independent client read: checks every handler slot (`2..2+width`) and both upgrade slots
    /// (`0..2`) against the case's final rows (including component patches) before writing
    /// `.client = synced`.
    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Relaxed) {
            return;
        }
        let plan = plan();
        let Some(menu) = host
            .local_player()
            .and_then(|player| player.container_menu(host))
        else {
            return;
        };
        if menu.kind(host).flatten().as_deref() != Some(plan.block) {
            return;
        }
        for index in 0..plan.width {
            let expected = plan
                .handlers
                .iter()
                .find(|&&(row, _, _, _)| row == index)
                .map(|&(_, id, count, patch)| stack_with_patch(&*host, id, count, patch));
            if menu.slot(host, 2 + index).flatten() != expected {
                return;
            }
        }
        for row in 0..2 {
            let expected = plan
                .upgrades
                .iter()
                .find(|&&(at, _, _, _)| at == row)
                .map(|&(_, id, count, patch)| stack_with_patch(&*host, id, count, patch));
            if menu.slot(host, row).flatten() != expected {
                return;
            }
        }
        let marker =
            PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(marker.with_extension("client"), b"synced").expect("the client marker");
        self.client_synced.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism::content::MachineFamily;
    use mekanism::content::e3c::{E3c, MACHINE_TILES};
    use mekanism_api::resource::ResourceContainer;
    use mekanism_machines::base::{Recipes, Upgrades};
    use mekanism_test_host::TestHost;
    use mekanism_transfer_machines::place::MachinePlace;
    use mekanism_transfer_machines::pump::{BASE_TICKS_REQUIRED as PUMP_TICKS, ElectricPump};
    use mod_api::__private::game::RegistrationContextNew as _;
    use mod_api::prelude::*;
    use mod_api::{
        AttachmentHolder, BlockEntityAccess, BlockEntityItemError, BlockEntityRef,
        BlockEntityScope, BlockEntitySideScope, BlockEntityView, BlockState, ENERGY, LevelHost,
        ModEntry, Mods, ResidentBlockEntity, TransactionContext, TransactionScopeError,
        TransactionUnavailable,
    };

    /// Serializes tests that install `Mekanism` hooks because `STORAGE` and part dispatch tables
    /// are process-wide statics.
    use crate::REGISTRY_LOCK as SERIAL;

    const TEST_ITEMS: [&str; 9] = [
        "minecraft:bucket",
        "minecraft:water_bucket",
        "minecraft:iron_ingot",
        "minecraft:iron_ore",
        "minecraft:coal",
        "minecraft:stone",
        "minecraft:dirt",
        "minecraft:sand",
        "minecraft:redstone",
    ];

    const GAS_MODE_BUTTON: u16 = 12;

    struct ResidentData {
        id: String,
        nbt: Compound,
        data_slots: Vec<i32>,
        slots: Vec<Option<(String, ItemStack)>>,
    }

    impl ResidentBlockEntity for ResidentData {
        fn id(&self) -> &str {
            &self.id
        }
        fn nbt(&self) -> &Compound {
            &self.nbt
        }
        fn set_nbt(&mut self, key: JavaString, value: Option<Tag>) -> bool {
            match value {
                Some(v) => self.nbt.insert(key, v).is_none(),
                None => self.nbt.remove(&key).is_some(),
            }
        }
        fn data_slots(&self) -> &[i32] {
            &self.data_slots
        }
        fn set_data_slot(&mut self, slot: u32, value: i32) -> bool {
            let Some(entry) = self.data_slots.get_mut(slot as usize) else {
                return false;
            };
            let changed = *entry != value;
            *entry = value;
            changed
        }
        fn set_data_slots(&mut self, values: &[i32]) -> bool {
            let changed = self.data_slots != values;
            self.data_slots.clear();
            self.data_slots.extend_from_slice(values);
            changed
        }
        fn item_slots(&self) -> usize {
            self.slots.len()
        }
        fn item_slot(&self, slot: u32) -> Option<(&str, u32)> {
            let (id, stack) = self.slots.get(slot as usize)?.as_ref()?;
            Some((id.as_str(), stack.count()))
        }
        fn copy_item_slot(&self, slot: u32) -> Option<ItemStack> {
            self.slots
                .get(slot as usize)?
                .as_ref()
                .map(|(_, stack)| stack.clone())
        }
        fn set_item_slot(
            &mut self,
            slot: u32,
            stack: Option<ItemStack>,
        ) -> Result<bool, BlockEntityItemError> {
            let len = self.slots.len() as u32;
            let entry = self
                .slots
                .get_mut(slot as usize)
                .ok_or(BlockEntityItemError::SlotOutOfBounds { slot, slots: len })?;
            let next = stack.map(|s| (String::new(), s));
            let changed = entry.as_ref().map(|(_, s)| s) != next.as_ref().map(|(_, s)| s);
            *entry = next;
            Ok(changed)
        }
        fn set_client_update_fields(&mut self, _: Compound) {}
    }

    struct ScopedBeAccess<'h> {
        host: &'h mut dyn ServerHost,
        entity: BlockEntityRef,
        state: BlockState,
        data: ResidentData,
    }

    impl BlockEntityAccess for ScopedBeAccess<'_> {
        fn with_view(&mut self, f: &mut dyn FnMut(BlockEntityView<'_>)) {
            f(BlockEntityView::new(
                self.entity,
                self.state,
                &mut self.data,
            ));
        }
        fn host(&mut self) -> &mut dyn ServerHost {
            self.host
        }
        fn with_current_transaction_scope(
            &mut self,
            _: &mut dyn for<'l> FnMut(&'l mut dyn BlockEntityAccess, &'l TransactionContext),
        ) -> Result<(), TransactionUnavailable> {
            Err(TransactionUnavailable)
        }
        fn with_transaction_scope(
            &mut self,
            _: &mut dyn for<'l> FnMut(
                &'l mut dyn BlockEntityAccess,
                &'l TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            Err(TransactionScopeError::Unavailable)
        }
    }

    struct BeAccess<'a> {
        host: &'a mut TestHost,
        entity: BlockEntityRef,
        state: BlockState,
        data: ResidentData,
    }

    impl BlockEntityAccess for BeAccess<'_> {
        fn with_view(&mut self, f: &mut dyn FnMut(BlockEntityView<'_>)) {
            f(BlockEntityView::new(
                self.entity,
                self.state,
                &mut self.data,
            ));
        }
        fn host(&mut self) -> &mut dyn ServerHost {
            self.host
        }
        fn with_current_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ),
        ) -> Result<(), TransactionUnavailable> {
            let entity = self.entity;
            let state = self.state;
            let id = self.data.id.clone();
            let nbt = self.data.nbt.clone();
            let data_slots = self.data.data_slots.clone();
            let slots = self.data.slots.clone();
            self.host.with_current_transaction_scope(&mut |host, tx| {
                let mut scoped = ScopedBeAccess {
                    host,
                    entity,
                    state,
                    data: ResidentData {
                        id: id.clone(),
                        nbt: nbt.clone(),
                        data_slots: data_slots.clone(),
                        slots: slots.clone(),
                    },
                };
                callback(&mut scoped, tx);
            })
        }
        fn with_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            let entity = self.entity;
            let state = self.state;
            let id = self.data.id.clone();
            let nbt = self.data.nbt.clone();
            let data_slots = self.data.data_slots.clone();
            let slots = self.data.slots.clone();
            self.host.with_transaction_scope(&mut |host, tx| {
                let mut scoped = ScopedBeAccess {
                    host,
                    entity,
                    state,
                    data: ResidentData {
                        id: id.clone(),
                        nbt: nbt.clone(),
                        data_slots: data_slots.clone(),
                        slots: slots.clone(),
                    },
                };
                callback(&mut scoped, tx)
            })
        }
    }

    struct DepartedLevel;
    impl LevelHost for DepartedLevel {
        fn block_entity_data(&self, _: BlockEntityRef) -> Option<Compound> {
            None
        }
    }
    impl mod_api::LevelRandomHost for DepartedLevel {}

    struct E3cHarness {
        host: TestHost,
        level: LevelRef,
        next_ordinal: u16,
    }

    impl E3cHarness {
        fn run(body: impl FnOnce(&mut Self)) {
            let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
            let entries = || -> Mods {
                vec![ModEntry::new(mekanism::MODID, Box::new(mekanism::Mekanism))].into()
            };
            mod_api::testing::with_mods(entries(), || {
                let mut declared_blocks: Vec<String> = Vec::new();
                {
                    let _guard = mod_api::__private::RegistrationGuard::open();
                    mod_api::dispatch_blocks(&mod_api::RegistrationContext::new(), &mut |listen| {
                        assert!(listen(&mut |declaration| {
                            declared_blocks.push(declaration.answer.id);
                            Ok(())
                        }));
                    });
                }
                for fluid in mekanism::fluids::all() {
                    let rid = fluid.entry.registry_id();
                    let id = format!("{}:{}", rid.namespace_str(), rid.path_str());
                    if !declared_blocks.iter().any(|b| b == &id) {
                        declared_blocks.push(id);
                    }
                }
                for extra in ["minecraft:water", "minecraft:air", "minecraft:stone"] {
                    if !declared_blocks.iter().any(|b| b == extra) {
                        declared_blocks.push(extra.to_owned());
                    }
                }
                mod_api::__private::part_tests::install_parts_fixture(&entries())
                    .expect("install full production Mekanism parts");
                let refs: Vec<&str> = declared_blocks.iter().map(String::as_str).collect();
                mekanism_test_host::resolve_all_block_parts(&refs);
                mod_api::__private::resolve_block_entity_types(MACHINE_TILES, |_| Some(()))
                    .expect("resolve E3c BE types");
                let mut host = TestHost::default();
                let level = host.fake.level.level();
                host.index_attachments(AttachmentHolder::Level(level));
                let mut item_ids: Vec<Identifier> = TEST_ITEMS
                    .iter()
                    .map(|id| Identifier::parse(id).expect("valid test item"))
                    .collect();
                item_ids.extend(
                    mekanism::items::all()
                        .into_iter()
                        .map(|item| Identifier::parse(&item.id).expect("valid declared item")),
                );
                item_ids.extend(
                    declared_blocks
                        .iter()
                        .map(|id| Identifier::parse(id).expect("valid declared block item")),
                );
                for fluid in mekanism::fluids::all() {
                    if fluid.properties.world_fluid.bucket {
                        let rid = fluid.entry.registry_id();
                        let bucket = format!("{}:{}_bucket", rid.namespace_str(), rid.path_str());
                        item_ids.push(Identifier::parse(&bucket).expect("valid fluid bucket"));
                    }
                }
                item_ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
                item_ids.dedup();
                host.fake
                    .registries
                    .resolve_items(item_ids)
                    .expect("resolve test items");
                for id in TEST_ITEMS {
                    host.fake.registries.item_component(
                        id,
                        "minecraft:max_stack_size",
                        Tag::Int(64),
                    );
                }
                host.fake.registries.item_component(
                    "minecraft:bucket",
                    "minecraft:max_stack_size",
                    Tag::Int(16),
                );
                host.fake.registries.item_component(
                    "minecraft:water_bucket",
                    "minecraft:max_stack_size",
                    Tag::Int(1),
                );
                let mut fluid_ids: Vec<String> = ["minecraft:water", "minecraft:lava"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                for fluid in mekanism::fluids::all() {
                    let rid = fluid.entry.registry_id();
                    fluid_ids.push(format!("{}:{}", rid.namespace_str(), rid.path_str()));
                    fluid_ids.push(format!(
                        "{}:flowing_{}",
                        rid.namespace_str(),
                        rid.path_str()
                    ));
                }
                fluid_ids.sort();
                fluid_ids.dedup();
                host.fake
                    .registries
                    .resolve_fluids(fluid_ids.iter().map(String::as_str))
                    .expect("resolve test fluids");
                host.fake
                    .registries
                    .fluid_bucket("minecraft:water", "minecraft:water_bucket");
                let mut harness = Self {
                    host,
                    level,
                    next_ordinal: 1,
                };
                body(&mut harness);
                content::storage::clear();
                content::clear_interactions();
            });
        }

        fn make_state(&mut self, block_id: &str, facing: Option<&str>) -> BlockState {
            let block = self
                .host
                .block_key(block_id)
                .unwrap_or_else(|| panic!("{block_id} not resolved"));
            self.next_ordinal += 1;
            let state = mod_api::__private::block_state_from_ordinal(block, self.next_ordinal);
            let props = self.host.state_properties.entry(state).or_default();
            if let Some(dir) = facing {
                props.insert("facing".to_owned(), dir.to_owned());
            }
            state
        }

        fn place_and_load(
            &mut self,
            pos: [i32; 3],
            block_id: &'static str,
            facing: Option<&str>,
            initial_slots: Vec<Option<ItemStack>>,
            saved: Compound,
        ) -> (BlockEntityRef, BlockState, MachineAttachment) {
            let state = self.make_state(block_id, facing);
            self.host.fake.level.set_block(pos, block_id);
            self.host.fake.level.block_entity(pos).of_type(block_id);
            self.host.block_states_at.insert((self.level, pos), state);
            let entity = self
                .host
                .block_entity(self.level, pos)
                .expect("resident block entity");
            self.host
                .index_attachments(AttachmentHolder::BlockEntity(entity));
            self.host.block_entity_nbt.insert(entity, saved.clone());
            for (slot, stack) in initial_slots.iter().enumerate() {
                self.host
                    .slots
                    .insert((entity, slot as u32), Ok(stack.clone()));
            }
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            let encoded_slots: Vec<Option<(String, ItemStack)>> = initial_slots
                .into_iter()
                .map(|slot| {
                    slot.map(|stack| {
                        let id = stack
                            .item()
                            .id(&self.host)
                            .unwrap_or("minecraft:air")
                            .to_owned();
                        (id, stack)
                    })
                })
                .collect();
            let mut access = BeAccess {
                host: &mut self.host,
                entity,
                state,
                data: ResidentData {
                    id: block_id.to_owned(),
                    nbt: saved,
                    data_slots: Vec::new(),
                    slots: encoded_slots,
                },
            };
            mod_api::dispatch_block_entity_on_load(mod_api::__private::BlockEntityOnLoadCall {
                id: kind,
                subject: BlockEntitySideScope::Server(BlockEntityScope::new(&mut access)),
            });
            let value = content::machine_of(&self.host, entity)
                .unwrap_or_else(|| panic!("{block_id}: MachinePart did not install attachment"));
            (entity, state, value)
        }

        fn tick_resident(
            &mut self,
            _pos: [i32; 3],
            block_id: &str,
            entity: BlockEntityRef,
            state: BlockState,
        ) {
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            let width = E3c
                .storage_layout(block_id)
                .expect("E3c layout")
                .container_slots();
            let slots: Vec<Option<(String, ItemStack)>> = (0..width as u32)
                .map(|slot| {
                    self.host
                        .slots
                        .get(&(entity, slot))
                        .and_then(|res| res.as_ref().ok())
                        .cloned()
                        .flatten()
                        .map(|stack| {
                            let id = stack
                                .item()
                                .id(&self.host)
                                .unwrap_or("minecraft:air")
                                .to_owned();
                            (id, stack)
                        })
                })
                .collect();
            let mut access = BeAccess {
                host: &mut self.host,
                entity,
                state,
                data: ResidentData {
                    id: block_id.to_owned(),
                    nbt: Compound::new(),
                    data_slots: Vec::new(),
                    slots,
                },
            };
            mod_api::dispatch_block_entity_tick(kind, BlockEntityScope::new(&mut access));
        }

        fn save_resident(&self, pos: [i32; 3], _block_id: &str) -> Compound {
            let entity = self
                .host
                .block_entity(self.level, pos)
                .expect("resident for save");
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            let mut tag = Compound::new();
            mod_api::dispatch_block_entity_save_additional(
                &self.host.level_host(),
                kind,
                entity,
                pos,
                self.level,
                &mut tag,
            );
            tag
        }

        fn remove_resident(&mut self, pos: [i32; 3], _block_id: &str, entity: BlockEntityRef) {
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            let _ = self.host.fake.level.remove_block_entity(pos);
            mod_api::dispatch_set_removed(
                &mut DepartedLevel,
                kind,
                mod_api::BlockPos::new(pos[0], pos[1], pos[2]),
                entity,
            );
        }
    }

    #[test]
    fn hooks_constructs_and_plans_match_all_eight_e3c_machines_and_tanks() {
        let _hooks = hooks();
        let mut host = TestHost::default();
        let items: Vec<Identifier> = TEST_ITEMS
            .iter()
            .map(|id| Identifier::parse(id).expect("valid item"))
            .collect();
        host.fake
            .registries
            .resolve_items(items)
            .expect("resolve items");
        host.fake
            .registries
            .resolve_fluids(["minecraft:water"])
            .expect("resolve fluids");

        type ExpectedCoords<'a> = (&'a str, &'a [(i32, i32)], i32, bool);
        let expected_coords: [ExpectedCoords<'_>; 8] = [
            (
                "mekanism:electric_pump",
                &[(28, 20), (28, 51), (143, 35)],
                15,
                true,
            ),
            (
                "mekanism:rotary_condensentrator",
                &[(5, 25), (5, 56), (155, 25), (155, 56), (155, 5)],
                24,
                true,
            ),
            (
                "mekanism:electrolytic_separator",
                &[(26, 35), (59, 52), (101, 52), (143, 35)],
                27,
                true,
            ),
            (
                "mekanism:pressurized_reaction_chamber",
                &[(54, 40), (116, 40), (141, 22)],
                25,
                true,
            ),
            (
                "mekanism:fluidic_plenisher",
                &[(28, 20), (28, 51), (143, 35)],
                16,
                true,
            ),
            (
                "mekanism:solar_neutron_activator",
                &[(5, 56), (155, 56)],
                19,
                true,
            ),
            (
                "mekanism:antiprotonic_nucleosynthesizer",
                &[(6, 69), (26, 40), (152, 40), (173, 69)],
                20,
                true,
            ),
            ("mekanism:dimensional_stabilizer", &[(143, 35)], 37, false),
        ];

        assert_eq!(MACHINE_TILES.len(), 8);
        for (block, coords, data_slots, has_elements) in expected_coords {
            let variant = format!("e3c-{}", block.strip_prefix("mekanism:").unwrap());
            let (_, plan) = PLANS
                .iter()
                .find(|(name, _)| *name == variant)
                .unwrap_or_else(|| panic!("missing variant {variant}"));
            assert_eq!(plan.block, block);
            assert_eq!(plan.width, coords.len(), "{block}");

            let layout = E3c
                .storage_layout(block)
                .unwrap_or_else(|| panic!("{block} has no storage layout"));
            let expected_mapping: Vec<Option<usize>> = [None, None]
                .into_iter()
                .chain((0..plan.width).map(Some))
                .collect();
            assert_eq!(layout.block_slots, expected_mapping, "{block}");
            assert!(layout.has_projected_faces(), "{block}: projected faces");

            let tile = E3c
                .machine_value(&mut host, block, [0, 0, 0], None)
                .unwrap_or_else(|| panic!("{block} built no machine"));
            let slots = tile.container_slots();
            let actual_coords: Vec<(i32, i32)> =
                slots.iter().map(|s| (s.gui_x(), s.gui_y())).collect();
            assert_eq!(actual_coords, coords, "{block}: Java slot coordinates");
            assert_eq!(
                tile.chemical_tanks().len(),
                plan.chemical_tanks.len(),
                "{block}: chemical tanks"
            );
            assert_eq!(
                tile.fluid_tanks().len(),
                plan.fluid_tanks.len(),
                "{block}: fluid tanks"
            );
            assert_eq!(
                E3c.tracked_slots(block),
                Some(data_slots),
                "{block}: data_slots"
            );
            assert_eq!(
                E3c.elements(block).is_some(),
                has_elements,
                "{block}: elements"
            );
        }
    }

    /// Electric Pump canary (`TileEntityElectricPump.java:83,136-141,427-433`):
    /// 1. Real 19-tick source pumping fills `fluidTank` (1 000 mB water), sets `activeType`,
    ///    records `recurringNodes`, and persists `progress`/`fluid`/`recurring_nodes`.
    /// 2. Through real production `Mekanism` hooks (`MachinePart` + `MachineItems`) on `TestHost`:
    ///    between real pump ticks, verifies all 6 sided `ITEMS` faces + quarter-turn rotation +
    ///    unsided read-only, hopper supplies `minecraft:bucket` into `Top` (aborted rollback +
    ///    commit), aborted fill tick rolls back slots + tank, committed pump tick drains 1 000 mB
    ///    into `minecraft:water_bucket` at handler 1 (`Bottom` extractable), upgrade output stays
    ///    independently at component index 1, and reopen restores everything cleanly.
    #[test]
    fn electric_pump_canary_hopper_between_ticks_sided_projection_rollback_fill_and_reopen() {
        E3cHarness::run(|h| {
            let pos = [-19, 64, -35];
            let below = [-19, 63, -35];

            // Part 1: Real 19-tick source pickup via `ElectricPump` on `TestHost`.
            let water_state = h.make_state("minecraft:water", None);
            let water_key = h
                .host
                .fluid_key("minecraft:water")
                .expect("water fluid key");
            h.host.fake.level.set_block(below, "minecraft:water");
            h.host.block_states_at.insert((h.level, below), water_state);
            h.host.state_fluids.insert(
                water_state,
                mekanism_test_host::fluid_state(water_key, 8, false, true),
            );
            let mut pump = ElectricPump::new(
                Upgrades::for_block(mekanism_blocks::block_type("mekanism:electric_pump").unwrap()),
                0,
                Recipes::installed(),
            )
            .expect("pump builds");
            let energy = pump.machine.energy_container();
            let cap = energy.capacity_as_long() as i32;
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    energy
                        .insert_energy(cap, host, tx, AutomationType::Internal)
                        .expect("charge pump");
                    Ok(())
                })
                .expect("charge commits");
            let at = MachinePlace::new(h.level, pos);
            for _ in 0..PUMP_TICKS {
                pump.tick(&mut h.host, at);
            }
            assert_eq!(
                pump.tank.amount_as_long(),
                1_000,
                "19 ticks pump 1000 mB water"
            );
            assert_eq!(
                pump.recurring_nodes(),
                &[below],
                "water source added to recurringNodes"
            );
            assert!(
                pump.active_type().is_some(),
                "activeType records pumped water"
            );
            // Refill the buffer (one operation drains the base 19-tick buffer) and advance 4 ticks
            // into the next cycle so `progress = 4` persists across save/load.
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    energy
                        .insert_energy(cap, host, tx, AutomationType::Internal)
                        .expect("recharge pump");
                    Ok(())
                })
                .expect("recharge commits");
            for _ in 0..4 {
                pump.tick(&mut h.host, at);
            }
            let mut pump_nbt = Compound::new();
            pump.save_fields(&mut pump_nbt);
            assert_eq!(pump_nbt.get(&"progress".into()), Some(&Tag::Int(4)));
            assert!(pump_nbt.contains_key(&"fluid".into()), "activeType encoded");
            assert!(
                pump_nbt.contains_key(&"recurring_nodes".into()),
                "recurringNodes encoded"
            );

            // Part 2: Full `MachinePart` + `MachineItems` resident flow on `TestHost`.
            let block = "mekanism:electric_pump";
            let (entity, state, value) =
                h.place_and_load(pos, block, Some("north"), vec![None, None, None], pump_nbt);
            let water = fluid_resource(&h.host, "minecraft:water");
            let iron3 = LargeResourceStack::of(
                ItemResource::of(&stack(&h.host, "minecraft:iron_ingot", 1)),
                3,
            )
            .unwrap();
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    content::lock_machine(&value)
                        .upgrades()
                        .unwrap()
                        .output_slot()
                        .base()
                        .set_contents(iron3, Some((host, tx)))
                        .unwrap();
                    Ok(())
                })
                .expect("seed pump upgrade index 1");

            // Run a real resident tick before hopper delivery (`block_entity_tick`).
            h.tick_resident(pos, block, entity, state);

            // Between real pump ticks: verify sided `ITEMS` projection (North-facing).
            let bucket = ItemResource::of(&stack(&h.host, "minecraft:bucket", 1));
            let water_bucket = ItemResource::of(&stack(&h.host, "minecraft:water_bucket", 1));
            let stone = ItemResource::of(&stack(&h.host, "minecraft:stone", 1));
            for closed in [Direction::North, Direction::East, Direction::West] {
                assert!(
                    h.level
                        .capability(&mut h.host, &ITEMS, pos, Some(closed))
                        .is_none(),
                    "pump closed face {closed:?}"
                );
            }
            let top = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::Up))
                .expect("pump Top ITEMS");
            let bottom = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::Down))
                .expect("pump Bottom ITEMS");
            let back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::South))
                .expect("pump Back (South) ITEMS");
            let unsided = h
                .level
                .capability(&mut h.host, &ITEMS, pos, None)
                .expect("pump unsided ITEMS");
            assert_eq!(top.size(&mut h.host), 1);
            assert_eq!(top.backing(&mut h.host, 0).map(|s| s.slot), Some(0));
            assert_eq!(bottom.size(&mut h.host), 1);
            assert_eq!(bottom.backing(&mut h.host, 0).map(|s| s.slot), Some(1));
            assert_eq!(back.size(&mut h.host), 1);
            assert_eq!(back.backing(&mut h.host, 0).map(|s| s.slot), Some(2));
            assert_eq!(unsided.size(&mut h.host), 3);

            // Quarter-turn rotation: facing East moves Back from South to West.
            let east_state = h.make_state(block, Some("east"));
            h.host.block_states_at.insert((h.level, pos), east_state);
            assert!(
                h.level
                    .capability(&mut h.host, &ITEMS, pos, Some(Direction::South))
                    .is_none(),
                "East-facing pump South is closed"
            );
            let east_back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::West))
                .expect("East-facing pump Back is West");
            assert_eq!(east_back.backing(&mut h.host, 0).map(|s| s.slot), Some(2));
            // Restore North-facing state.
            h.host.block_states_at.insert((h.level, pos), state);

            // Aborted hopper supply: stone & water_bucket rejected on Top; Bottom refuses insert;
            // valid bucket insert into Top rolls back cleanly on abort.
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(top.insert_at(host, tx, 0, &stone, 1), Ok(0));
                assert_eq!(top.insert_at(host, tx, 0, &water_bucket, 1), Ok(0));
                assert_eq!(bottom.insert_at(host, tx, 0, &bucket, 1), Ok(0));
                assert_eq!(unsided.insert_at(host, tx, 0, &bucket, 1), Ok(0));
                assert_eq!(top.insert_at(host, tx, 0, &bucket, 1), Ok(1));
                assert_eq!(top.amount(host, 0), 1);
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(top.amount(&mut h.host, 0), 0);

            // Committed hopper supply of 2 empty buckets between real pump ticks.
            // (Using a stack of 2 exercises the `scratch_slots` overflow transfer to handler 1;
            // the single-bucket `count == 1` bug in `with_item_handler` is pinned separately by
            // `electric_pump_single_bucket_fill_moves_water_bucket_to_output_slot_per_in_out_slot_access`.)
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(top.insert_at(host, tx, 0, &bucket, 2), Ok(2));
                    Ok(())
                })
                .expect("hopper buckets commit");
            assert_eq!(top.amount(&mut h.host, 0), 2);

            // Fill the pump's fluid tank (2 500 mB water) as pumped water arrives.
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    content::lock_machine(&value).fluid_tanks()[0]
                        .set_contents(
                            LargeResourceStack::of(water.clone(), 2_500).unwrap(),
                            Some((host, tx)),
                        )
                        .unwrap();
                    Ok(())
                })
                .expect("fill pump fluidTank");

            // Aborted pump tick: 1 bucket drains 1000 mB into water_bucket at handler 1 (leaving
            // 1 empty bucket at handler 0), then rolls back handler 0, handler 1, and fluidTank.
            let aborted_tick = h.host.transaction(|host, _| -> Result<(), ()> {
                content::lock_machine(&value).tick_server(host, h.level, pos, state);
                let machine = content::lock_machine(&value);
                assert_eq!(
                    machine.container_slots()[0].as_item_stack(),
                    Some(stack(host, "minecraft:bucket", 1))
                );
                assert_eq!(
                    machine.container_slots()[1].as_item_stack(),
                    Some(stack(host, "minecraft:water_bucket", 1))
                );
                assert_eq!(machine.fluid_tanks()[0].amount_as_long(), 1_500);
                Err(())
            });
            assert!(matches!(aborted_tick, Err(TransactionError::Aborted(()))));
            {
                let machine = content::lock_machine(&value);
                assert_eq!(
                    machine.container_slots()[0].as_item_stack(),
                    Some(stack(&h.host, "minecraft:bucket", 2))
                );
                assert!(machine.container_slots()[1].is_empty());
                assert_eq!(machine.fluid_tanks()[0].amount_as_long(), 2_500);
            }

            // Committed real pump tick via `MachinePart::block_entity_tick`: fills one bucket!
            h.tick_resident(pos, block, entity, state);
            {
                let machine = content::lock_machine(&value);
                assert_eq!(
                    machine.container_slots()[0].as_item_stack(),
                    Some(stack(&h.host, "minecraft:bucket", 1))
                );
                assert_eq!(
                    machine.container_slots()[1].as_item_stack(),
                    Some(stack(&h.host, "minecraft:water_bucket", 1))
                );
                assert_eq!(machine.fluid_tanks()[0].amount_as_long(), 1_500);
            }
            assert_eq!(bottom.resource(&mut h.host, 0), Some(water_bucket.clone()));
            assert_eq!(bottom.amount(&mut h.host, 0), 1);
            // Aborted extraction from Bottom rolls back cleanly.
            let aborted_extract = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(bottom.extract_at(host, tx, 0, &water_bucket, 1), Ok(1));
                Err(())
            });
            assert!(matches!(
                aborted_extract,
                Err(TransactionError::Aborted(()))
            ));
            assert_eq!(bottom.amount(&mut h.host, 0), 1);

            // Save & reopen persistence: engine Items slot 0 holds remaining bucket, slot 1 holds
            // water_bucket, component_upgrade holds index 1 only (lowercase `items`), and pump's
            // `progress`/`fluid`/`recurring_nodes` survive reload.
            let saved = h.save_resident(pos, block);
            assert_eq!(saved.get(&"progress".into()), Some(&Tag::Int(4)));
            assert!(saved.contains_key(&"fluid".into()));
            assert!(saved.contains_key(&"recurring_nodes".into()));
            let upgrade_rows = saved
                .get(&"component_upgrade".into())
                .and_then(|t| t.get("items"))
                .expect("component_upgrade.items");
            let Tag::List(upgrade_rows) = upgrade_rows else {
                panic!("expected upgrade list");
            };
            assert_eq!(upgrade_rows.len(), 1);
            assert_eq!(upgrade_rows[0].get("container"), Some(&Tag::Byte(1)));

            let persisted_slot0 = h
                .host
                .slots
                .get(&(entity, 0))
                .and_then(|r| r.as_ref().ok())
                .cloned()
                .flatten();
            assert_eq!(persisted_slot0, Some(stack(&h.host, "minecraft:bucket", 1)));
            let persisted_slot1 = h
                .host
                .slots
                .get(&(entity, 1))
                .and_then(|r| r.as_ref().ok())
                .cloned()
                .flatten();
            assert_eq!(
                persisted_slot1,
                Some(stack(&h.host, "minecraft:water_bucket", 1))
            );
            h.remove_resident(pos, block, entity);

            let (_, _, reloaded) = h.place_and_load(
                pos,
                block,
                Some("north"),
                vec![persisted_slot0, persisted_slot1, None],
                saved,
            );
            let reloaded_machine = content::lock_machine(&reloaded);
            assert_eq!(
                reloaded_machine.container_slots()[0].as_item_stack(),
                Some(stack(&h.host, "minecraft:bucket", 1))
            );
            assert_eq!(
                reloaded_machine.container_slots()[1].as_item_stack(),
                Some(stack(&h.host, "minecraft:water_bucket", 1))
            );
            let reloaded_upgrades = reloaded_machine.upgrades().unwrap();
            assert!(reloaded_upgrades.input_slot().base().is_empty());
            assert_eq!(reloaded_upgrades.output_slot().base().amount_as_int(), 3);
            let mut resaved = Compound::new();
            reloaded_machine.save(&mut resaved);
            assert_eq!(resaved.get(&"progress".into()), Some(&Tag::Int(4)));
            assert!(resaved.contains_key(&"fluid".into()));
            assert!(resaved.contains_key(&"recurring_nodes".into()));
        });
    }

    /// Rotary Condensentrator canary (`TileEntityRotaryCondensentrator.java:132,192-201,223-245`):
    /// switches mode (`false <-> true`) with occupied output indices `1` and `3`, independent
    /// upgrade output at component index `1`, and distinct `minecraft:custom_data` component
    /// patches preserved across mode flips, aborted sided extraction, and save/reopen.
    #[test]
    fn rotary_condensentrator_canary_mode_switch_occupied_outputs_patches_and_reopen() {
        E3cHarness::run(|h| {
            let pos = [-33, 64, -17];
            let block = "mekanism:rotary_condensentrator";
            let gas_out_stack =
                stack_with_patch(&h.host, "minecraft:iron_ingot", 2, PatchKind::RotaryGasOut);
            let fluid_out_stack =
                stack_with_patch(&h.host, "minecraft:bucket", 2, PatchKind::RotaryFluidOut);
            let upgrade_out_stack = stack_with_patch(
                &h.host,
                "minecraft:iron_ingot",
                3,
                PatchKind::RotaryUpgradeOut,
            );

            let (entity, _state, value) = h.place_and_load(
                pos,
                block,
                Some("north"),
                vec![
                    None,
                    Some(gas_out_stack.clone()),
                    None,
                    Some(fluid_out_stack.clone()),
                    None,
                ],
                Compound::new(),
            );
            let upgrade_contents = LargeResourceStack::of(
                ItemResource::of(&stack_with_patch(
                    &h.host,
                    "minecraft:iron_ingot",
                    1,
                    PatchKind::RotaryUpgradeOut,
                )),
                3,
            )
            .unwrap();
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    content::lock_machine(&value)
                        .upgrades()
                        .unwrap()
                        .output_slot()
                        .base()
                        .set_contents(upgrade_contents, Some((host, tx)))
                        .unwrap();
                    Ok(())
                })
                .expect("seed patched upgrade output");

            // Default mode is `false` (condensentrating: chemical -> fluid).
            assert_eq!(
                format!("{:?}", content::lock_machine(&value).menu_value("mode")),
                "Some(Bool(false))"
            );
            // Flip mode false -> true -> false -> true via `gui_arms()`.
            for (interaction, expected) in [
                (NEXT_MODE, "Some(Bool(true))"),
                (PREVIOUS_MODE, "Some(Bool(false))"),
                (NEXT_MODE, "Some(Bool(true))"),
            ] {
                let outcome = {
                    let mut machine = content::lock_machine(&value);
                    machine.gui_arms().expect("rotary gui_arms").consume(
                        &mut h.host,
                        interaction,
                        0,
                    )
                };
                assert_eq!(format!("{outcome:?}"), "Handled");
                assert_eq!(
                    format!("{:?}", content::lock_machine(&value).menu_value("mode")),
                    expected
                );
            }

            // Occupied output indices 1 & 3 (with patches) and upgrade output index 1 (with patch)
            // survive all mode flips intact.
            {
                let machine = content::lock_machine(&value);
                let slots = machine.container_slots();
                assert!(slots[0].is_empty());
                assert_eq!(slots[1].as_item_stack(), Some(gas_out_stack.clone()));
                assert!(slots[2].is_empty());
                assert_eq!(slots[3].as_item_stack(), Some(fluid_out_stack.clone()));
                assert!(slots[4].is_empty());
                let window = machine.upgrades().unwrap();
                assert!(window.input_slot().base().is_empty());
                assert_eq!(
                    window.output_slot().base().as_item_stack(),
                    Some(upgrade_out_stack.clone())
                );
            }

            // Verify sided `ITEMS` projection and aborted extraction rollback with patches.
            let gas_res = ItemResource::of(&gas_out_stack);
            let fluid_res = ItemResource::of(&fluid_out_stack);
            let top = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::Up))
                .expect("rotary Top ITEMS");
            let right = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::West))
                .expect("rotary Right (West) ITEMS");
            let back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::South))
                .expect("rotary Back (South) ITEMS");
            let unsided = h
                .level
                .capability(&mut h.host, &ITEMS, pos, None)
                .expect("rotary unsided ITEMS");
            assert_eq!(top.size(&mut h.host), 2);
            assert_eq!(top.backing(&mut h.host, 0).map(|s| s.slot), Some(0));
            assert_eq!(top.backing(&mut h.host, 1).map(|s| s.slot), Some(2));
            assert_eq!(right.size(&mut h.host), 2);
            assert_eq!(right.backing(&mut h.host, 0).map(|s| s.slot), Some(1));
            assert_eq!(right.backing(&mut h.host, 1).map(|s| s.slot), Some(3));
            assert_eq!(back.size(&mut h.host), 1);
            assert_eq!(back.backing(&mut h.host, 0).map(|s| s.slot), Some(4));
            assert_eq!(unsided.size(&mut h.host), 5);

            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                // `OutputInventorySlot` refuses external insertion on Right.
                assert_eq!(right.insert_at(host, tx, 0, &gas_res, 1), Ok(0));
                assert_eq!(right.insert_at(host, tx, 1, &fluid_res, 1), Ok(0));
                // Unsided handler is read-only.
                assert_eq!(unsided.extract_at(host, tx, 1, &gas_res, 1), Ok(0));
                assert_eq!(right.extract_at(host, tx, 0, &gas_res, 1), Ok(1));
                assert_eq!(right.extract_at(host, tx, 1, &fluid_res, 1), Ok(1));
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(right.resource(&mut h.host, 0), Some(gas_res));
            assert_eq!(right.amount(&mut h.host, 0), 2);
            assert_eq!(right.resource(&mut h.host, 1), Some(fluid_res));
            assert_eq!(right.amount(&mut h.host, 1), 2);

            // Save & reopen: `mode = Byte(1)`, `component_upgrade.items` index 1 with patch, and
            // engine `Items` slots 1 & 3 with exact component patches survive reload.
            let saved = h.save_resident(pos, block);
            assert_eq!(saved.get(&"mode".into()), Some(&Tag::Byte(1)));
            let upgrade_rows = saved
                .get(&"component_upgrade".into())
                .and_then(|t| t.get("items"))
                .expect("component_upgrade.items");
            let Tag::List(upgrade_rows) = upgrade_rows else {
                panic!("expected upgrade list");
            };
            assert_eq!(upgrade_rows.len(), 1);
            assert_eq!(upgrade_rows[0].get("container"), Some(&Tag::Byte(1)));

            let slot1 = h
                .host
                .slots
                .get(&(entity, 1))
                .unwrap()
                .as_ref()
                .unwrap()
                .clone();
            let slot3 = h
                .host
                .slots
                .get(&(entity, 3))
                .unwrap()
                .as_ref()
                .unwrap()
                .clone();
            assert_eq!(slot1, Some(gas_out_stack.clone()));
            assert_eq!(slot3, Some(fluid_out_stack.clone()));
            h.remove_resident(pos, block, entity);

            let (_, _, reloaded) = h.place_and_load(
                pos,
                block,
                Some("north"),
                vec![None, slot1, None, slot3, None],
                saved,
            );
            let reloaded_machine = content::lock_machine(&reloaded);
            assert_eq!(
                format!("{:?}", reloaded_machine.menu_value("mode")),
                "Some(Bool(true))",
                "mode survives reopen"
            );
            assert_eq!(
                reloaded_machine.container_slots()[1].as_item_stack(),
                Some(gas_out_stack),
                "handler 1 patch survives reopen"
            );
            assert_eq!(
                reloaded_machine.container_slots()[3].as_item_stack(),
                Some(fluid_out_stack),
                "handler 3 patch survives reopen"
            );
            let reloaded_upgrades = reloaded_machine.upgrades().unwrap();
            assert!(reloaded_upgrades.input_slot().base().is_empty());
            assert_eq!(
                reloaded_upgrades.output_slot().base().as_item_stack(),
                Some(upgrade_out_stack),
                "upgrade output index 1 patch survives reopen"
            );
        });
    }

    /// Remaining six E3c layouts (`electrolytic_separator`, `pressurized_reaction_chamber`,
    /// `fluidic_plenisher`, `solar_neutron_activator`, `antiprotonic_nucleosynthesizer`,
    /// `dimensional_stabilizer`): verifies Java tank capacities, sided `ITEMS` projections, and
    /// tile-specific saved keys through production `Mekanism` hooks on `TestHost`.
    #[test]
    fn remaining_e3c_layouts_match_java_handlers_tanks_and_sided_faces() {
        E3cHarness::run(|h| {
            // 1. Electrolytic Separator: 24 000 mB fluid + 2 × 2 400 chem, TWO_OUTPUT_ITEM faces,
            //    and `GAS_MODE_BUTTON` + `dumpLeft`/`dumpRight` save/load.
            let sep_pos = [-1, 64, -1];
            let (sep_ent, _, sep_val) = h.place_and_load(
                sep_pos,
                "mekanism:electrolytic_separator",
                Some("north"),
                vec![None; 4],
                Compound::new(),
            );
            {
                let m = content::lock_machine(&sep_val);
                assert_eq!(m.fluid_tanks()[0].capacity_as_long(&h.host, None), 24_000);
                assert_eq!(m.chemical_tanks()[0].capacity_as_long(&h.host, None), 2_400);
                assert_eq!(m.chemical_tanks()[1].capacity_as_long(&h.host, None), 2_400);
            }
            for (dir, expected_slot) in [
                (Direction::North, 0),
                (Direction::East, 1),
                (Direction::West, 2),
                (Direction::South, 3),
            ] {
                let cap = h
                    .level
                    .capability(&mut h.host, &ITEMS, sep_pos, Some(dir))
                    .unwrap_or_else(|| panic!("separator {dir:?} ITEMS"));
                assert_eq!(cap.size(&mut h.host), 1);
                assert_eq!(
                    cap.backing(&mut h.host, 0).map(|s| s.slot),
                    Some(expected_slot)
                );
            }
            for closed in [Direction::Up, Direction::Down] {
                assert!(
                    h.level
                        .capability(&mut h.host, &ITEMS, sep_pos, Some(closed))
                        .is_none()
                );
            }
            {
                let mut m = content::lock_machine(&sep_val);
                let outcome = m
                    .gui_arms()
                    .unwrap()
                    .consume(&mut h.host, GAS_MODE_BUTTON, 1);
                assert_eq!(format!("{outcome:?}"), "Handled");
            }
            let sep_saved = h.save_resident(sep_pos, "mekanism:electrolytic_separator");
            assert_eq!(
                sep_saved.get(&"dump_right".into()),
                Some(&Tag::String("dumping_excess".into()))
            );
            h.remove_resident(sep_pos, "mekanism:electrolytic_separator", sep_ent);

            // 2. Pressurized Reaction Chamber: 10 000 fluid + 2 × 10 000 chem, MACHINE faces.
            let prc_pos = [-3, 64, -1];
            let (prc_ent, _, prc_val) = h.place_and_load(
                prc_pos,
                "mekanism:pressurized_reaction_chamber",
                Some("north"),
                vec![None; 3],
                Compound::new(),
            );
            {
                let m = content::lock_machine(&prc_val);
                assert_eq!(m.fluid_tanks()[0].capacity_as_long(&h.host, None), 10_000);
                assert_eq!(
                    m.chemical_tanks()[0].capacity_as_long(&h.host, None),
                    10_000
                );
                assert_eq!(
                    m.chemical_tanks()[1].capacity_as_long(&h.host, None),
                    10_000
                );
            }
            assert_eq!(
                h.level
                    .capability(&mut h.host, &ITEMS, prc_pos, Some(Direction::Up))
                    .unwrap()
                    .backing(&mut h.host, 0)
                    .map(|s| s.slot),
                Some(0)
            );
            assert_eq!(
                h.level
                    .capability(&mut h.host, &ITEMS, prc_pos, Some(Direction::West))
                    .unwrap()
                    .backing(&mut h.host, 0)
                    .map(|s| s.slot),
                Some(1)
            );
            assert_eq!(
                h.level
                    .capability(&mut h.host, &ITEMS, prc_pos, Some(Direction::South))
                    .unwrap()
                    .backing(&mut h.host, 0)
                    .map(|s| s.slot),
                Some(2)
            );
            h.remove_resident(prc_pos, "mekanism:pressurized_reaction_chamber", prc_ent);

            // 3. Fluidic Plenisher: 10 000 fluid, PUMP faces, `finished` flag persistence.
            let pl_pos = [-5, 64, -1];
            let pl_in = Compound::from([("finished".into(), Tag::Byte(1))]);
            let (pl_ent, _, pl_val) = h.place_and_load(
                pl_pos,
                "mekanism:fluidic_plenisher",
                Some("north"),
                vec![None; 3],
                pl_in,
            );
            assert_eq!(
                content::lock_machine(&pl_val).fluid_tanks()[0].capacity_as_long(&h.host, None),
                10_000
            );
            assert_eq!(
                h.save_resident(pl_pos, "mekanism:fluidic_plenisher")
                    .get(&"finished".into()),
                Some(&Tag::Byte(1))
            );
            assert!(
                h.level
                    .capability(&mut h.host, &ITEMS, pl_pos, Some(Direction::North))
                    .is_none()
            );
            assert_eq!(
                h.level
                    .capability(&mut h.host, &ITEMS, pl_pos, Some(Direction::Up))
                    .unwrap()
                    .backing(&mut h.host, 0)
                    .map(|s| s.slot),
                Some(0)
            );
            assert_eq!(
                h.level
                    .capability(&mut h.host, &ITEMS, pl_pos, Some(Direction::Down))
                    .unwrap()
                    .backing(&mut h.host, 0)
                    .map(|s| s.slot),
                Some(1)
            );
            h.remove_resident(pl_pos, "mekanism:fluidic_plenisher", pl_ent);

            // 4. Solar Neutron Activator: 2 × 10 000 chem, 0 fluid, Top closed, Right=[1],
            //    Front/Left/Bottom=[0]. (Back bug is covered by dedicated ignored regression test.)
            let sna_pos = [-7, 64, -1];
            let (sna_ent, _, sna_val) = h.place_and_load(
                sna_pos,
                "mekanism:solar_neutron_activator",
                Some("north"),
                vec![None; 2],
                Compound::new(),
            );
            {
                let m = content::lock_machine(&sna_val);
                assert_eq!(
                    m.chemical_tanks()[0].capacity_as_long(&h.host, None),
                    10_000
                );
                assert_eq!(
                    m.chemical_tanks()[1].capacity_as_long(&h.host, None),
                    10_000
                );
                assert!(m.fluid_tanks().is_empty());
            }
            assert!(
                h.level
                    .capability(&mut h.host, &ITEMS, sna_pos, Some(Direction::Up))
                    .is_none(),
                "SNA Top is disabled"
            );
            assert_eq!(
                h.level
                    .capability(&mut h.host, &ITEMS, sna_pos, Some(Direction::North))
                    .unwrap()
                    .backing(&mut h.host, 0)
                    .map(|s| s.slot),
                Some(0)
            );
            assert_eq!(
                h.level
                    .capability(&mut h.host, &ITEMS, sna_pos, Some(Direction::West))
                    .unwrap()
                    .backing(&mut h.host, 0)
                    .map(|s| s.slot),
                Some(1)
            );
            h.remove_resident(sna_pos, "mekanism:solar_neutron_activator", sna_ent);

            // 5. Antiprotonic Nucleosynthesizer: gas container 0 BEFORE item input 1, output 2,
            //    energy 3; EXTRA_MACHINE faces (Bottom=[0], Top=[1], Right=[2], Back=[3]).
            let nuc_pos = [-9, 64, -1];
            let coal = stack(&h.host, "minecraft:coal", 1);
            let ore = stack(&h.host, "minecraft:iron_ore", 2);
            let ingot = stack(&h.host, "minecraft:iron_ingot", 3);
            let (nuc_ent, _, nuc_val) = h.place_and_load(
                nuc_pos,
                "mekanism:antiprotonic_nucleosynthesizer",
                Some("north"),
                vec![Some(coal), Some(ore), Some(ingot), None],
                Compound::new(),
            );
            assert_eq!(
                content::lock_machine(&nuc_val).chemical_tanks()[0].capacity_as_long(&h.host, None),
                10_000
            );
            for (dir, expected_slot, expected_amount) in [
                (Direction::Down, 0, 1i64),
                (Direction::Up, 1, 2),
                (Direction::West, 2, 3),
                (Direction::South, 3, 0),
            ] {
                let cap = h
                    .level
                    .capability(&mut h.host, &ITEMS, nuc_pos, Some(dir))
                    .unwrap_or_else(|| panic!("nucleosynthesizer {dir:?} ITEMS"));
                assert_eq!(
                    cap.backing(&mut h.host, 0).map(|s| s.slot),
                    Some(expected_slot)
                );
                assert_eq!(cap.amount(&mut h.host, 0), expected_amount);
            }
            h.remove_resident(nuc_pos, "mekanism:antiprotonic_nucleosynthesizer", nuc_ent);

            // 6. Dimensional Stabilizer: non-directional, sole energy slot 0 behind Back (South).
            let stab_pos = [-11, 64, -1];
            let (stab_ent, _, stab_val) = h.place_and_load(
                stab_pos,
                "mekanism:dimensional_stabilizer",
                None,
                vec![None; 1],
                Compound::new(),
            );
            {
                let m = content::lock_machine(&stab_val);
                assert!(m.fluid_tanks().is_empty());
                assert!(m.chemical_tanks().is_empty());
            }
            assert_eq!(
                h.level
                    .capability(&mut h.host, &ITEMS, stab_pos, Some(Direction::South))
                    .expect("stabilizer Back (South) ITEMS")
                    .backing(&mut h.host, 0)
                    .map(|s| s.slot),
                Some(0)
            );
            for closed in [
                Direction::North,
                Direction::East,
                Direction::West,
                Direction::Up,
                Direction::Down,
            ] {
                assert!(
                    h.level
                        .capability(&mut h.host, &ITEMS, stab_pos, Some(closed))
                        .is_none(),
                    "stabilizer {closed:?} is closed"
                );
            }
            h.remove_resident(stab_pos, "mekanism:dimensional_stabilizer", stab_ent);
        });
    }

    /// Regression test for `crates/mekanism/src/content/e3c.rs`:
    /// `MekanismBlocks.java:745` assigns `AttachedSideConfig.SNA`, which uses
    /// `LightConfigInfo.without(LightConfigInfo.OUT_NO_EJECT, RelativeSide.TOP)`
    /// (`AttachedSideConfig.java:151-156,239`). `OUT_NO_EJECT = create(RIGHT, null, null, false)`
    /// leaves `BACK` as `DataType.INPUT` (handler 0, insert-only), NOT `ENERGY`/`CLOSED`.
    #[test]
    fn solar_neutron_activator_back_face_exposes_input_slot_per_attached_side_config_sna() {
        E3cHarness::run(|h| {
            let pos = [-15, 64, -1];
            let (ent, _, _) = h.place_and_load(
                pos,
                "mekanism:solar_neutron_activator",
                Some("north"),
                vec![None; 2],
                Compound::new(),
            );
            let back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::South))
                .expect("SNA Back (South) must expose input handler 0 per OUT_NO_EJECT");
            assert_eq!(back.size(&mut h.host), 1);
            assert_eq!(back.backing(&mut h.host, 0).map(|s| s.slot), Some(0));
            h.remove_resident(pos, "mekanism:solar_neutron_activator", ent);
        });
    }

    /// Regression test for `crates/mekanism/src/content/e3c.rs`:
    /// `TransferTile` exposes `MachineTile::{energy_container, bind_energy_handler, energy_handler}`,
    /// so all 7 powered E3c machines return `Some` from `energy_container()` and expose an
    /// `&ENERGY` capability (`TileEntityElectricPump.java:130-133`, etc.).
    #[test]
    fn powered_e3c_machines_expose_energy_container_and_capability() {
        E3cHarness::run(|h| {
            let pos = [-17, 64, -1];
            let (ent, _, value) = h.place_and_load(
                pos,
                "mekanism:electric_pump",
                Some("north"),
                vec![None; 3],
                Compound::new(),
            );
            assert!(
                content::lock_machine(&value).energy_container().is_some(),
                "TransferTile must expose ElectricPump's energy container"
            );
            assert!(
                h.level
                    .capability(&mut h.host, &ENERGY, pos, Some(Direction::South))
                    .is_some(),
                "ElectricPump must expose ENERGY capability on Back (South)"
            );
            h.remove_resident(pos, "mekanism:electric_pump", ent);
        });
    }

    /// Regression test for `crates/mekanism-inventory/src/slot/resource.rs`:
    /// `scratch_query` uses `host.scratch_slots`, so `can_drain_item` → `GameBucket::insert_at` →
    /// `place.exchange(bucket -> water_bucket)` succeeds when `fluidTank` is non-empty, allowing
    /// hoppers to supply an empty bucket into an already-filled `ElectricPump`
    /// (`FluidInventorySlot.java:49-53`).
    #[test]
    fn electric_pump_top_accepts_empty_bucket_from_hopper_while_fluid_tank_is_non_empty() {
        E3cHarness::run(|h| {
            let pos = [-21, 64, -1];
            let block = "mekanism:electric_pump";
            let (ent, _, value) =
                h.place_and_load(pos, block, Some("north"), vec![None; 3], Compound::new());
            let water = fluid_resource(&h.host, "minecraft:water");
            let bucket = ItemResource::of(&stack(&h.host, "minecraft:bucket", 1));
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    content::lock_machine(&value).fluid_tanks()[0]
                        .set_contents(
                            LargeResourceStack::of(water, 2_000).unwrap(),
                            Some((host, tx)),
                        )
                        .unwrap();
                    Ok(())
                })
                .expect("fill fluidTank");
            let top = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::Up))
                .expect("pump Top ITEMS");
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(
                        top.insert_at(host, tx, 0, &bucket, 1),
                        Ok(1),
                        "hopper must insert empty bucket into non-empty pump tank"
                    );
                    Ok(())
                })
                .expect("commit bucket insert");
            h.remove_resident(pos, block, ent);
        });
    }

    /// Regression test for `crates/mekanism-inventory/src/slot/resource.rs` (`with_item_handler`):
    /// when `input_slot` holds a single bucket (`count == 1`), `with_item_handler` moves the
    /// completed container to `output` (handler 1) as Java's
    /// `InOutSlotResourceItemAccess.java:53-86` does when `getAmount() == 0`.
    #[test]
    fn electric_pump_single_bucket_fill_moves_water_bucket_to_output_slot_per_in_out_slot_access() {
        E3cHarness::run(|h| {
            let pos = [-23, 64, -1];
            let block = "mekanism:electric_pump";
            let (ent, state, value) = h.place_and_load(
                pos,
                block,
                Some("north"),
                vec![Some(stack(&h.host, "minecraft:bucket", 1)), None, None],
                Compound::new(),
            );
            let water = fluid_resource(&h.host, "minecraft:water");
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    content::lock_machine(&value).fluid_tanks()[0]
                        .set_contents(
                            LargeResourceStack::of(water, 1_000).unwrap(),
                            Some((host, tx)),
                        )
                        .unwrap();
                    Ok(())
                })
                .expect("fill fluidTank");
            h.tick_resident(pos, block, ent, state);
            let machine = content::lock_machine(&value);
            assert!(
                machine.container_slots()[0].is_empty(),
                "single filled bucket must leave input slot 0"
            );
            assert_eq!(
                machine.container_slots()[1].as_item_stack(),
                Some(stack(&h.host, "minecraft:water_bucket", 1)),
                "single filled bucket must move to output slot 1"
            );
            drop(machine);
            h.remove_resident(pos, block, ent);
        });
    }
}
