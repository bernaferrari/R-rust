#!/usr/bin/env python3
"""Compare GNU primitive lookup types and advertised internal names across targets."""
from __future__ import annotations

import argparse
from collections import Counter
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from join_gnu_r_api_evidence import digest, require, write_table
from probe_namespace_behaviors import check_optimized, execute
from validate_r_oracle import DEFAULT_MANIFEST, load_manifest, verify_runtime

TARGETS = ("native", "wasm")

# Only the pinned GNU runtime enumerates the base frame. Never force active
# bindings. Aliases such as as.numeric have their own .Primitive lookup.
PRIMITIVES = r"""local({
    ns <- baseenv()
    rows <- character()
    for (key in ls(envir = ns, all.names = TRUE)) {
        if (bindingIsActive(key, ns)) next
        value <- get(key, envir = ns, inherits = FALSE)
        if (is.primitive(value)) {
            kind <- typeof(.Primitive(key))
            rows <- c(rows, paste(key, kind, sep = "\t"))
        }
    }
    cat(length(rows), "\n", sep = "")
    for (row in rows) cat(row, "\n", sep = "")
})
"""

# This is an advertisement only. Never synthesize an .Internal call from a name.
INTERNALS = r"""local({
    keys <- .Internal(builtins(TRUE))
    stopifnot(is.character(keys))
    cat(length(keys), "\n", sep = "")
    for (key in keys) cat(key, "\n", sep = "")
})
"""


def checked_name(name: str) -> str:
    require(bool(name) and all(33 <= ord(c) <= 126 for c in name), f"invalid key {name!r}")
    return name


def inventory(raw: bytes, *, primitives: bool) -> dict[str, str]:
    lines = raw.decode("ascii").splitlines()
    require(bool(lines) and lines[0] == str(len(lines) - 1), "invalid inventory length")
    require(not primitives or len(lines) > 1, "empty GNU primitive inventory")
    result = {}
    for row in lines[1:]:
        name, sep, kind = row.partition("\t")
        checked_name(name)
        require(name not in result, f"duplicate inventory key {name!r}")
        if primitives:
            require(kind in {"builtin", "special"}, f"invalid GNU type for {name!r}")
        else:
            require(not sep, f"unexpected internal metadata for {name!r}")
        result[name] = kind
    return result


def lookup_source(keys: list[str]) -> str:
    items = ",\n".join(json.dumps(checked_name(key)) for key in keys)
    return r"""local({
    keys <- c(""" + items + r""")
    for (i in seq_along(keys)) {
        kind <- tryCatch(typeof(.Primitive(keys[[i]])), error = function(e) {
            if (identical(conditionMessage(e), "no such primitive function")) "absent"
            else "lookup_error"
        })
        cat(i, "\t", kind, "\n", sep = "")
    }
})
"""


def parse_lookup(raw: bytes, keys: list[str]) -> dict[str, str]:
    lines = raw.decode("ascii").splitlines()
    require(len(lines) == len(keys), "missing or extra lookup rows")
    result = {}
    for i, (key, row) in enumerate(zip(keys, lines), 1):
        index, _, kind = row.partition("\t")
        require(index == str(i) and kind in {"builtin", "special", "absent", "lookup_error"},
                f"invalid lookup row {i}: {row!r}")
        result[key] = kind
    return result


def join(primitives, internals):
    lookups = []
    for name, expected in sorted(primitives["gnu"].items()):
        row = {"name": name, "gnu_type": expected, "behavior_status": "not_tested"}
        for target in TARGETS:
            observed = primitives[target][name]
            found = observed in {"builtin", "special"}
            row[target + "_type"] = observed if found else ""
            status = "same_type" if expected == observed else "different_type"
            row[target + "_lookup"] = status if found else observed
        lookups.append(row)
    advertised = []
    for name in sorted(set().union(*internals.values())):
        row = {"name": name, "dispatch_status": "not_probed", "behavior_status": "not_tested"}
        for target in ("gnu", *TARGETS):
            row[target + "_advertised"] = "TRUE" if name in internals[target] else "FALSE"
        advertised.append(row)
    return lookups, advertised


def run(args):
    manifest = load_manifest(DEFAULT_MANIFEST)
    commit = manifest["source"]["commit"]
    oracle = (args.runtime or Path.home() / ".cache/rport/r-oracle" / commit / "bin/Rscript").resolve()
    runner, wasm = args.runner.resolve(), args.wasm_dir.resolve()
    scripts = Path(__file__).resolve().parent
    adapter = scripts / "probe_namespace_bindings.mjs"
    node = shutil.which("node")
    require(node is not None, "Node.js is required")
    node = Path(node).resolve()
    commands = {"gnu": [oracle, "--vanilla"], "native": [runner], "wasm": [node, adapter, wasm]}
    artifacts = {
        "oracle_manifest": DEFAULT_MANIFEST, "oracle": oracle, "native": runner, "node": node,
        "adapter": adapter, "probe": Path(__file__), "wasm": wasm / "r_wasm_bg.wasm",
        "glue": wasm / "r_wasm.js", "optimization": wasm / "rust-runtime-optimization.json",
        "executor": scripts / "probe_namespace_behaviors.py",
        "oracle_validator": scripts / "validate_r_oracle.py",
        "evidence": scripts / "join_gnu_r_api_evidence.py",
    }
    output = args.output.absolute()
    require(not output.exists() and not output.is_symlink(), "output must be a new directory")
    hashes = {key: digest(path) for key, path in artifacts.items()}
    verify_runtime(manifest, DEFAULT_MANIFEST, str(oracle))
    check_optimized(wasm)
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as folder:
        def probe(target, source):
            script = Path(folder) / "probe.R"
            script.write_text(source, encoding="ascii")
            code, stdout, stderr = execute(commands[target], script)
            require(code == 0 and not stderr, f"{target} probe failed ({code}): {stderr[-512:]!r}")
            return stdout

        primitives = {"gnu": inventory(probe("gnu", PRIMITIVES), primitives=True)}
        internals = {t: inventory(probe(t, INTERNALS), primitives=False) for t in commands}
        require(bool(internals["gnu"]), "empty GNU internal inventory")
        keys = sorted(primitives["gnu"])
        for target in TARGETS:
            primitives[target] = parse_lookup(probe(target, lookup_source(keys)), keys)
        lookups, advertised = join(primitives, internals)
        require(hashes == {k: digest(v) for k, v in artifacts.items()}, "probe artifacts changed")
        stage = Path(folder) / "results"
        stage.mkdir()
        for filename, rows in (("primitives.csv", lookups), ("internals.csv", advertised)):
            write_table(stage / filename, list(rows[0]), rows)
        summary = {
            "schema_version": 1, "oracle_source_commit": commit, "artifact_sha256": hashes,
            "primitives_sha256": digest(stage / "primitives.csv"),
            "internals_sha256": digest(stage / "internals.csv"),
            "primitive_scope": "Direct non-active GNU base primitives queried by .Primitive(name)",
            "internal_scope": "Union of advertised .Internal(builtins(TRUE)) names only",
            "behavior_status": "not_tested", "full_gnu_r_parity": False,
            "primitive_count": len(keys),
            "lookup_counts": {t: Counter(row[t + "_lookup"] for row in lookups) for t in TARGETS},
            "advertised_counts": {t: len(internals[t]) for t in commands},
            "advertisement_deltas": {
                t: {"missing": len(internals["gnu"].keys() - internals[t].keys()),
                    "extra": len(internals[t].keys() - internals["gnu"].keys())}
                for t in TARGETS
            },
        }
        (stage / "provenance.json").write_text(
            json.dumps(summary, sort_keys=True, indent=2) + "\n", encoding="utf-8")
        stage.rename(output)
    print(json.dumps(summary, sort_keys=True))
    return 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runner", required=True, type=Path)
    parser.add_argument("--wasm-dir", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--runtime", type=Path)
    try:
        sys.exit(run(parser.parse_args()))
    except (ValueError, OSError, subprocess.SubprocessError) as exc:
        sys.exit(f"Primitive probe failed: {exc}")
