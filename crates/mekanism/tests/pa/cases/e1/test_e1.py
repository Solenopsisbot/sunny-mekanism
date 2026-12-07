"""E1's sandbox vectors: the case table against Java's own handler order and the shipped menus.

Runs without a game, a Java checkout or prepared resources. The expected values are Java's
(`mekanism-src@ae01d09a2753`), not the case table's:

* `TileEntityElectricMachine.java:100-108`: input (64,17), output (116,35), charging (64,53).
* `TileEntityAdvancedElectricMachine.java:160-181`: input (64,17), chemical slot (64,53), output
  (116,35), charging (39,35).
* `TileEntityPrecisionSawmill.java:112-122`: input (56,17), output (116,35), secondary output
  (132,35), charging (56,53).
* `TileEntityCombiner.java:112-133`: main input (64,17), extra input (64,53), output (116,35),
  charging (39,35).
* `TileEntityMetallurgicInfuser.java:148-157`: infusion slot (17,35), input (51,43), output
  (109,43), charging (143,35).

The four vectors the package names are the rows below: the compressor's and combiner's second input
at handler 1, the sawmill's second result at handler 2, and the infuser's infusion slot at handler 0
with its item input behind it at 1.
"""
import json
from pathlib import Path
import sys
import unittest

PA = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(PA))

from region import handler, upgrade  # noqa: E402  (the runner's own region reader)
from runner_source import discover  # noqa: E402  (the runner's own case discovery)

# (kind, gui x, gui y) per handler index, `getInitialInventory`'s order.
JAVA = {
    "mekanism:enrichment_chamber": [
        ("item", 64, 17),
        ("item", 116, 35),
        ("energy", 64, 53),
    ],
    "mekanism:crusher": [
        ("item", 64, 17),
        ("item", 116, 35),
        ("energy", 64, 53),
    ],
    "mekanism:energized_smelter": [
        ("item", 64, 17),
        ("item", 116, 35),
        ("energy", 64, 53),
    ],
    "mekanism:osmium_compressor": [
        ("item", 64, 17),
        ("chemical", 64, 53),
        ("item", 116, 35),
        ("energy", 39, 35),
    ],
    "mekanism:precision_sawmill": [
        ("item", 56, 17),
        ("item", 116, 35),
        ("item", 132, 35),
        ("energy", 56, 53),
    ],
    "mekanism:combiner": [
        ("item", 64, 17),
        ("item", 64, 53),
        ("item", 116, 35),
        ("energy", 39, 35),
    ],
    "mekanism:metallurgic_infuser": [
        ("chemical", 17, 35),
        ("item", 51, 43),
        ("item", 109, 43),
        ("energy", 143, 35),
    ],
}

VARIANTS = {f"e1-{block.split(':')[1]}": block for block in JAVA}
MENUS = PA.parents[1] / "data" / "mekanism" / "sunrise" / "menu"


def e1_cases():
    return {name: case for name, (case, _) in discover().items() if name.startswith("e1-")}


def indices(rows):
    return sorted(row["Slot"].value for row in rows)


class E1Cases(unittest.TestCase):
    def test_the_table_is_the_clay_canary_plus_the_seven_layout_variants(self):
        cases = e1_cases()
        self.assertEqual(sorted(cases), sorted(["e1-clay", *VARIANTS]))
        self.assertEqual({cases[name].block for name in VARIANTS}, set(JAVA))
        self.assertEqual(cases["e1-clay"].block, "mekanism:enrichment_chamber")

    def test_the_canary_leaves_three_clay_balls_at_handler_one(self):
        case = e1_cases()["e1-clay"]
        # The operation's own deadline is what the runner's wait must cover: 200 ticks.
        self.assertGreaterEqual(case.ticks, 200)
        # The recipe table is republished between the open and the operation.
        self.assertIsNotNone(case.after_open)
        self.assertEqual(case.handlers, (handler(1, "minecraft:clay_ball", 3),))
        # `component_upgrade.items` keeps one row, the output at index 1 (`TileComponentUpgrade`).
        self.assertEqual(case.upgrades, (upgrade(1, "minecraft:iron_ingot", 3),))

    def test_each_variant_seeds_one_row_per_item_handler_and_never_the_charging_slot(self):
        for name, block in VARIANTS.items():
            rows = e1_cases()[name].handlers
            java = JAVA[block]
            # One row per handler Java fills or drains: everything but the charging slot.
            self.assertEqual(
                indices(rows),
                [index for index, (kind, _, _) in enumerate(java) if kind != "energy"],
                f"{name}: seeded handlers",
            )
            for index in indices(rows):
                self.assertLess(index, len(java), f"{name}: handler {index} is not Java's")
                self.assertNotEqual(
                    java[index][0], "energy", f"{name}: handler {index} is the charging slot"
                )

    def test_the_compressor_and_combiner_put_their_second_input_at_handler_one(self):
        cases = e1_cases()
        compressor = JAVA["mekanism:osmium_compressor"]
        self.assertEqual(compressor[1][0], "chemical")
        self.assertIn(1, indices(cases["e1-osmium_compressor"].handlers))
        combiner = JAVA["mekanism:combiner"]
        self.assertEqual(combiner[1][0], "item")
        self.assertIn(1, indices(cases["e1-combiner"].handlers))
        # Two different second inputs at the same index: one chemical, one an item.
        self.assertNotEqual(compressor[1][0], combiner[1][0])

    def test_the_sawmill_has_a_second_result_at_handler_two(self):
        java = JAVA["mekanism:precision_sawmill"]
        self.assertEqual([kind for kind, _, _ in java[1:3]], ["item", "item"])
        self.assertEqual(java[2][1:], (132, 35))
        self.assertIn(2, indices(e1_cases()["e1-precision_sawmill"].handlers))

    def test_the_infuser_takes_its_infusion_before_its_item_input(self):
        java = JAVA["mekanism:metallurgic_infuser"]
        self.assertEqual(java[0][0], "chemical")
        self.assertEqual(java[1][0], "item")
        rows = e1_cases()["e1-metallurgic_infuser"].handlers
        # The infusion slot (0) and the item input (1) are both seeded, in that order.
        self.assertEqual([row["Slot"].value for row in rows][:2], [0, 1])

    def test_every_shipped_menu_maps_handler_zero_to_its_third_slot(self):
        for block in JAVA:
            name = block.split(":")[1]
            path = MENUS / f"{name}.json"
            self.assertTrue(path.is_file(), path)
            menu = json.loads(path.read_text())
            width = len(JAVA[block])
            # `MekanismTileContainer.addSlots` puts the upgrade window first: menu slots 0 and 1
            # are its component rows, then one menu slot per handler.
            self.assertEqual(menu["slots"], width + 2, f"{name}: menu width")
            self.assertEqual(
                menu["block_slots"], [None, None, *range(width)], f"{name}: handler mapping"
            )


if __name__ == "__main__":
    unittest.main()