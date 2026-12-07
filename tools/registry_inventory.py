#!/usr/bin/env python3
# Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.
"""Rebuild the integration test's independent registry fixture from an offline Mekanism checkout."""
import argparse
import json
from pathlib import Path
import re

FIXTURE = Path(__file__).resolve().parents[1] / "crates/mekanism/tests/fixtures/registry_inventory.json"
KINDS = ("block", "item", "block_entity", "menu", "entity", "recipe_serializer")


class Sources:
    def __init__(self, root):
        self.files = {}
        for module in ("api", "main", "generators", "tools", "additions"):
            for path in (root / "src" / module / "java").rglob("*.java"):
                self.files.setdefault(path.stem, []).append(path)

    def read(self, name):
        path, = self.files[name]
        # Ignore comments before matching Java initializers.
        return re.sub(r"/\*.*?\*/|//[^\n]*", "", path.read_text(), flags=re.S)

    def fields(self, name, java_type):
        pattern = rf"public static final (?:{java_type})\b[^;=]*? (\w+)\s*=\s*([^;]+)"
        return re.findall(pattern, self.read(name))

    def enum_strings(self, name):
        return dict(re.findall(r'^    (\w+)\("([a-z_]+)"', self.read(name), re.M))


def literal(expr):
    match = re.match(r'\w+(?:\s*\.\s*\w+)?\(\s*"([a-z_]+)"', expr)
    return match[1] if match else None


def extract(java):
    out = {ns: {kind: set() for kind in KINDS} for ns in
           ("mekanism", "mekanismgenerators", "mekanismtools", "mekanismadditions")}
    resources = java.enum_strings("BlockResourceInfo")
    primary = java.enum_strings("PrimaryResource")
    forms = java.enum_strings("ResourceType")
    materials = primary | java.enum_strings("MiscResource")
    tiers = re.findall(r"^    \w+\(BaseTier\.(\w+),", java.read("FactoryTier"), re.M)
    factories = {f"{tier.lower()}_{process}_factory" for tier in tiers
                 for process in java.enum_strings("FactoryType").values()}
    block_menus = {}

    for owner, ns in (("Mekanism", "mekanism"), ("Generators", "mekanismgenerators")):
        rows = out[ns]
        blocks = {}
        items = {}
        for field, expr in java.fields(owner + "Blocks", "BlockRegistryObject|DeferredHolder"):
            path = literal(expr)
            if path is None:
                if match := re.match(r"registerResourceBlock\(BlockResourceInfo\.(\w+)", expr):
                    path = "block_" + resources[match[1]]
                else:
                    # Tiered helpers pass their block type to registerTieredBlock.
                    match = re.match(r"register\w+\(MekanismBlockTypes\.(\w+)", expr)
                    if not match:
                        raise ValueError(f"unhandled block {field}: {expr[:100]}")
                    path = match[1].lower()
            blocks[field] = path
            rows["block"].add(path)
            if "registerBlockOnly(" not in expr:
                rows["item"].add(path)

        if owner == "Mekanism":
            resource_refs = re.findall(r"BlockResourceInfo\.(\w+)", java.read("PrimaryResource"))
            generated = {"block_" + resources[ref] for ref in resource_refs}
            ores = re.findall(r"^    ([A-Z_]+)\(", java.read("OreType"), re.M)
            generated.update(prefix + ore.lower() + "_ore" for ore in ores for prefix in ("", "deepslate_"))
            for kind in ("block", "item"):
                rows[kind].update(generated | factories)
            rows["block_entity"].update(factories)

        for field, expr in java.fields(owner + "Items", "ItemRegistryObject"):
            path = literal(expr)
            if expr.startswith("registerQIODrive"):
                path = "qio_drive_" + path
            elif expr.startswith("registerAlloy"):
                path = "alloy_" + re.search(r"AlloyTier\.(\w+)", expr)[1].lower()
            elif expr.startswith(("registerInstaller", "registerCircuit")):
                tier = re.findall(r"BaseTier\.(\w+)", expr)[-1].lower()
                path = tier + ("_tier_installer" if expr.startswith("registerInstaller") else "_control_circuit")
            elif path is None:
                kind = re.search(r"ResourceType\.(\w+)", expr)
                resource = re.search(r"(?:Primary|Misc)Resource\.(\w+)", expr)
                if not kind or not resource:
                    raise ValueError(f"unhandled item {field}: {expr[:100]}")
                path = forms[kind[1]] + "_" + materials[resource[1]]
            rows["item"].add(path)
            items[field] = path

        if owner == "Mekanism":
            # PrimaryResource.has(ResourceType) gates MekanismItems' nested loop.
            for field, resource in primary.items():
                is_vanilla = "BlockResourceInfo." not in re.search(
                    rf"^    {field}\((.*)$", java.read("PrimaryResource"), re.M)[1]
                for form in forms.values():
                    if form != "enriched" and not (is_vanilla and form in {"ingot", "raw", "nugget"}):
                        rows["item"].add(f"{form}_{resource}")

        for field, expr in java.fields(owner + "Fluids", "FluidRegistryObject"):
            # FluidDeferredRegister uses the chemical key's path, or the explicit literal.
            path = literal(expr) or re.search(r"ChemicalConstants\.(\w+)\)", expr)[1].lower()
            rows["block"].add(path)
            rows["item"].add(path + "_bucket")

        for field, expr in java.fields(owner + "TileEntityTypes", "TileEntityTypeRegistryObject"):
            if expr.startswith("registerDiversionTransporter()"):
                field = "DIVERSION_TRANSPORTER"
            else:
                field = re.search(r"(?:Mekanism|Generators)Blocks\.(\w+)", expr)[1]
            rows["block_entity"].add(blocks[field])

        block_menus[ns] = {}
        for field, expr in java.fields(owner + "ContainerTypes", "ContainerTypeRegistryObject"):
            path = literal(expr)
            if path is None:
                match = re.match(r"CONTAINER_TYPES\.\w+\((?:Mekanism|Generators)(Blocks|Items)\.(\w+)", expr)
                table, key = match.groups()
                path = (blocks if table == "Blocks" else items)[key]
                if table == "Blocks":
                    block_menus[ns][path] = blocks[key]
            rows["menu"].add(path)

    core = out["mekanism"]
    core["entity"].update(re.findall(r'ENTITY_TYPES\.register(?:Builder)?\("([\w]+)"', java.read("MekanismEntityTypes")))
    aliases = dict(re.findall(r'(\w+) = key\("(\w+)"', java.read("MekanismRecipeSerializers")))
    internal = java.read("MekanismRecipeSerializersInternal")
    core["recipe_serializer"].update(aliases[key] for key in re.findall(r"register\(Names\.(\w+),", internal))
    for ns, text in (("mekanism", internal), ("mekanismtools", java.read("ToolsRecipeSerializers"))):
        out[ns]["recipe_serializer"].update(re.findall(r'RECIPE_SERIALIZERS\.register\("(\w+)"', text))

    tools = out["mekanismtools"]["item"]
    tools.update(material + "_paxel" for material in re.findall(
        r"= registerPaxel\(MekanismToolsConfig\.materials\.(\w+)\)", java.read("ToolsItems")))
    for collection in ("ToolCollection", "ArmorCollection"):
        suffixes = re.findall(r'registryPrefix\(\) \+ "(_\w+)"', java.read(collection))
        suffixes.extend("_" + armor.lower() for armor in re.findall(
            r"registerArmor\(registry, material, ArmorType\.(\w+)\)", java.read(collection)))
        for field, _ in java.fields("ToolsItems", collection):
            material = field.rsplit("_", 1)[0].lower()
            tools.update(material + suffix for suffix in suffixes)

    additions = out["mekanismadditions"]
    colors = {name: (dye or prefix).lower() for name, dye, prefix in re.findall(
        r'^    (\w+)\((?:DyeColor\.(\w+)|"(\w+)"),', java.read("EnumColor"), re.M)}
    ordered = re.findall(r"^          EnumColor\.(\w+)", java.read("EnumColorCollection"), re.M)
    suffixes = re.findall(r'"(_[a-z_]+)"', java.read("AdditionsBlocks"))
    additions["block"].update(colors[color] + suffix for color in ordered for suffix in suffixes)
    additions["block"].update(re.findall(r'BLOCKS\.register\("(\w+)"', java.read("AdditionsBlocks")))
    additions["item"].update(additions["block"])
    additions["item"].update(colors[color] + "_balloon" for color in ordered)
    additions["item"].update(re.findall(r'ITEMS\.registerItem\("(\w+)"', java.read("AdditionsItems")))
    babies = {"baby_" + parent.lower() for parent in re.findall(r"^    \w+\(EntityTypeIds\.(\w+)", java.read("BabyType"), re.M)}
    additions["entity"].update(babies)
    additions["entity"].update(re.findall(r'ENTITY_TYPES\.registerBuilder\("(\w+)"', java.read("AdditionsEntityTypes")))
    additions["item"].update(baby + "_spawn_egg" for baby in babies)

    return {"registries": {ns: {kind: sorted(paths) for kind, paths in rows.items()}
                           for ns, rows in out.items()},
            "factory_layouts": sorted(factories), "block_menus": block_menus}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("java", type=Path, help="root of the Mekanism source checkout")
    parser.add_argument("--check", action="store_true", help="compare with the committed fixture")
    args = parser.parse_args()
    fixture = json.dumps(extract(Sources(args.java)), indent=2, sort_keys=True) + "\n"
    if args.check:
        if FIXTURE.read_text() != fixture:
            parser.exit(1, f"regenerate {FIXTURE}\n")
    else:
        FIXTURE.parent.mkdir(parents=True, exist_ok=True)
        FIXTURE.write_text(fixture)


if __name__ == "__main__":
    main()
