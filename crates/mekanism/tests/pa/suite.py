"""P82 full machine-family PA matrix driver and reproducible report generator.

Enumerates all 74 expected Mekanism machine and QIO block variants across all 7 machine
families (E1, E2, E3b, E3c, E3d, E4, E16) from an independent Java oracle table derived
directly from Mekanism 26.3 (`mekanism-src@ae01d09a2753`, MIT):

- `MekanismBlocks.java:205-213, 282-943`
- `MekanismContainerTypes.java:107-171`
- `MekanismTileContainer.java:71-90`
- `TileEntityElectricMachine.java:100-108`
- `TileComponentUpgrade.java:257-262`
- `FactoryTier.java:17-20`, `FactoryType.java:31-39`
- Every family's `TileEntity*::getInitialInventory`

For every variant, this driver:
1. Validates the shipped menu JSON (`crates/mekanism/data/mekanism/sunrise/menu/<name>.json`)
   against Java slot counts, `block_slots`, `results`, `inputs`, `data_slots`, and explicit
   intended fixed-layout differences.
2. Validates auto-discovery via P1's `runner_source.discover()` and staging integrity via
   `runner_source.stage_packages()`.
3. Accounts explicitly for three independent proof tiers per ID:
   - `helper_unit`
   - `fixture_game`
   - `full_production_hook_game` (strict 4-gate pass rule: `server_marker`, `client_marker`,
     `disk_rows_ok`, AND `second_process_reopen_ok` — never faked when upstream
     `Holder::Menu` `MissingHolder` blocks live opens on pinned `port-integration@8d3bb1e17ab`).
4. Emits deterministic, byte-reproducible JSON and Markdown matrix reports recording exact
   `port_sha`, `sunrise_sha`, and `java_sha` along with per-family totals and exact
   failed/missing/pending case names.
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from typing import Any

PA_DIR = Path(__file__).resolve().parent
if str(PA_DIR) not in sys.path:
    sys.path.insert(0, str(PA_DIR))

from runner_source import MODS, ROOT, Case, discover, installed, stage_packages  # noqa: E402

MENUS_DIR = ROOT / "crates" / "mekanism" / "data" / "mekanism" / "sunrise" / "menu"

JAVA_ORACLE_REVISION = "ae01d09a275377d697e466d54f9119dc809df32e"
PINNED_SUNRISE_SHA = "8d3bb1e17abd740412eca8285e04cd582c0a63e0"
HOLDER_MENU_BLOCKER = (
    "Upstream Sunrise Holder::Menu MissingHolder blocker on port-integration@8d3bb1e17ab "
    "(AttachmentKey::read falls through lent_attachment_slot into world_attachment_ref; "
    "fixed in Sunrise PRs #7712/#7771, awaiting port-integration rebuild)"
)

ALLOWED_MENU_KEYS = frozenset({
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
    "links",
})

FAMILY_ORDER = ("E1", "E2", "E3b", "E3c", "E3d", "E4", "E16")

FAMILY_UNIT_TEST_FILES = {
    "E1": ("crates/mekanism/tests/pa/cases/e1/test_e1.py", "crates/mekanism/tests/pa_storage.rs"),
    "E2": ("crates/mekanism/tests/pa/cases/e2/test_e2.py", "crates/mekanism/tests/pa_storage.rs"),
    "E3b": ("crates/mekanism/tests/pa/cases/e3b/test_e3b.py", "crates/mekanism/tests/pa_storage.rs"),
    "E3c": ("crates/mekanism/tests/pa/cases/e3c/test_e3c.py", "crates/mekanism/tests/pa_storage.rs"),
    "E3d": ("crates/mekanism/tests/pa/cases/e3d/test_e3d.py", "crates/mekanism/tests/pa_storage.rs"),
    "E4": ("crates/mekanism/tests/pa/cases/e4/test_e4.py", "crates/mekanism/tests/pa_storage.rs"),
    "E16": ("crates/mekanism/tests/pa/cases/e16/test_e16.py", "crates/mekanism/tests/pa_storage.rs"),
}


@dataclass(frozen=True)
class JavaVariantSpec:
    """Independent Java specification for one machine or QIO block variant."""

    family: str
    block: str
    java_block_anchor: str
    java_tile_anchor: str
    java_container_anchor: str
    upgrade_prefix: int
    handler_slots: int
    transient_slots: int
    menu_slots: int
    expected_block_slots: tuple[int | None, ...] | None
    expected_results: tuple[int, ...] | None
    expected_inputs: tuple[int, ...] | None
    expected_data_slots: int
    fixed_layout_notes: str
    primary_case: str
    canary_cases: tuple[str, ...] = ()
    fixture_case: str | None = None

    @property
    def short_name(self) -> str:
        return self.block.split(":", 1)[1]

    @property
    def supports_upgrades(self) -> bool:
        return self.upgrade_prefix == 2


@dataclass(frozen=True)
class AuxiliaryMenuSpec:
    """Secondary machine/QIO menu sharing an installed block entity."""

    family: str
    menu: str
    owner_block: str
    java_container_anchor: str
    menu_slots: int
    expected_data_slots: int
    expected_block_slots: tuple[int | None, ...] | None
    expected_results: tuple[int, ...] | None
    player_inventory: bool | None
    case_name: str | None
    fixed_layout_notes: str

    @property
    def short_name(self) -> str:
        return self.menu.split(":", 1)[1]


@dataclass(frozen=True)
class ProductionGameEvidence:
    """Recorded evidence for one full production-hook two-process PA game run."""

    case_name: str
    attempted: bool = True
    server_marker: bool = False
    client_marker: bool = False
    disk_rows_ok: bool = False
    second_process_reopen_ok: bool = False
    failure_reason: str | None = None
    blocker: str | None = None
    port_sha: str | None = None
    sunrise_sha: str | None = None

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> ProductionGameEvidence:
        return cls(
            case_name=str(data["case_name"]),
            attempted=bool(data.get("attempted", True)),
            server_marker=bool(data.get("server_marker", False)),
            client_marker=bool(data.get("client_marker", False)),
            disk_rows_ok=bool(data.get("disk_rows_ok", False)),
            second_process_reopen_ok=bool(data.get("second_process_reopen_ok", False)),
            failure_reason=data.get("failure_reason"),
            blocker=data.get("blocker"),
            port_sha=data.get("port_sha"),
            sunrise_sha=data.get("sunrise_sha"),
        )


def _mapped_block_slots(upgrade_prefix: int, handler_slots: int) -> tuple[int | None, ...]:
    return (None,) * upgrade_prefix + tuple(range(handler_slots))


# Java `FactoryTier.java:17-20` & `FactoryType.java:31-39` (`mekanism-src@ae01d09a2753`).
JAVA_FACTORY_TIERS: tuple[tuple[str, int], ...] = (
    ("basic", 3),
    ("advanced", 5),
    ("elite", 7),
    ("ultimate", 9),
)

# (kind, sawing, extra_slot, chemical_tank, error_count, tile_anchor)
JAVA_FACTORY_KINDS: tuple[tuple[str, bool, bool, bool, int, str], ...] = (
    ("smelting", False, False, False, 4, "TileEntityItemToItemFactory.java:46-69"),
    ("enriching", False, False, False, 4, "TileEntityItemToItemFactory.java:46-69"),
    ("crushing", False, False, False, 4, "TileEntityItemToItemFactory.java:46-69"),
    (
        "compressing",
        False,
        True,
        True,
        5,
        "TileEntityItemStackChemicalToItemStackFactory.java:144-157",
    ),
    ("combining", False, True, False, 5, "TileEntityCombiningFactory.java:78-87"),
    (
        "purifying",
        False,
        True,
        True,
        5,
        "TileEntityItemStackChemicalToItemStackFactory.java:144-157",
    ),
    (
        "injecting",
        False,
        True,
        True,
        5,
        "TileEntityItemStackChemicalToItemStackFactory.java:144-157",
    ),
    (
        "infusing",
        False,
        True,
        True,
        5,
        "TileEntityItemStackChemicalToItemStackFactory.java:144-157",
    ),
    ("sawing", True, False, False, 5, "TileEntitySawingFactory.java:92-119,171"),
)


def _build_e4_specs() -> tuple[JavaVariantSpec, ...]:
    specs: list[JavaVariantSpec] = []
    for tier_name, processes in JAVA_FACTORY_TIERS:
        for kind, sawing, extra_slot, chem_tank, err_count, tile_anchor in JAVA_FACTORY_KINDS:
            name = f"{tier_name}_{kind}_factory"
            stride = 3 if sawing else 2
            handlers = processes * stride + int(extra_slot) + 1
            results = [1]
            for process in range(processes):
                base = 2 + process * stride
                results.append(base + 1)
                if sawing:
                    results.append(base + 2)
            base_data = 11 if chem_tank else 9
            data_slots = base_data + processes + processes * err_count + 5
            canaries: tuple[str, ...] = ()
            if name == "basic_sawing_factory":
                canaries = ("e4-sawing",)
            elif name == "basic_enriching_factory":
                canaries = ("e4-enriching",)
            specs.append(
                JavaVariantSpec(
                    family="E4",
                    block=f"mekanism:{name}",
                    java_block_anchor="MekanismBlocks.java:209-213",
                    java_tile_anchor=f"TileEntityFactory.java:142-155; {tile_anchor}",
                    java_container_anchor="MekanismContainerTypes.java:156 (FACTORY)",
                    upgrade_prefix=2,
                    handler_slots=handlers,
                    transient_slots=0,
                    menu_slots=2 + handlers,
                    expected_block_slots=_mapped_block_slots(2, handlers),
                    expected_results=tuple(results),
                    expected_inputs=None,
                    expected_data_slots=data_slots,
                    fixed_layout_notes=(
                        "Java single variable-width `mekanism:factory` menu "
                        "(MekanismContainerTypes.java:156) intentionally expands to 36 "
                        f"concrete fixed-width Sunrise menus ({tier_name} P={processes}, "
                        f"stride={stride}, extra={int(extra_slot)})."
                    ),
                    primary_case=f"e4-{name}",
                    canary_cases=canaries,
                )
            )
    return tuple(specs)


# Complete independent Java oracle enumeration of all 74 machine & QIO variants across all 7
# families (`mekanism-src@ae01d09a2753`).
JAVA_EXPECTED_VARIANTS: tuple[JavaVariantSpec, ...] = (
    # --- E1 (7 basic electric machines) ---
    JavaVariantSpec(
        family="E1",
        block="mekanism:enrichment_chamber",
        java_block_anchor="MekanismBlocks.java:282",
        java_tile_anchor="TileEntityElectricMachine.java:100-108",
        java_container_anchor="MekanismContainerTypes.java:120",
        upgrade_prefix=2,
        handler_slots=3,
        transient_slots=0,
        menu_slots=5,
        expected_block_slots=_mapped_block_slots(2, 3),
        expected_results=(1, 3),
        expected_inputs=None,
        expected_data_slots=18,
        fixed_layout_notes="Standard 2-slot upgrade prefix + 3 handlers (in 0, out 1, energy 2).",
        primary_case="e1-enrichment_chamber",
        canary_cases=("e1-clay", "chamber"),
        fixture_case="n62",
    ),
    JavaVariantSpec(
        family="E1",
        block="mekanism:osmium_compressor",
        java_block_anchor="MekanismBlocks.java:297",
        java_tile_anchor="TileEntityAdvancedElectricMachine.java:160-181",
        java_container_anchor="MekanismContainerTypes.java:128",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1, 4),
        expected_inputs=None,
        expected_data_slots=21,
        fixed_layout_notes="2-slot upgrade prefix + 4 handlers (in 0, chem 1, out 2, energy 3).",
        primary_case="e1-osmium_compressor",
    ),
    JavaVariantSpec(
        family="E1",
        block="mekanism:combiner",
        java_block_anchor="MekanismBlocks.java:316",
        java_tile_anchor="TileEntityCombiner.java:112-133",
        java_container_anchor="MekanismContainerTypes.java:113",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1, 4),
        expected_inputs=None,
        expected_data_slots=19,
        fixed_layout_notes="2-slot upgrade prefix + 4 handlers (main 0, extra 1, out 2, energy 3).",
        primary_case="e1-combiner",
    ),
    JavaVariantSpec(
        family="E1",
        block="mekanism:crusher",
        java_block_anchor="MekanismBlocks.java:332",
        java_tile_anchor="TileEntityElectricMachine.java:100-108",
        java_container_anchor="MekanismContainerTypes.java:114",
        upgrade_prefix=2,
        handler_slots=3,
        transient_slots=0,
        menu_slots=5,
        expected_block_slots=_mapped_block_slots(2, 3),
        expected_results=(1, 3),
        expected_inputs=None,
        expected_data_slots=18,
        fixed_layout_notes="Standard 2-slot upgrade prefix + 3 handlers (in 0, out 1, energy 2).",
        primary_case="e1-crusher",
    ),
    JavaVariantSpec(
        family="E1",
        block="mekanism:metallurgic_infuser",
        java_block_anchor="MekanismBlocks.java:369",
        java_tile_anchor="TileEntityMetallurgicInfuser.java:148-157",
        java_container_anchor="MekanismContainerTypes.java:126",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1, 4),
        expected_inputs=None,
        expected_data_slots=21,
        fixed_layout_notes="Infusion-first order: handler 0 infusion, 1 input, 2 output, 3 energy.",
        primary_case="e1-metallurgic_infuser",
    ),
    JavaVariantSpec(
        family="E1",
        block="mekanism:energized_smelter",
        java_block_anchor="MekanismBlocks.java:407",
        java_tile_anchor="TileEntityElectricMachine.java:100-108",
        java_container_anchor="MekanismContainerTypes.java:119",
        upgrade_prefix=2,
        handler_slots=3,
        transient_slots=0,
        menu_slots=5,
        expected_block_slots=_mapped_block_slots(2, 3),
        expected_results=(1, 3),
        expected_inputs=None,
        expected_data_slots=18,
        fixed_layout_notes="Standard 2-slot upgrade prefix + 3 handlers (in 0, out 1, energy 2).",
        primary_case="e1-energized_smelter",
    ),
    JavaVariantSpec(
        family="E1",
        block="mekanism:precision_sawmill",
        java_block_anchor="MekanismBlocks.java:557",
        java_tile_anchor="TileEntityPrecisionSawmill.java:112-122",
        java_container_anchor="MekanismContainerTypes.java:129",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1, 3, 4),
        expected_inputs=None,
        expected_data_slots=19,
        fixed_layout_notes="Dual output handlers: handler 1 primary out, handler 2 secondary out.",
        primary_case="e1-precision_sawmill",
    ),
    # --- E2 (8 chemical machines) ---
    JavaVariantSpec(
        family="E2",
        block="mekanism:purification_chamber",
        java_block_anchor="MekanismBlocks.java:388",
        java_tile_anchor="TileEntityAdvancedElectricMachine.java:160-170",
        java_container_anchor="MekanismContainerTypes.java:131",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1, 4),
        expected_inputs=None,
        expected_data_slots=19,
        fixed_layout_notes="2-slot upgrade prefix + 4 handlers (in 0, chem 1, out 2, energy 3).",
        primary_case="e2-purification_chamber",
    ),
    JavaVariantSpec(
        family="E2",
        block="mekanism:chemical_oxidizer",
        java_block_anchor="MekanismBlocks.java:477",
        java_tile_anchor="TileEntityChemicalOxidizer.java:122-130",
        java_container_anchor="MekanismContainerTypes.java:111",
        upgrade_prefix=2,
        handler_slots=3,
        transient_slots=0,
        menu_slots=5,
        expected_block_slots=_mapped_block_slots(2, 3),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=18,
        fixed_layout_notes="2-slot upgrade prefix + 3 handlers (in 0, chem drain 1, energy 2).",
        primary_case="e2-chemical_oxidizer",
    ),
    JavaVariantSpec(
        family="E2",
        block="mekanism:chemical_infuser",
        java_block_anchor="MekanismBlocks.java:494",
        java_tile_anchor="TileEntityChemicalInfuser.java:157-170",
        java_container_anchor="MekanismContainerTypes.java:109",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=24,
        fixed_layout_notes="TWO_INPUT_ITEM: left chem 0, right chem 1, drain 2, energy 3.",
        primary_case="e2-chemical_infuser",
    ),
    JavaVariantSpec(
        family="E2",
        block="mekanism:chemical_injection_chamber",
        java_block_anchor="MekanismBlocks.java:514",
        java_tile_anchor="TileEntityAdvancedElectricMachine.java:160-170",
        java_container_anchor="MekanismContainerTypes.java:110",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1, 4),
        expected_inputs=None,
        expected_data_slots=19,
        fixed_layout_notes="2-slot upgrade prefix + 4 handlers (in 0, chem 1, out 2, energy 3).",
        primary_case="e2-chemical_injection_chamber",
    ),
    JavaVariantSpec(
        family="E2",
        block="mekanism:chemical_dissolution_chamber",
        java_block_anchor="MekanismBlocks.java:573",
        java_tile_anchor="TileEntityChemicalDissolutionChamber.java:162-172",
        java_container_anchor="MekanismContainerTypes.java:108",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=22,
        fixed_layout_notes="Gas container 0 precedes recipe input 1, drain 2, energy 3.",
        primary_case="e2-chemical_dissolution_chamber",
    ),
    JavaVariantSpec(
        family="E2",
        block="mekanism:chemical_washer",
        java_block_anchor="MekanismBlocks.java:591",
        java_tile_anchor="TileEntityChemicalWasher.java:156-166",
        java_container_anchor="MekanismContainerTypes.java:112",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1, 3),
        expected_inputs=(2,),
        expected_data_slots=24,
        fixed_layout_notes="Menu 3 maps to empty-container handler 1; menu 2 is fluid input handler 0.",
        primary_case="e2-chemical_washer",
        canary_cases=("e2-washer",),
    ),
    JavaVariantSpec(
        family="E2",
        block="mekanism:chemical_crystallizer",
        java_block_anchor="MekanismBlocks.java:613",
        java_tile_anchor="TileEntityChemicalCrystallizer.java:120-129",
        java_container_anchor="MekanismContainerTypes.java:107",
        upgrade_prefix=2,
        handler_slots=3,
        transient_slots=0,
        menu_slots=5,
        expected_block_slots=_mapped_block_slots(2, 3),
        expected_results=(1, 3),
        expected_inputs=None,
        expected_data_slots=18,
        fixed_layout_notes="2-slot upgrade prefix + 3 handlers (chem in 0, item out 1, energy 2).",
        primary_case="e2-chemical_crystallizer",
    ),
    JavaVariantSpec(
        family="E2",
        block="mekanism:isotopic_centrifuge",
        java_block_anchor="MekanismBlocks.java:656",
        java_tile_anchor="TileEntityIsotopicCentrifuge.java:135-145",
        java_container_anchor="MekanismContainerTypes.java:137",
        upgrade_prefix=2,
        handler_slots=3,
        transient_slots=0,
        menu_slots=5,
        expected_block_slots=_mapped_block_slots(2, 3),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=21,
        fixed_layout_notes="CENTRIFUGE side config (top closed); chem in 0, drain 1, energy 2.",
        primary_case="e2-isotopic_centrifuge",
    ),
    # --- E3b (2 miner / assembler machines) ---
    JavaVariantSpec(
        family="E3b",
        block="mekanism:digital_miner",
        java_block_anchor="MekanismBlocks.java:347",
        java_tile_anchor="TileEntityDigitalMiner.java:218-237,830-841",
        java_container_anchor="MekanismContainerTypes.java:115",
        upgrade_prefix=2,
        handler_slots=28,
        transient_slots=0,
        menu_slots=30,
        expected_block_slots=_mapped_block_slots(2, 28),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=22,
        fixed_layout_notes=(
            "27 main slots (0..26) + energy slot 27 excluded from sided automation; "
            "secondary blockless menu `digital_miner_config` (`slots=0`, `data_slots=14`) "
            "shares the resident BE."
        ),
        primary_case="e3b-digital_miner",
        canary_cases=("e3b-digital_miner_config",),
    ),
    JavaVariantSpec(
        family="E3b",
        block="mekanism:formulaic_assemblicator",
        java_block_anchor="MekanismBlocks.java:781",
        java_tile_anchor="TileEntityFormulaicAssemblicator.java:133-140,152-201",
        java_container_anchor="MekanismContainerTypes.java:122",
        upgrade_prefix=2,
        handler_slots=35,
        transient_slots=0,
        menu_slots=37,
        expected_block_slots=_mapped_block_slots(2, 35),
        expected_results=(1, 30, 31, 32, 33, 34, 35),
        expected_inputs=None,
        expected_data_slots=17,
        fixed_layout_notes="Formula 0, stock 1..18, grid 19..27, results 28..33, energy 34.",
        primary_case="e3b-formulaic_assemblicator",
    ),
    # --- E3c (8 transfer / fluid / chunk machines) ---
    JavaVariantSpec(
        family="E3c",
        block="mekanism:electric_pump",
        java_block_anchor="MekanismBlocks.java:429",
        java_tile_anchor="TileEntityElectricPump.java:136-141,427-433",
        java_container_anchor="MekanismContainerTypes.java:117",
        upgrade_prefix=2,
        handler_slots=3,
        transient_slots=0,
        menu_slots=5,
        expected_block_slots=_mapped_block_slots(2, 3),
        expected_results=(1, 3),
        expected_inputs=None,
        expected_data_slots=15,
        fixed_layout_notes="Fluid drain 0 (top), output 1 (bottom), energy 2 (back).",
        primary_case="e3c-electric_pump",
        canary_cases=("e3c-pump",),
    ),
    JavaVariantSpec(
        family="E3c",
        block="mekanism:rotary_condensentrator",
        java_block_anchor="MekanismBlocks.java:455",
        java_tile_anchor="TileEntityRotaryCondensentrator.java:192-201",
        java_container_anchor="MekanismContainerTypes.java:134",
        upgrade_prefix=2,
        handler_slots=5,
        transient_slots=0,
        menu_slots=7,
        expected_block_slots=_mapped_block_slots(2, 5),
        expected_results=(1, 3, 5),
        expected_inputs=(2, 4),
        expected_data_slots=24,
        fixed_layout_notes="Reversible rotary: gas in/out (0,1), fluid in/out (2,3), energy 4.",
        primary_case="e3c-rotary_condensentrator",
        canary_cases=("e3c-rotary",),
    ),
    JavaVariantSpec(
        family="E3c",
        block="mekanism:electrolytic_separator",
        java_block_anchor="MekanismBlocks.java:533",
        java_tile_anchor="TileEntityElectrolyticSeparator.java:209-218",
        java_container_anchor="MekanismContainerTypes.java:118",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1,),
        expected_inputs=(2,),
        expected_data_slots=27,
        fixed_layout_notes="TWO_OUTPUT_ITEM: fluid fill 0, left gas 1, right gas 2, energy 3.",
        primary_case="e3c-electrolytic_separator",
    ),
    JavaVariantSpec(
        family="E3c",
        block="mekanism:pressurized_reaction_chamber",
        java_block_anchor="MekanismBlocks.java:635",
        java_tile_anchor="TileEntityPressurizedReactionChamber.java:172-181",
        java_container_anchor="MekanismContainerTypes.java:130",
        upgrade_prefix=2,
        handler_slots=3,
        transient_slots=0,
        menu_slots=5,
        expected_block_slots=_mapped_block_slots(2, 3),
        expected_results=(1, 3),
        expected_inputs=None,
        expected_data_slots=25,
        fixed_layout_notes="2-slot upgrade prefix + 3 handlers (in 0, out 1, energy 2).",
        primary_case="e3c-pressurized_reaction_chamber",
    ),
    JavaVariantSpec(
        family="E3c",
        block="mekanism:fluidic_plenisher",
        java_block_anchor="MekanismBlocks.java:700",
        java_tile_anchor="TileEntityFluidicPlenisher.java:115-120",
        java_container_anchor="MekanismContainerTypes.java:121",
        upgrade_prefix=2,
        handler_slots=3,
        transient_slots=0,
        menu_slots=5,
        expected_block_slots=_mapped_block_slots(2, 3),
        expected_results=(1, 3),
        expected_inputs=None,
        expected_data_slots=16,
        fixed_layout_notes="Fluid fill 0 (top), output 1 (bottom), energy 2 (back).",
        primary_case="e3c-fluidic_plenisher",
    ),
    JavaVariantSpec(
        family="E3c",
        block="mekanism:solar_neutron_activator",
        java_block_anchor="MekanismBlocks.java:742",
        java_tile_anchor="TileEntitySolarNeutronActivator.java:127-135",
        java_container_anchor="MekanismContainerTypes.java:140",
        upgrade_prefix=2,
        handler_slots=2,
        transient_slots=0,
        menu_slots=4,
        expected_block_slots=_mapped_block_slots(2, 2),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=19,
        fixed_layout_notes="No energy charging slot in Java (2 handlers: gas fill 0, gas drain 1).",
        primary_case="e3c-solar_neutron_activator",
    ),
    JavaVariantSpec(
        family="E3c",
        block="mekanism:antiprotonic_nucleosynthesizer",
        java_block_anchor="MekanismBlocks.java:814",
        java_tile_anchor="TileEntityAntiprotonicNucleosynthesizer.java:151-161",
        java_container_anchor="MekanismContainerTypes.java:143",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1, 4),
        expected_inputs=None,
        expected_data_slots=20,
        fixed_layout_notes="Gas container 0 precedes item input 1, output 2, energy 3.",
        primary_case="e3c-antiprotonic_nucleosynthesizer",
    ),
    JavaVariantSpec(
        family="E3c",
        block="mekanism:dimensional_stabilizer",
        java_block_anchor="MekanismBlocks.java:902",
        java_tile_anchor="TileEntityDimensionalStabilizer.java:85-88",
        java_container_anchor="MekanismContainerTypes.java:153",
        upgrade_prefix=2,
        handler_slots=1,
        transient_slots=0,
        menu_slots=3,
        expected_block_slots=_mapped_block_slots(2, 1),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=37,
        fixed_layout_notes="2-slot upgrade prefix + sole energy charging slot 0; 37 data slots.",
        primary_case="e3c-dimensional_stabilizer",
    ),
    # --- E3d (8 utility machines) ---
    JavaVariantSpec(
        family="E3d",
        block="mekanism:seismic_vibrator",
        java_block_anchor="MekanismBlocks.java:629",
        java_tile_anchor="TileEntitySeismicVibrator.java:56-59",
        java_container_anchor="MekanismContainerTypes.java:139",
        upgrade_prefix=0,
        handler_slots=1,
        transient_slots=0,
        menu_slots=1,
        expected_block_slots=_mapped_block_slots(0, 1),
        expected_results=None,
        expected_inputs=None,
        expected_data_slots=6,
        fixed_layout_notes=(
            "No AttributeUpgradeSupport in Java: upgrade_prefix=0, no invented upgrade slots "
            "or component_upgrade NBT."
        ),
        primary_case="e3d-seismic_vibrator",
    ),
    JavaVariantSpec(
        family="E3d",
        block="mekanism:nutritional_liquifier",
        java_block_anchor="MekanismBlocks.java:674",
        java_tile_anchor="TileEntityNutritionalLiquifier.java:156-167",
        java_container_anchor="MekanismContainerTypes.java:138",
        upgrade_prefix=2,
        handler_slots=5,
        transient_slots=0,
        menu_slots=7,
        expected_block_slots=_mapped_block_slots(2, 5),
        expected_results=(1, 3, 5),
        expected_inputs=None,
        expected_data_slots=19,
        fixed_layout_notes=(
            "Result menu 3 -> handler 1 (food use_remainder), menu 5 -> handler 3 "
            "(containerOutputSlot), independent upgrade output at menu 1."
        ),
        primary_case="e3d-nutritional_liquifier",
        canary_cases=("e3d-liquifier",),
    ),
    JavaVariantSpec(
        family="E3d",
        block="mekanism:oredictionificator",
        java_block_anchor="MekanismBlocks.java:759",
        java_tile_anchor="TileEntityOredictionificator.java:66-71,150-165",
        java_container_anchor="MekanismContainerTypes.java:127",
        upgrade_prefix=0,
        handler_slots=2,
        transient_slots=0,
        menu_slots=2,
        expected_block_slots=_mapped_block_slots(0, 2),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=5,
        fixed_layout_notes=(
            "No AttributeUpgradeSupport in Java: upgrade_prefix=0, output at menu 1 / handler 1, "
            "no invented upgrade slots or component_upgrade NBT."
        ),
        primary_case="e3d-oredictionificator",
        canary_cases=("e3d-oredict",),
    ),
    JavaVariantSpec(
        family="E3d",
        block="mekanism:resistive_heater",
        java_block_anchor="MekanismBlocks.java:771",
        java_tile_anchor="TileEntityResistiveHeater.java:86-89",
        java_container_anchor="MekanismContainerTypes.java:133",
        upgrade_prefix=2,
        handler_slots=1,
        transient_slots=0,
        menu_slots=3,
        expected_block_slots=_mapped_block_slots(2, 1),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=18,
        fixed_layout_notes="Muffling-only upgrade support (upgrade_prefix=2) + energy slot 0.",
        primary_case="e3d-resistive_heater",
    ),
    JavaVariantSpec(
        family="E3d",
        block="mekanism:fuelwood_heater",
        java_block_anchor="MekanismBlocks.java:797",
        java_tile_anchor="TileEntityFuelwoodHeater.java:56-59; FuelInventorySlot.java:22-25",
        java_container_anchor="MekanismContainerTypes.java:123",
        upgrade_prefix=0,
        handler_slots=1,
        transient_slots=0,
        menu_slots=1,
        expected_block_slots=_mapped_block_slots(0, 1),
        expected_results=None,
        expected_inputs=None,
        expected_data_slots=11,
        fixed_layout_notes=(
            "No AttributeUpgradeSupport in Java: upgrade_prefix=0, single fuel slot 0 "
            "(refuses external fuel extraction), no invented component_upgrade NBT."
        ),
        primary_case="e3d-fuelwood_heater",
        canary_cases=("e3d-fuelwood",),
    ),
    JavaVariantSpec(
        family="E3d",
        block="mekanism:pigment_extractor",
        java_block_anchor="MekanismBlocks.java:832",
        java_tile_anchor="TileEntityPigmentExtractor.java:123-130",
        java_container_anchor="MekanismContainerTypes.java:144",
        upgrade_prefix=2,
        handler_slots=3,
        transient_slots=0,
        menu_slots=5,
        expected_block_slots=_mapped_block_slots(2, 3),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=18,
        fixed_layout_notes="2-slot upgrade prefix + 3 handlers (in 0, chem drain 1, energy 2).",
        primary_case="e3d-pigment_extractor",
    ),
    JavaVariantSpec(
        family="E3d",
        block="mekanism:pigment_mixer",
        java_block_anchor="MekanismBlocks.java:850",
        java_tile_anchor="TileEntityPigmentMixer.java:164-176",
        java_container_anchor="MekanismContainerTypes.java:145",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=24,
        fixed_layout_notes="TWO_INPUT_ITEM: left pigment 0, right pigment 1, drain 2, energy 3.",
        primary_case="e3d-pigment_mixer",
    ),
    JavaVariantSpec(
        family="E3d",
        block="mekanism:painting_machine",
        java_block_anchor="MekanismBlocks.java:870",
        java_tile_anchor="TileEntityPaintingMachine.java:142-152",
        java_container_anchor="MekanismContainerTypes.java:146",
        upgrade_prefix=2,
        handler_slots=4,
        transient_slots=0,
        menu_slots=6,
        expected_block_slots=_mapped_block_slots(2, 4),
        expected_results=(1, 4),
        expected_inputs=None,
        expected_data_slots=19,
        fixed_layout_notes="Pigment container 0 precedes item input 1, item output 2, energy 3.",
        primary_case="e3d-painting_machine",
    ),
    # --- E4 (all 36 tier x kind factories, tier-major) ---
    *_build_e4_specs(),
    # --- E16 (5 QIO components) ---
    JavaVariantSpec(
        family="E16",
        block="mekanism:qio_drive_array",
        java_block_anchor="MekanismBlocks.java:912",
        java_tile_anchor="TileEntityQIODriveArray.java:41,55-66; QIODriveSlot.java:19,28-34",
        java_container_anchor="MekanismContainerTypes.java:147",
        upgrade_prefix=0,
        handler_slots=12,
        transient_slots=0,
        menu_slots=12,
        expected_block_slots=None,
        expected_results=None,
        expected_inputs=None,
        expected_data_slots=2,
        fixed_layout_notes=(
            "Unmapped MenuContainer::Closed (no block_slots, no upgrades); 12 real persistent "
            "drive slots in Items (external automation closed)."
        ),
        primary_case="e16-qio_drive_array",
    ),
    JavaVariantSpec(
        family="E16",
        block="mekanism:qio_dashboard",
        java_block_anchor="MekanismBlocks.java:919",
        java_tile_anchor="TileEntityQIODashboard.java:45-60; QIOItemViewerContainer.java:185-194",
        java_container_anchor="MekanismContainerTypes.java:148",
        upgrade_prefix=0,
        handler_slots=30,
        transient_slots=0,
        menu_slots=30,
        expected_block_slots=None,
        expected_results=(9, 19, 29),
        expected_inputs=None,
        expected_data_slots=3,
        fixed_layout_notes=(
            "Unmapped MenuContainer::Closed (no block_slots, no upgrades); 30 crafting-window "
            "slots across 3 grids with result slots at [9, 19, 29]."
        ),
        primary_case="e16-qio_dashboard",
    ),
    JavaVariantSpec(
        family="E16",
        block="mekanism:qio_importer",
        java_block_anchor="MekanismBlocks.java:927",
        java_tile_anchor="TileEntityQIOImporter.java; MekanismTileContainer.java:77-90",
        java_container_anchor="MekanismContainerTypes.java:149",
        upgrade_prefix=2,
        handler_slots=0,
        transient_slots=0,
        menu_slots=2,
        expected_block_slots=(None, None),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=6,
        fixed_layout_notes=(
            "block_slots=[null, null], 0 persistent handler slots (no Items rows), upgrade "
            "window only with result position 1."
        ),
        primary_case="e16-qio_importer",
    ),
    JavaVariantSpec(
        family="E16",
        block="mekanism:qio_exporter",
        java_block_anchor="MekanismBlocks.java:933",
        java_tile_anchor="TileEntityQIOExporter.java:86-97; InternalInventorySlot.java:15-23",
        java_container_anchor="MekanismContainerTypes.java:150",
        upgrade_prefix=2,
        handler_slots=0,
        transient_slots=1,
        menu_slots=2,
        expected_block_slots=(None, None),
        expected_results=(1,),
        expected_inputs=None,
        expected_data_slots=7,
        fixed_layout_notes=(
            "block_slots=[null, null], 0 persistent handler slots; 1 transient back "
            "InternalInventorySlot excluded from menu and Items NBT, upgrade window only."
        ),
        primary_case="e16-qio_exporter",
    ),
    JavaVariantSpec(
        family="E16",
        block="mekanism:qio_redstone_adapter",
        java_block_anchor="MekanismBlocks.java:940",
        java_tile_anchor="TileEntityQIORedstoneAdapter.java",
        java_container_anchor="MekanismContainerTypes.java:151",
        upgrade_prefix=0,
        handler_slots=0,
        transient_slots=0,
        menu_slots=0,
        expected_block_slots=None,
        expected_results=None,
        expected_inputs=None,
        expected_data_slots=8,
        fixed_layout_notes=(
            "0 container slots, no upgrades (no component_upgrade NBT), 8 data slots + item payload."
        ),
        primary_case="e16-qio_redstone_adapter",
    ),
)

AUXILIARY_MENUS: tuple[AuxiliaryMenuSpec, ...] = (
    AuxiliaryMenuSpec(
        family="E3b",
        menu="mekanism:digital_miner_config",
        owner_block="mekanism:digital_miner",
        java_container_anchor="MekanismContainerTypes.java:170; DigitalMinerConfigContainer.java:24-32",
        menu_slots=0,
        expected_data_slots=14,
        expected_block_slots=None,
        expected_results=None,
        player_inventory=None,
        case_name="e3b-digital_miner_config",
        fixed_layout_notes="Blockless config window over digital_miner: 0 tile slots, 14 data slots.",
    ),
    AuxiliaryMenuSpec(
        family="E16",
        menu="mekanism:qio_frequency_select_tile",
        owner_block="mekanism:qio_dashboard",
        java_container_anchor="MekanismContainerTypes.java:165",
        menu_slots=0,
        expected_data_slots=0,
        expected_block_slots=None,
        expected_results=None,
        player_inventory=False,
        case_name=None,
        fixed_layout_notes="EmptyTileContainer frequency selector: 0 slots, 0 data slots, player_inventory=false.",
    ),
)

# Recorded baseline N62 fixture-game seam evidence (`docs/briefs/next-2.md` §1).
# Explicitly separated from `full_production_hook_game` because N62 replaces the core mod with
# `fixture.rs` and copies fixture JSON rather than exercising shipped production hooks.
RECORDED_FIXTURE_GAME_EVIDENCE: dict[str, dict[str, Any]] = {
    "mekanism:enrichment_chamber": {
        "status": "pass",
        "case": "n62",
        "port_sha": "f1b11d8",
        "sunrise_sha": "a37e8af555a",
        "note": (
            "Preserved N62 fixture-seam proof (fixture.rs replaces core mod with fixture menu); "
            "proves engine seam only, NOT full production hooks."
        ),
    }
}


def variants_by_block() -> dict[str, JavaVariantSpec]:
    return {spec.block: spec for spec in JAVA_EXPECTED_VARIANTS}


def variants_by_family() -> dict[str, list[JavaVariantSpec]]:
    grouped: dict[str, list[JavaVariantSpec]] = {family: [] for family in FAMILY_ORDER}
    for spec in JAVA_EXPECTED_VARIANTS:
        grouped[spec.family].append(spec)
    return grouped


def _git_head(path: Path) -> str | None:
    if not path.exists():
        return None
    try:
        out = subprocess.check_output(
            ["git", "-C", str(path), "rev-parse", "HEAD"],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
    except (OSError, subprocess.CalledProcessError):
        return None
    return out or None


def resolve_shas(
    *,
    port_sha: str | None = None,
    sunrise_sha: str | None = None,
    java_sha: str | None = None,
    java_src: Path | None = None,
) -> dict[str, str]:
    resolved_port = port_sha or _git_head(ROOT) or "unknown"
    sunrise_path = (ROOT / "sunrise").resolve()
    resolved_sunrise = sunrise_sha or _git_head(sunrise_path) or PINNED_SUNRISE_SHA
    env_java = os.environ.get("MEKANISM_SRC")
    java_candidates = [
        p
        for p in (java_src, Path(env_java) if env_java else None, ROOT / "mekanism-src")
        if p is not None
    ]
    resolved_java = java_sha
    if not resolved_java:
        for candidate in java_candidates:
            head = _git_head(candidate)
            if head:
                resolved_java = head
                break
    if not resolved_java:
        resolved_java = JAVA_ORACLE_REVISION
    return {
        "port_sha": resolved_port,
        "sunrise_sha": resolved_sunrise,
        "java_sha": resolved_java,
    }


def verify_shipped_menu(spec: JavaVariantSpec, menus_dir: Path = MENUS_DIR) -> list[str]:
    """Validate one shipped menu JSON strictly against its independent Java spec."""
    errors: list[str] = []
    path = menus_dir / f"{spec.short_name}.json"
    if not path.is_file():
        return [f"missing shipped menu JSON: {path.name}"]
    try:
        menu = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        return [f"invalid menu JSON {path.name}: {exc}"]
    if not isinstance(menu, dict):
        return [f"{path.name}: menu root must be a JSON object"]

    unknown_keys = sorted(set(menu) - ALLOWED_MENU_KEYS)
    if unknown_keys:
        errors.append(f"{path.name}: unexpected keys {unknown_keys}")
    if menu.get("slots") != spec.menu_slots:
        errors.append(f"{path.name}: slots expected {spec.menu_slots}, got {menu.get('slots')!r}")
    if menu.get("data_slots") != spec.expected_data_slots:
        errors.append(
            f"{path.name}: data_slots expected {spec.expected_data_slots}, got {menu.get('data_slots')!r}"
        )

    expected_block_slots = (
        list(spec.expected_block_slots) if spec.expected_block_slots is not None else None
    )
    if expected_block_slots is None:
        if "block_slots" in menu:
            errors.append(f"{path.name}: unexpected block_slots {menu['block_slots']!r}")
    elif menu.get("block_slots") != expected_block_slots:
        errors.append(
            f"{path.name}: block_slots expected {expected_block_slots!r}, got {menu.get('block_slots')!r}"
        )

    expected_results = list(spec.expected_results) if spec.expected_results is not None else None
    if expected_results is None:
        if "results" in menu:
            errors.append(f"{path.name}: unexpected results {menu['results']!r}")
    elif menu.get("results") != expected_results:
        errors.append(
            f"{path.name}: results expected {expected_results!r}, got {menu.get('results')!r}"
        )

    expected_inputs = list(spec.expected_inputs) if spec.expected_inputs is not None else None
    if expected_inputs is None:
        if "inputs" in menu:
            errors.append(f"{path.name}: unexpected inputs {menu['inputs']!r}")
    elif menu.get("inputs") != expected_inputs:
        errors.append(
            f"{path.name}: inputs expected {expected_inputs!r}, got {menu.get('inputs')!r}"
        )

    return errors


def verify_auxiliary_menu(
    spec: AuxiliaryMenuSpec,
    discovered: dict[str, tuple[Any, Path]],
    menus_dir: Path = MENUS_DIR,
) -> dict[str, Any]:
    errors: list[str] = []
    path = menus_dir / f"{spec.short_name}.json"
    if not path.is_file():
        errors.append(f"missing shipped menu JSON: {path.name}")
    else:
        menu = json.loads(path.read_text(encoding="utf-8"))
        if menu.get("slots") != spec.menu_slots:
            errors.append(f"{path.name}: slots expected {spec.menu_slots}, got {menu.get('slots')!r}")
        if menu.get("data_slots") != spec.expected_data_slots:
            errors.append(
                f"{path.name}: data_slots expected {spec.expected_data_slots}, "
                f"got {menu.get('data_slots')!r}"
            )
        if spec.expected_block_slots is None and "block_slots" in menu:
            errors.append(f"{path.name}: unexpected block_slots")
        if spec.expected_results is None and "results" in menu:
            errors.append(f"{path.name}: unexpected results")
        if spec.player_inventory is not None and menu.get("player_inventory") is not spec.player_inventory:
            errors.append(
                f"{path.name}: player_inventory expected {spec.player_inventory!r}, "
                f"got {menu.get('player_inventory')!r}"
            )
    case_ok = True
    if spec.case_name is not None:
        if spec.case_name not in discovered:
            case_ok = False
            errors.append(f"missing PA case {spec.case_name!r}")
        else:
            case, _ = discovered[spec.case_name]
            if not isinstance(case, Case) or case.block != spec.owner_block or case.menu != spec.menu:
                case_ok = False
                errors.append(f"PA case {spec.case_name!r} block/menu mismatch")
    return {
        "family": spec.family,
        "menu": spec.menu,
        "owner_block": spec.owner_block,
        "java_container_anchor": spec.java_container_anchor,
        "case_name": spec.case_name,
        "case_discovered": case_ok,
        "menu_ok": not errors,
        "errors": errors,
        "fixed_layout_notes": spec.fixed_layout_notes,
    }


def verify_discovered_case(
    spec: JavaVariantSpec,
    discovered: dict[str, tuple[Any, Path]],
) -> tuple[bool, list[str], list[str]]:
    """Validate primary and canary PA cases for one variant.

    Returns `(primary_discovered, missing_case_names, error_messages)`.
    """
    missing: list[str] = []
    errors: list[str] = []

    if spec.primary_case not in discovered:
        missing.append(spec.primary_case)
        return False, missing, [f"missing primary PA case {spec.primary_case!r}"]

    primary, observer = discovered[spec.primary_case]
    if not isinstance(primary, Case):
        errors.append(f"{spec.primary_case}: expected Case, got {type(primary).__name__}")
    else:
        if primary.block != spec.block:
            errors.append(
                f"{spec.primary_case}: block expected {spec.block!r}, got {primary.block!r}"
            )
        if not spec.supports_upgrades and primary.upgrades:
            errors.append(
                f"{spec.primary_case}: machine has no Java upgrade support but seeds upgrades"
            )
        for row in primary.handlers:
            slot = row["Slot"].value
            if slot < 0 or slot >= spec.handler_slots:
                errors.append(
                    f"{spec.primary_case}: handler slot {slot} outside 0..{spec.handler_slots}"
                )
    if not observer.is_file():
        errors.append(f"{spec.primary_case}: missing observer {observer}")

    for canary_name in spec.canary_cases:
        if canary_name not in discovered:
            missing.append(canary_name)
            errors.append(f"missing canary PA case {canary_name!r}")
            continue
        canary, canary_obs = discovered[canary_name]
        if not isinstance(canary, Case):
            errors.append(f"{canary_name}: expected Case, got {type(canary).__name__}")
        elif canary.block != spec.block:
            errors.append(f"{canary_name}: block expected {spec.block!r}, got {canary.block!r}")
        elif not spec.supports_upgrades and canary.upgrades:
            errors.append(f"{canary_name}: machine has no Java upgrade support but seeds upgrades")
        if not canary_obs.is_file():
            errors.append(f"{canary_name}: missing observer {canary_obs}")

    if spec.fixture_case is not None and spec.fixture_case not in discovered:
        missing.append(spec.fixture_case)
        errors.append(f"missing fixture PA case {spec.fixture_case!r}")

    return True, missing, errors


def verify_staging_for_cases(
    discovered: dict[str, tuple[Any, Path]],
    case_names: list[str],
    menus_dir: Path = MENUS_DIR,
) -> dict[str, list[str]]:
    """Run `runner_source.stage_packages` into a temp root and verify shipped menu byte-identity."""
    failures: dict[str, list[str]] = {}
    with TemporaryDirectory(prefix="p82-stage-") as tmp:
        root = Path(tmp)
        carried = root / "carried"
        for _, folder in MODS.values():
            for subdir in ("assets", "data"):
                (carried / folder / subdir).mkdir(parents=True)
        for name in case_names:
            if name not in discovered:
                failures[name] = [f"cannot stage missing case {name!r}"]
                continue
            case, _ = discovered[name]
            try:
                if tuple(installed(case, name)) != tuple(MODS) and name != "n62":
                    raise AssertionError(f"unexpected mod set for {name}")
                dest = root / f"stage-{name}"
                stage_packages(dest, carried, name, case)
                if isinstance(case, Case) and name != "n62":
                    namespace, menu_name = (case.menu or case.block).split(":", 1)
                    shipped = menus_dir / f"{menu_name}.json"
                    staged = dest / namespace / "data" / namespace / "sunrise/menu" / f"{menu_name}.json"
                    if staged.read_bytes() != shipped.read_bytes():
                        raise AssertionError(f"staged menu differs from {shipped}")
            except Exception as exc:  # noqa: BLE001
                failures[name] = [str(exc)]
    return failures


def evaluate_production_game_tier(
    case_name: str,
    case_discovered: bool,
    evidence: ProductionGameEvidence | None,
    default_blocker: str = HOLDER_MENU_BLOCKER,
) -> dict[str, Any]:
    """Strict 4-gate evaluator for `full_production_hook_game`.

    A pass requires ALL FOUR gates to be True (`server_marker`, `client_marker`, `disk_rows_ok`,
    `second_process_reopen_ok`) with `attempted=True`, `failure_reason=None`, and `blocker=None`.
    """
    if not case_discovered:
        return {
            "status": "missing",
            "case": case_name,
            "gates": {
                "server_marker": False,
                "client_marker": False,
                "disk_rows_ok": False,
                "second_process_reopen_ok": False,
            },
            "failed_gates": ["case_missing"],
            "reason": f"PA case {case_name!r} not discovered",
        }
    if evidence is None:
        return {
            "status": "pending",
            "case": case_name,
            "gates": {
                "server_marker": False,
                "client_marker": False,
                "disk_rows_ok": False,
                "second_process_reopen_ok": False,
            },
            "failed_gates": [],
            "reason": default_blocker,
        }

    gates = {
        "server_marker": bool(evidence.server_marker),
        "client_marker": bool(evidence.client_marker),
        "disk_rows_ok": bool(evidence.disk_rows_ok),
        "second_process_reopen_ok": bool(evidence.second_process_reopen_ok),
    }
    failed_gates = [gate for gate, passed in gates.items() if not passed]

    if not evidence.attempted:
        return {
            "status": "pending",
            "case": case_name,
            "gates": gates,
            "failed_gates": [],
            "reason": evidence.blocker or evidence.failure_reason or default_blocker,
        }

    if not failed_gates and evidence.failure_reason is None and evidence.blocker is None:
        return {
            "status": "pass",
            "case": case_name,
            "gates": gates,
            "failed_gates": [],
            "reason": None,
        }

    reason = (
        evidence.failure_reason
        or evidence.blocker
        or f"failed pass gates: {', '.join(failed_gates)}"
    )
    return {
        "status": "fail",
        "case": case_name,
        "gates": gates,
        "failed_gates": failed_gates,
        "reason": reason,
    }


def evaluate_fixture_game_tier(spec: JavaVariantSpec) -> dict[str, Any]:
    """Return explicit `fixture_game` tier accounting (distinct from production hooks)."""
    recorded = RECORDED_FIXTURE_GAME_EVIDENCE.get(spec.block)
    if recorded is not None:
        return dict(recorded)
    return {
        "status": "not_applicable",
        "case": None,
        "port_sha": None,
        "sunrise_sha": None,
        "note": "No custom fixture-seam override; runs through production hooks only.",
    }


def verify_java_oracle_against_source(java_root: Path) -> list[str]:
    """Cross-check the pinned Java oracle table directly against a local `mekanism-src` checkout."""
    errors: list[str] = []
    common = java_root / "src" / "main" / "java" / "mekanism" / "common"
    blocks_file = common / "registries" / "MekanismBlocks.java"
    containers_file = common / "registries" / "MekanismContainerTypes.java"
    tile_container_file = common / "inventory" / "container" / "tile" / "MekanismTileContainer.java"
    upgrade_file = common / "tile" / "component" / "TileComponentUpgrade.java"
    tier_file = common / "tier" / "FactoryTier.java"
    type_file = common / "content" / "blocktype" / "FactoryType.java"

    for required in (
        blocks_file,
        containers_file,
        tile_container_file,
        upgrade_file,
        tier_file,
        type_file,
    ):
        if not required.is_file():
            return [f"missing Java oracle source file: {required}"]

    blocks_text = blocks_file.read_text(encoding="utf-8")
    containers_text = containers_file.read_text(encoding="utf-8")
    tile_container_text = tile_container_file.read_text(encoding="utf-8")
    upgrade_text = upgrade_file.read_text(encoding="utf-8")
    tier_text = tier_file.read_text(encoding="utf-8")
    type_text = type_file.read_text(encoding="utf-8")

    # 1. Verify factory registration loop and tier/type enums in Java.
    if "for (FactoryTier tier : FactoryTier.VALUES)" not in blocks_text:
        errors.append("MekanismBlocks.java missing FactoryTier.VALUES loop")
    if "for (FactoryType type : FactoryType.VALUES)" not in blocks_text:
        errors.append("MekanismBlocks.java missing FactoryType.VALUES loop")
    for tier_name, processes in JAVA_FACTORY_TIERS:
        pattern = rf'{tier_name.upper()}\s*\([^;]*,\s*{processes}\s*\)'
        if not re.search(pattern, tier_text):
            errors.append(f"FactoryTier.java missing {tier_name.upper()} with processes={processes}")
    for kind, *_ in JAVA_FACTORY_KINDS:
        if f'"{kind}"' not in type_text:
            errors.append(f"FactoryType.java missing kind {kind!r}")

    # 2. Verify all 38 non-factory machine/QIO block IDs in MekanismBlocks.java and
    #    corresponding container registrations in MekanismContainerTypes.java.
    for spec in JAVA_EXPECTED_VARIANTS:
        if spec.family == "E4":
            continue
        if f'"{spec.short_name}"' not in blocks_text:
            errors.append(f"MekanismBlocks.java missing block id {spec.short_name!r}")
        const_name = spec.short_name.upper()
        if f"MekanismBlocks.{const_name}" not in containers_text:
            errors.append(
                f"MekanismContainerTypes.java missing container for MekanismBlocks.{const_name}"
            )

    if 'register("factory"' not in containers_text:
        errors.append("MekanismContainerTypes.java missing named FACTORY container")
    if 'register("digital_miner_config"' not in containers_text:
        errors.append("MekanismContainerTypes.java missing digital_miner_config container")
    if 'registerEmpty("qio_frequency_select_tile"' not in containers_text:
        errors.append("MekanismContainerTypes.java missing qio_frequency_select_tile container")

    # 3. Verify MekanismTileContainer.addSlots upgrade-window-first ordering.
    if "if (tile.supportsUpgrades())" not in tile_container_text:
        errors.append("MekanismTileContainer.java missing supportsUpgrades() gate")
    if "upgradeSlot = upgradeComponent.getUpgradeSlot().createContainerSlot(player)" not in tile_container_text:
        errors.append("MekanismTileContainer.java missing upgradeSlot registration")
    if "upgradeOutputSlot = upgradeComponent.getUpgradeOutputSlot().createContainerSlot(player)" not in tile_container_text:
        errors.append("MekanismTileContainer.java missing upgradeOutputSlot registration")

    # 4. Verify TileComponentUpgrade persists via ContainerType.ITEM.
    if "ContainerType.ITEM" not in upgrade_text:
        errors.append("TileComponentUpgrade.java missing ContainerType.ITEM persistence")

    return errors


def build_matrix_report(
    *,
    discovered: dict[str, tuple[Any, Path]] | None = None,
    menus_dir: Path = MENUS_DIR,
    evidence_by_case: dict[str, ProductionGameEvidence] | None = None,
    verify_staging: bool = False,
    port_sha: str | None = None,
    sunrise_sha: str | None = None,
    java_sha: str | None = None,
    java_src: Path | None = None,
) -> dict[str, Any]:
    """Build a deterministic, reproducible matrix report across all 74 machine/QIO variants."""
    if discovered is None:
        discovered = discover()
    evidence_by_case = evidence_by_case or {}
    shas = resolve_shas(
        port_sha=port_sha,
        sunrise_sha=sunrise_sha,
        java_sha=java_sha,
        java_src=java_src,
    )

    staging_failures: dict[str, list[str]] = {}
    if verify_staging:
        stage_targets = sorted({
            name
            for spec in JAVA_EXPECTED_VARIANTS
            for name in (spec.primary_case, *spec.canary_cases)
            if name in discovered
        })
        staging_failures = verify_staging_for_cases(discovered, stage_targets, menus_dir=menus_dir)

    java_source_check: dict[str, Any] = {"checked": False, "ok": None, "errors": []}
    if java_src is not None and java_src.is_dir():
        java_errors = verify_java_oracle_against_source(java_src)
        java_source_check = {
            "checked": True,
            "ok": not java_errors,
            "errors": java_errors,
        }

    variant_rows: list[dict[str, Any]] = []
    failed_cases: list[dict[str, Any]] = []
    missing_cases: set[str] = set()
    pending_cases: set[str] = set()

    family_totals: dict[str, dict[str, Any]] = {
        family: {
            "expected": 0,
            "shipped_menus_ok": 0,
            "discovered_cases_ok": 0,
            "upgrade_supported": 0,
            "no_upgrades": 0,
            "helper_unit_pass": 0,
            "helper_unit_fail": 0,
            "fixture_game_pass": 0,
            "production_game_pass": 0,
            "production_game_pending": 0,
            "production_game_fail": 0,
            "production_game_missing": 0,
        }
        for family in FAMILY_ORDER
    }

    tier_totals = {
        "helper_unit": {"pass": 0, "fail": 0, "missing": 0},
        "fixture_game": {"pass": 0, "not_applicable": 0, "pending": 0, "fail": 0},
        "full_production_hook_game": {"pass": 0, "pending": 0, "fail": 0, "missing": 0},
    }

    for spec in JAVA_EXPECTED_VARIANTS:
        menu_errors = verify_shipped_menu(spec, menus_dir=menus_dir)
        primary_discovered, variant_missing, case_errors = verify_discovered_case(spec, discovered)
        missing_cases.update(variant_missing)

        stage_errors: list[str] = []
        for cname in (spec.primary_case, *spec.canary_cases):
            stage_errors.extend(staging_failures.get(cname, []))

        all_helper_errors = [*menu_errors, *case_errors, *stage_errors]
        if not primary_discovered:
            helper_status = "missing"
        elif all_helper_errors:
            helper_status = "fail"
        else:
            helper_status = "pass"

        helper_tier = {
            "status": helper_status,
            "menu_ok": not menu_errors,
            "case_discovered": primary_discovered,
            "staging_checked": verify_staging,
            "staging_ok": (not stage_errors) if verify_staging else None,
            "unit_evidence": list(FAMILY_UNIT_TEST_FILES[spec.family]),
            "errors": all_helper_errors,
        }

        fixture_tier = evaluate_fixture_game_tier(spec)

        # Evaluate full production-hook game tier for the primary case (and any associated
        # canary cases; a variant passes production game ONLY if its primary case passes).
        primary_prod_evidence = evidence_by_case.get(spec.primary_case)
        prod_tier = evaluate_production_game_tier(
            spec.primary_case, primary_discovered, primary_prod_evidence
        )

        canary_prod_tiers: dict[str, dict[str, Any]] = {}
        for canary_name in spec.canary_cases:
            c_discovered = canary_name in discovered
            c_tier = evaluate_production_game_tier(
                canary_name, c_discovered, evidence_by_case.get(canary_name)
            )
            canary_prod_tiers[canary_name] = c_tier
            if c_tier["status"] == "pending":
                pending_cases.add(canary_name)
            elif c_tier["status"] == "fail":
                failed_cases.append(
                    {
                        "case": canary_name,
                        "block": spec.block,
                        "tier": "full_production_hook_game",
                        "failed_gates": c_tier["failed_gates"],
                        "reason": c_tier["reason"],
                    }
                )

        if helper_status == "fail":
            failed_cases.append(
                {
                    "case": spec.primary_case,
                    "block": spec.block,
                    "tier": "helper_unit",
                    "failed_gates": ["helper_unit"],
                    "reason": "; ".join(all_helper_errors),
                }
            )
        if prod_tier["status"] == "pending":
            pending_cases.add(spec.primary_case)
        elif prod_tier["status"] == "fail":
            failed_cases.append(
                {
                    "case": spec.primary_case,
                    "block": spec.block,
                    "tier": "full_production_hook_game",
                    "failed_gates": prod_tier["failed_gates"],
                    "reason": prod_tier["reason"],
                }
            )

        ft = family_totals[spec.family]
        ft["expected"] += 1
        ft["shipped_menus_ok"] += int(not menu_errors)
        ft["discovered_cases_ok"] += int(primary_discovered and not case_errors)
        ft["upgrade_supported"] += int(spec.supports_upgrades)
        ft["no_upgrades"] += int(not spec.supports_upgrades)
        ft["helper_unit_pass"] += int(helper_status == "pass")
        ft["helper_unit_fail"] += int(helper_status != "pass")
        ft["fixture_game_pass"] += int(fixture_tier["status"] == "pass")
        ft[f"production_game_{prod_tier['status']}"] += 1

        tier_totals["helper_unit"][helper_status] += 1
        tier_totals["fixture_game"][fixture_tier["status"]] += 1
        tier_totals["full_production_hook_game"][prod_tier["status"]] += 1

        variant_rows.append(
            {
                "family": spec.family,
                "block": spec.block,
                "java_block_anchor": spec.java_block_anchor,
                "java_tile_anchor": spec.java_tile_anchor,
                "java_container_anchor": spec.java_container_anchor,
                "upgrade_prefix": spec.upgrade_prefix,
                "handler_slots": spec.handler_slots,
                "transient_slots": spec.transient_slots,
                "menu_slots": spec.menu_slots,
                "expected_data_slots": spec.expected_data_slots,
                "expected_block_slots": (
                    list(spec.expected_block_slots)
                    if spec.expected_block_slots is not None
                    else None
                ),
                "expected_results": (
                    list(spec.expected_results) if spec.expected_results is not None else None
                ),
                "expected_inputs": (
                    list(spec.expected_inputs) if spec.expected_inputs is not None else None
                ),
                "fixed_layout_notes": spec.fixed_layout_notes,
                "primary_case": spec.primary_case,
                "canary_cases": list(spec.canary_cases),
                "fixture_case": spec.fixture_case,
                "tiers": {
                    "helper_unit": helper_tier,
                    "fixture_game": fixture_tier,
                    "full_production_hook_game": prod_tier,
                },
                "canary_production_game": canary_prod_tiers,
            }
        )

    auxiliary_rows = [
        verify_auxiliary_menu(aux, discovered, menus_dir=menus_dir) for aux in AUXILIARY_MENUS
    ]
    for aux_row in auxiliary_rows:
        if not aux_row["menu_ok"] or not aux_row["case_discovered"]:
            failed_cases.append(
                {
                    "case": aux_row["case_name"] or aux_row["menu"],
                    "block": aux_row["owner_block"],
                    "tier": "helper_unit",
                    "failed_gates": ["auxiliary_menu"],
                    "reason": "; ".join(aux_row["errors"]),
                }
            )

    failed_cases.sort(key=lambda item: (item["case"], item["tier"], item["reason"]))

    all_prod_passed = tier_totals["full_production_hook_game"]["pass"] == len(JAVA_EXPECTED_VARIANTS)

    return {
        "schema_version": 1,
        "shas": shas,
        "blocker": None if all_prod_passed else HOLDER_MENU_BLOCKER,
        "java_source_check": java_source_check,
        "totals": {
            "expected_variants": len(JAVA_EXPECTED_VARIANTS),
            "shipped_menus_ok": sum(ft["shipped_menus_ok"] for ft in family_totals.values()),
            "discovered_cases_ok": sum(ft["discovered_cases_ok"] for ft in family_totals.values()),
            "upgrade_supported": sum(ft["upgrade_supported"] for ft in family_totals.values()),
            "no_upgrades": sum(ft["no_upgrades"] for ft in family_totals.values()),
            "auxiliary_menus": len(AUXILIARY_MENUS),
            "auxiliary_menus_ok": sum(int(r["menu_ok"]) for r in auxiliary_rows),
            "tiers": tier_totals,
        },
        "families": family_totals,
        "failed_cases": failed_cases,
        "missing_cases": sorted(missing_cases),
        "pending_cases": sorted(pending_cases),
        "auxiliary_menus": auxiliary_rows,
        "variants": variant_rows,
    }


def serialize_report_json(report: dict[str, Any]) -> str:
    """Deterministic JSON serialization (stable field ordering, trailing newline)."""
    return json.dumps(report, indent=2, ensure_ascii=True) + "\n"


def render_markdown(report: dict[str, Any]) -> str:
    """Deterministic Markdown matrix summary table."""
    shas = report["shas"]
    totals = report["totals"]
    tiers = totals["tiers"]
    lines = [
        "# Mekanism Machine-Family PA Matrix Report (P82)",
        "",
        f"- **Port SHA:** `{shas['port_sha']}`",
        f"- **Sunrise SHA:** `{shas['sunrise_sha']}`",
        f"- **Java Oracle SHA:** `{shas['java_sha']}` (`mekanism-src`, MIT 26.3)",
        f"- **Expected Variants:** `{totals['expected_variants']}` "
        f"(shipped menus ok: `{totals['shipped_menus_ok']}/{totals['expected_variants']}`, "
        f"discovered PA cases ok: `{totals['discovered_cases_ok']}/{totals['expected_variants']}`)",
        "",
        "## Proof-Tier Totals",
        "",
        "| Tier | Pass | Pending | Fail | Missing | Not Applicable |",
        "|---|---:|---:|---:|---:|---:|",
        f"| `helper_unit` | {tiers['helper_unit']['pass']} | 0 | "
        f"{tiers['helper_unit']['fail']} | {tiers['helper_unit']['missing']} | 0 |",
        f"| `fixture_game` | {tiers['fixture_game']['pass']} | "
        f"{tiers['fixture_game']['pending']} | {tiers['fixture_game']['fail']} | 0 | "
        f"{tiers['fixture_game']['not_applicable']} |",
        f"| `full_production_hook_game` | {tiers['full_production_hook_game']['pass']} | "
        f"{tiers['full_production_hook_game']['pending']} | "
        f"{tiers['full_production_hook_game']['fail']} | "
        f"{tiers['full_production_hook_game']['missing']} | 0 |",
        "",
    ]
    if report["blocker"]:
        lines.extend([f"> **Production-Game Blocker:** {report['blocker']}", ""])

    lines.extend([
        "## Per-Family Summary",
        "",
        "| Family | Expected | Menus OK | Cases OK | Upgrades (Yes/No) | `helper_unit` | `fixture_game` | `full_production_hook_game` (pass/pend/fail/miss) |",
        "|---|---:|---:|---:|---|---:|---:|---|",
    ])
    for family in FAMILY_ORDER:
        ft = report["families"][family]
        lines.append(
            f"| `{family}` | {ft['expected']} | {ft['shipped_menus_ok']} | "
            f"{ft['discovered_cases_ok']} | {ft['upgrade_supported']}/{ft['no_upgrades']} | "
            f"{ft['helper_unit_pass']}/{ft['expected']} | {ft['fixture_game_pass']} | "
            f"{ft['production_game_pass']}/{ft['production_game_pending']}/"
            f"{ft['production_game_fail']}/{ft['production_game_missing']} |"
        )

    lines.extend([
        "",
        "## Failed / Missing / Pending Cases",
        "",
        f"- **Failed cases (`{len(report['failed_cases'])}`):** "
        + (
            ", ".join(f"`{c['case']}` ({c['tier']}: {c['reason']})" for c in report["failed_cases"])
            if report["failed_cases"]
            else "none"
        ),
        f"- **Missing cases (`{len(report['missing_cases'])}`):** "
        + (", ".join(f"`{c}`" for c in report["missing_cases"]) if report["missing_cases"] else "none"),
        f"- **Pending `full_production_hook_game` cases (`{len(report['pending_cases'])}`):** "
        + (", ".join(f"`{c}`" for c in report["pending_cases"]) if report["pending_cases"] else "none"),
        "",
        "## Full 74-Variant Matrix",
        "",
        "| Family | Block | Primary PA Case | Canaries | Slots (Upg+H) | Data | `helper_unit` | `fixture_game` | `full_production_hook_game` | Fixed-Layout Notes |",
        "|---|---|---|---|---|---:|---|---|---|---|",
    ])
    for row in report["variants"]:
        canaries = ", ".join(f"`{c}`" for c in row["canary_cases"]) or "—"
        slot_desc = f"{row['menu_slots']} ({row['upgrade_prefix']}+{row['handler_slots']}"
        if row["transient_slots"]:
            slot_desc += f"+{row['transient_slots']}t"
        slot_desc += ")"
        lines.append(
            f"| `{row['family']}` | `{row['block']}` | `{row['primary_case']}` | {canaries} | "
            f"{slot_desc} | {row['expected_data_slots']} | "
            f"`{row['tiers']['helper_unit']['status']}` | "
            f"`{row['tiers']['fixture_game']['status']}` | "
            f"`{row['tiers']['full_production_hook_game']['status']}` | "
            f"{row['fixed_layout_notes']} |"
        )
    lines.append("")
    return "\n".join(lines)


def load_evidence_file(path: Path) -> dict[str, ProductionGameEvidence]:
    raw = json.loads(path.read_text(encoding="utf-8"))
    if isinstance(raw, dict) and "cases" in raw:
        items = raw["cases"]
    elif isinstance(raw, list):
        items = raw
    elif isinstance(raw, dict):
        items = [{"case_name": k, **v} for k, v in raw.items()]
    else:
        raise ValueError(f"unsupported evidence format in {path}")
    result: dict[str, ProductionGameEvidence] = {}
    for entry in items:
        ev = ProductionGameEvidence.from_dict(entry)
        result[ev.case_name] = ev
    return result


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="Validate all 74 variants, shipped menus, discovery, and package staging.",
    )
    parser.add_argument(
        "--report",
        type=Path,
        default=None,
        help="Write deterministic report (JSON by default, or Markdown if path ends with .md).",
    )
    parser.add_argument(
        "--markdown",
        type=Path,
        default=None,
        help="Additionally write the deterministic Markdown report to this path.",
    )
    parser.add_argument(
        "--evidence",
        type=Path,
        default=None,
        help="Optional JSON file with recorded full_production_hook_game run evidence.",
    )
    parser.add_argument(
        "--java-src",
        type=Path,
        default=None,
        help="Optional path to mekanism-src checkout to cross-check Java oracle anchors.",
    )
    parser.add_argument(
        "--verify-staging",
        action="store_true",
        help="Verify runner_source.stage_packages byte-identity for every family case.",
    )
    parser.add_argument(
        "--require-production-game",
        action="store_true",
        help="Exit non-zero unless all 74 variants pass full_production_hook_game.",
    )
    parser.add_argument("--port-sha", default=None)
    parser.add_argument("--sunrise-sha", default=None)
    parser.add_argument("--java-sha", default=None)
    args = parser.parse_args(argv)

    evidence = load_evidence_file(args.evidence) if args.evidence else None
    report = build_matrix_report(
        evidence_by_case=evidence,
        verify_staging=args.verify_staging or args.check,
        port_sha=args.port_sha,
        sunrise_sha=args.sunrise_sha,
        java_sha=args.java_sha,
        java_src=args.java_src,
    )

    if args.report is not None:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        if args.report.suffix.lower() == ".md":
            args.report.write_text(render_markdown(report), encoding="utf-8")
        else:
            args.report.write_text(serialize_report_json(report), encoding="utf-8")

    if args.markdown is not None:
        args.markdown.parent.mkdir(parents=True, exist_ok=True)
        args.markdown.write_text(render_markdown(report), encoding="utf-8")

    totals = report["totals"]
    tiers = totals["tiers"]
    print(
        f"P82 matrix: {totals['expected_variants']} variants "
        f"(menus={totals['shipped_menus_ok']}/{totals['expected_variants']}, "
        f"cases={totals['discovered_cases_ok']}/{totals['expected_variants']}, "
        f"helper_unit={tiers['helper_unit']['pass']} pass/{tiers['helper_unit']['fail']} fail/"
        f"{tiers['helper_unit']['missing']} missing, "
        f"fixture_game={tiers['fixture_game']['pass']} pass/"
        f"{tiers['fixture_game']['not_applicable']} n/a, "
        f"full_production_hook_game={tiers['full_production_hook_game']['pass']} pass/"
        f"{tiers['full_production_hook_game']['pending']} pending/"
        f"{tiers['full_production_hook_game']['fail']} fail/"
        f"{tiers['full_production_hook_game']['missing']} missing)"
    )

    if args.check:
        if report["java_source_check"]["checked"] and not report["java_source_check"]["ok"]:
            print(f"Java oracle check failed: {report['java_source_check']['errors']}", file=sys.stderr)
            return 1
        if report["missing_cases"] or report["failed_cases"]:
            if report["missing_cases"]:
                print(f"Missing cases: {report['missing_cases']}", file=sys.stderr)
            if report["failed_cases"]:
                print(f"Failed cases: {report['failed_cases']}", file=sys.stderr)
            return 1
        if totals["shipped_menus_ok"] != totals["expected_variants"]:
            return 1
        if totals["discovered_cases_ok"] != totals["expected_variants"]:
            return 1

    if args.require_production_game:
        if tiers["full_production_hook_game"]["pass"] != totals["expected_variants"]:
            print(
                f"Production game gate incomplete: {len(report['pending_cases'])} pending, "
                f"{len(report['failed_cases'])} failed, {len(report['missing_cases'])} missing",
                file=sys.stderr,
            )
            return 1

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
