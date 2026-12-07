// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The machines' menu types, as committed data (`docs/gaps/triage-port-6.md`, "A machine's menu
//! type").
//!
//! A menu type is not code on Sunrise: it is `data/<id>/sunrise/menu/<name>.json`, whose `slots`
//! are the container's, whose `data_slots` are the synced `i32`s (`ContainerData`), whose
//! `results` are the slots players only take from and whose `inputs` are the machine feeds
//! (`docs/modding/src/how-to/content-mods.md`, "Menu types"). A block opens one when its
//! container names it with the same slot count (`Registrar::block_container`), so the file and the
//! family's declaration are one declaration in two halves:
//!
//! | Half | Where |
//! |---|---|
//! | the layout (`slots`, `data_slots`, `results`, `inputs`, player groups) | [`MENU_DATA_DIR`]'s one file per menu, named after the block (`MekanismContainerTypes`' `register(MekanismBlocks.X, …)` rows) |
//! | the container it opens over | the machine family's `menus` (`MachineFamily::declare_containers`, one row per block in `content/e1.rs`, `e2.rs`, ...) |
//!
//! The files live in this crate and not in `mods/mekanism/data` because that tree is
//! `tools/carry_over.py`'s output and stays out of git; the script copies [`MENU_DATA_DIR`] beside
//! the carried data, which is the package's `data/` the game reads.
//!
//! Every number comes from Mekanism's Java, and `docs/gaps/port-w22.md` carries the derivation per
//! menu: the slot order is `MekanismTileContainer.addSlots` (the upgrade component's two slots,
//! then the tile's `getInventorySlots`), `results` are the `OutputInventorySlot`s and the
//! `ChemicalInventorySlot.drain`/`EnergyInventorySlot.drain` slots (`Slot.mayPlace` false).
//!
//! `data_slots` is the port's data-slot count (`TrackedList::next_slot()`), not Java's property
//! count: a wide value takes two slots, the security mode and `lastEnergyReceived` are not tracked,
//! `getActive` is, and a payload value takes a property index and no slot. `docs/gaps/port-w32.md`
//! and `docs/briefs/wiring-8.md` give the rules.

/// The committed menu declarations, from this crate's root (`data/mekanism/sunrise/menu`).
pub const MENU_DATA_DIR: &str = "data/mekanism/sunrise/menu";

/// This crate's directory, so a test reads the committed tree rather than the built package.
#[cfg(test)]
fn menu_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(MENU_DATA_DIR)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// One committed declaration, read the way the engine reads it
    /// (`sunrise-mod-package`'s `MenuType`): the keys are exactly the ones it accepts.
    fn read(name: &str) -> Value {
        let path = menu_dir().join(format!("{name}.json"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let value: Value = serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let object = value.as_object().expect("a menu declaration is an object");
        for key in object.keys() {
            assert!(
                [
                    "slots",
                    "data_slots",
                    "results",
                    "inputs",
                    "player_inventory",
                    "player_slots",
                    "player_equipment",
                    "owned_slots",
                    "block_slots",
                    "crafting",
                    "links"
                ]
                .contains(&key.as_str()),
                "{name}: `{key}` is not a menu declaration's field"
            );
        }
        value
    }

    fn numbers(value: &Value, key: &str) -> Vec<usize> {
        value
            .get(key)
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .map(|slot| slot.as_u64().expect("a slot index") as usize)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every menu in the tree is a menu that a machine screen knows, or one whose screen another
    /// package owns: the list of the second kind is the tree's whole remainder, so a stray file
    /// fails here.
    ///
    /// A screen is what a player opens a menu through, so the two halves of one declaration — the
    /// committed layout and the registered screen — must name the same menu.
    #[test]
    fn every_menu_that_has_a_screen_here_is_committed_and_named_alike() {
        // The screens package D5a registers (`MACHINE_SCREENS`), which are this tree's machines.
        // A screen may draw a menu with no container slots of its own (`digital_miner_config`'s
        // configuration tab), so only the file's presence is checked here.
        for (name, _frame) in mekanism_machine_screens::frames::MACHINE_SCREENS {
            let menu = format!("mekanism:{name}");
            assert!(
                mekanism_machine_screens::frames::frame_of(&menu).is_some(),
                "{menu} has no screen frame"
            );
            let _ = read(name);
        } // The menus whose screen belongs to another package (the standalone tiles' and the status
        // menus'), which this package declares but does not draw.
        const ELSEWHERE: [&str; 34] = [
            "boiler_stats",
            "chemical_tank",
            "dictionary",
            "dimensional_stabilizer",
            "dynamic_tank",
            "energy_cube",
            "fluid_tank",
            "induction_matrix",
            "inventory_robit",
            "laser_amplifier",
            "laser_tractor_beam",
            "main_robit",
            "matrix_stats",
            "modification_station",
            "module_tweaker",
            "personal_storage_block",
            "personal_storage_item",
            "portable_qio_dashboard",
            "portable_teleporter",
            "qio_dashboard",
            "qio_drive_array",
            "qio_exporter",
            "qio_frequency_select_item",
            "qio_frequency_select_tile",
            "qio_importer",
            "qio_redstone_adapter",
            "quantum_entangloporter",
            "security_desk",
            "seismic_reader",
            "smelting_robit",
            "sps_casing",
            "teleporter",
            "thermal_evaporation_controller",
            "thermoelectric_boiler",
        ];
        let mut committed: Vec<String> = std::fs::read_dir(menu_dir())
            .expect("the committed menu tree")
            .map(|entry| {
                entry
                    .expect("a directory entry")
                    .file_name()
                    .into_string()
                    .unwrap()
            })
            .map(|file| file.trim_end_matches(".json").to_owned())
            .collect();
        committed.sort();
        let mut expected: Vec<String> = mekanism_machine_screens::frames::MACHINE_SCREENS
            .iter()
            .map(|(name, _)| *name)
            .chain(
                crate::content::e4::factory_blocks()
                    .iter()
                    .map(|id| id.strip_prefix("mekanism:").expect("a Mekanism factory")),
            )
            .chain(ELSEWHERE)
            .map(str::to_owned)
            .collect();
        expected.sort();
        assert_eq!(committed, expected, "the tree and its menu list disagree");
        for name in &committed {
            let declared = read(name);
            let slots = declared["slots"].as_u64().expect("slots") as usize;
            // A take-only slot and a machine feed are container slots, and never the same one.
            let results = numbers(&declared, "results");
            let inputs = numbers(&declared, "inputs");
            for slot in results.iter().chain(&inputs) {
                assert!(
                    *slot < slots,
                    "{name}: slot {slot} is past the menu's {slots}"
                );
            }
            for slot in &results {
                assert!(
                    !inputs.contains(slot),
                    "{name}: slot {slot} is both an input and a take-only slot"
                );
            }
            // A menu with no container slots has nothing for an equipment group to sit beside.
            assert!(
                !(declared["player_equipment"] == Value::Bool(true) && slots == 0),
                "{name} declares an equipment group with no container slots"
            );
        }
    }

    /// Every family's menus open the container its committed file declares.
    ///
    /// For an unmapped menu the engine opens it only when the container names it *and* its slot count agrees
    /// with the container's (`Registrar::block_container`), so this is the pair that makes a
    /// machine's GUI reachable at all. A menu that is not the block's handler
    /// ([`crate::content::MenuContainer`]) declares the tile's own container slots instead and
    /// names no menu. Mapped families declare each menu position separately.
    #[test]
    fn every_familys_machines_open_the_menu_their_file_declares() {
        let entries = || {
            vec![mod_api::ModEntry::new(
                crate::MODID,
                Box::new(crate::Mekanism),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut declared = Vec::new();
            for family in crate::content::FAMILIES {
                for menu in family.menus() {
                    declared.push(menu.block);
                    let container =
                        mod_api::__private::parts_installation::block_container(menu.block)
                            .unwrap_or_else(|| panic!("{} declared no container", menu.block));
                    let name = menu
                        .block
                        .strip_prefix("mekanism:")
                        .expect("a mekanism block");
                    let file = read(name);
                    assert_eq!(
                        file["slots"].as_u64().expect("slots") as usize,
                        menu.slots,
                        "{name}: the menu file and the row disagree"
                    );
                    if let Some(layout) = family.storage_layout(menu.block) {
                        let mapping: Vec<Option<usize>> =
                            serde_json::from_value(file["block_slots"].clone())
                                .expect("a mapped menu declares integer handler slots and nulls");
                        assert_eq!(mapping.len(), menu.slots, "{name}: menu width");
                        assert_eq!(mapping, layout.block_slots, "{name}: menu backing");
                        let mut handlers: Vec<_> = mapping.into_iter().flatten().collect();
                        handlers.sort_unstable();
                        assert_eq!(
                            handlers,
                            (0..container.slots).collect::<Vec<_>>(),
                            "{name}: each persistent slot has one menu position"
                        );
                        assert_eq!(container.inputs, layout.inputs, "{name}: insert roles");
                        assert_eq!(container.outputs, layout.outputs, "{name}: extract roles");
                        assert!(
                            container
                                .inputs
                                .iter()
                                .chain(&container.outputs)
                                .all(|&slot| slot < container.slots),
                            "{name}: automation slot"
                        );
                        assert!(
                            container.faces.iter().all(|face| {
                                if layout.has_projected_faces() {
                                    face.is_empty()
                                } else {
                                    face == &handlers
                                }
                            }),
                            "{name}: a projected layout declares exactly empty static faces; any other maps every handler"
                        );
                        assert_eq!(container.menu.as_deref(), Some(menu.block), "{name}");
                        continue;
                    }
                    assert!(file.get("block_slots").is_none(), "{name}: unmapped family");
                    assert_eq!(container.inputs.as_slice(), menu.inputs, "{name}");
                    assert_eq!(container.outputs.as_slice(), menu.outputs, "{name}");
                    match family.menu_container(menu) {
                        // The menu is the handler, index for index, and every side reaches it.
                        crate::content::MenuContainer::Handler => {
                            assert_eq!(container.slots, menu.slots, "{}", menu.block);
                            assert_eq!(
                                container.menu.as_deref(),
                                Some(menu.block),
                                "{} names the wrong menu",
                                menu.block
                            );
                            assert!(
                                container.faces.iter().all(|face| face.len() == menu.slots),
                                "{name}: a handler container is open on every side"
                            );
                        }
                        // The menu is the handler, but Java's own slot rules keep automation out
                        // (`QIODriveSlot`'s `notExternal`, the crafting windows' manual slots).
                        crate::content::MenuContainer::Closed => {
                            assert_eq!(container.slots, menu.slots, "{}", menu.block);
                            assert_eq!(
                                container.menu.as_deref(),
                                Some(menu.block),
                                "{} names the wrong menu",
                                menu.block
                            );
                            assert!(
                                container.faces.iter().all(|face| face.is_empty()),
                                "{name}: no side reaches a closed container"
                            );
                        }
                        // Not the handler: the tile's own container slots, no menu, no side.
                        crate::content::MenuContainer::Inert { slots } => {
                            assert_eq!(container.slots, slots, "{}", menu.block);
                            assert_eq!(
                                container.menu, None,
                                "{name}: a menu that is not its handler opens none"
                            );
                            assert!(
                                container.faces.iter().all(|face| face.is_empty()),
                                "{name}: no side reaches an inert container"
                            );
                        }
                    }
                }
            }
            declared.sort_unstable();
            let mut blocks = crate::content::MACHINE_BLOCKS.to_vec();
            blocks.sort_unstable();
            assert_eq!(declared, blocks, "every machine block declares one menu");
        });
    }

    /// A family's menus and its committed files agree, and every role it declares is one of the
    /// menu's own slots.
    #[test]
    fn every_familys_container_and_its_menu_file_declare_the_same_slots() {
        for family in crate::content::FAMILIES {
            for menu in family.menus() {
                let name = menu
                    .block
                    .strip_prefix("mekanism:")
                    .expect("a mekanism block");
                let declared = read(name);
                assert_eq!(
                    declared["slots"].as_u64().expect("slots") as usize,
                    menu.slots,
                    "{name}: the menu file and the container disagree"
                );
                assert_eq!(crate::content::menu_id(menu), menu.block);
                // A mapped family's automation roles are expressed in the persistent handler.
                let (width, inputs, outputs) = family
                    .storage_layout(menu.block)
                    .map_or((menu.slots, menu.inputs, menu.outputs), |layout| {
                        (layout.container_slots(), layout.inputs, layout.outputs)
                    });
                for slot in inputs.iter().chain(outputs) {
                    assert!(*slot < width, "{name}: slot {slot} is past the container");
                }
                // An upgrade pair first (for a machine that has one), then the machine's own slots:
                // `MekanismTileContainer.addSlots`. A row with no role at all is a menu whose
                // container no side reaches (every QIO menu's slots are `not_external` or manual) or
                // one with no container slots to reach.
                assert!(
                    !inputs.is_empty()
                        || !outputs.is_empty()
                        || menu.slots == 0
                        || family.menu_container(menu) != crate::content::MenuContainer::Handler,
                    "{name} declares no role at all; leave it out of the list instead"
                );
            }
        }
    }

    /// A family that tracks its menu values declares exactly them: the file's `data_slots` is the
    /// port's count (`TrackedList::next_slot()`), which is both what the engine sends — indices
    /// `0..data_slots` — and what the client screen lays its plan out over.
    ///
    /// A family that has not landed its list answers `None` here and keeps Java's number in its
    /// files (`docs/gaps/port-w22.md`, "data_slots is a value count"), so this starts checking a
    /// family the round it answers.
    #[test]
    fn a_family_that_tracks_values_declares_exactly_them() {
        for family in crate::content::FAMILIES {
            for menu in family.menus() {
                let name = menu
                    .block
                    .strip_prefix("mekanism:")
                    .expect("a mekanism block");
                let declared = read(name);
                let data_slots = declared["data_slots"]
                    .as_u64()
                    .unwrap_or_else(|| panic!("{name} declares no data slots"));
                let Some(tracked) = family.tracked_slots(&crate::content::menu_id(menu)) else {
                    continue;
                };
                assert_eq!(
                    data_slots as i32, tracked,
                    "{name}: the tracked list is {tracked} slots and the file says {data_slots}"
                );
            }
        }
    }
}
