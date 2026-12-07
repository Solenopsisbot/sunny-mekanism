"""Read a single Anvil chunk independently of the game's save and stack codecs."""
from dataclasses import dataclass
import gzip
from io import BytesIO
import struct
import zlib


@dataclass(frozen=True)
class Number:
    """Retain the NBT width, including inside a stack's component patch."""
    kind: str
    value: int | float


class Reader:
    numbers = {1: "b", 2: "h", 3: "i", 4: "q", 5: "f", 6: "d"}

    def __init__(self, data):
        self.stream = BytesIO(data)

    def read(self, size):
        if size < 0:
            raise ValueError("negative NBT length")
        data = self.stream.read(size)
        if len(data) != size:
            raise ValueError("truncated NBT")
        return data

    def unpack(self, fmt):
        return struct.unpack(">" + fmt, self.read(struct.calcsize(">" + fmt)))[0]

    def string(self):
        data = self.read(self.unpack("H")).replace(b"\xc0\x80", b"\0")
        text = data.decode("utf-8", "surrogatepass")
        return text.encode("utf-16-be", "surrogatepass").decode("utf-16-be", "surrogatepass")

    def payload(self, kind):
        if kind in self.numbers:
            fmt = self.numbers[kind]
            return Number(fmt, self.unpack(fmt))
        if kind == 8:
            return self.string()
        if kind == 10:
            fields = {}
            while child := self.unpack("B"):
                key = self.string()
                if key in fields:
                    raise ValueError(f"duplicate NBT key {key!r}")
                fields[key] = self.payload(child)
            return fields
        if kind in (7, 9, 11, 12):
            child = self.unpack("B") if kind == 9 else None
            length = self.unpack("i")
            if length < 0:
                raise ValueError("negative NBT collection length")
            if kind == 9:
                return [self.payload(child) for _ in range(length)]
            fmt = {7: "b", 11: "i", 12: "q"}[kind]
            return (fmt, self.read(struct.calcsize(fmt) * length))
        raise ValueError(f"unknown NBT tag {kind}")

    def root(self):
        if self.unpack("B") != 10:
            raise ValueError("expected a named root compound")
        self.string()
        result = self.payload(10)
        if self.stream.read(1):
            raise ValueError("trailing bytes after chunk NBT")
        return result


def block_entity(region, pos, block):
    x, y, z = pos
    cx, cz = x // 16, z // 16
    path = region / f"r.{cx // 32}.{cz // 32}.mca"
    with path.open("rb") as fp:
        fp.seek(4 * (cx % 32 + 32 * (cz % 32)))
        location = int.from_bytes(fp.read(4), "big")
        sector, sectors = location >> 8, location & 255
        if sector < 2 or sectors == 0:
            raise ValueError(f"missing chunk {(cx, cz)} in {path}")
        fp.seek(4096 * sector)
        length, codec = struct.unpack(">IB", fp.read(5))
        if not 1 <= length <= sectors * 4096 - 4:
            raise ValueError(f"invalid chunk length {length} in {path}")
        data = fp.read(length - 1)
        if len(data) != length - 1:
            raise ValueError(f"truncated chunk in {path}")
    if codec & 128:
        data = (region / f"c.{cx}.{cz}.mcc").read_bytes()
        codec &= 127
    if codec == 1:
        data = gzip.decompress(data)
    elif codec == 2:
        data = zlib.decompress(data)
    elif codec != 3:
        raise ValueError(f"unsupported Anvil compression {codec} in {path}")
    chunk = Reader(data).root()
    if (chunk["xPos"], chunk["zPos"]) != (Number("i", cx), Number("i", cz)):
        raise AssertionError(f"wrong chunk in {path} for {pos}")
    coords = [Number("i", n) for n in (x, y, z)]
    matches = [be for be in chunk["block_entities"] if [be[k] for k in "xyz"] == coords]
    if len(matches) != 1 or matches[0]["id"] != block:
        raise AssertionError(f"expected exactly one {block} at {pos} in {path}, found {matches}")
    return matches[0]


def handler(slot, item, count, patch=None):
    row = {"Slot": Number("b", slot), "id": item, "count": Number("i", count)}
    if patch is not None:
        row["components"] = patch
    return row


def upgrade(slot, item, amount, patch=None):
    stack = {"id": item, "count": Number("i", 1)}
    if patch is not None:
        stack["components"] = patch
    return {"container": Number("b", slot),
            "stored": {"type": stack, "amount": Number("q", amount)}}


def verify_storage(entity, handlers, upgrades):
    def compare(label, rows, key, expected):
        if not isinstance(rows, list):
            raise AssertionError(f"{label} must be a list, got {rows!r}")

        def indexed(records):
            result = {}
            for row in records:
                index = row[key]
                if not isinstance(index, Number) or index.kind != "b" or index.value in result:
                    raise AssertionError(f"{label} contains invalid or repeated {key} {index}")
                result[index.value] = row
            return result

        if indexed(rows) != indexed(expected):
            raise AssertionError(f"{label}: expected {expected!r}, got {rows!r}")

    compare("Items", entity.get("Items", []), "Slot", handlers)
    component = entity.get("component_upgrade", {})
    if "Items" in component:
        raise AssertionError("unexpected uppercase Items in component_upgrade")
    compare("component_upgrade.items", component.get("items", []), "container", upgrades)
