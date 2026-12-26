"""P84 PA cases for real multiplayer updates, world lifecycle, and portable QIO interoperability.

Java oracles (`mekanism-src@ae01d09a2753`):
* `MekanismContainer.java:647-690`: per-player `broadcastChanges` / `sendAllDataToRemote` via
  `PacketUpdateContainer` (`mekanism:update_container`), carrying `MenuOpening` (window +
  generation) so reusing a numeric window id never accepts a late payload from an older generation.
* `QIOFrequency.java:521-556, 557-568`: `onDeactivate` / `update` / `onRemove`, viewer subscriber
  lifecycle (`playersViewingItems`), incremental item deltas (`PacketUpdateItemViewer` ->
  `mekanism:update_qio`), and `killItemViewer` (`mekanism:kill_qio`).
* `TileEntityQIOComponent.java:27-31, 47-83`: QIO frequency tracking, colour/active update tags,
  and reduced tile updates via `TileEntityUpdateable.sendUpdatePacket` -> `PacketUpdateTile`
  (`mekanism:update_tile`).
* `PacketPlayerData.java:13-43`, `PacketResetPlayerClient.java:12-28`, `CommonPlayerTracker.java:51-75`,
  `PacketGearStateUpdate.java:33-43`, `PlayerState.java:64-156`: tracking-scoped gear broadcast,
  direct start-tracking sync, and client reset without cross-player corruption or loopback.
* `PortableQIODashboardInventory.java:31-56`, `PortableQIODashboardContainer.java:128-146`:
  portable QIO dashboard interoperability with a block dashboard on the same `QIOFrequency`,
  held-item swap protection (`PortableHandGuard`), and explicit `GAP(B5)` refusal for mutable
  bound-hand `Back` / crafting-grid writes.
"""
import math
import struct

from region import Number, block_entity, handler, upgrade, verify_storage
from runner_source import Scenario

CORE_MODS = ("mekanism",)
GUEST_B = "GuestB"
MULTIPLAYER_GUESTS = (GUEST_B,)

# Wire payload channel identifiers (`crates/mekanism-network/src/to_client/`).
PLAYER_DATA_CHANNEL = "mekanism:player_data"
RESET_CLIENT_CHANNEL = "mekanism:reset_client"
UPDATE_CONTAINER_CHANNEL = "mekanism:update_container"
UPDATE_TILE_CHANNEL = "mekanism:update_tile"
UPDATE_QIO_CHANNEL = "mekanism:update_qio"
KILL_QIO_CHANNEL = "mekanism:kill_qio"

# Shipped menus exercised by P84 multiplayer & portable QIO cases
# (`MekanismContainerTypes.java:147-166`).
SHIPPED_MENUS = {
    "enrichment_chamber": {
        "slots": 5,
        "data_slots": 18,
        "results": [1, 3],
        "block_slots": [None, None, 0, 1, 2],
    },
    "qio_importer": {
        "slots": 2,
        "data_slots": 6,
        "results": [1],
        "block_slots": [None, None],
    },
    "qio_exporter": {
        "slots": 2,
        "data_slots": 7,
        "results": [1],
        "block_slots": [None, None],
    },
    "qio_drive_array": {
        "slots": 12,
        "data_slots": 2,
    },
    "qio_dashboard": {
        "slots": 30,
        "data_slots": 3,
        "results": [9, 19, 29],
    },
    "portable_qio_dashboard": {
        "slots": 30,
        "results": [9, 19, 29],
    },
    "qio_frequency_select_tile": {
        "slots": 0,
        "data_slots": 0,
        "player_inventory": False,
    },
    "qio_frequency_select_item": {
        "slots": 0,
        "player_inventory": False,
    },
}

# Explicit held boundaries preserved on pinned `port-integration@8d3bb1e17ab`
# (`docs/briefs/next-2.md` §Blocked B5/B8/B9/B13 & `docs/gaps/port-p70.md`).
EXPLICIT_GAPS = {
    "B5": "Portable QIO Dashboard Back & mutable bound-hand crafting-grid writes refuse via PortableDashboardRefusal::MutableBoundHandUnsupported",
    "B8": "Initial block_entity_update_tag level lookup and client-side chunk-eviction retirement remain pending upstream callbacks",
    "B9": "Immutable named-level remote attachment read and lazy capability decline remain explicitly refused when unavailable",
}

# Independent QIO drive patch matching `MekanismItems.java:116` (base drive: 16,000 items / 128 types).
DRIVE_SLOT = 0
DRIVE_UUID_MSB = 0x1111222233334444
DRIVE_UUID_LSB = 0x5555666677778888
DRIVE_STORED_COUNT = 10
DRIVE_PATCH = {
    "mekanism:drive_metadata": {
        "count": Number("q", DRIVE_STORED_COUNT),
        "types": Number("i", 1),
        "capacity": {
            "count": Number("q", 16_000),
            "types": Number("i", 128),
        },
    },
    "mekanism:drive_contents": (
        "q",
        struct.pack(">3q", DRIVE_UUID_MSB, DRIVE_UUID_LSB, DRIVE_STORED_COUNT),
    ),
}

WINDOWS_IMPORTER_UPGRADES = (upgrade(1, "minecraft:iron_ingot", 3),)
PORTABLE_DRIVE_HANDLERS = (handler(DRIVE_SLOT, "mekanism:qio_drive_base", 1, DRIVE_PATCH),)


def _require_guest(guests):
    if not guests or GUEST_B not in guests:
        raise AssertionError(f"expected LAN guest {GUEST_B!r}, got {guests!r}")
    return guests[GUEST_B]


def _interact_block(command, pos, expected_block, stand):
    command("command", "/tp @s " + " ".join(map(str, stand)))
    command("wait", "10")
    command("goto", *map(str, stand), "--near", "0.8")
    command("look-at-block", *map(str, pos))
    command("wait", "2")
    target = command("status")["target"]
    if not target or target["pos"] != list(pos) or target["block"] != expected_block:
        raise AssertionError(f"expected {expected_block} at {pos}, got {target}")
    click = command("interact", *map(str, pos))
    if click["block"]["pos"] != list(pos) or click["block"]["block"] != expected_block:
        raise AssertionError(f"interaction missed {expected_block} at {pos}: {click}")


def _wait_guest_menu(guest, expected):
    marker = guest.marker.with_suffix(".client")
    for _ in range(100):
        if marker.is_file() and (actual := marker.read_text()):
            if actual != expected:
                raise AssertionError(f"guest expected {expected}, opened {actual}")
            return
        guest("wait", "2")
    raise AssertionError(f"guest never opened {expected}")


def _check_dashboard(guest, original_slot, selected):
    inventory = guest("inventory")
    original = inventory["hotbar"][original_slot - 1]
    if (inventory["selected"] != selected or inventory["carried"] is not None
            or original["item"] != "mekanism:portable_qio_dashboard" or original["count"] != 1):
        raise AssertionError(f"portable dashboard moved during hand change: {inventory}")


def _use_portable_dashboard_and_swap(guest, stand, reopen):
    guest("command", "/tp @s " + " ".join(map(str, stand)))
    guest("wait", "10")
    # use-item right-clicks the current target. Face open sky, away from both blocks.
    guest("look", "0", "-90")
    dashboard = "mekanism:portable_qio_dashboard"
    selected = guest("select", dashboard)["selected"]
    # ItemSecurityUtils.claimOrOpenGui consumes the first use to claim a fresh item.
    # A returning player must already have the claimed stack from the previous save.
    if not reopen:
        guest("use-item")
        guest("wait", "5")  # Let the normal right-click delay expire.
    for _ in range(100):
        held = guest("inventory")["hotbar"][selected - 1]
        if held["item"] == dashboard and '"mekanism:owner"' in held.get("components", ""):
            break
        guest("wait", "2")
    else:
        raise AssertionError(f"missing dashboard owner (reopen={reopen}): {held}")
    guest("use-item")
    _wait_guest_menu(guest, dashboard)
    # The observer submitted a number-key swap. Allow the server correction to arrive.
    guest("wait", "10")
    _check_dashboard(guest, selected, selected)
    if guest("state")["screen"] != "container":
        raise AssertionError("protected swap closed the portable dashboard")
    other_slot = 2 if selected == 1 else 1
    guest("select", str(other_slot))
    guest("wait-for", "screen", "playing", "--timeout", "30")
    _check_dashboard(guest, selected, other_slot)
    _use_linked_dashboard(guest, selected, reopen)


def _use_linked_dashboard(guest, original, reopen):
    # The server gives this same player a separate linked stack after the unlinked close.
    slot = 9 if reopen else 8
    for _ in range(100):
        linked = guest("inventory")["hotbar"][slot - 1]
        if (linked and linked["item"] == "mekanism:portable_qio_dashboard"
                and '"mekanism:qio_frequency"' in linked.get("components", "")):
            break
        guest("wait", "2")
    else:
        raise AssertionError(f"linked dashboard never arrived: {linked}")
    guest("select", str(slot))
    guest("wait", "5")
    guest("use-item")
    # Only the guest's live ClientView can authorize the server to invalidate this opening.
    signal = guest.marker.with_name("linked-reopen" if reopen else "linked-first")
    for _ in range(100):
        if signal.is_file() and signal.read_text() == "PAStorage":
            break
        guest("wait", "2")
    else:
        raise AssertionError("guest never received the linked drive inventory")
    guest("wait-for", "screen", "playing", "--timeout", "30")
    guest("wait", "5")
    _check_dashboard(guest, original, slot)
    held = guest("inventory")["hotbar"][slot - 1]
    if reopen:
        if held != linked:
            raise AssertionError(f"frequency removal modified dashboard: {linked} -> {held}")
    elif not held or held["item"] != "minecraft:stone" or held["count"] != 7:
        raise AssertionError(f"linked close overwrote replacement: {held}")


def drive_multiplayer_windows(command, prior_witness, reopen, *, guests=None):
    """Host opens `qio_importer` while GuestB joins over LAN and opens `enrichment_chamber` independently."""
    guest = _require_guest(guests)
    if prior_witness:
        importer = tuple(prior_witness["importer"])
        chamber = tuple(prior_witness["chamber"])
    else:
        x, y, z = map(math.floor, command("state")["player"]["position"])
        y += 3
        importer = (x, y, z + 2)
        chamber = (x + 2, y, z + 2)
        command("command", f"/fill {x - 1} {y - 1} {z - 1} {x + 4} {y - 1} {z + 4} minecraft:stone")
        command("command", f"/fill {x - 1} {y} {z - 1} {x + 4} {y + 3} {z + 4} minecraft:air")
        command("command", f"/setblock {importer[0]} {importer[1]} {importer[2]} mekanism:qio_importer")
        command("command", f"/setblock {chamber[0]} {chamber[1]} {chamber[2]} mekanism:enrichment_chamber")
        command("wait", "10")

    host_stand = (importer[0] + 0.5, importer[1], importer[2] - 1.5)
    guest_stand = (chamber[0] + 0.5, chamber[1], chamber[2] - 1.5)
    _interact_block(command, importer, "mekanism:qio_importer", host_stand)
    command("wait", "10")
    _interact_block(guest, chamber, "mekanism:enrichment_chamber", guest_stand)
    _wait_guest_menu(guest, "mekanism:enrichment_chamber")
    guest("close")
    guest("wait", "5")
    command("wait", "10")
    return prior_witness or {"importer": importer, "chamber": chamber, "guest": GUEST_B}


def inspect_multiplayer_windows_save(save_dir, witness):
    """Independently inspects saved `qio_importer` NBT before process restart."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    importer_pos = tuple(witness["importer"])
    be = block_entity(region, importer_pos, "mekanism:qio_importer")
    verify_storage(be, (), WINDOWS_IMPORTER_UPGRADES)
    return be


def _wait_dimension(guest, dimension):
    for _ in range(100):
        if guest("state")["dimension"] == dimension:
            guest("wait-for", "loaded", "--timeout", "300")
            return
        guest("wait", "2")
    raise AssertionError(f"guest did not reach {dimension}")


def drive_multiplayer_lifecycle(command, prior_witness, reopen, *, guests=None):
    """Host and GuestB open `qio_dashboard` + `qio_drive_array`; GuestB changes dimension and disconnects."""
    guest = _require_guest(guests)
    if prior_witness:
        dashboard = tuple(prior_witness["dashboard"])
        drive_array = tuple(prior_witness["drive_array"])
    else:
        x, y, z = map(math.floor, command("state")["player"]["position"])
        y += 3
        dashboard = (x, y, z + 2)
        drive_array = (x + 1, y, z + 2)
        command("command", f"/fill {x - 1} {y - 1} {z - 1} {x + 3} {y - 1} {z + 4} minecraft:stone")
        command("command", f"/fill {x - 1} {y} {z - 1} {x + 3} {y + 3} {z + 4} minecraft:air")
        command("command", f"/setblock {dashboard[0]} {dashboard[1]} {dashboard[2]} mekanism:qio_dashboard")
        command("command", f"/setblock {drive_array[0]} {drive_array[1]} {drive_array[2]} mekanism:qio_drive_array")
        command("wait", "10")

    host_stand = (dashboard[0] + 0.5, dashboard[1], dashboard[2] - 1.5)
    guest_stand = (drive_array[0] + 0.5, drive_array[1], drive_array[2] - 1.5)
    _interact_block(command, dashboard, "mekanism:qio_dashboard", host_stand)
    command("wait", "10")
    if reopen:
        guest(
            "command",
            f"/execute in minecraft:overworld run tp @s {guest_stand[0]} {guest_stand[1]} {guest_stand[2]}",
        )
        _wait_dimension(guest, "minecraft:overworld")
    _interact_block(guest, drive_array, "mekanism:qio_drive_array", guest_stand)
    _wait_guest_menu(guest, "mekanism:qio_drive_array")
    if not reopen:
        guest("command", "/execute in minecraft:the_nether run tp @s 0.5 100 0.5")
        _wait_dimension(guest, "minecraft:the_nether")
    guest.disconnect()
    command("wait", "10")
    return prior_witness or {"dashboard": dashboard, "drive_array": drive_array, "guest": GUEST_B}


def inspect_multiplayer_lifecycle_save(save_dir, witness):
    """Independently inspects saved `qio_dashboard` and `qio_drive_array` before process restart."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    dash_pos = tuple(witness["dashboard"])
    dash_be = block_entity(region, dash_pos, "mekanism:qio_dashboard")
    verify_storage(dash_be, (), ())
    block_entity(region, tuple(witness["drive_array"]), "mekanism:qio_drive_array")
    return dash_be


def drive_portable_qio_interop(command, prior_witness, reopen, *, guests=None):
    """Host opens placed `qio_dashboard` while GuestB opens held `portable_qio_dashboard` and swaps slot."""
    guest = _require_guest(guests)
    if prior_witness:
        dashboard = tuple(prior_witness["dashboard"])
        drive_array = tuple(prior_witness["drive_array"])
    else:
        x, y, z = map(math.floor, command("state")["player"]["position"])
        y += 3
        dashboard = (x, y, z + 2)
        drive_array = (x + 1, y, z + 2)
        command("command", f"/fill {x - 1} {y - 1} {z - 1} {x + 3} {y - 1} {z + 4} minecraft:stone")
        command("command", f"/fill {x - 1} {y} {z - 1} {x + 3} {y + 3} {z + 4} minecraft:air")
        command("command", f"/setblock {dashboard[0]} {dashboard[1]} {dashboard[2]} mekanism:qio_dashboard")
        command("command", f"/setblock {drive_array[0]} {drive_array[1]} {drive_array[2]} mekanism:qio_drive_array")
        command("command", f"/give {GUEST_B} mekanism:portable_qio_dashboard 1")
        command("wait", "10")

    host_stand = (dashboard[0] + 0.5, dashboard[1], dashboard[2] - 1.5)
    guest_stand = (drive_array[0] + 0.5, drive_array[1], drive_array[2] - 1.5)
    _interact_block(command, dashboard, "mekanism:qio_dashboard", host_stand)
    command("wait", "10")
    _use_portable_dashboard_and_swap(guest, guest_stand, reopen)
    command("wait", "10")
    return prior_witness or {"dashboard": dashboard, "drive_array": drive_array, "guest": GUEST_B}


def inspect_portable_qio_save(save_dir, witness):
    """Independently inspects saved `qio_drive_array` with its patched drive before process restart."""
    region = save_dir / "dimensions/minecraft/overworld/region"
    drive_pos = tuple(witness["drive_array"])
    drive_be = block_entity(region, drive_pos, "mekanism:qio_drive_array")
    verify_storage(drive_be, PORTABLE_DRIVE_HANDLERS, ())
    return drive_be


CASES = {
    "multiplayer-windows": Scenario(
        drive=drive_multiplayer_windows,
        inspect_save=inspect_multiplayer_windows_save,
        ticks=200,
        mods=CORE_MODS,
        guests=MULTIPLAYER_GUESTS,
    ),
    "multiplayer-lifecycle": Scenario(
        drive=drive_multiplayer_lifecycle,
        inspect_save=inspect_multiplayer_lifecycle_save,
        ticks=200,
        mods=CORE_MODS,
        guests=MULTIPLAYER_GUESTS,
    ),
    "multiplayer-portable-qio": Scenario(
        drive=drive_portable_qio_interop,
        inspect_save=inspect_portable_qio_save,
        ticks=200,
        mods=CORE_MODS,
        guests=MULTIPLAYER_GUESTS,
    ),
}
