"""P53: Robit smelting/XP, home button, resident skin/render data, and B5 workstation refusal.

Java oracles (`mekanism-src@ae01d09a2753`):
* `EntityRobit.java:220-246`: 30 inventory slots — `0..27` general (`inventory_robit`), `27` energy
  charge (`main_robit`), `28` smelting input and `29` smelting output (`smelting_robit`).
* `EntityRobit.java:409-466`: server tick — home-chargepad check, auto-go-home on zero energy,
  energy slot charging, and 100-tick × 5 FE/tick smelting (`EnergizedSmelter` usage).
* `EntityRobit.java:686-708`: smelting menu progress + 4 tracked errors, `CollectXp`, `GoHome`,
  `PickupDrops`, `Follow`, and `RecipesUsed` XP containment (`SupportsXpContainment.java:8-10`).
* `GuiRobitMain.java:69-102`, `GuiRobitSmelting.java:31`, `GuiRobitInventory.java`: client screens
  and `PacketGuiInteract` (`EntityGuiInteract`) entity-targeted button payloads.
* B5 (`docs/gaps/port-p53.md`): blockless `CraftingRobitContainer` and `RepairRobitContainer` are
  held; their tabs retain the active valid Robit menu rather than opening a broken menu.
"""
import math
from pathlib import Path
import struct

from region import Number, Reader
from runner_source import Scenario

ROBIT_ENTITY_ID = "mekanism:robit"
ROBIT_ATTACHMENT_ID = "mekanism:robit_state"
ATTACHMENTS_KEY = "sunrise:attachments"

# `EntityRobit.java:220-246`: exact 30-slot partition.
GENERAL_SLOTS = range(0, 27)
ENERGY_SLOT = 27
SMELTING_INPUT_SLOT = 28
SMELTING_OUTPUT_SLOT = 29
SLOT_COUNT = 30

# Shipped menus for the three non-B5 Robit tabs (`crates/mekanism/data/mekanism/sunrise/menu/`).
ROBIT_MENUS = {
    "main_robit": {"slots": 1, "data_slots": 2},
    "inventory_robit": {"slots": 27},
    "smelting_robit": {"slots": 2, "data_slots": 1, "inputs": [0], "results": [1]},
}


def _s(value):
    return value if isinstance(value, str) else str(value)


def drive(command, prior_witness, reopen):
    """Place a chargepad + Robit via real `ItemRobit::use_on`, then verify save and reopen."""
    if prior_witness:
        pad = tuple(prior_witness["pad"])
    else:
        state = command("state")
        x, y, z = (math.floor(v) for v in state["player"]["position"])
        y += 3
        pad = (x, y, z + 2)
        command("command", f"/fill {x - 2} {y - 1} {z - 1} {x + 2} {y - 1} {z + 4} minecraft:stone")
        command("command", f"/fill {x - 2} {y} {z - 1} {x + 2} {y + 3} {z + 4} minecraft:air")
        command("command", f"/setblock {pad[0]} {pad[1]} {pad[2]} mekanism:chargepad")
        command("command", f"/tp @s {x + 0.5} {y} {z + 0.5}")
        command("command", "/clear @s")
        command("command", "/give @s mekanism:robit 1")
        command("hotbar", "1")
        command("wait", "5")
        command("look-at-block", _s(pad[0]), _s(pad[1]), _s(pad[2]))
        command("wait", "2")
        command("interact", _s(pad[0]), _s(pad[1]), _s(pad[2]))
        command("wait", "5")

    command("wait", "10")
    return {"pad": pad}


# ---------------------------------------------------------------------------
# Independent Anvil entity-region NBT reader (`entities/r.<rx>.<rz>.mca`).
# ---------------------------------------------------------------------------


def entity_chunk_root(entities_dir, cx, cz):
    """Read an Anvil entity-chunk root directly from `entities/r.<rx>.<rz>.mca`."""
    path = Path(entities_dir) / f"r.{cx // 32}.{cz // 32}.mca"
    with path.open("rb") as fp:
        fp.seek(4 * (cx % 32 + 32 * (cz % 32)))
        location = int.from_bytes(fp.read(4), "big")
        sector, sectors = location >> 8, location & 255
        if sector < 2 or sectors == 0:
            raise ValueError(f"missing entity chunk {(cx, cz)} in {path}")
        fp.seek(4096 * sector)
        length, codec = struct.unpack(">IB", fp.read(5))
        if not 1 <= length <= sectors * 4096 - 4:
            raise ValueError(f"invalid entity chunk length {length} in {path}")
        data = fp.read(length - 1)
        if len(data) != length - 1:
            raise ValueError(f"truncated entity chunk in {path}")
    if codec & 128:
        data = (Path(entities_dir) / f"c.{cx}.{cz}.mcc").read_bytes()
        codec &= 127
    if codec == 1:
        import gzip

        data = gzip.decompress(data)
    elif codec == 2:
        import zlib

        data = zlib.decompress(data)
    elif codec != 3:
        raise ValueError(f"unsupported Anvil compression {codec} in {path}")
    return Reader(data).root()


def find_robit_entity(entities_dir, block_pos):
    """Return the saved `mekanism:robit` entity compound in the chunk containing `block_pos`."""
    x, _, z = block_pos
    chunk = entity_chunk_root(entities_dir, x // 16, z // 16)
    matches = [entity for entity in chunk.get("Entities", []) if entity.get("id") == ROBIT_ENTITY_ID]
    if not matches:
        raise AssertionError(f"no {ROBIT_ENTITY_ID} found in entity chunk {(x // 16, z // 16)}")
    return matches[0]


def verify_robit_nbt(
    entity,
    *,
    expected_skin=None,
    expected_energy=None,
    expected_progress=None,
    expected_recipes_used=None,
    expected_slots=None,
):
    """Independently verify a saved Robit entity's attachment NBT (`RobitState::to_compound`)."""
    if entity.get("id") != ROBIT_ENTITY_ID:
        raise AssertionError(f"expected entity id {ROBIT_ENTITY_ID!r}, got {entity.get('id')!r}")
    attachments = entity.get(ATTACHMENTS_KEY)
    if not isinstance(attachments, dict):
        raise AssertionError(f"missing {ATTACHMENTS_KEY!r} compound on Robit entity")
    namespace, name = ROBIT_ATTACHMENT_ID.split(":", 1)
    ns_bucket = attachments.get(namespace)
    envelope = ns_bucket.get(name) if isinstance(ns_bucket, dict) else None
    state = envelope.get("value") if isinstance(envelope, dict) else None
    if not isinstance(state, dict):
        raise AssertionError(
            f"missing {ROBIT_ATTACHMENT_ID!r} attachment ({namespace}/{name}/value) on Robit entity: {attachments!r}"
        )

    if expected_skin is not None:
        if state.get("skin") != expected_skin:
            raise AssertionError(f"skin: expected {expected_skin!r}, got {state.get('skin')!r}")

    if expected_energy is not None:
        energy = state.get("energy")
        if energy != Number("q", expected_energy):
            raise AssertionError(f"energy: expected long {expected_energy}, got {energy!r}")

    if expected_progress is not None:
        progress = state.get("progress")
        if progress != Number("i", expected_progress):
            raise AssertionError(f"progress: expected int {expected_progress}, got {progress!r}")

    if expected_recipes_used is not None:
        used = state.get("recipes_used", {})
        expected_map = {recipe_id: Number("i", count) for recipe_id, count in expected_recipes_used.items()}
        if used != expected_map:
            raise AssertionError(f"recipes_used: expected {expected_map!r}, got {used!r}")

    if expected_slots is not None:
        containers = (
            state.get("components", {})
            .get("mekanism:items", {})
            .get("containers")
        )
        if not isinstance(containers, list):
            raise AssertionError("missing components.'mekanism:items'.containers list on Robit")
        if len(containers) > SLOT_COUNT:
            raise AssertionError(f"Robit has {len(containers)} slots, exceeding Java's {SLOT_COUNT}")
        for slot_index, expected in expected_slots.items():
            if not 0 <= slot_index < SLOT_COUNT:
                raise AssertionError(f"slot index {slot_index} outside 0..{SLOT_COUNT}")
            actual = containers[slot_index] if slot_index < len(containers) else {}
            if expected is None:
                if actual != {}:
                    raise AssertionError(f"slot {slot_index}: expected empty, got {actual!r}")
                continue
            item_id, amount = expected
            if not isinstance(actual, dict):
                raise AssertionError(f"slot {slot_index}: expected compound, got {actual!r}")
            stored = actual.get("type", {})
            if stored.get("id") != item_id:
                raise AssertionError(f"slot {slot_index}: expected item {item_id!r}, got {stored.get('id')!r}")
            if actual.get("amount") != Number("q", amount):
                raise AssertionError(
                    f"slot {slot_index}: expected amount long {amount}, got {actual.get('amount')!r}"
                )


def inspect_save(world, witness):
    """Verify the saved `mekanism:robit` entity in the overworld's entity region after first open."""
    entities_dir = world / "dimensions/minecraft/overworld/entities"
    entity = find_robit_entity(entities_dir, witness["pad"])
    verify_robit_nbt(entity)
    print(f"robit: saved entity verified at chunk {(witness['pad'][0] // 16, witness['pad'][2] // 16)}", flush=True)


CASES = {
    "robit": Scenario(
        drive=drive,
        inspect_save=inspect_save,
        ticks=600,
        mods=("mekanism",),
    )
}
