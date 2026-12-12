#!/usr/bin/env python3
"""Measure direct namespace binding types against an authenticated GNU census."""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from join_gnu_r_api_evidence import (
    DEFAULT_MANIFEST, FUNCTION_COLUMNS, checked_census, digest, require, write_table,
)
from probe_namespace_behaviors import CASES, check_optimized, execute, run as run_behaviors
from validate_r_oracle import verify_runtime


# One clean process per batch. Never evaluate a binding name as code or
# inherit from base when a package's own binding is absent.
def probe_source(package: str, bindings: list[dict[str, str]]) -> str:
    def quote(value: str) -> str:
        require(all(ord(c) >= 32 for c in value), "control character in census key")
        return json.dumps(value, ensure_ascii=False)

    items = ",\n".join(quote(r["name"]) for r in bindings)
    exported = []
    for index, row in enumerate(bindings, 1):
        if row["local_binding"] != "TRUE":
            require(row["local_binding"] == "FALSE" and row["exported"] == "TRUE",
                    "nonlocal binding must be exported")
            exported.append(str(index))
    reexports = "c(" + ",".join(exported) + ")" if exported else "integer()"
    return f"""local({{
    ns <- tryCatch(loadNamespace({quote(package)}), error = function(e) NULL)
    keys <- c({items})
    reexports <- {reexports}
    for (i in seq_along(keys)) {{
        key <- keys[[i]]
        kind <- tryCatch({{
            if (!is.environment(ns)) "unavailable"
            else if (i %in% reexports) typeof(getExportedValue({quote(package)}, key))
            else if (!exists(key, envir = ns, inherits = FALSE)) "absent"
            else typeof(get(key, envir = ns, inherits = FALSE))
        }}, error = function(e) "lookup_error")
        cat(i, kind, sep = " ", fill = FALSE)
        cat("\\n")
    }}
}})
"""


def parse_output(raw: bytes, count: int) -> list[str]:
    lines = raw.decode("utf-8").splitlines()
    require(len(lines) == count, f"expected {count} binding rows, got {len(lines)}")
    result = []
    for index, line in enumerate(lines, 1):
        parts = line.split()
        require(len(parts) == 2 and parts[0] == str(index), f"invalid binding row {index}: {line!r}")
        result.append(parts[1])
    return result


def classify(expected: str, observed: str) -> str:
    if observed in {"absent", "unavailable", "lookup_error"}:
        return observed
    return "same_type" if observed == expected else "different_type"


def batches(packages, limit=256):
    # Use identical bounded requests on all three targets. Large namespaces
    # such as tools can exceed one browser session's expression node limit.
    for package, rows in sorted(packages.items()):
        for start in range(0, len(rows), limit):
            yield package, rows[start:start + limit]


def run(args: argparse.Namespace) -> int:
    manifest, provenance, _, rows = checked_census(args.census, DEFAULT_MANIFEST)
    # Use a separately selected executable, never the path in supplied metadata.
    oracle = args.runtime or (Path.home() / ".cache/rport/r-oracle"
                              / manifest["source"]["commit"] / "bin/Rscript")
    oracle = oracle.resolve()
    verify_runtime(manifest, DEFAULT_MANIFEST, str(oracle))
    require(digest(oracle) == provenance["oracle_runtime_sha256"], "different oracle launcher")
    wasm = args.wasm_dir.resolve()
    adapter = Path(__file__).with_name("probe_namespace_bindings.mjs").resolve()
    runner = args.runner.resolve()
    node = shutil.which("node")
    require(node is not None, "Node.js is required")
    check_optimized(wasm)
    commands = {"gnu": [oracle, "--vanilla"], "native": [runner], "wasm": [node, adapter, wasm]}
    artifacts = {
        "oracle": oracle, "native": runner, "node": Path(node).resolve(), "adapter": adapter,
        "wasm": wasm / "r_wasm_bg.wasm", "glue": wasm / "r_wasm.js",
        "optimization": wasm / "rust-runtime-optimization.json", "probe": Path(__file__),
        "census": args.census / "provenance.json",
        "behaviors": adapter.with_name("probe_namespace_behaviors.py"),
    }
    hashes = {key: digest(path) for key, path in artifacts.items()}
    packages = defaultdict(list)
    for row in rows:
        package = row["package"]
        require(package in provenance["selected_packages"], f"unselected package {package}")
        packages[package].append(row)
    require(bool(rows), "no census bindings to probe")
    output = args.output.absolute()
    require(not output.exists(), "output directory already exists")
    output.parent.mkdir(parents=True, exist_ok=True)
    joined = []
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        work = Path(tmp)
        script = work / "probe.R"
        for package, bindings in batches(packages):
            script.write_text(probe_source(package, bindings), encoding="utf-8")
            results = {}
            for target, command in commands.items():
                code, stdout, stderr = execute(command, script)
                require(code == 0 and not stderr, f"{package} {target} failed: {stderr[-512:]!r}")
                results[target] = parse_output(stdout, len(bindings))
            for i, row in enumerate(bindings):
                expected = results["gnu"][i]
                require(expected == row["function_type"],
                        f"oracle lookup disagrees with census for {package}::{row['name']}: {expected}")
                item = dict(row)
                for target in ("native", "wasm"):
                    observed = results[target][i]
                    item[target + "_type"] = observed
                    item[target + "_binding"] = classify(expected, observed)
                joined.append(item)
        stage = work / "output"
        stage.mkdir()
        # Exercise only the reviewed, source-controlled cases. Each binding
        # references its exact fixture rows, never a global pass flag.
        behavior_args = argparse.Namespace(**vars(args))
        behavior_args.output = stage / "behavior"
        status = run_behaviors(behavior_args)
        by_key = defaultdict(list)
        for filename, (package, name, _) in CASES.items():
            by_key[package, name].append("tests/namespace-behaviors/" + filename)
        for row in joined:
            fixtures = by_key[row["package"], row["name"]]
            row["behavior_fixtures"] = json.dumps(fixtures)
        require(hashes == {k: digest(v) for k, v in artifacts.items()}, "probe artifacts changed")
        table = stage / "functions.csv"
        write_table(table, FUNCTION_COLUMNS + ["native_type", "native_binding",
                                              "wasm_type", "wasm_binding", "behavior_fixtures"], joined)
        summary = {
            "schema_version": 1,
            "census_sha256": digest(args.census / "provenance.json"),
            "oracle_source_commit": provenance["oracle_source_commit"],
            "namespace_scan_complete": provenance["namespace_scan_complete"],
            "artifact_sha256": hashes,
            "functions_sha256": digest(table),
            "bindings": len(joined),
            "binding_counts": {t: Counter(r[t + "_binding"] for r in joined)
                               for t in ("native", "wasm")},
            "behavior_report_sha256": digest(stage / "behavior/behavior-evidence.json"),
            "behavior_scope": "Only listed fixture rows, separately for each target.",
            "unlisted_behavior": "not_tested",
            "full_gnu_r_parity": False,
        }
        (stage / "provenance.json").write_text(
            json.dumps(summary, sort_keys=True, indent=2) + "\n", encoding="utf-8")
        stage.rename(output)
    print(json.dumps(summary["binding_counts"], sort_keys=True))
    return status


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("census", type=Path)
    parser.add_argument("--runner", type=Path, required=True)
    parser.add_argument("--wasm-dir", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--runtime", type=Path)
    try:
        sys.exit(run(parser.parse_args()))
    except (ValueError, OSError, subprocess.SubprocessError) as exc:
        sys.exit(f"Namespace probe failed: {exc}")
