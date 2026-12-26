"""P73: PA transport routing proof for Logistical Sorter + Logistical Transporter graph.

Java oracles (`mekanism-src@ae01d09a2753`):
- `TileEntityLogisticalSorter.java:100-111, 118-171`: internal slot does not persist `Items`
  (`persists(ContainerType.ITEM) == false`), `delayTicks` resets to 10 (`TICKS_PER_HALF_SECOND`),
  deactivates when `delayTicks == 6` (4 ticks after transfer), filter priority precedes default
  auto-eject, `rr_target` (`SidedBlockPos`) persists across save/load.
- `TransporterTier.java:32-35`: exact pull amounts and speeds per tier —
  Basic `(1, 5)`, Advanced `(16, 10)`, Elite `(32, 20)`, Ultimate `(64, 50)`.
- `LogisticalTransporterBase.java:406-424, 543` & `TransporterStack.java:190`: mid-transit stacks
  serialize under lowercase `items` with `progress`, `original_location`, `path_type`, `color`,
  `item`, and resume delivery exactly once after restart without duplication or loss.
"""
import math

from region import Number, block_entity, handler, upgrade, verify_storage
from runner_source import Case, Scenario

SORTER_BLOCK = "mekanism:logistical_sorter"
BASIC_TRANSPORTER = "mekanism:basic_logistical_transporter"
ADVANCED_TRANSPORTER = "mekanism:advanced_logistical_transporter"
ELITE_TRANSPORTER = "mekanism:elite_logistical_transporter"
ULTIMATE_TRANSPORTER = "mekanism:ultimate_logistical_transporter"

# `TransporterTier.java:32-35`: `(pull_amount, speed_per_tick)`.
JAVA_TRANSPORTER_TIERS = {
    "basic": (1, 5),
    "advanced": (16, 10),
    "elite": (32, 20),
    "ultimate": (64, 50),
}

# `TileEntityLogisticalSorter.java:116-156`:
SORTER_COOLDOWN_TICKS = 10
SORTER_DEACTIVATE_AT_DELAY = 6

# `TileEntityLogisticalSorter.java:108-111`: the internal slot never persists `Items`; only the
# upgrade window (`component_upgrade.items`) persists.
SORTER_HANDLERS = ()
SORTER_UPGRADES = (upgrade(1, "minecraft:iron_ingot", 1),)


def _drive_transport_routing(command, prior_witness, reopen):
    """Places back chest -> logistical sorter -> ultimate transporter line -> east/south chests."""
    if reopen:
        witness = {k: tuple(v) for k, v in prior_witness.items()}
    else:
        witness = _place_route(command)

    # Stand outside the line so neither the pipes nor a neighbouring chest intercept the click.
    for name, block, dz in (
        ("sorter", SORTER_BLOCK, -2),
        ("dest_east", "minecraft:chest", -2),
        ("dest_south", "minecraft:chest", 2),
    ):
        x, y, z = witness[name]
        command("command", f"/tp @s {x + 0.5} {y} {z + dz + 0.5}")
        command("wait", "10")
        command("look-at-block", str(x), str(y), str(z))
        command("wait", "2")
        hit = command("interact", str(x), str(y), str(z))["block"]
        if hit["pos"] != [x, y, z] or hit["block"] != block:
            raise AssertionError(f"missed {name} at {(x, y, z)}: {hit}")
        # Allow four single-item cycles and delivery before inspecting either client menu.
        command("wait", "80" if name == "sorter" else "10")
        command("close")
    return witness


def _place_route(command):
    x, y, z = map(math.floor, command("state")["player"]["position"])
    y += 3
    source = (x - 1, y, z + 2)
    sorter = (x, y, z + 2)
    pipe_a = (x + 1, y, z + 2)
    pipe_b = (x + 2, y, z + 2)
    dest_east = (x + 3, y, z + 2)
    dest_south = (x + 2, y, z + 3)

    command("command", f"/fill {x - 2} {y - 1} {z} {x + 4} {y - 1} {z + 5} minecraft:stone")
    command("command", f"/fill {x - 2} {y} {z} {x + 4} {y + 2} {z + 5} minecraft:air")
    command("command", f"/setblock {source[0]} {source[1]} {source[2]} minecraft:chest")
    command("command", f"/setblock {sorter[0]} {sorter[1]} {sorter[2]} {SORTER_BLOCK}[facing=east]")
    command("command", f"/setblock {pipe_a[0]} {pipe_a[1]} {pipe_a[2]} {ULTIMATE_TRANSPORTER}")
    command("command", f"/setblock {pipe_b[0]} {pipe_b[1]} {pipe_b[2]} {ULTIMATE_TRANSPORTER}")
    command("command", f"/setblock {dest_east[0]} {dest_east[1]} {dest_east[2]} minecraft:chest")
    command("command", f"/setblock {dest_south[0]} {dest_south[1]} {dest_south[2]} minecraft:chest")
    command("wait", "10")
    return {
        "source": source,
        "sorter": sorter,
        "pipe_a": pipe_a,
        "pipe_b": pipe_b,
        "dest_east": dest_east,
        "dest_south": dest_south,
    }


def verify_sorter_state(entity, *, expect_rr_target=True):
    """Verifies sustained sorter NBT fields (`TileEntityLogisticalSorter.java:162-171`)."""
    for key in ("eject", "round_robin", "single_item"):
        val = entity.get(key)
        if not isinstance(val, Number) or val.kind != "b":
            raise AssertionError(f"sorter missing byte flag {key!r}: {val!r}")
    if expect_rr_target:
        rr = entity.get("rr_target")
        if not isinstance(rr, dict):
            raise AssertionError(f"sorter missing rr_target compound: {rr!r}")
        pos = rr.get("position")
        side = rr.get("side")
        if not isinstance(pos, Number) or pos.kind != "q":
            raise AssertionError(f"rr_target.position must be long: {pos!r}")
        if side not in ("down", "up", "north", "south", "west", "east"):
            raise AssertionError(f"rr_target.side invalid: {side!r}")


def verify_transporter_in_transit(entity, *, expected_stacks):
    """Verifies a saved Logistical Transporter's lowercase `items` in-transit list (`LogisticalTransporterBase.java:414-424`)."""
    if "ITEMS" in entity:
        raise AssertionError("unexpected uppercase ITEMS in transporter save (Java writes lowercase items)")
    rows = entity.get("items", [])
    if not isinstance(rows, list):
        raise AssertionError(f"transporter items must be a list, got {rows!r}")
    if len(rows) != len(expected_stacks):
        raise AssertionError(
            f"transporter items count: expected {len(expected_stacks)}, got {len(rows)}: {rows!r}"
        )
    for idx, (row, expected) in enumerate(zip(rows, expected_stacks)):
        progress = row.get("progress")
        if not isinstance(progress, Number) or progress.kind != "i" or not 0 <= progress.value <= 100:
            raise AssertionError(f"stack[{idx}] invalid int progress: {progress!r}")
        orig = row.get("original_location")
        if not isinstance(orig, Number) or orig.kind != "q":
            raise AssertionError(f"stack[{idx}] invalid long original_location: {orig!r}")
        if row.get("color") != expected["color"]:
            raise AssertionError(
                f"stack[{idx}] color: expected {expected['color']!r}, got {row.get('color')!r}"
            )
        item = row.get("item")
        if not isinstance(item, dict):
            raise AssertionError(f"stack[{idx}] missing item compound: {row!r}")
        item_type = item.get("type", {})
        if item_type.get("id") != expected["item"]:
            raise AssertionError(
                f"stack[{idx}] item id: expected {expected['item']!r}, got {item_type.get('id')!r}"
            )
        amount = item.get("amount")
        if amount != Number("q", expected["amount"]):
            raise AssertionError(
                f"stack[{idx}] amount: expected long {expected['amount']}, got {amount!r}"
            )


def inspect_transport_routing_save(save_dir, witness):
    """Verifies saved sorter + transporter + chest state before restart."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    sorter_pos = tuple(witness["sorter"])
    sorter_be = block_entity(region, sorter_pos, SORTER_BLOCK)
    verify_storage(sorter_be, SORTER_HANDLERS, SORTER_UPGRADES)
    verify_sorter_state(sorter_be, expect_rr_target=True)

    for key in ("eject", "round_robin", "single_item"):
        if sorter_be[key] != Number("b", 1):
            raise AssertionError(f"disabled sorter setting {key}: {sorter_be[key]!r}")

    # Either equal-cost branch can be first. The next target must name a real
    # destination and the exact face through which the final pipe enters it.
    targets = []
    for name, face in (("dest_east", "west"), ("dest_south", "north")):
        x, y, z = witness[name]
        packed = ((x & 0x3ffffff) << 38) | ((z & 0x3ffffff) << 12) | (y & 0xfff)
        if packed >= 1 << 63:
            packed -= 1 << 64
        targets.append({"position": Number("q", packed), "side": face})
    if sorter_be["rr_target"] not in targets:
        raise AssertionError(f"wrong routing target: {sorter_be['rr_target']!r}")

    for name in ("pipe_a", "pipe_b"):
        pos = tuple(witness[name])
        pipe = block_entity(region, pos, ULTIMATE_TRANSPORTER)
        conn = pipe.get("connection")
        if conn != ("i", bytes(24)):
            raise AssertionError(f"transporter at {pos} expected six NORMAL connection modes: {conn!r}")
        verify_transporter_in_transit(pipe, expected_stacks=[])

    for name in ("source", "dest_east", "dest_south"):
        chest = block_entity(region, tuple(witness[name]), "minecraft:chest")
        expected = [] if name == "source" else [handler(0, "minecraft:stone", 2)]
        if chest.get("Items") != expected:
            raise AssertionError(f"{name}: expected {expected!r}, got {chest.get('Items')!r}")


CASES = {
    "transport-sorter": Case(
        SORTER_BLOCK,
        SORTER_HANDLERS,
        SORTER_UPGRADES,
        ticks=200,
    ),
    "transport-routing-scenario": Scenario(
        drive=_drive_transport_routing,
        inspect_save=inspect_transport_routing_save,
        ticks=200,
    ),
}
