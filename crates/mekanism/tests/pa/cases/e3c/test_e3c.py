"""E3c's sandbox vectors: the case table against Java's handler order, side configs and shipped menus.

Runs without a game, a Java checkout or prepared resources. Every expected value is derived from
Java (`mekanism-src@ae01d09a2753`), never from the Rust or case table under test:

* `TileEntityElectricPump.java:83-85,123-127,136-141,427-433` (`MekanismBlocks.java:428`):
  0 fluid drain (28,20) TOP, 1 output (28,51) BOTTOM, 2 charging (143,35) BACK;
  0 chemical tanks, 1 fluid tank (10 000); `BASE_TICKS_REQUIRED = 19`.
* `TileEntityRotaryCondensentrator.java:89-90,132,161-202,236-245,299-303` (`MekanismBlocks.java:454`):
  0 gas rotary (5,25) INPUT, 1 gas output (5,56), 2 fluid rotary (155,25) INPUT,
  3 fluid output (155,56), 4 charging (155,5); 1 chemical tank (10 000), 1 fluid tank (10 000);
  `AttachedSideConfig.ROTARY` (`MACHINE` with `alwaysAllow = true`, inputs=[0,2], outputs=[1,3],
  energy=[4]).
* `TileEntityElectrolyticSeparator.java:99-101,149-156,188-219` (`MekanismBlocks.java:532`):
  0 fluid fill (26,35) INPUT, 1 left gas drain (59,52), 2 right gas drain (101,52),
  3 charging (143,35); 2 chemical tanks (2 400 each), 1 fluid tank (24 000);
  `AttachedSideConfig.SEPARATOR` (`TWO_OUTPUT_ITEM`: front=[0], left=[1], right=[2], back=[3]).
* `TileEntityPressurizedReactionChamber.java:86-88,125,147-182` (`MekanismBlocks.java:556`):
  0 item input (54,40), 1 item output (116,40), 2 charging (141,22);
  2 chemical tanks (10 000 each), 1 fluid tank (10 000); `AttachedSideConfig.REACTION` (`MACHINE`,
  `alwaysAllow = false`).
* `TileEntityFluidicPlenisher.java:70-71,102-121` (`MekanismBlocks.java:697`):
  0 fluid fill (28,20) TOP, 1 output (28,51) BOTTOM, 2 charging (143,35) BACK;
  0 chemical tanks, 1 fluid tank (10 000); `BASE_TICKS_REQUIRED = 20`.
* `TileEntitySolarNeutronActivator.java:70,100-102,117-136` (`MekanismBlocks.java:741`):
  0 gas fill (5,56), 1 gas drain (155,56), no charging slot; 2 chemical tanks (10 000 each),
  0 fluid tanks; `AttachedSideConfig.SNA` (`without(OUT_NO_EJECT, TOP)`: front/left/back/bottom=[0]
  insert-only, right=[1] extract-only, top=closed).
* `TileEntityAntiprotonicNucleosynthesizer.java:80-81,115,138-162` (`MekanismBlocks.java:813`):
  0 gas container (6,69) BEFORE 1 item input (26,40), 2 item output (152,40), 3 charging (173,69);
  1 chemical tank (10 000), 0 fluid tanks; `AttachedSideConfig.ADVANCED_MACHINE_INPUT_ONLY`
  (`EXTRA_MACHINE`: input=[1], output=[2], extra=[0], energy=[3]).
* `TileEntityDimensionalStabilizer.java:85-89` (`MekanismBlocks.java:901`):
  0 charging (143,35) BACK only; 0 chemical tanks, 0 fluid tanks; non-directional (`NORTH`).
"""
from copy import deepcopy
import json
from pathlib import Path
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
import zlib

PA = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PA))

from region import Number, block_entity, handler, upgrade, verify_storage  # noqa: E402
from runner_source import MODS, discover, installed, stage_packages  # noqa: E402

# (kind, role, gui x, gui y) per handler index, in Java `getInitialInventory` order.
# `role` is "result" for `OutputInventorySlot`, "input" for container slots marked
# `ContainerSlotType.INPUT` that map to Sunrise menu `inputs`, "energy" for `EnergyInventorySlot`,
# or "slot" otherwise.
JAVA_HANDLERS = {
    "mekanism:electric_pump": [
        ("fluid", "slot", 28, 20),
        ("item", "result", 28, 51),
        ("energy", "energy", 143, 35),
    ],
    "mekanism:rotary_condensentrator": [
        ("chemical", "input", 5, 25),
        ("item", "result", 5, 56),
        ("fluid", "input", 155, 25),
        ("item", "result", 155, 56),
        ("energy", "energy", 155, 5),
    ],
    "mekanism:electrolytic_separator": [
        ("fluid", "input", 26, 35),
        ("chemical", "slot", 59, 52),
        ("chemical", "slot", 101, 52),
        ("energy", "energy", 143, 35),
    ],
    "mekanism:pressurized_reaction_chamber": [
        ("item", "slot", 54, 40),
        ("item", "result", 116, 40),
        ("energy", "energy", 141, 22),
    ],
    "mekanism:fluidic_plenisher": [
        ("fluid", "slot", 28, 20),
        ("item", "result", 28, 51),
        ("energy", "energy", 143, 35),
    ],
    "mekanism:solar_neutron_activator": [
        ("chemical", "slot", 5, 56),
        ("chemical", "slot", 155, 56),
    ],
    "mekanism:antiprotonic_nucleosynthesizer": [
        ("chemical", "slot", 6, 69),
        ("item", "slot", 26, 40),
        ("item", "result", 152, 40),
        ("energy", "energy", 173, 69),
    ],
    "mekanism:dimensional_stabilizer": [
        ("energy", "energy", 143, 35),
    ],
}

# (chemical_tank_capacities, fluid_tank_capacities) in `getInitialChemicalTanks` /
# `getInitialFluidTanks` order (`mekanism-src@ae01d09a2753`).
JAVA_TANKS = {
    "mekanism:electric_pump": ((), (10_000,)),
    "mekanism:rotary_condensentrator": ((10_000,), (10_000,)),
    "mekanism:electrolytic_separator": ((2_400, 2_400), (24_000,)),
    "mekanism:pressurized_reaction_chamber": ((10_000, 10_000), (10_000,)),
    "mekanism:fluidic_plenisher": ((), (10_000,)),
    "mekanism:solar_neutron_activator": ((10_000, 10_000), ()),
    "mekanism:antiprotonic_nucleosynthesizer": ((10_000,), ()),
    "mekanism:dimensional_stabilizer": ((), ()),
}

# Shipped `data_slots` width matching each machine's `addContainerTrackers`.
JAVA_DATA_SLOTS = {
    "mekanism:electric_pump": 15,
    "mekanism:rotary_condensentrator": 24,
    "mekanism:electrolytic_separator": 27,
    "mekanism:pressurized_reaction_chamber": 25,
    "mekanism:fluidic_plenisher": 16,
    "mekanism:solar_neutron_activator": 19,
    "mekanism:antiprotonic_nucleosynthesizer": 20,
    "mekanism:dimensional_stabilizer": 37,
}

# Java default item side config: `(front, left, right, back, top, bottom)` as
# `(handler_indices, can_insert, can_extract)` from `AttachedSideConfig.java` and each tile's
# `getInitialInventory` / `TileComponentConfig`.
JAVA_ITEM_FACES = {
    "mekanism:electric_pump": {
        "front": ((), False, False),
        "left": ((), False, False),
        "right": ((), False, False),
        "back": ((2,), True, True),
        "top": ((0,), True, True),
        "bottom": ((1,), False, True),
    },
    "mekanism:rotary_condensentrator": {
        "front": ((0, 2), True, True),
        "left": ((0, 2), True, True),
        "right": ((1, 3), True, True),
        "back": ((4,), True, True),
        "top": ((0, 2), True, True),
        "bottom": ((0, 2), True, True),
    },
    "mekanism:electrolytic_separator": {
        "front": ((0,), True, True),
        "left": ((1,), True, True),
        "right": ((2,), True, True),
        "back": ((3,), True, True),
        "top": ((), False, False),
        "bottom": ((), False, False),
    },
    "mekanism:pressurized_reaction_chamber": {
        "front": ((0,), True, False),
        "left": ((0,), True, False),
        "right": ((1,), False, True),
        "back": ((2,), True, True),
        "top": ((0,), True, False),
        "bottom": ((0,), True, False),
    },
    "mekanism:fluidic_plenisher": {
        "front": ((), False, False),
        "left": ((), False, False),
        "right": ((), False, False),
        "back": ((2,), True, True),
        "top": ((0,), True, True),
        "bottom": ((1,), False, True),
    },
    # `AttachedSideConfig.SNA`: `without(OUT_NO_EJECT, TOP)` (`AttachedSideConfig.java:151-156,239`).
    "mekanism:solar_neutron_activator": {
        "front": ((0,), True, False),
        "left": ((0,), True, False),
        "right": ((1,), False, True),
        "back": ((0,), True, False),
        "top": ((), False, False),
        "bottom": ((0,), True, False),
    },
    "mekanism:antiprotonic_nucleosynthesizer": {
        "front": ((1,), True, False),
        "left": ((1,), True, False),
        "right": ((2,), False, True),
        "back": ((3,), True, True),
        "top": ((1,), True, False),
        "bottom": ((0,), True, True),
    },
    "mekanism:dimensional_stabilizer": {
        "front": ((), False, False),
        "left": ((), False, False),
        "right": ((), False, False),
        "back": ((0,), True, True),
        "top": ((), False, False),
        "bottom": ((), False, False),
    },
}

VARIANTS = {f"e3c-{block.split(':')[1]}": block for block in JAVA_HANDLERS}
MENUS = PA.parents[1] / "data" / "mekanism" / "sunrise" / "menu"


def e3c_cases():
    return {name: case for name, (case, _) in discover().items() if name.startswith("e3c-")}


def indices(rows):
    return sorted(row["Slot"].value for row in rows)


def _nbt_string(value):
    data = value.encode()
    return struct.pack(">H", len(data)) + data


def _nbt_field(kind, name, data):
    return bytes([kind]) + _nbt_string(name) + data


def _nbt_compound(*fields):
    return b"".join(fields) + b"\0"


def _nbt_value(value):
    if isinstance(value, Number):
        kinds = {"b": 1, "h": 2, "i": 3, "q": 4, "f": 5, "d": 6}
        return kinds[value.kind], struct.pack(">" + value.kind, value.value)
    if isinstance(value, str):
        return 8, _nbt_string(value)
    if isinstance(value, dict):
        fields = []
        for k, v in value.items():
            kind, payload = _nbt_value(v)
            fields.append(_nbt_field(kind, k, payload))
        return 10, _nbt_compound(*fields)
    raise TypeError(f"unsupported synthetic NBT value: {value!r}")


def _nbt_int(key, value):
    return _nbt_field(3, key, struct.pack(">i", value))


def _nbt_list(key, rows):
    return _nbt_field(9, key, struct.pack(">Bi", 10, len(rows)) + b"".join(rows))


def _encode_components(patch):
    if patch is None:
        return b""
    kind, payload = _nbt_value(patch)
    assert kind == 10
    return _nbt_field(10, "components", payload)


def write_synthetic_region(directory, pos, block, items_rows, upgrade_rows, extra_fields=()):
    """Write a single-chunk Anvil region at negative chunk coordinates independently of the game."""
    x, y, z = pos
    cx, cz = x // 16, z // 16
    encoded_items = []
    for row in items_rows:
        slot, item_id, count = row[:3]
        patch = row[3] if len(row) > 3 else None
        encoded_items.append(
            _nbt_compound(
                _nbt_field(1, "Slot", bytes([slot])),
                _nbt_int("count", count),
                _nbt_field(8, "id", _nbt_string(item_id)),
                _encode_components(patch),
            )
        )
    encoded_upgrades = []
    for row in upgrade_rows:
        slot, item_id, amount = row[:3]
        patch = row[3] if len(row) > 3 else None
        encoded_upgrades.append(
            _nbt_compound(
                _nbt_field(1, "container", bytes([slot])),
                _nbt_field(
                    10,
                    "stored",
                    _nbt_compound(
                        _nbt_field(
                            10,
                            "type",
                            _nbt_compound(
                                _nbt_field(8, "id", _nbt_string(item_id)),
                                _nbt_int("count", 1),
                                _encode_components(patch),
                            ),
                        ),
                        _nbt_field(4, "amount", struct.pack(">q", amount)),
                    ),
                ),
            )
        )
    encoded_extras = []
    for key, val in extra_fields:
        kind, payload = _nbt_value(val)
        encoded_extras.append(_nbt_field(kind, key, payload))
    be = _nbt_compound(
        _nbt_int("x", x),
        _nbt_int("y", y),
        _nbt_int("z", z),
        _nbt_field(8, "id", _nbt_string(block)),
        _nbt_list("Items", encoded_items),
        _nbt_field(10, "component_upgrade", _nbt_compound(_nbt_list("items", encoded_upgrades))),
        *encoded_extras,
    )
    root = _nbt_compound(
        _nbt_int("xPos", cx),
        _nbt_int("zPos", cz),
        _nbt_list("block_entities", [be]),
    )
    payload = zlib.compress(b"\x0a\0\0" + root)
    sectors = bytearray(3 * 4096)
    offset = 4 * (cx % 32 + 32 * (cz % 32))
    sectors[offset:offset + 4] = b"\0\0\2\1"
    struct.pack_into(">IB", sectors, 8192, len(payload) + 1, 2)
    sectors[8197:8197 + len(payload)] = payload
    (directory / f"r.{cx // 32}.{cz // 32}.mca").write_bytes(sectors)


class E3cCases(unittest.TestCase):
    def test_the_table_is_both_canaries_plus_all_eight_e3c_variants_and_run_py_lists_them(self):
        cases = e3c_cases()
        self.assertEqual(len(VARIANTS), 8)
        expected_names = sorted(["e3c-pump", "e3c-rotary", *VARIANTS])
        self.assertEqual(sorted(cases), expected_names)
        self.assertEqual({cases[name].block for name in VARIANTS}, set(JAVA_HANDLERS))
        self.assertEqual(cases["e3c-pump"].block, "mekanism:electric_pump")
        self.assertEqual(cases["e3c-rotary"].block, "mekanism:rotary_condensentrator")

        listed = subprocess.run(
            [sys.executable, "-B", str(PA / "run.py"), "--list"],
            check=True,
            text=True,
            stdout=subprocess.PIPE,
        ).stdout.splitlines()
        for name in expected_names:
            self.assertIn(name, listed, f"run.py --list missing {name}")

    def test_pump_canary_contract_maps_menu_three_to_output_handler_one_and_upgrade_index_one(self):
        case = e3c_cases()["e3c-pump"]
        self.assertGreaterEqual(case.ticks, 100)
        self.assertIsNotNone(case.after_open)
        # `TileEntityElectricPump.java:136-141`: handler 0 is fluid drain (28,20), handler 1 is
        # `outputSlot` (28,51), handler 2 is charging (143,35).
        pump_java = JAVA_HANDLERS["mekanism:electric_pump"]
        self.assertEqual(pump_java[0], ("fluid", "slot", 28, 20))
        self.assertEqual(pump_java[1], ("item", "result", 28, 51))
        self.assertEqual(pump_java[2], ("energy", "energy", 143, 35))
        self.assertEqual(case.handlers, (handler(1, "minecraft:water_bucket", 1),))
        self.assertEqual(case.upgrades, (upgrade(1, "minecraft:iron_ingot", 3),))
        menu = json.loads((MENUS / "electric_pump.json").read_text())
        self.assertEqual(menu["slots"], 5)
        self.assertEqual(menu["block_slots"], [None, None, 0, 1, 2])
        self.assertEqual(menu["block_slots"][3], 1)
        self.assertIsNone(menu["block_slots"][1])
        self.assertEqual(menu["results"], [1, 3])

    def test_rotary_canary_contract_has_occupied_outputs_1_and_3_upgrade_1_and_component_patches(self):
        case = e3c_cases()["e3c-rotary"]
        self.assertGreaterEqual(case.ticks, 100)
        # `TileEntityRotaryCondensentrator.java:192-201`:
        # 0 gasInputSlot (5,25), 1 gasOutputSlot (5,56), 2 fluidInputSlot (155,25),
        # 3 fluidOutputSlot (155,56), 4 energySlot (155,5).
        rotary_java = JAVA_HANDLERS["mekanism:rotary_condensentrator"]
        self.assertEqual(rotary_java[1], ("item", "result", 5, 56))
        self.assertEqual(rotary_java[3], ("item", "result", 155, 56))
        self.assertEqual([row["Slot"].value for row in case.handlers], [1, 3])
        self.assertIn("components", case.handlers[0])
        self.assertIn("components", case.handlers[1])
        self.assertNotEqual(case.handlers[0]["components"], case.handlers[1]["components"])
        # Independent upgrade output at component index 1, also carrying a component patch.
        self.assertEqual(len(case.upgrades), 1)
        self.assertEqual(case.upgrades[0]["container"], Number("b", 1))
        self.assertIn("components", case.upgrades[0]["stored"]["type"])
        menu = json.loads((MENUS / "rotary_condensentrator.json").read_text())
        self.assertEqual(menu["slots"], 7)
        self.assertEqual(menu["block_slots"], [None, None, 0, 1, 2, 3, 4])
        self.assertEqual(menu["block_slots"][3], 1)
        self.assertEqual(menu["block_slots"][5], 3)
        self.assertIsNone(menu["block_slots"][1])
        self.assertEqual(menu["results"], [1, 3, 5])
        self.assertEqual(menu["inputs"], [2, 4])

    def test_nucleosynthesizer_orders_gas_container_before_recipe_input_and_distinct_sentinels(self):
        # `TileEntityAntiprotonicNucleosynthesizer.java:151-161`:
        # 0 is `gasInputSlot` (6, 69), 1 is `inputSlot` (26, 40), 2 is `outputSlot` (152, 40).
        nucleo = JAVA_HANDLERS["mekanism:antiprotonic_nucleosynthesizer"]
        self.assertEqual(nucleo[0], ("chemical", "slot", 6, 69))
        self.assertEqual(nucleo[1], ("item", "slot", 26, 40))
        self.assertEqual(nucleo[2], ("item", "result", 152, 40))
        self.assertEqual(nucleo[3], ("energy", "energy", 173, 69))
        rows = e3c_cases()["e3c-antiprotonic_nucleosynthesizer"].handlers
        self.assertEqual([row["Slot"].value for row in rows], [0, 1, 2])
        self.assertNotEqual(rows[0]["id"], rows[1]["id"])
        self.assertNotEqual(rows[0]["count"], rows[1]["count"])

    def test_java_side_configs_and_tank_capacities_for_all_eight_e3c_machines(self):
        self.assertEqual(set(JAVA_ITEM_FACES), set(JAVA_HANDLERS))
        self.assertEqual(set(JAVA_TANKS), set(JAVA_HANDLERS))
        # Pump and Plenisher: TOP=[0], BOTTOM=[1] (extract-only), BACK=[2], flanks closed.
        for block in ("mekanism:electric_pump", "mekanism:fluidic_plenisher"):
            faces = JAVA_ITEM_FACES[block]
            self.assertEqual(faces["top"], ((0,), True, True), block)
            self.assertEqual(faces["bottom"], ((1,), False, True), block)
            self.assertEqual(faces["back"], ((2,), True, True), block)
            for closed in ("front", "left", "right"):
                self.assertEqual(faces[closed], ((), False, False), f"{block} {closed}")
            self.assertEqual(JAVA_TANKS[block], ((), (10_000,)), block)
        # Separator (`TWO_OUTPUT_ITEM`): front=[0], left=[1], right=[2], back=[3], top/bottom closed.
        sep = JAVA_ITEM_FACES["mekanism:electrolytic_separator"]
        self.assertEqual(sep["front"], ((0,), True, True))
        self.assertEqual(sep["left"], ((1,), True, True))
        self.assertEqual(sep["right"], ((2,), True, True))
        self.assertEqual(sep["back"], ((3,), True, True))
        self.assertEqual(sep["top"], ((), False, False))
        self.assertEqual(sep["bottom"], ((), False, False))
        self.assertEqual(JAVA_TANKS["mekanism:electrolytic_separator"], ((2_400, 2_400), (24_000,)))
        # Solar Neutron Activator (`AttachedSideConfig.SNA = without(OUT_NO_EJECT, TOP)`):
        # Back is INPUT ([0]), NOT ENERGY/CLOSED; Top is closed; Right is OUTPUT ([1]).
        sna = JAVA_ITEM_FACES["mekanism:solar_neutron_activator"]
        self.assertEqual(sna["back"], ((0,), True, False))
        self.assertEqual(sna["right"], ((1,), False, True))
        self.assertEqual(sna["top"], ((), False, False))
        # PRC: MACHINE without alwaysAllow; Nucleosynthesizer: EXTRA_MACHINE (bottom=[0], top=[1]).
        self.assertEqual(JAVA_ITEM_FACES["mekanism:pressurized_reaction_chamber"]["top"], ((0,), True, False))
        self.assertEqual(JAVA_ITEM_FACES["mekanism:pressurized_reaction_chamber"]["right"], ((1,), False, True))
        self.assertEqual(JAVA_ITEM_FACES["mekanism:antiprotonic_nucleosynthesizer"]["bottom"], ((0,), True, True))
        self.assertEqual(JAVA_ITEM_FACES["mekanism:antiprotonic_nucleosynthesizer"]["top"], ((1,), True, False))
        # Stabilizer: BACK=[0] only, zero tanks.
        self.assertEqual(JAVA_ITEM_FACES["mekanism:dimensional_stabilizer"]["back"], ((0,), True, True))
        self.assertEqual(JAVA_ITEM_FACES["mekanism:dimensional_stabilizer"]["top"], ((), False, False))
        self.assertEqual(JAVA_TANKS["mekanism:dimensional_stabilizer"], ((), ()))

    def test_each_variant_seeds_every_non_charging_handler_and_never_the_charging_slot(self):
        cases = e3c_cases()
        for name, block in VARIANTS.items():
            rows = cases[name].handlers
            java = JAVA_HANDLERS[block]
            self.assertEqual(
                indices(rows),
                [index for index, (kind, _, _, _) in enumerate(java) if kind != "energy"],
                f"{name}: seeded handlers",
            )
            for index in indices(rows):
                self.assertLess(index, len(java), f"{name}: handler {index} out of bounds")
                self.assertNotEqual(
                    java[index][0], "energy", f"{name}: handler {index} is the charging slot"
                )

    def test_all_eight_shipped_menus_match_java_width_mapping_results_inputs_and_data_slots(self):
        for block, java in JAVA_HANDLERS.items():
            name = block.split(":")[1]
            path = MENUS / f"{name}.json"
            self.assertTrue(path.is_file(), path)
            menu = json.loads(path.read_text())
            width = len(java)
            self.assertEqual(menu["slots"], width + 2, f"{name}: menu width")
            self.assertEqual(
                menu["block_slots"], [None, None, *range(width)], f"{name}: handler mapping"
            )
            self.assertEqual(menu["data_slots"], JAVA_DATA_SLOTS[block], f"{name}: data_slots")
            expected_results = [1] + [
                2 + index for index, (_, role, _, _) in enumerate(java) if role == "result"
            ]
            self.assertEqual(menu["results"], expected_results, f"{name}: result slots")
            expected_inputs = [
                2 + index for index, (_, role, _, _) in enumerate(java) if role == "input"
            ]
            if expected_inputs:
                self.assertEqual(menu.get("inputs"), expected_inputs, f"{name}: input slots")
            else:
                self.assertNotIn("inputs", menu, f"{name}: unexpected inputs list")

    def test_stage_packages_verifies_shipped_menu_for_all_ten_e3c_cases(self):
        cases = e3c_cases()
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for _, folder in MODS.values():
                for subdir in ("assets", "data"):
                    (root / folder / subdir).mkdir(parents=True)
            for name, case in cases.items():
                self.assertEqual(tuple(installed(case, name)), tuple(MODS))
                dest = root / f"stage-{name}"
                stage_packages(dest, root, name, case)
                menu_name = case.block.split(":")[1]
                shipped = MENUS / f"{menu_name}.json"
                staged = dest / "mekanism/data/mekanism/sunrise/menu" / f"{menu_name}.json"
                self.assertEqual(staged.read_bytes(), shipped.read_bytes(), name)

    def test_pump_rotary_and_nucleosynthesizer_negative_chunk_region_verification(self):
        cases = e3c_cases()
        with TemporaryDirectory() as tmp:
            region = Path(tmp)

            # 1. Electric Pump canary at negative chunk coordinates (-33, -1).
            pump_pos = (-513, 70, -3)
            pump_case = cases["e3c-pump"]
            write_synthetic_region(
                region,
                pump_pos,
                "mekanism:electric_pump",
                [(1, "minecraft:water_bucket", 1)],
                [(1, "minecraft:iron_ingot", 3)],
                extra_fields=[("progress", Number("i", 5))],
            )
            pump_be = block_entity(region, pump_pos, "mekanism:electric_pump")
            verify_storage(pump_be, pump_case.handlers, pump_case.upgrades)
            self.assertEqual(pump_be["progress"], Number("i", 5))
            # Writing the filled bucket to menu slot 3 instead of engine handler 1 must fail.
            wrong_slot = deepcopy(pump_be)
            wrong_slot["Items"][0]["Slot"] = Number("b", 3)
            with self.assertRaises(AssertionError):
                verify_storage(wrong_slot, pump_case.handlers, pump_case.upgrades)
            # Upgrade index 0 or uppercase `Items` under `component_upgrade` must fail.
            wrong_upgrade = deepcopy(pump_be)
            wrong_upgrade["component_upgrade"]["items"][0]["container"] = Number("b", 0)
            with self.assertRaises(AssertionError):
                verify_storage(wrong_upgrade, pump_case.handlers, pump_case.upgrades)
            wrong_case = deepcopy(pump_be)
            wrong_case["component_upgrade"]["Items"] = wrong_case["component_upgrade"].pop("items")
            with self.assertRaises(AssertionError):
                verify_storage(wrong_case, pump_case.handlers, pump_case.upgrades)

            # 2. Rotary Condensentrator canary at negative chunk coordinates (-2, -3) with
            #    occupied output indices 1 & 3, independent upgrade index 1, component patches,
            #    and saved `mode = Byte(1)`.
            rotary_pos = (-19, 64, -35)
            rotary_case = cases["e3c-rotary"]
            write_synthetic_region(
                region,
                rotary_pos,
                "mekanism:rotary_condensentrator",
                [
                    (1, "minecraft:iron_ingot", 2, rotary_case.handlers[0]["components"]),
                    (3, "minecraft:bucket", 2, rotary_case.handlers[1]["components"]),
                ],
                [
                    (
                        1,
                        "minecraft:iron_ingot",
                        3,
                        rotary_case.upgrades[0]["stored"]["type"]["components"],
                    )
                ],
                extra_fields=[("mode", Number("b", 1))],
            )
            rotary_be = block_entity(region, rotary_pos, "mekanism:rotary_condensentrator")
            verify_storage(rotary_be, rotary_case.handlers, rotary_case.upgrades)
            self.assertEqual(rotary_be["mode"], Number("b", 1))
            # Mutating NBT integer width inside handler 1's component patch must fail.
            wrong_width = deepcopy(rotary_be)
            wrong_width["Items"][0]["components"]["minecraft:custom_data"]["rev"] = Number("b", 1)
            with self.assertRaises(AssertionError):
                verify_storage(wrong_width, rotary_case.handlers, rotary_case.upgrades)
            # Dropping the upgrade output's component patch must fail.
            missing_upgrade_patch = deepcopy(rotary_be)
            del missing_upgrade_patch["component_upgrade"]["items"][0]["stored"]["type"]["components"]
            with self.assertRaises(AssertionError):
                verify_storage(missing_upgrade_patch, rotary_case.handlers, rotary_case.upgrades)
            # Swapping output indices 1 and 3 must fail.
            swapped_outputs = deepcopy(rotary_be)
            swapped_outputs["Items"][0]["Slot"], swapped_outputs["Items"][1]["Slot"] = (
                Number("b", 3),
                Number("b", 1),
            )
            with self.assertRaises(AssertionError):
                verify_storage(swapped_outputs, rotary_case.handlers, rotary_case.upgrades)

            # 3. Nucleosynthesizer: swapping gas container (0) and item input (1) must fail.
            nucleo_pos = (-65, 64, -17)
            nucleo_case = cases["e3c-antiprotonic_nucleosynthesizer"]
            write_synthetic_region(
                region,
                nucleo_pos,
                "mekanism:antiprotonic_nucleosynthesizer",
                [(0, "minecraft:coal", 1), (1, "minecraft:iron_ore", 2), (2, "minecraft:iron_ingot", 3)],
                [(0, "minecraft:iron_ingot", 2), (1, "minecraft:iron_ingot", 4)],
            )
            nucleo_be = block_entity(region, nucleo_pos, "mekanism:antiprotonic_nucleosynthesizer")
            verify_storage(nucleo_be, nucleo_case.handlers, nucleo_case.upgrades)
            swapped_nucleo = deepcopy(nucleo_be)
            swapped_nucleo["Items"][0]["Slot"], swapped_nucleo["Items"][1]["Slot"] = (
                Number("b", 1),
                Number("b", 0),
            )
            with self.assertRaises(AssertionError):
                verify_storage(swapped_nucleo, nucleo_case.handlers, nucleo_case.upgrades)


if __name__ == "__main__":
    unittest.main()
