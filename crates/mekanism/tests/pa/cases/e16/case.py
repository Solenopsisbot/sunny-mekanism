"""E16 on the PA runner: QIO Importer, QIO Exporter, Drive Array control, Dashboard, and Redstone Adapter.

Java oracle (`mekanism-src@ae01d09a2753`):

| block | Java source | slots | persistent handlers (`Items`) | upgrades (`component_upgrade.items`) |
|---|---|---|---|---|
| `qio_drive_array` | `TileEntityQIODriveArray.java:41,55-66`; `QIODriveSlot.java:19,28-34` | 12 (`2×6` drives) | 12 (`0..12`, real persistent drive slots, external closed) | none |
| `qio_dashboard` | `TileEntityQIODashboard.java:45-60`; `QIOItemViewerContainer.java:185-194` | 30 (`3×(9+1)` grids) | 30 (`0..30`, results at `9, 19, 29`, read-only container) | none |
| `qio_importer` | `TileEntityQIOImporter.java`; `TileEntityMekanism.java:1229-1231`; `MekanismTileContainer.java:77-90` | 2 (`block_slots: [null, null]`) | 0 (no inventory) | 2 (input `0`, output `1`, result position `1`) |
| `qio_exporter` | `TileEntityQIOExporter.java:86-97`; `InternalInventorySlot.java:15-23`; `MekanismTileContainer.java:77-90` | 2 (`block_slots: [null, null]`) | 0 (`persists(ITEM) == false`; 1 transient back `InternalInventorySlot`) | 2 (input `0`, output `1`, result position `1`) |
| `qio_redstone_adapter` | `TileEntityQIORedstoneAdapter.java` | 0 | 0 | none |

`test_e16.py` checks these cases against Java's contracts, all shipped E16 menu JSON files,
`runner_source.discover`/`stage_packages`, and negative-chunk synthetic Anvil `.mca` region
verification via `region.verify_storage` (explicitly rejecting any transient buffer row in
`Items` on the importer/exporter while requiring the patched drive row in `Items` on the drive array).
"""
import struct

from region import Number, handler, upgrade
from runner_source import Case

# `TileComponentUpgrade.java:257-262` and `IListContainerType.java:80-108`: only occupied rows
# are serialized under lowercase `component_upgrade.items`. Both QIO transfer blocks empty
# upgrade input (0) and leave exactly component index 1 occupied.
UPGRADE_OUTPUT_ONLY = (upgrade(1, "minecraft:iron_ingot", 3),)

# Control QIO drive patch (`MekanismItems.java:116`, `DriveMetadata.java`, `DriveContents.java`):
# non-default `mekanism:drive_metadata` and `mekanism:drive_contents` so the engine serializes an
# explicit `components` patch in `Items` at a non-zero drive slot (`DRIVE_SLOT = 5`, row 0 col 5).
DRIVE_SLOT = 5
DRIVE_UUID_MSB = 0x0123456789ABCDEF
DRIVE_UUID_LSB = 0x1122334455667788
DRIVE_STORED_COUNT = 42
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

CASES = {
    # QIO Importer (`TileEntityQIOImporter.java`, `MekanismTileContainer.java:77-90`):
    # `block_slots: [null, null]`, no persistent handler slots (`Items` empty), result position 1,
    # upgrade output only at component index 1 across abort -> commit -> save -> reopen.
    "e16-qio_importer": Case(
        "mekanism:qio_importer",
        (),
        UPGRADE_OUTPUT_ONLY,
    ),
    # QIO Exporter (`TileEntityQIOExporter.java:86-97`, `InternalInventorySlot.java:15-23`):
    # `block_slots: [null, null]`, hidden back `ITEMS` connectivity without a persistent external
    # slot; the observer fills the internal export buffer separately and leaves it occupied through
    # save to prove disk has NO buffer row in `Items` and EXACTLY component index 1 in
    # `component_upgrade.items`, and the reopened internal buffer is empty.
    "e16-qio_exporter": Case(
        "mekanism:qio_exporter",
        (),
        UPGRADE_OUTPUT_ONLY,
    ),
    # QIO Drive Array control (`TileEntityQIODriveArray.java:41,55-66`, `QIODriveSlot.java:19,28-34`):
    # an occupied drive slot remains a real persistent engine item slot in `Items` (distinct from
    # importer/exporter's transient buffer) and survives save/reopen with exact slot index 5 and
    # component patch (`mekanism:drive_metadata` + `mekanism:drive_contents`), with no upgrades.
    "e16-qio_drive_array": Case(
        "mekanism:qio_drive_array",
        (handler(DRIVE_SLOT, "mekanism:qio_drive_base", 1, DRIVE_PATCH),),
        (),
    ),
    # QIO Dashboard (`TileEntityQIODashboard.java:45-60`, `QIOItemViewerContainer.java:185-194`):
    # 30 persistent container slots across three 9+1 crafting windows (results at 9, 19, 29),
    # no upgrades; seeds non-crafting input slots 0 (window 0) and 10 (window 1) so result slots
    # remain empty (a single `oak_planks` matches vanilla's `oak_button` recipe in live Sunrise).
    "e16-qio_dashboard": Case(
        "mekanism:qio_dashboard",
        (
            handler(0, "minecraft:cobblestone", 2),
            handler(10, "minecraft:stick", 1),
        ),
        (),
    ),
    # QIO Redstone Adapter (`TileEntityQIORedstoneAdapter.java`):
    # 0 container slots, no upgrades, 8 synced data slots + 1 target-item payload.
    "e16-qio_redstone_adapter": Case(
        "mekanism:qio_redstone_adapter",
        (),
        (),
    ),
}
