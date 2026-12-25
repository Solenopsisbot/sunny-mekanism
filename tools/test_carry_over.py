"""Exercise the 26.3 package builder with independent resource fixtures."""
import contextlib
import io
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch

if str(Path(__file__).resolve().parent) not in sys.path:
    sys.path.insert(0, str(Path(__file__).resolve().parent))

import carry_over


def inventory(*ids):
    """A registry inventory report whose item rows declare exactly `ids`."""
    return {"mekanism": {"item": {"java_registry": "present",
                                  "rows": [{"id": i, "declared": "ItemsEvent"} for i in ids]}}}


# MIT, Copyright (c) 2017-2025 Aidan C. Brady. Verbatim files at Mekanism
# ae01d09a2753, src/datagen/generated/mekanism/data/mekanism/{recipe,mekanism}.
CLAY = b'''{
  "type": "mekanism:enriching",
  "experience": 0.1,
  "input": {
    "count": 1,
    "ingredient": "minecraft:clay"
  },
  "output": {
    "count": 4,
    "id": "minecraft:clay_ball"
  }
}'''
WATER = b'''{
  "type": "mekanism:separating",
  "experience": 1.00000005E-4,
  "input": {
    "amount": 2,
    "ingredient": "#minecraft:water"
  },
  "output": {
    "left": {
      "amount": 2,
      "id": "mekanism:hydrogen"
    },
    "right": {
      "amount": 1,
      "id": "mekanism:oxygen"
    }
  }
}'''
HYDROGEN = b'''{
  "type": "mekanism:basic",
  "icon": "mekanism:mek_liquid/liquid",
  "tint": "#ffffffff"
}'''
OXYGEN = b'''{
  "type": "mekanism:basic",
  "icon": "mekanism:mek_liquid/liquid",
  "tint": "#ff6ce2ff"
}'''


class _CarryFixture(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.src = self.root / "upstream"
        self.out = self.root / "out"
        self.prepared = self.root / "prepared"
        self.inventory = self.write_inventory(self.root / "registry-inventory.json",
                                              "mekanism:clay_ball")
        self.core = self.src / "src/datagen/generated/mekanism"
        self.recipe = Path("data/mekanism/recipe")
        self.chemical = Path("data/mekanism/mekanism/chemical")

    @staticmethod
    def write_inventory(path, *ids):
        path.write_text(json.dumps(inventory(*ids)))
        return path

    def write(self, base, path, data):
        path = base / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data if isinstance(data, bytes) else json.dumps(data).encode())

    def package(self):
        with patch.multiple(carry_over, REPO=self.root, SRC=self.src, OUT=self.out,
                            PREPARED=self.prepared, CONVENTION_DATA=self.root / "conventions",
                            REGISTRY_INVENTORY=self.inventory), \
                contextlib.redirect_stdout(io.StringIO()):
            carry_over.Carry(False).run()
        return json.loads((self.out / "carry-report.json").read_bytes())["files"]


class PackageCarryTest(_CarryFixture):
    def test_required_addon_tag_layers_follow_their_packages(self):
        generators = "mekanism_generators"
        additions = "mekanism_additions"
        fixtures = [
            ("data_component_type", "config/clearable", ["mekanism:heat"],
             [(generators, ["mekanismgenerators:fission_logic"]),
              (additions, ["mekanismadditions:walkie_data"])]),
        ]
        for registry in ("block", "item"):
            fixtures.extend([
                (registry, "structures/common", ["mekanism:structural_glass"],
                 [(generators, ["mekanismgenerators:reactor_glass"])]),
                (registry, "structures", ["#mekanism:structures/tank", "#mekanism:structures/matrix"],
                 [(generators, ["#mekanismgenerators:structures/turbine",
                                "#mekanismgenerators:structures/reactors"])]),
            ])
        for registry, path, base, layers in fixtures:
            rel = f"data/mekanism/tags/{registry}/{path}.json"
            self.write(self.core, rel, {"values": base})
            for source, members in layers:
                root = self.core.parent / source.replace("_", "")
                self.write(root, rel, {"values": members})
        self.package()

        for registry, path, base, layers in fixtures:
            parent = self.out / "mekanism" / f"data/mekanism/tags/{registry}/{path}.json"
            result = json.loads(parent.read_bytes())["values"]
            self.assertEqual(result[:len(base)], base)
            self.assertEqual(len(result), len(base) + len(layers))
            for ref, (module, expected) in zip(result[len(base):], layers):
                self.assertTrue(ref.startswith("#c:"))
                shared = f"data/c/tags/{registry}/{ref[3:]}.json"
                self.assertEqual(json.loads((self.out / "mekanism" / shared).read_bytes()),
                                 {"values": []})
                self.assertEqual(json.loads((self.out / module / shared).read_bytes()),
                                 {"values": expected})

    def test_addon_tag_replacement_cannot_be_moved_into_a_nested_tag(self):
        self.write(self.core.parent / "mekanismgenerators", "data/mekanism/tags/block/structures.json",
                   {"replace": True, "values": []})
        with self.assertRaisesRegex(ValueError, "expected an additive tag layer"):
            self.package()

    def test_miner_holidays_preserve_rotation_and_require_every_model(self):
        path = "assets/mekanism/blockstates/digital_miner.json"
        offline = {"model": "minecraft:block/stone", "y": 90}
        self.write(self.core, path, {"variants": {
            "active=false,facing=east": offline,
            "active=true,facing=east": {
                "type": "mekanism:holiday_selector", "model": "minecraft:block/dirt", "y": 90,
                "holidays": {"May4": "mekanism:block/may", "AprilFools": "minecraft:block/sand"},
            },
        }})
        self.package()
        self.assertTrue((self.out / "mekanism/needs_code" / path).exists())
        self.write(self.core, "assets/mekanism/models/block/may.json", {"parent": "minecraft:block/block"})
        self.package()
        variants = json.loads((self.out / "mekanism" / path).read_bytes())["variants"]
        self.assertEqual(variants["active=false,facing=east"], offline)
        self.assertEqual(variants["active=true,facing=east"], {"sunrise:select": {
            "property": "mekanism:holiday_selector",
            "cases": [{"when": "May4", "apply": {"model": "mekanism:block/may", "y": 90}},
                      {"when": "AprilFools", "apply": {"model": "minecraft:block/sand", "y": 90}}],
            "fallback": {"model": "minecraft:block/dirt", "y": 90},
        }})

    def test_trimmed_armor_preserves_untrimmed_base_and_resolves_palette_swaps(self):
        tools = self.src / "src/datagen/generated/mekanismtools"
        item = "assets/mekanismtools/items/bronze_boots.json"
        base = {"type": "minecraft:model", "model": "mekanismtools:item/bronze_boots"}
        trim = "minecraft:trims/items/boots_trim"
        self.write(tools, item, {"model": {
            "type": "neoforge:trimmed_armor", "base_model": base, "base_trim_texture": trim,
            "palette_replacement": {"target": "mekanism:trim/bronze",
                                    "replacement": "mekanism:trim/bronze_lighter"}}})
        self.write(tools, "assets/mekanismtools/models/item/bronze_boots.json", {
            "parent": "minecraft:item/generated", "textures": {"layer0": "mekanismtools:item/boots"}})
        self.write(tools, "assets/mekanismtools/textures/item/boots.png", b"boots")
        self.write(self.core, "data/mekanism/trim_material/bronze.json",
                   {"palette_id": "mekanism:trim/bronze"})
        self.write(self.prepared, "data/minecraft/trim_material/gold.json",
                   {"palette_id": "minecraft:trim/gold"})
        atlas = "assets/minecraft/atlases/items.json"
        self.write(self.prepared, atlas, {"sources": [{
            "type": "minecraft:paletted_permutations", "palette_key": "minecraft:trim_base",
            "textures": [trim], "permutations": {"gold": "minecraft:trim/gold"}}]})
        for path in ("palettes/trim_base", "palettes/trim/gold", "trims/items/boots_trim"):
            self.write(self.prepared, f"assets/minecraft/textures/{path}.png", b"texture")
        self.package()
        out = self.out / "mekanism_tools"
        self.assertTrue((out / "needs_code" / item).is_file())
        self.assertFalse((out / atlas).exists())
        self.write(self.core, "assets/mekanism/textures/palettes/trim/bronze_lighter.png", b"lighter")
        self.package()
        select = json.loads((out / item).read_bytes())["model"]
        self.assertEqual(select["property"], "minecraft:trim_material")
        self.assertEqual(select["fallback"], base)
        overlays = {}
        for case in select["cases"]:
            path = case["model"]["model"].split(":")[1]
            model = json.loads((out / f"assets/mekanismtools/models/{path}.json").read_bytes())
            self.assertEqual(model["parent"], base["model"])
            overlays[case["when"]] = model["textures"]["layer1"]
        source, = json.loads((out / atlas).read_bytes())["sources"]
        self.assertEqual(source["textures"], [trim])
        suffix, = source["permutations"]
        self.assertEqual(source["permutations"][suffix], "mekanism:trim/bronze_lighter")
        self.assertEqual(overlays, {"minecraft:gold": trim + "_gold", "mekanism:bronze": trim + "_" + suffix})

    def test_component_models_keep_branches_and_use_native_properties(self):
        base = {"type": "minecraft:model", "model": "minecraft:item/stick"}
        alt = {"type": "minecraft:model", "model": "minecraft:item/apple"}
        box = {"type": "minecraft:condition", "on_true": alt, "on_false": base}
        tool = {"type": "minecraft:select", "cases": [{"when": "rotate", "model": alt}],
                "fallback": base}
        items = Path("assets/mekanism/items")
        self.write(self.core, items / "cardboard_box.json", {"model": {
            **box, "property": "minecraft:has_component", "component": "mekanism:block_data",
            "ignore_default": True}})
        self.write(self.core, items / "configurator.json", {"model": {
            **tool, "property": "minecraft:component", "component": "mekanism:configurator_mode"}})
        radio = {"type": "minecraft:select", "fallback": base, "cases": [
            {"when": {"channel": 9, "running": True}, "model": alt}]}
        radio_path = Path("assets/mekanismadditions/items/walkie_talkie.json")
        self.write(self.core.parent / "mekanismadditions", radio_path, {"model": {
            **radio, "property": "minecraft:component", "component": "mekanismadditions:walkie_data"}})
        self.package()
        shipped = self.out / "mekanism" / items
        self.assertEqual(json.loads((shipped / "cardboard_box.json").read_bytes()),
                         {"model": {**box, "property": "mekanism:box_has_contents"}})
        self.assertEqual(json.loads((shipped / "configurator.json").read_bytes()),
                         {"model": {**tool, "property": "mekanism:configurator_mode"}})
        self.assertEqual(json.loads((self.out / "mekanism_additions" / radio_path).read_bytes()),
                         {"model": {**radio, "property": "mekanismadditions:walkie_data"}})

    def test_clay_and_separator_ship_with_exact_resources(self):
        # The use of #minecraft:water (fluid) and both output ids comes from
        # recipe/separator/water.json:4-17, independent of the Python classifier.
        self.write(self.core, self.recipe / "enriching/clay_ball.json", CLAY)
        self.write(self.core, self.recipe / "separator/water.json", WATER)
        self.write(self.core, self.chemical / "hydrogen.json", HYDROGEN)
        self.write(self.core, self.chemical / "oxygen.json", OXYGEN)
        self.write(self.prepared, "data/minecraft/tags/fluid/water.json",
                   {"values": ["minecraft:water", "minecraft:flowing_water"]})
        (self.prepared / "data/minecraft/tags/item").mkdir()
        self.package()
        package = self.out / "mekanism"
        self.assertEqual((package / self.recipe / "enriching/clay_ball.json").read_bytes(), CLAY)
        self.assertEqual((package / self.recipe / "separator/water.json").read_bytes(), WATER)
        self.assertEqual((package / self.chemical / "hydrogen.json").read_bytes(), HYDROGEN)
        self.assertEqual((package / self.chemical / "oxygen.json").read_bytes(), OXYGEN)

    def test_cooking_providers_require_complete_typed_dependencies(self):
        # MekanismContextIntProviders.java:14–16 and the generated
        # context_int_provider/cooking/time_charcoal_block.json at ae01d09a2753.
        folder = Path("data/mekanism/context_int_provider/cooking")
        fuel = {"type": "minecraft:div", "left": 16000, "right": {
            "type": "minecraft:conditional", "condition": "minecraft:block/fast_cooking",
            "on_false": "minecraft:cooking/normal_burn_time_reduction_factor",
            "on_true": "minecraft:cooking/fast_burn_time_reduction_factor",
        }}
        for factor in ("normal", "fast"):
            self.write(self.prepared, f"data/minecraft/context_int_provider/cooking/{factor}_burn_time_reduction_factor.json", 1)
        self.write(self.prepared, "data/minecraft/predicate/block/fast_cooking.json", {})

        def reference(name):
            return {"type": "minecraft:abs", "input": name}

        for name, value in {
            "a": reference("mekanism:cooking/b"), "b": reference("mekanism:cooking/fuel"),
            "fuel": fuel, "unknown": reference("minecraft:cooking/absent"),
            "wrong_registry": reference("minecraft:block/fast_cooking"),
            "unknown_type": {"type": "minecraft:div", "left": 4, "right": {"type": "addon:scale"}},
            "rejected": reference("mekanism:cooking/unknown_type"),
            "cycle": reference("mekanism:cooking/cycle"),
        }.items():
            self.write(self.core, folder / (name + ".json"), value)
        rows = {r["path"]: r for r in self.package()}
        for name in ("fuel", "a", "b"):
            rel = folder / (name + ".json")
            self.assertEqual((self.out / "mekanism" / rel).read_bytes(), (self.core / rel).read_bytes())
        for name, reason in [
            ("unknown", "context_int_provider `minecraft:cooking/absent`"),
            ("wrong_registry", "context_int_provider `minecraft:block/fast_cooking`"),
            ("unknown_type", "unsupported context_int_provider type `addon:scale`"),
            ("rejected", "context_int_provider `mekanism:cooking/unknown_type`"),
            ("cycle", "context_int_provider `mekanism:cooking/cycle`"),
        ]:
            rel = folder / (name + ".json")
            self.assertFalse((self.out / "mekanism" / rel).exists())
            self.assertEqual(rows[str(rel)]["status"], "needs_code")
            self.assertIn(reason, rows[str(rel)]["reason"])

    def test_dependencies_must_resolve_in_their_own_registry(self):
        self.write(self.core, self.recipe / "water.json", WATER)
        self.write(self.core, self.chemical / "hydrogen.json", HYDROGEN)
        # Same paths, wrong registries. Also reject a chemical whose codec is absent.
        self.write(self.core, "data/minecraft/tags/item/water.json", {"values": ["minecraft:clay"]})
        (self.prepared / "data/minecraft/tags/fluid").mkdir(parents=True)
        self.write(self.core, self.chemical / "oxygen.json", {"type": "addon:gas"})
        recipe = {"type": "mekanism:injecting",
                  "chemical_input": {"amount": 1, "ingredient": "#mekanism:water_vapor"},
                  "item_input": {"count": 1, "ingredient": "#c:bricks/normal"},
                  "output": {"id": "minecraft:clay_ball"}}
        self.write(self.core, self.recipe / "clay.json", recipe)
        self.write(self.core, "data/mekanism/tags/mekanism/chemical/water_vapor.json",
                   {"values": ["mekanism:steam"]})
        self.write(self.core, self.chemical / "steam.json", HYDROGEN)
        self.write(self.core, "data/c/tags/block/bricks/normal.json", {"values": ["minecraft:bricks"]})
        rows = self.package()
        held = {row["path"]: row["reason"] for row in rows if row["status"] == "needs_code"}
        self.assertIn("undefined fluid tag #minecraft:water", held[str(self.recipe / "water.json")])
        self.assertIn("undefined chemical mekanism:oxygen", held[str(self.recipe / "water.json")])
        self.assertEqual(held[str(self.recipe / "clay.json")], "undefined item tag #c:bricks/normal")
        self.write(self.core, "data/c/tags/item/bricks/normal.json", {"values": ["minecraft:bricks"]})
        self.package()
        package = self.out / "mekanism"
        self.assertTrue((package / self.recipe / "clay.json").is_file())
        self.assertFalse((package / self.recipe / "water.json").exists())
        (self.core / self.chemical / "steam.json").unlink()
        rows = self.package()
        self.assertFalse((package / self.recipe / "clay.json").exists())
        reason = next(row["reason"] for row in rows if row["path"] == str(self.recipe / "clay.json"))
        self.assertIn("undefined chemical tag #mekanism:water_vapor", reason)

    def test_installed_crafting_kinds_ship_and_the_two_held_ones_name_why(self):
        # MekanismRecipeSerializersInternal.java:125-128 and ToolsRecipeSerializers.java:18: five
        # crafting serializers. `crafting::register` installs four, the Tools module the fifth; the
        # files at data/mekanism/recipe/{mek_data,bin_extract,bin_insert,clear_configuration}.json:1
        # hold only the type. A serializer nothing reads stays withheld.
        shipped = ("mekanism:mek_data", "mekanism:bin_extract")
        PackageCarryTest.write_inventory(self.inventory, "mekanism:clay_ball",
                                         "mekanismtools:iron_paxel")
        held = {"mekanism:bin_insert": "BinInsertRecipe.onCrafting",
                "mekanism:clear_configuration": "data-component-type tag"}
        for kind in (*shipped, *held, "mekanism:unknown"):
            self.write(self.core, self.recipe / (kind.split(":")[1] + ".json"), {"type": kind})
        # Generated mekanismtools/recipe/iron/tools/paxel.json: the shaped kind over vanilla tools.
        paxel = Path("data/mekanismtools/recipe/iron/tools/paxel.json")
        self.write(self.src / "src/datagen/generated/mekanismtools", paxel,
                   {"type": "mekanismtools:paxel", "pattern": ["APS", " R ", " R "],
                    "key": {"A": "iron_axe", "P": "iron_pickaxe", "S": "iron_shovel",
                            "R": "#c:rods/wooden"},
                    "result": {"id": "mekanismtools:iron_paxel"}})
        self.write(self.core, "data/c/tags/item/rods/wooden.json", {"values": ["minecraft:stick"]})
        rows = self.package()
        by_path = {r["path"]: r for r in rows}
        package = self.out / "mekanism"
        for kind in shipped:
            path = str(self.recipe / (kind.split(":")[1] + ".json"))
            self.assertEqual(by_path[path]["status"], "data", by_path[path])
            self.assertEqual((package / path).read_bytes(), json.dumps({"type": kind}).encode())
        self.assertEqual(by_path[str(paxel)]["status"], "data", by_path[str(paxel)])
        self.assertEqual((self.out / "mekanism_tools" / paxel).is_file(), True)
        for kind, why in held.items():
            path = str(self.recipe / (kind.split(":")[1] + ".json"))
            row = by_path[path]
            self.assertEqual(row["status"], "needs_code")
            self.assertIn(f"recipe serializer `{kind}`: withheld", row["reason"])
            self.assertIn(why, row["reason"])
            self.assertFalse((package / path).exists())
        unknown = by_path[str(self.recipe / "unknown.json")]
        self.assertIn("no admitted reader", unknown["reason"])
        # The paxel names vanilla tools and a carried tag: nothing the branch must declare.
        self.assertNotIn("paxel", json.dumps({k: v for k, v in by_path.items()
                                              if v["status"] == "needs_code"}))

    def test_a_crafting_kind_recipe_waits_for_its_result_item(self):
        # The kind is installed, but the game refuses a recipe whose result item does not exist:
        # data/mekanism/recipe/robit.json names mekanism:robit.
        robit = {"type": "mekanism:mek_data", "pattern": ["III"], "key": {"I": "minecraft:iron_ingot"},
                 "result": {"id": "mekanism:robit"}}
        self.write(self.core, self.recipe / "robit.json", robit)
        rows = self.package()
        path = str(self.recipe / "robit.json")
        self.assertEqual(rows and {r["path"]: r for r in rows}[path]["reason"],
                         "undeclared item mekanism:robit")
        PackageCarryTest.write_inventory(self.inventory, "mekanism:robit")
        rows = self.package()
        self.assertEqual({r["path"]: r for r in rows}[path]["status"], "data")
        self.assertEqual((self.out / "mekanism" / path).read_bytes(), json.dumps(robit).encode())

    def test_registered_data_maps_ship_from_source_mods_and_refuse_b7_and_unknown_maps(self):
        # IMekanismDataMapTypes.java:67: mekanism/data_maps/item/supported_modules.json.
        # Both core and Generators write `#mekanism:module_containers/armor/helmet`; each mod must
        # keep its own data-map layer (`sunrise-mod-package::content::check_namespace` permits
        # cross-namespace data_maps) so core loads alone without missing addon module keys and
        # Sunrise merges both layers via `SupportedModulesDataMap::merge` without clobbering.
        core = Path("data/mekanism/data_maps")
        core_supported = {
            "values": {
                "#mekanism:module_containers": "mekanism:energy_unit",
                "#mekanism:module_containers/armor/helmet": [
                    "mekanism:electrolytic_breathing_unit",
                    "mekanism:vision_enhancement_unit",
                ],
            }
        }
        gen_supported = {
            "values": {
                "#mekanism:module_containers/armor/helmet": "mekanismgenerators:solar_recharging_unit",
                "#mekanism:module_containers/armor/leggings": "mekanismgenerators:geothermal_generator_unit",
            }
        }
        self.write(self.core, core / "item/supported_modules.json", core_supported)
        self.write(self.src / "src/datagen/generated/mekanismgenerators",
                   core / "item/supported_modules.json", gen_supported)
        self.write(self.core, core / "mekanism/chemical/chemical_attribute_fuel.json",
                   {"values": {"mekanism:ethene": {"energy": 8, "maxBurnPerTick": 10}}})
        self.write(self.core, core / "item/unknown_map.json", {"values": {"minecraft:stone": 1}})
        self.write(self.core, Path("data/neoforge/data_maps/game_event/vibration_frequencies.json"),
                   {"values": {"mekanism:seismic_vibration": {"frequency": 10}}})
        self.write(self.core, Path("data/neoforge/data_maps/item/unregistered_builtin.json"),
                   {"values": {"minecraft:stone": 1}})
        rows = self.package()
        by_mod_path = {(r["mod"], r["path"]): r for r in rows}
        self.assertEqual(
            json.loads((self.out / "mekanism" / core / "item/supported_modules.json").read_bytes()),
            core_supported,
        )
        self.assertEqual(
            json.loads((self.out / "mekanism_generators" / core / "item/supported_modules.json").read_bytes()),
            gen_supported,
        )
        self.assertEqual(by_mod_path[("mekanism", str(core / "item/supported_modules.json"))]["status"], "data")
        self.assertEqual(
            by_mod_path[("mekanism_generators", str(core / "item/supported_modules.json"))]["status"],
            "data",
        )
        self.assertTrue((self.out / "mekanism" / core / "mekanism/chemical/chemical_attribute_fuel.json").is_file())
        self.assertTrue((self.out / "mekanism/data/neoforge/data_maps/game_event/vibration_frequencies.json").is_file())
        held = by_mod_path[("mekanism", str(core / "item/unknown_map.json"))]
        self.assertEqual(held["status"], "needs_code")
        self.assertIn("no `DataMap` the branch registers reads it", held["reason"])
        held_nf = by_mod_path[("mekanism", "data/neoforge/data_maps/item/unregistered_builtin.json")]
        self.assertEqual(held_nf["status"], "needs_code")
        self.assertIn("BUILTIN_DATA_MAPS", held_nf["reason"])

        # B7 refusals on `supported_modules.json`: partial tag/compound removal, `#tag` inside a
        # list, and unknown holder-set compound type stay withheld instead of shipping.
        for bad_payload, fragment in [
            ({"values": {"#mekanism:module_containers": ["#mekanism:tag_in_list"]}}, "tags not allowed inside lists"),
            ({"values": {"#mekanism:module_containers": {"type": "addon:xor", "values": []}}}, "unsupported holder-set compound type"),
            ({"remove": {"#mekanism:module_containers/armor/helmet": "#mekanism:custom_modules"}}, "refused under B7"),
            ({"remove": {"#mekanism:module_containers/armor/helmet": {"type": "neoforge:or", "values": []}}}, "refused under B7"),
        ]:
            self.write(self.core, core / "item/supported_modules.json", bad_payload)
            b7_rows = {(r["mod"], r["path"]): r for r in self.package()}
            row = b7_rows[("mekanism", str(core / "item/supported_modules.json"))]
            self.assertEqual(row["status"], "needs_code", bad_payload)
            self.assertIn(fragment, row["reason"])
            self.assertFalse((self.out / "mekanism" / core / "item/supported_modules.json").exists())

    def test_load_keeps_the_nested_condition_and_version_check(self):
        # ConditionExistsCondition.java:15-16,29-32 delegates its optional child.
        recipe = json.loads(CLAY)
        recipe["neoforge:conditions"] = [
            {"type": "neoforge:and", "values": [
                {"type": "mekanism:condition_exists", "condition": {"type": "neoforge:never"}},
                {"type": "mekanism:mod_version_loaded", "modid": "biomeswevegone", "version": "2.4.0"}
            ]}
        ]
        self.write(self.core, self.recipe / "gated.json", recipe)
        bad = dict(recipe, **{"neoforge:conditions": [{"type": "neoforge:not",
                                                       "value": {"type": "addon:unknown"}}]})
        self.write(self.core, self.recipe / "unknown.json", bad)
        self.package()
        package = self.out / "mekanism"
        self.assertEqual((package / self.recipe / "gated.json").read_bytes(), json.dumps(recipe).encode())
        self.assertFalse((package / self.recipe / "unknown.json").exists())

    def test_optional_overlay_cannot_replace_the_base_recipe(self):
        # Generated mekanism/pack.mcmeta:3-14 gates the entire ae2-compat directory.
        self.write(self.core, "pack.mcmeta", {"overlays": {"entries": [{
            "directory": "ae2-compat", "min_format": 121, "max_format": 121,
            "neoforge:conditions": [{"type": "neoforge:mod_loaded", "modid": "ae2"}]
        }]}})
        self.write(self.core, self.recipe / "clay.json", CLAY)
        overlay = self.core / "ae2-compat"
        self.write(overlay, self.recipe / "clay.json", WATER)
        self.write(overlay, self.recipe / "only_here.json", CLAY)
        self.package()
        package = self.out / "mekanism"
        self.assertEqual((package / self.recipe / "clay.json").read_bytes(), CLAY)
        self.assertFalse((package / self.recipe / "only_here.json").exists())
        self.assertEqual((package / "needs_code/ae2-compat" / self.recipe / "clay.json").read_bytes(), WATER)

    def test_native_data_wins_at_its_owned_path_without_masking_other_namespaces(self):
        path = Path("mekanismadditions/neoforge/biome_modifier/baby_skeleton.json")
        self.write(self.src / "src/datagen/generated/mekanismadditions", "data" / path,
                   {"type": "neoforge:add_spawns"})
        native = {"type": "neoforge:add_spawns", "biomes": "#mekanismadditions:test"}
        self.write(self.root / "crates/mekanism-additions-mod/data", path, native)
        self.write(self.src / "src/generators/resources", self.recipe / "shared.json", CLAY)
        self.write(self.src / "src/tools/resources", "data/mekanismtools/recipe/shared.json", CLAY)
        self.package()
        self.assertEqual(json.loads((self.out / "mekanism_additions/data" / path).read_bytes()), native)
        self.assertEqual((self.out / "mekanism" / self.recipe / "shared.json").read_bytes(), CLAY)
        self.assertFalse((self.out / "mekanism_generators" / self.recipe / "shared.json").exists())
        self.assertEqual((self.out / "mekanism_tools/data/mekanismtools/recipe/shared.json").read_bytes(), CLAY)


class LootTableCarryTest(unittest.TestCase):
    """A loot table naming a loot type the port does not register stops the carry."""

    def setUp(self):
        # A loot table names no item; any declared set serves.
        inventory_file = Path(tempfile.mkdtemp()) / "registry-inventory.json"
        self.addCleanup(shutil.rmtree, inventory_file.parent)
        patcher = patch.object(carry_over, "REGISTRY_INVENTORY",
                               PackageCarryTest.write_inventory(inventory_file))
        patcher.start()
        self.addCleanup(patcher.stop)

    # Shape of src/datagen/generated/mekanism/data/mekanism/loot_table/blocks/personal_barrel.json:
    # a function's id sits under "type" inside "modifier".
    def table(self, function):
        return json.dumps({"type": "minecraft:block", "pools": [{"rolls": 1, "entries": [
            {"type": "minecraft:item", "name": "minecraft:stone",
             "modifier": [{"type": function}]}]}]}).encode()

    def handle(self, tmp):
        carry = carry_over.Carry(False)
        carry.handle("mekanism", "data/mekanism/loot_table/blocks/box.json",
                     Path(tmp) / "box.json")
        carry.flush()
        return Path(tmp) / "mekanism/data/mekanism/loot_table/blocks/box.json"

    @staticmethod
    def write(tmp, content):
        file = Path(tmp) / "box.json"
        file.write_bytes(content)
        return file

    def test_unregistered_function_fails_the_carry(self):
        # Withheld, the block would drop nothing: the carry stops and names the table and type.
        with tempfile.TemporaryDirectory() as tmp, patch.object(carry_over, "OUT", Path(tmp)):
            self.write(tmp, self.table("mekanism:unported"))
            with self.assertRaisesRegex(
                    ValueError, r"unsupported loot type in data/mekanism/loot_table/blocks/box.json: "
                                r"mekanism:unported"):
                self.handle(tmp)

    def test_registered_function_is_packaged_verbatim(self):
        table = self.table("mekanism:personal_storage_contents")
        with tempfile.TemporaryDirectory() as tmp, patch.object(carry_over, "OUT", Path(tmp)):
            self.write(tmp, table)
            self.assertEqual(self.handle(tmp).read_bytes(), table)

    def test_every_upstream_loot_type_is_registered(self):
        # Every table Mekanism's data generator wrote for the four modules: a function or
        # condition id the port does not register would stop the game's loot data load.
        root = Path(os.environ.get("MEKANISM_SRC", carry_over.SRC))
        generated = root / "src/datagen/generated"
        if not generated.is_dir():
            self.skipTest("set MEKANISM_SRC to compare the upstream loot tables")
        with tempfile.TemporaryDirectory() as tmp, patch.object(carry_over, "OUT", Path(tmp)):
            carry = carry_over.Carry(False)
            tables = []
            for file in sorted(generated.glob("*/data/*/loot_table/**/*.json")):
                module = file.relative_to(generated).parts[0]
                rel = file.relative_to(generated / module).as_posix()
                tables.append(rel)
                carry.handle(module, rel, file)
            carry.flush()
            held = {row["path"]: row["reason"] for row in carry.files
                    if row["status"] == "needs_code"}
            carried = sum(row["status"] == "data" for row in carry.files)
        self.assertEqual(held, {})
        self.assertEqual(carried, len(tables))


class RecipeDeclarationTest(unittest.TestCase):
    """The game refuses a recipe whose ingredient or result item the branch does not declare."""

    # src/datagen/generated/mekanism/data/mekanism/recipe/teleporter.json: result
    # mekanism:teleporter (wired by a package not on the branch).
    TELEPORTER = b'''{"type": "minecraft:crafting_shaped", "pattern": ["XXX", "X X", "XXX"],
      "key": {"X": "minecraft:osmium"}, "result": {"count": 1, "id": "mekanism:teleporter"}}'''
    INGREDIENT = b'''{"type": "minecraft:crafting_shaped", "pattern": ["X"], "key":
      {"X": "mekanism:teleporter"}, "result": {"count": 1, "id": "minecraft:clay"}}'''
    CRUSHING = b'''{"type": "mekanism:crushing", "input": {"ingredient": "minecraft:clay"},
      "output": {"count": 4, "id": "mekanism:teleporter"}}'''

    def carry(self, tmp, declared, recipes):
        self.root = Path(tmp)
        report = PackageCarryTest.write_inventory(self.root / "registry-inventory.json", *declared)
        with patch.multiple(carry_over, OUT=self.root / "out", REGISTRY_INVENTORY=report):
            carry = carry_over.Carry(False)
            for name, content in recipes.items():
                carry.handle("mekanism", f"data/mekanism/recipe/{name}.json",
                             self.file(self.root, name, content))
            carry.flush()
        rows = {row["path"]: row for row in carry.files}
        return self.root / "out", rows

    def tmp(self):
        directory = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, directory, ignore_errors=True)
        return directory

    @staticmethod
    def file(root, name, content):
        path = root / f"{name}.json"
        path.write_bytes(content)
        return path

    def test_undeclared_ingredient_or_result_holds_the_recipe_back(self):
        # An undeclared result, an undeclared ingredient and an undeclared machine output each
        # keep their recipe in needs_code, named for the item, like a recipe with no reader.
        _, rows = self.carry(self.tmp(), (), {"teleporter": self.TELEPORTER,
                                                      "ingredient": self.INGREDIENT,
                                                      "crushing": self.CRUSHING})
        for name in ("teleporter", "ingredient", "crushing"):
            path = f"data/mekanism/recipe/{name}.json"
            self.assertEqual((rows[path]["status"], rows[path]["reason"]),
                             ("needs_code", "undeclared item mekanism:teleporter"), path)

    def test_declared_recipe_is_packaged_verbatim(self):
        out, rows = self.carry(self.tmp(), ("mekanism:teleporter",),
                               {"teleporter": self.TELEPORTER, "crushing": self.CRUSHING})
        recipes = {"teleporter": self.TELEPORTER, "crushing": self.CRUSHING}
        for name in ("teleporter", "crushing"):
            path = f"data/mekanism/recipe/{name}.json"
            self.assertEqual(rows[path]["status"], "data", rows[path])
            self.assertEqual((out / "mekanism" / path).read_bytes(), recipes[name])

    def test_missing_inventory_fails_the_carry(self):
        # Without the report the carry cannot know what the branch declares: it stops.
        with patch.object(carry_over, "REGISTRY_INVENTORY", Path(tempfile.mkdtemp()) / "none"), \
                self.assertRaisesRegex(ValueError, "no registry inventory at .*none"):
            carry_over.Carry(False)


class OreWorldgenCarryTest(unittest.TestCase):
    def test_upstream_all_five_ore_families_ship_and_salt_stays_withheld(self):
        # MekanismDatapackRegistries and OreType.java:15-36 generate all five ore families plus salt.
        root = Path(os.environ.get("MEKANISM_SRC", carry_over.SRC))
        if not root.is_dir():
            self.skipTest("set MEKANISM_SRC to run the full upstream ore worldgen comparison")
        generated = root / "src/datagen/generated/mekanism"
        data = generated / "data/mekanism"
        expected_veins = {
            "osmium": ["mekanism:ore_osmium_upper", "mekanism:ore_osmium_middle", "mekanism:ore_osmium_small"],
            "tin": ["mekanism:ore_tin_small", "mekanism:ore_tin_large"],
            "uranium": ["mekanism:ore_uranium_small", "mekanism:ore_uranium_buried"],
            "fluorite": ["mekanism:ore_fluorite_normal", "mekanism:ore_fluorite_buried"],
            "lead": ["mekanism:ore_lead_normal"],
        }
        ore_drops = {
            "osmium": "mekanism:raw_osmium",
            "tin": "mekanism:raw_tin",
            "uranium": "mekanism:raw_uranium",
            "lead": "mekanism:raw_lead",
            "fluorite": "mekanism:fluorite_gem",
        }
        files = [*data.glob("worldgen/*/*.json"), *data.glob("neoforge/biome_modifier/*.json"),
                 data / "tags/worldgen/biome/spawn_ores.json",
                 data / "loot_table/blocks/block_salt.json"]
        for ore in expected_veins:
            for kind in ("block", "item"):
                files.append(generated / f"data/c/tags/{kind}/ores/{ore}.json")
            for prefix in ("", "deepslate_"):
                files.append(data / f"loot_table/blocks/{prefix}{ore}_ore.json")
        with tempfile.TemporaryDirectory() as tmp, patch.object(carry_over, "OUT", Path(tmp)), \
                patch.object(carry_over, "REGISTRY_INVENTORY",
                             PackageCarryTest.write_inventory(Path(tmp) / "registry-inventory.json")):
            carry = carry_over.Carry(False)
            for file in files:
                carry.handle("mekanism", file.relative_to(generated).as_posix(), file)
            carry.flush()
            rows = {row["path"]: row for row in carry.files}
            package = Path(tmp) / "mekanism/data"
            shipped = package / "mekanism/worldgen"
            expected_worldgen = set()
            for ore, veins in expected_veins.items():
                blocks = [f"mekanism:{ore}_ore", f"mekanism:deepslate_{ore}_ore"]
                for vein in [*veins, *(base + "_retrogen" for base in veins)]:
                    name = vein.split(":")[1] + ".json"
                    for kind in ("placed_feature", "feature"):
                        rel = Path(kind) / name
                        expected_worldgen.add(rel)
                        self.assertEqual((shipped / rel).read_bytes(),
                                         (data / "worldgen" / rel).read_bytes())
                    placed = json.loads((shipped / "placed_feature" / name).read_bytes())
                    self.assertEqual(placed["feature"], vein)
                    self.assertEqual(placed["placement"][0]["retro_gen"], vein.endswith("_retrogen"))
                    feature = json.loads((shipped / "feature" / name).read_bytes())
                    self.assertEqual([t["state"] for t in feature["targets"]], blocks)
                    self.assertEqual(feature.get("retro_gen", False), vein.endswith("_retrogen"))
                for kind in ("block", "item"):
                    tag = package / f"c/tags/{kind}/ores/{ore}.json"
                    self.assertEqual(json.loads(tag.read_bytes())["values"], blocks)
                for block in blocks:
                    loot = package / "mekanism/loot_table/blocks" / (block.split(":")[1] + ".json")
                    alternatives = json.loads(loot.read_bytes())["pools"][0]["entries"][0]["children"]
                    self.assertEqual([a["name"] for a in alternatives], [block, ore_drops[ore]])
            self.assertEqual({p.relative_to(shipped) for p in shipped.rglob("*.json")}, expected_worldgen)
            # Osmium's modifier is native in `ores.rs`; the 4 non-osmium ore families each ship once.
            self.assertEqual(rows["data/mekanism/neoforge/biome_modifier/osmium.json"]["status"], "skipped")
            self.assertEqual(
                {p.name for p in (package / "mekanism/neoforge/biome_modifier").glob("*.json")},
                {"tin.json", "lead.json", "uranium.json", "fluorite.json"},
            )
            # Salt feature, both salt placed features, and salt biome modifier stay withheld under B1,
            # while block_salt loot ships independently.
            for salt_path in (
                "data/mekanism/worldgen/feature/salt.json",
                "data/mekanism/worldgen/placed_feature/salt.json",
                "data/mekanism/worldgen/placed_feature/salt_retrogen.json",
                "data/mekanism/neoforge/biome_modifier/salt.json",
            ):
                self.assertEqual(rows[salt_path]["status"], "needs_code", salt_path)
                self.assertIn("B1", rows[salt_path]["reason"])
            self.assertTrue((package / "mekanism/loot_table/blocks/block_salt.json").is_file())
            self.assertTrue((package / "mekanism/tags/worldgen/biome/spawn_ores.json").is_file())


class OfflineP68CoverageTest(_CarryFixture):
    """Offline unit coverage for every P68 owner gate (runs without a local Java checkout)."""

    def test_all_five_ore_families_ship_with_retrogen_and_salt_stays_withheld_b1(self):
        # OreType.java:15-36 & MekanismDatapackRegistries.java:95-142.
        families = {
            "osmium": ["ore_osmium_upper", "ore_osmium_middle", "ore_osmium_small"],
            "tin": ["ore_tin_small", "ore_tin_large"],
            "lead": ["ore_lead_normal"],
            "uranium": ["ore_uranium_small", "ore_uranium_buried"],
            "fluorite": ["ore_fluorite_normal", "ore_fluorite_buried"],
        }
        for ore, veins in families.items():
            blocks = [f"mekanism:{ore}_ore", f"mekanism:deepslate_{ore}_ore"]
            for base in veins:
                for retro in (False, True):
                    name = f"{base}_retrogen" if retro else base
                    self.write(self.core, f"data/mekanism/worldgen/feature/{name}.json", {
                        "type": "mekanism:ore",
                        "config": {
                            "ore_type": base.removeprefix("ore_"),
                            "retro_gen": retro,
                            "targets": [{"state": b, "target": {"predicate_type": "minecraft:tag_match",
                                                                "tag": "minecraft:stone_ore_replaceables"}}
                                        for b in blocks],
                        },
                    })
                    self.write(self.core, f"data/mekanism/worldgen/placed_feature/{name}.json", {
                        "feature": f"mekanism:{name}",
                        "placement": [
                            {"type": "mekanism:disableable", "ore_type": base.removeprefix("ore_"),
                             "retro_gen": retro},
                            {"type": "minecraft:count", "count": {"type": "mekanism:configurable_constant",
                                                                  "ore_type": base.removeprefix("ore_")}},
                            {"type": "minecraft:height_range", "height": {"type": "mekanism:configurable",
                                                                          "ore_type": base.removeprefix("ore_")}},
                        ],
                    })
            features = [f"mekanism:{v}" for v in veins]
            self.write(self.core, f"data/mekanism/neoforge/biome_modifier/{ore}.json", {
                "type": "neoforge:add_features",
                "biomes": "#mekanism:spawn_ores",
                "features": features[0] if len(features) == 1 else features,
                "step": "underground_ores",
            })
        # Salt feature (B1: mekanism:disk) + two placed features + biome modifier + salt block loot.
        self.write(self.core, "data/mekanism/worldgen/feature/salt.json", {
            "type": "mekanism:disk",
            "config": {"radius": {"type": "mekanism:configurable_uniform"}},
        })
        for name in ("salt", "salt_retrogen"):
            self.write(self.core, f"data/mekanism/worldgen/placed_feature/{name}.json", {
                "feature": "mekanism:salt",
                "placement": [{"type": "mekanism:disableable", "retro_gen": name.endswith("_retrogen")},
                              {"type": "minecraft:count", "count": {"type": "mekanism:configurable_constant"}}],
            })
        self.write(self.core, "data/mekanism/neoforge/biome_modifier/salt.json", {
            "type": "neoforge:add_features", "biomes": "#mekanism:spawn_ores",
            "features": "mekanism:salt", "step": "underground_ores",
        })
        self.write(self.core, "data/mekanism/loot_table/blocks/block_salt.json", {
            "type": "minecraft:block",
            "pools": [{"rolls": 1, "entries": [{"type": "minecraft:item", "name": "mekanism:salt"}]}],
        })
        rows = {r["path"]: r for r in self.package()}
        # All 5 families x 20 features + 20 placed features ship.
        shipped_wg = list((self.out / "mekanism/data/mekanism/worldgen").rglob("*.json"))
        self.assertEqual(len(shipped_wg), 40)
        # Biome modifier emitted once per vein family (osmium native -> skipped; 4 non-osmium -> data).
        self.assertEqual(rows["data/mekanism/neoforge/biome_modifier/osmium.json"]["status"], "skipped")
        self.assertEqual(
            {p.name for p in (self.out / "mekanism/data/mekanism/neoforge/biome_modifier").glob("*.json")},
            {"tin.json", "lead.json", "uranium.json", "fluorite.json"},
        )
        # Salt worldgen stays withheld under B1 independently of block_salt loot.
        self.assertEqual(rows["data/mekanism/worldgen/feature/salt.json"]["status"], "needs_code")
        self.assertIn("mekanism:disk", rows["data/mekanism/worldgen/feature/salt.json"]["reason"])
        self.assertIn("B1", rows["data/mekanism/worldgen/feature/salt.json"]["reason"])
        for rel in ("data/mekanism/worldgen/placed_feature/salt.json",
                    "data/mekanism/worldgen/placed_feature/salt_retrogen.json",
                    "data/mekanism/neoforge/biome_modifier/salt.json"):
            self.assertEqual(rows[rel]["status"], "needs_code", rel)
            self.assertIn("mekanism:salt", rows[rel]["reason"])
            self.assertIn("B1", rows[rel]["reason"])
        self.assertEqual(rows["data/mekanism/loot_table/blocks/block_salt.json"]["status"], "data")

    def test_both_personal_storage_loot_tables_ship_offline(self):
        # MekanismLootFunctions.java:18 & P51 registration in crates/mekanism/src/registration.rs:78.
        for block in ("personal_barrel", "personal_chest"):
            rel = f"data/mekanism/loot_table/blocks/{block}.json"
            payload = {
                "type": "minecraft:block",
                "pools": [{
                    "name": "main",
                    "rolls": 1,
                    "entries": [{
                        "type": "minecraft:item",
                        "name": f"mekanism:{block}",
                        "modifier": [
                            {"type": "minecraft:copy_name", "source": "block_entity"},
                            {"type": "minecraft:copy_components", "source": "block_entity",
                             "include": ["mekanism:owner", "mekanism:security"]},
                            {"type": "mekanism:personal_storage_contents"},
                        ],
                    }],
                }],
            }
            self.write(self.core, rel, payload)
        rows = {r["path"]: r for r in self.package()}
        for block in ("personal_barrel", "personal_chest"):
            rel = f"data/mekanism/loot_table/blocks/{block}.json"
            self.assertEqual(rows[rel]["status"], "data")
            self.assertEqual(rows[rel]["warnings"], [])
            self.assertEqual((self.out / "mekanism" / rel).read_bytes(),
                             (self.core / rel).read_bytes())

    def test_robit_skins_upgrades_and_upgrade_tags_ship_and_b7_extras_are_refused(self):
        # P32: crates/mekanism-api/src/{robit,upgrade}.rs & docs/gaps/port-p32.md.
        self.write(self.core, "data/mekanism/mekanism/robit_skin/robit.json", {
            "type": "mekanism:basic", "textures": ["mekanism:robit"],
        })
        self.write(self.core, "data/mekanism/mekanism/robit_skin/allay.json", {
            "type": "mekanism:advancement_based",
            "advancement": "minecraft:husbandry/allay_deliver_cake_to_note_block",
            "custom_model": "mekanism:entity/robit_allay",
            "textures": ["mekanism:allay"],
        })
        self.write(self.core, "data/mekanism/mekanism/robit_skin/addon_extra.json", {
            "type": "mekanism:basic", "textures": ["mekanism:robit"], "addon_extra": True,
        })
        self.write(self.core, "data/mekanism/mekanism/robit_skin/addon_codec.json", {
            "type": "addon:animated", "textures": ["mekanism:robit"],
        })
        for name in ("speed", "energy"):
            self.write(self.core, f"data/mekanism/mekanism/upgrade/{name}.json", {
                "display_name": {"translate": f"upgrade.mekanism.{name}"},
                "description": {"translate": f"upgrade.mekanism.{name}.description"},
                "color": "bright_green",
                "max": 8,
            })
        self.write(self.core, "data/mekanism/mekanism/upgrade/bad_extra.json", {
            "display_name": "x", "description": "y", "color": "white", "extra": 1,
        })
        self.write(self.core, "data/mekanism/mekanism/upgrade/bad_max.json", {
            "display_name": "x", "description": "y", "color": "white", "max": 0,
        })
        self.write(self.core, "data/mekanism/tags/mekanism/upgrade/upgrade_support/simple_machine.json", {
            "values": ["mekanism:energy", "mekanism:speed"],
        })
        self.write(self.core, "data/mekanism/tags/mekanism/upgrade/upgrade_support/default_machine.json", {
            "values": ["#mekanism:upgrade_support/simple_machine"],
        })
        self.write(self.core, "data/mekanism/tags/mekanism/upgrade/upgrade_support/broken.json", {
            "values": ["mekanism:bad_extra"],
        })
        rows = {r["path"]: r for r in self.package()}
        for ok_path in (
            "data/mekanism/mekanism/robit_skin/robit.json",
            "data/mekanism/mekanism/robit_skin/allay.json",
            "data/mekanism/mekanism/upgrade/speed.json",
            "data/mekanism/mekanism/upgrade/energy.json",
            "data/mekanism/tags/mekanism/upgrade/upgrade_support/simple_machine.json",
            "data/mekanism/tags/mekanism/upgrade/upgrade_support/default_machine.json",
        ):
            self.assertEqual(rows[ok_path]["status"], "data", rows[ok_path])
            self.assertEqual((self.out / "mekanism" / ok_path).read_bytes(),
                             (self.core / ok_path).read_bytes())
        for bad_path, fragment in (
            ("data/mekanism/mekanism/robit_skin/addon_extra.json", "unknown root field(s) addon_extra"),
            ("data/mekanism/mekanism/robit_skin/addon_codec.json", "unsupported robit_skin serializer `addon:animated`"),
            ("data/mekanism/mekanism/upgrade/bad_extra.json", "unknown root field(s) extra"),
            ("data/mekanism/mekanism/upgrade/bad_max.json", "invalid upgrade `max`"),
            ("data/mekanism/tags/mekanism/upgrade/upgrade_support/broken.json",
             "unresolved members in upgrade tag #mekanism:upgrade_support/broken"),
        ):
            self.assertEqual(rows[bad_path]["status"], "needs_code", bad_path)
            self.assertIn(fragment, rows[bad_path]["reason"])
            self.assertFalse((self.out / "mekanism" / bad_path).exists())

    def test_additions_authored_biomes_win_and_unoverridden_custom_modifiers_stay_withheld(self):
        # AdditionsEntityTypes.java:102-110; BabyEntitySpawnBiomeModifier.java.
        additions_gen = self.src / "src/datagen/generated/mekanismadditions"
        bm_skel = Path("mekanismadditions/neoforge/biome_modifier/baby_skeleton.json")
        bm_stray = Path("mekanismadditions/neoforge/biome_modifier/baby_stray.json")
        sm_skel = Path("mekanismadditions/neoforge/structure_modifier/baby_skeleton.json")
        self.write(additions_gen, "data" / bm_skel, {"type": "mekanismadditions:baby_mob_spawn"})
        self.write(additions_gen, "data" / bm_stray, {"type": "mekanismadditions:baby_mob_spawn"})
        self.write(additions_gen, "data" / sm_skel, {"type": "mekanismadditions:baby_mob_spawn"})
        authored = {
            "type": "sunrise:add_spawns_from",
            "biomes": {"type": "neoforge:not", "value": "#mekanismadditions:blacklist/baby_skeleton"},
            "parent": "minecraft:skeleton",
            "child": "mekanismadditions:baby_skeleton",
            "size_percentage": 0.5,
            "weight_percentage": 0.05,
        }
        self.write(self.root / "crates/mekanism-additions-mod/data", bm_skel, authored)
        rows = self.package()
        by_path_status = {(r["path"], r["status"]): r for r in rows}
        self.assertIn((f"data/{bm_skel}", "data"), by_path_status)
        self.assertIn((f"data/{bm_skel}", "skipped"), by_path_status)
        self.assertEqual(json.loads((self.out / "mekanism_additions/data" / bm_skel).read_bytes()), authored)
        # Unoverridden upstream custom biome modifier stays withheld (not shipped by folder alone).
        self.assertIn((f"data/{bm_stray}", "needs_code"), by_path_status)
        self.assertIn("mekanismadditions:baby_mob_spawn",
                      by_path_status[(f"data/{bm_stray}", "needs_code")]["reason"])
        self.assertFalse((self.out / "mekanism_additions/data" / bm_stray).exists())
        # Structure modifier stays withheld (B4).
        self.assertIn((f"data/{sm_skel}", "needs_code"), by_path_status)
        self.assertFalse((self.out / "mekanism_additions/data" / sm_skel).exists())

    def test_models_blockstates_and_item_models_validate_registered_ids_and_references(self):
        # P33/P34/P54 registered client model handlers vs unregistered parser-accepted JSON.
        core_res = self.src / "src/main/resources"
        tools_gen = self.src / "src/datagen/generated/mekanismtools"
        gen_gen = self.src / "src/datagen/generated/mekanismgenerators"

        # 1. Model loaders: registered `mekanism:energy_cube` + child, `.obj.mek`, `.bbmodel`/`.blend`,
        #    and unregistered root/nested composite loaders + dangling parent chain.
        self.write(core_res, "assets/mekanism/models/block/energy_cube/base.json", {
            "parent": "minecraft:block/block", "loader": "mekanism:energy_cube",
        })
        self.write(core_res, "assets/mekanism/models/block/energy_cube/basic.json", {
            "parent": "mekanism:block/energy_cube/base",
        })
        self.write(core_res, "assets/mekanism/models/block/transmitter_large.obj.mek", b"# obj\n")
        self.write(core_res, "assets/mekanism/models/block/transmitter_large.mtl", b"# mtl\n")
        self.write(core_res, "assets/mekanism/models/block/transmitter/large.json", {
            "loader": "neoforge:obj", "model": "mekanism:models/block/transmitter_large.obj.mek",
        })
        self.write(core_res, "assets/mekanism/models/entity/mekasuit.bbmodel", b"{}")
        self.write(core_res, "assets/mekanism/models/transmitter_large.blend", b"BLENDER")
        self.write(core_res, "assets/mekanism/models/block/custom_loader.json", {
            "loader": "addon:unregistered_loader",
        })
        self.write(core_res, "assets/mekanism/models/block/child_of_withheld.json", {
            "parent": "mekanism:block/custom_loader",
        })
        self.write(core_res, "assets/mekanism/models/block/composite_bad_child.json", {
            "loader": "neoforge:composite",
            "children": {"bad": {"loader": "addon:nested_loader"}},
        })

        # 2. Blockstates: plain vanilla ok; unregistered custom variant types & missing model ref withheld.
        self.write(core_res, "assets/mekanism/models/block/steel_casing.json", {
            "parent": "minecraft:block/cube_all",
        })
        self.write(self.core, "assets/mekanism/blockstates/steel_casing.json", {
            "variants": {"": {"model": "mekanism:block/steel_casing"}},
        })
        self.write(self.core, "assets/mekanism/blockstates/basic_energy_cube.json", {
            "variants": {"facing=north": {"type": "mekanism:energy_cube_sided",
                                          "tier_model": {"model": "mekanism:block/energy_cube/basic"}}},
        })
        self.write(self.core, "assets/mekanism/blockstates/qio_drive_array.json", {
            "variants": {"facing=north": {"type": "mekanism:qio_drive",
                                          "model": "mekanism:block/steel_casing"}},
        })
        self.write(self.core, "assets/mekanism/blockstates/broken_ref.json", {
            "variants": {"": {"model": "mekanism:block/missing_model"}},
        })

        # 3. Item models: all registered renderers/types/tints/properties admitted;
        #    unregistered `neoforge:trimmed_armor`, unregistered special renderer,
        #    unregistered tint/properties, and missing model ref withheld (never warned-and-shipped).
        for m in ("item/basic_energy_cube", "item/basic_fluid_tank", "item/robit_transforms",
                  "block/qio_drive_array", "item/upgrade", "item/mekasuit_helmet",
                  "item/configuration_card", "item/configuration_card_encoded",
                  "item/crafting_formula", "item/geiger_counter"):
            self.write(core_res, f"assets/mekanism/models/{m}.json", {"parent": "minecraft:item/generated"})
        self.write(tools_gen, "assets/mekanismtools/models/item/bronze_shield.json",
                   {"parent": "minecraft:item/generated"})
        self.write(tools_gen, "assets/mekanismtools/models/item/bronze_helmet.json",
                   {"parent": "minecraft:item/generated"})
        self.write(gen_gen, "assets/mekanismgenerators/models/item/wind_generator.json",
                   {"parent": "minecraft:item/generated"})

        self.write(self.core, "assets/mekanism/items/basic_energy_cube.json", {
            "model": {"type": "minecraft:special", "base": "mekanism:item/basic_energy_cube",
                      "model": {"type": "mekanism:energy_cube"}},
        })
        self.write(self.core, "assets/mekanism/items/basic_fluid_tank.json", {
            "model": {"type": "minecraft:special", "base": "mekanism:item/basic_fluid_tank",
                      "model": {"type": "mekanism:fluid_tank"}},
        })
        self.write(self.core, "assets/mekanism/items/robit.json", {
            "model": {"type": "minecraft:special", "base": "mekanism:item/robit_transforms",
                      "model": {"type": "mekanism:robit"}},
        })
        self.write(self.core, "assets/mekanism/items/qio_drive_array.json", {
            "model": {"type": "mekanism:qio_drive_item", "model": "mekanism:block/qio_drive_array",
                      "tints": [{"type": "minecraft:constant", "value": -1},
                                {"type": "mekanism:color_component"}]},
        })
        self.write(self.core, "assets/mekanism/items/upgrade.json", {
            "model": {"type": "mekanism:component_item", "mek_data": "mekanism:upgrade",
                      "model": "mekanism:item/upgrade"},
        })
        self.write(self.core, "assets/mekanism/items/mekasuit_helmet.json", {
            "model": {"type": "minecraft:model", "model": "mekanism:item/mekasuit_helmet",
                      "tints": [{"type": "mekanism:color_modulation_unit"}]},
        })
        self.write(self.core, "assets/mekanism/items/configuration_card.json", {
            "model": {"type": "minecraft:condition", "property": "mekanism:config_card",
                      "on_true": {"type": "minecraft:model", "model": "mekanism:item/configuration_card_encoded"},
                      "on_false": {"type": "minecraft:model", "model": "mekanism:item/configuration_card"}},
        })
        self.write(self.core, "assets/mekanism/items/crafting_formula.json", {
            "model": {"type": "minecraft:select", "property": "mekanism:crafting_formula",
                      "cases": [], "fallback": {"type": "minecraft:model", "model": "mekanism:item/crafting_formula"}},
        })
        self.write(self.core, "assets/mekanism/items/geiger_counter.json", {
            "model": {"type": "minecraft:select", "property": "mekanism:client_radiation",
                      "cases": [], "fallback": {"type": "minecraft:model", "model": "mekanism:item/geiger_counter"}},
        })
        self.write(tools_gen, "assets/mekanismtools/items/bronze_shield.json", {
            "model": {"type": "minecraft:special", "base": "mekanismtools:item/bronze_shield",
                      "model": {"type": "mekanismtools:shield", "texture": "mekanismtools:bronze"}},
        })
        self.write(gen_gen, "assets/mekanismgenerators/items/wind_generator.json", {
            "model": {"type": "minecraft:special", "base": "mekanismgenerators:item/wind_generator",
                      "model": {"type": "mekanismgenerators:wind_generator_model"}},
        })
        # Withheld item models:
        self.write(tools_gen, "assets/mekanismtools/items/bronze_helmet.json", {
            "model": {"type": "neoforge:trimmed_armor",
                      "base_model": {"type": "minecraft:model", "model": "mekanismtools:item/bronze_helmet"}},
        })
        self.write(gen_gen, "assets/mekanismgenerators/items/unknown_special.json", {
            "model": {"type": "minecraft:special", "base": "mekanismgenerators:item/wind_generator",
                      "model": {"type": "addon:unknown_special"}},
        })
        self.write(self.core, "assets/mekanism/items/bad_cond_prop.json", {
            "model": {"type": "minecraft:condition", "property": "addon:flag",
                      "on_true": {"type": "minecraft:model", "model": "mekanism:item/upgrade"},
                      "on_false": {"type": "minecraft:model", "model": "mekanism:item/upgrade"}},
        })
        self.write(self.core, "assets/mekanism/items/bad_select_prop.json", {
            "model": {"type": "minecraft:select", "property": "addon:mode",
                      "cases": [], "fallback": {"type": "minecraft:model", "model": "mekanism:item/upgrade"}},
        })
        self.write(self.core, "assets/mekanism/items/bad_range_prop.json", {
            "model": {"type": "minecraft:range_dispatch", "property": "addon:charge",
                      "entries": [], "fallback": {"type": "minecraft:model", "model": "mekanism:item/upgrade"}},
        })
        self.write(self.core, "assets/mekanism/items/bad_tint.json", {
            "model": {"type": "minecraft:model", "model": "mekanism:item/upgrade",
                      "tints": [{"type": "addon:rainbow"}]},
        })
        self.write(self.core, "assets/mekanism/items/dangling_ref.json", {
            "model": {"type": "minecraft:model", "model": "mekanism:item/nonexistent"},
        })

        rows = {r["path"]: r for r in self.package()}
        for admitted in (
            "assets/mekanism/models/block/energy_cube/base.json",
            "assets/mekanism/models/block/energy_cube/basic.json",
            "assets/mekanism/models/block/transmitter/large.json",
            "assets/mekanism/blockstates/steel_casing.json",
            "assets/mekanism/items/basic_energy_cube.json",
            "assets/mekanism/items/basic_fluid_tank.json",
            "assets/mekanism/items/robit.json",
            "assets/mekanism/items/qio_drive_array.json",
            "assets/mekanism/items/upgrade.json",
            "assets/mekanism/items/mekasuit_helmet.json",
            "assets/mekanism/items/configuration_card.json",
            "assets/mekanism/items/crafting_formula.json",
            "assets/mekanism/items/geiger_counter.json",
            "assets/mekanismtools/items/bronze_shield.json",
            "assets/mekanismgenerators/items/wind_generator.json",
        ):
            self.assertEqual(rows[admitted]["status"], "assets", rows[admitted])
            self.assertEqual(rows[admitted]["warnings"], [], rows[admitted])
        for skipped in ("assets/mekanism/models/entity/mekasuit.bbmodel",
                        "assets/mekanism/models/transmitter_large.blend"):
            self.assertEqual(rows[skipped]["status"], "skipped", skipped)
        for withheld, fragment in (
            ("assets/mekanism/models/block/custom_loader.json", "addon:unregistered_loader"),
            ("assets/mekanism/models/block/child_of_withheld.json", "unresolved model reference"),
            ("assets/mekanism/models/block/composite_bad_child.json", "addon:nested_loader"),
            ("assets/mekanism/blockstates/basic_energy_cube.json", "mekanism:energy_cube_sided"),
            ("assets/mekanism/blockstates/qio_drive_array.json", "mekanism:qio_drive"),
            ("assets/mekanism/blockstates/broken_ref.json", "unresolved model reference"),
            ("assets/mekanismtools/items/bronze_helmet.json", "neoforge:trimmed_armor"),
            ("assets/mekanismgenerators/items/unknown_special.json", "addon:unknown_special"),
            ("assets/mekanism/items/bad_cond_prop.json", "addon:flag"),
            ("assets/mekanism/items/bad_select_prop.json", "addon:mode"),
            ("assets/mekanism/items/bad_range_prop.json", "addon:charge"),
            ("assets/mekanism/items/bad_tint.json", "addon:rainbow"),
            ("assets/mekanism/items/dangling_ref.json", "unresolved model reference"),
        ):
            self.assertEqual(rows[withheld]["status"], "needs_code", rows[withheld])
            self.assertIn(fragment, rows[withheld]["reason"])

    def test_advancements_admit_ported_triggers_and_withhold_unknown_triggers_and_b10_predicates(self):
        # MekanismCriteriaTriggers.java:27-47 (P37) & B10 / #5952 data component predicates.
        self.write(self.core, "data/mekanism/advancement/robit_aesthetics.json", {
            "criteria": {"skin": {"trigger": "mekanism:change_robit_skin", "conditions": {}}},
        })
        self.write(self.core, "data/mekanism/advancement/sps_experiment_creeper.json", {
            "criteria": {"exp": {"trigger": "mekanism:sps_experiment",
                                 "conditions": {"entity": {"type": "#c:creepers"}}}},
        })
        self.write(self.core, "data/mekanism/advancement/unknown_trigger.json", {
            "criteria": {"bad": {"trigger": "addon:unregistered", "conditions": {}}},
        })
        for name, pred in (
            ("full_canteen", "mekanism:full_canteen"),
            ("upgraded_mekasuit", "mekanism:maxed_module_container"),
            ("stone_generator", "mekanism:upgrades"),
        ):
            self.write(self.core, f"data/mekanism/advancement/{name}.json", {
                "criteria": {"c": {"trigger": "minecraft:inventory_changed",
                                   "conditions": {"items": [{"predicates": {pred: {}}}]}}},
            })
        rows = {r["path"]: r for r in self.package()}
        for ok in ("data/mekanism/advancement/robit_aesthetics.json",
                   "data/mekanism/advancement/sps_experiment_creeper.json"):
            self.assertEqual(rows[ok]["status"], "data", rows[ok])
            self.assertEqual(rows[ok]["warnings"], [])
        self.assertEqual(rows["data/mekanism/advancement/unknown_trigger.json"]["status"], "needs_code")
        self.assertIn("addon:unregistered", rows["data/mekanism/advancement/unknown_trigger.json"]["reason"])
        for name, pred in (
            ("full_canteen", "mekanism:full_canteen"),
            ("upgraded_mekasuit", "mekanism:maxed_module_container"),
            ("stone_generator", "mekanism:upgrades"),
        ):
            rel = f"data/mekanism/advancement/{name}.json"
            self.assertEqual(rows[rel]["status"], "needs_code", rows[rel])
            self.assertIn(pred, rows[rel]["reason"])
            self.assertIn("B10", rows[rel]["reason"])


if __name__ == "__main__":
    unittest.main()
