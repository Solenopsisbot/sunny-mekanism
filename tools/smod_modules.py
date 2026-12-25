"""Lower the Mekanism production crates to modules of their owning SDK roots.

Sunrise's registry compiler binds SDK externs at mod roots. The core root owns
every helper in its closure. Addons name those modules through the declared
mekanism dependency, so their public signatures use the same Rust types.
"""

from __future__ import annotations

import re
import tomllib


# Match path heads only in code. Consume literals and comments before looking
# for paths, including raw strings with embedded quotes and nested comments.
_TOKEN = re.compile(
    r'//[^\n]*|/\*|\b(?:br|cr|r)(?P<hash>\#*)".*?"(?P=hash)'
    r'|"(?:[^"\\]|\\.)*"|\'(?:[^\'\\]|\\.)\''
    r'|(?<![\w:$])(?:::)?(?P<head>crate|mekanism_\w+)\b(?=\s*::)',
    re.DOTALL,
)
_COMMENT = re.compile(r'/\*|\*/')


def qualify_paths(source: str, module: str | None, owners: dict[str, str]) -> str:
    """Resolve local paths in the generated crate without editing string data."""
    parts = []
    start = pos = 0
    while match := _TOKEN.search(source, pos):
        pos = match.end()
        if match[0] == "/*":
            depth = 1
            while depth:
                delimiter = _COMMENT.search(source, pos)
                if not delimiter:
                    raise ValueError("unterminated Rust block comment")
                depth += 1 if delimiter[0] == "/*" else -1
                pos = delimiter.end()
            continue
        head = match["head"]
        if head == "crate" and module:
            replacement = f"crate::{module}"
        elif head in owners:
            replacement = f"{owners[head]}::{head}"
        else:
            continue
        parts.extend((source[start:match.start()], replacement))
        start = pos
    return "".join(parts) + source[start:]


def as_modules(files: dict[str, bytes], core_helpers: set[str]) -> tuple[dict[str, bytes], dict]:
    """Return root sources and the manifest with external dependencies promoted."""
    root = tomllib.loads(files["Cargo.toml"].decode())
    manifests = {
        name.split("/")[1]: tomllib.loads(data.decode())
        for name, data in files.items()
        if name.startswith("crates/") and name.endswith("/Cargo.toml")
    }
    owners = {}
    deps = {}
    for name, cargo in [(None, root), *manifests.items()]:
        if set(cargo) - {"package", "lib", "dependencies"} or cargo["lib"]["path"] != "src/lib.rs":
            raise ValueError(f"{name}: unsupported module manifest")
        if name:
            module = name.replace("-", "_")
            if cargo["package"]["name"] != name or cargo["lib"]["name"] != module:
                raise ValueError(f"{name}: renamed helper is unsupported")
            owners[module] = "mekanism" if name in core_helpers else "crate"
            if name in core_helpers:
                continue
        for key, dep in cargo["dependencies"].items():
            if key in manifests:
                expected = ("../" if name else "crates/") + key
                if dep != {"path": expected}:
                    raise ValueError(f"{name}: unsupported helper dependency {key}")
                continue
            if isinstance(dep, dict) and "path" in dep and key != "sunrise-mod-api":
                raise ValueError(f"{name}: unexpected local dependency {key}")
            if deps.setdefault(key, dep) != dep:
                raise ValueError(f"{name}: conflicting external dependency {key}")
    root["dependencies"] = deps

    result = {}
    for path, data in files.items():
        if path == "Cargo.toml" or path.endswith("/Cargo.toml"):
            continue
        module = None
        if path.startswith("crates/"):
            _, name, rel = path.split("/", 2)
            if name in core_helpers:
                continue
            module = name.replace("-", "_")
            if not rel.startswith("src/"):
                raise ValueError(f"{path}: unsupported helper file")
            suffix = "mod.rs" if rel == "src/lib.rs" else rel[4:]
            path = f"src/{module}/{suffix}"
        if not path.startswith("src/") or path in result:
            raise ValueError(f"{path}: invalid or duplicate module file")
        if path.endswith(".rs"):
            data = qualify_paths(data.decode(), module, owners).encode()
        result[path] = data

    for module, owner in sorted(owners.items()):
        if owner == "crate":
            result["src/lib.rs"] += f"\npub mod {module};\n".encode()
    # #[macro_export] exports at the new crate root. Retain the original
    # machines module path used by the other machine implementations.
    if owners.get("mekanism_machines") == "crate":
        result["src/mekanism_machines/mod.rs"] += b"\npub use crate::held_recipe;\n"
    return result, root
