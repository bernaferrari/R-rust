"""Check post-expansion Android statics before the linker can discard them."""

import json
from pathlib import Path
import re
import shlex


MIR_HEADER = "// WARNING: This output format is intended for human consumers only"
STATIC = re.compile(r"static (mut )?(.+?): .+ = \{")
RETURN = re.compile(r"    let mut _0: (.+);")


def declarations(lines):
    """Read storage types from the return places, not abbreviated item headers."""
    lines = iter(lines)
    if next(lines, "").rstrip() != MIR_HEADER:
        raise ValueError("unrecognized rustc MIR header")
    has_items = False
    for line in lines:
        if not has_items and line.startswith(("fn ", "const ", "static ")):
            has_items = True
        if line.startswith("alloc") and " (extern static: " in line:
            # There are no reviewed external data references in this target.
            raise ValueError(f"unreviewed external data reference: {line.rstrip()}")
        if "static " not in line or not line.lstrip().startswith(("static ", "pub static ")):
            continue
        item = STATIC.fullmatch(line.rstrip())
        place = RETURN.fullmatch(next(lines, "").rstrip())
        if not item or not place:
            raise ValueError(f"unrecognized MIR static: {line.rstrip()}")
        yield item[2], (item[1] or "") + place[1]
    if not has_items:
        raise ValueError("empty or unrecognized MIR unit")


def output_path(path):
    """Cargo preserves a symlinked target directory in JSON and dep-info.
    Resolve directory aliases consistently while preserving artifact names.
    """
    path = Path(path)
    return path.parent.resolve() / path.name


def rule_output(lhs):
    targets = shlex.split(lhs)
    return output_path(targets[0]) if len(targets) == 1 else None


def compiler_inputs(root, library, mir):
    """Require the same rustc unit and input set for the library and MIR."""
    rules = {}
    for line in mir.with_suffix(".d").read_text().splitlines():
        lhs, sep, rhs = line.partition(": ")
        if not sep:
            continue
        key = rule_output(lhs)
        if key in (library, mir):
            if key in rules or not rhs:
                raise ValueError(f"invalid rustc input rule: {key}")
            rules[key] = rhs
    if len(rules) != 2 or len(set(rules.values())) != 1:
        raise ValueError(f"missing or inconsistent MIR inputs: {mir}")
    return {
        (root / path).resolve(strict=True).relative_to(root).as_posix()
        for path in shlex.split(rules[library]) if path.endswith(".rs")
    }


def compiler_units(root, artifact, messages, sources):
    """Use Cargo's exact artifact names. Never glob for old compiler outputs."""
    units = {}
    compiled = set()
    deps = artifact.parent / "deps"
    completed = False
    for line in messages:
        message = json.loads(line)
        if completed:
            raise ValueError("unexpected messages after the Android build")
        if message["reason"] == "build-finished":
            if message["success"] is not True:
                raise ValueError("unsuccessful Android build")
            completed = True
            continue
        if message["reason"] != "compiler-artifact":
            continue
        manifest = Path(message["manifest_path"]).resolve(strict=True)
        if not manifest.is_relative_to(root / "crates"):
            continue
        target = message["target"]
        if target["kind"] == ["custom-build"]:
            continue
        name = target["name"]
        if (manifest != root / "crates" / name.replace("_", "-") / "Cargo.toml"
                or name in units or message["profile"]["test"]):
            raise ValueError(f"unexpected Android compilation unit: {name}")
        files = [output_path(path) for path in message["filenames"]]
        if name == "r_uniffi" and artifact not in files:
            raise ValueError("Cargo did not produce this Android library")
        libraries = [file for file in files if file.suffix == ".rlib"]
        if len(libraries) != 1:
            raise ValueError(f"expected a single rlib for {name}")
        library = libraries[0]
        stem = library.stem.removeprefix("lib")
        if (library.parent not in (deps, artifact.parent)
                or not re.fullmatch(rf"{re.escape(name)}(?:-[0-9a-f]+)?", stem)):
            raise ValueError(f"unexpected Android artifact: {library}")
        library = deps / library.name
        library.resolve(strict=True)
        mir = deps / f"{stem}.mir"
        inputs = compiler_inputs(root, library, mir)
        if f"crates/{name.replace('_', '-')}/src/lib.rs" not in inputs:
            raise ValueError(f"missing crate root for {name}")
        compiled.update(inputs)
        units[name] = mir
    if not completed or "r_uniffi" not in units or compiled != sources:
        raise ValueError(f"incomplete Android compiler graph: {sorted(compiled ^ sources)}")
    return units


def immutable_metadata(output):
    """The locked UniFFI generator also emits exported read-only byte arrays."""
    metadata = {}
    for line in output.splitlines():
        if not line.startswith("UNIFFI_META_"):
            continue
        fields = line.split()
        if (len(fields) != 4 or fields[1] != "R"
                or not re.fullmatch(r"UNIFFI_META_(?:NAMESPACE_RPORT|R_UNIFFI_[A-Z0-9_]+)", fields[0])
                or fields[0] in metadata or not re.fullmatch("[0-9a-fA-F]+", fields[3])):
            raise ValueError(f"invalid UniFFI metadata symbol: {line}")
        metadata[fields[0]] = f"[u8; {int(fields[3], 16)}]"
    return metadata


def check_declarations(units, approved, reviewed, metadata=None):
    """Every reviewed production declaration must match exactly once."""
    if set(reviewed) != approved:
        raise ValueError(f"reviewed type inventory differs: {sorted(set(reviewed) ^ approved)}")
    arrays = dict(metadata or {})
    remaining = set(approved)
    for package, path in units.items():
        with path.open(encoding="utf-8") as stream:
            for suffix, storage in declarations(stream):
                if package == "r_uniffi" and suffix in arrays:
                    if arrays.pop(suffix) != storage:
                        raise ValueError(f"unexpected UniFFI metadata storage: {suffix}: {storage}")
                    continue
                # rustc prints a shortest unambiguous suffix. Never choose
                # arbitrarily when multiple inventory paths could match.
                matches = [item for item in approved if item.startswith(package + "::")
                           and item.endswith("::" + suffix)]
                if len(matches) != 1 or matches[0] not in remaining:
                    raise ValueError(f"unclassified or ambiguous MIR static: {package}::{suffix}")
                item = matches[0]
                if reviewed[item] != storage:
                    raise ValueError(f"changed MIR storage for {item}: {storage}")
                remaining.remove(item)
    if arrays:
        raise ValueError(f"missing UniFFI metadata definitions: {sorted(arrays)}")
    if remaining:
        raise ValueError(f"missing MIR declarations: {sorted(remaining)}")


def reviewed_types(text):
    result = {}
    for line in text.splitlines():
        name, storage = line.split("\t")
        if not name or not storage or name in result:
            raise ValueError(f"invalid reviewed MIR type: {line}")
        result[name] = storage
    return result
