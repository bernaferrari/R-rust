"""Compare named Rust data in an unstripped Android build with the source inventory."""

import argparse
import filecmp
import hashlib
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tomllib

from android_mir_globals import (
    check_declarations, compiler_units, immutable_metadata, reviewed_types, rule_output,
)


# Cargo.lock identities for the reviewed callback generator and pointer storage.
UNIFFI = {
    "uniffi_macros": "330be6770532e86320df31f54c70bb0be67588594e8e77fa56e9083a3fed5d0d",
    "uniffi_core": "8e32e261c5b0dfaba6488f536e71957dddd6b1a498ac7eb791bee56b60a086be",
}


def check_generator(lock):
    for name, checksum in UNIFFI.items():
        entries = [p.get("checksum") for p in lock["package"] if p["name"] == name]
        if entries != [checksum]:
            raise ValueError(f"unrecognized {name} callback implementation")


def source_graph(root, artifact, depfile):
    # Cargo's final dep-info rule includes the local dependencies of a cdylib.
    output, sep, deps = depfile.read_text().strip().partition(": ")
    if not sep or "\n" in deps:
        raise ValueError("unexpected Cargo dep-info rule for this artifact")
    declared = rule_output(output)
    if declared != artifact:
        # Cargo emits a single transitive rule for a target with both
        # crate types. Verify rustc emitted both files in the same unit.
        sibling = artifact.with_suffix(".rlib")
        if declared != sibling or artifact.suffix != ".so":
            raise ValueError("unexpected Cargo dep-info rule for this artifact")
        unit = artifact.parent / "deps"
        rules = (unit / "r_uniffi.d").read_text().splitlines()
        inputs = []
        for file in (artifact, sibling):
            built = unit / file.name
            if not filecmp.cmp(file, built, shallow=False):
                raise ValueError(f"artifact does not match compiler output: {file.name}")
            matches = []
            for line in rules:
                lhs, separator, rhs = line.partition(": ")
                if separator and rule_output(lhs) == built:
                    matches.append(rhs)
            if len(matches) != 1 or not matches[0]:
                raise ValueError(f"missing compiler rule for {file.name}")
            inputs.append(matches[0])
        if inputs[0] != inputs[1]:
            raise ValueError("different compiler inputs for the two crate types")
    sources = set()
    for raw in shlex.split(deps):
        # Cargo also lists build-script watch paths, including deleted
        # non-Rust assets. Only Rust inputs must resolve to scanned source.
        path = (root / raw).resolve(strict=raw.endswith(".rs"))
        if path.suffix != ".rs":
            if raw.endswith(".rs"):
                raise ValueError(f"unexpected Rust input alias: {raw}")
            continue
        if not path.is_file():
            raise ValueError(f"missing Rust input: {path}")
        relative = path.relative_to(root)
        if relative.parts[0] == "vendor":
            continue  # Separate third-party policy.
        if relative.parts[:1] == ("crates",) and relative.parts[2:] == ("build.rs",):
            continue  # Host build script.
        if (len(relative.parts) < 4 or relative.parts[0] != "crates"
                or relative.parts[2] != "src" or "target" in relative.parts):
            raise ValueError(f"compiled Rust outside scanner coverage: {relative}")
        sources.add(relative.as_posix())
    for name in ("r-uniffi", "r-runtime", "r-core", "r-base"):
        if f"crates/{name}/src/lib.rs" not in sources:
            raise ValueError(f"incomplete dep-info: missing {name}")
    return sources


def identities(root, sources, manifest):
    approved = set()
    for line in manifest.splitlines():
        if not line or line.startswith("#"):
            continue
        path, _, name, _, policy, _, _, digest = line.split("\t")
        if path not in sources:
            continue
        if hashlib.sha256((root / path).read_bytes()).hexdigest() != digest:
            raise ValueError(f"source fingerprint changed: {path}")
        if policy not in {"allow-process", "allow-immutable", "allow-session-dispatch"}:
            continue
        _, package, _, *module = Path(path).with_suffix("").parts
        if module[-1] in {"mod", "lib"}:
            module.pop()
        # #[path = "tztables.rs"] mod tables in strptime.rs.
        if path == "crates/r-base/src/tztables.rs":
            module = ["strptime", "tables"]
        identity = "::".join([package.replace("-", "_"), *module, name.split("@")[0]])
        if identity in approved:
            raise ValueError(f"ambiguous production declaration: {identity}")
        approved.add(identity)
    return approved


def check_symbols(output, approved):
    seen = set()
    for line in output.splitlines():
        parts = line.rsplit(None, 3)
        if len(parts) != 4 or parts[1].upper() not in "BDGSRVC":
            continue
        # llvm-nm renders internalized data shards as "name (.0)"
        # or "name (.llvm.123...)", including both suffixes after LTO.
        raw = re.sub(r" \(\.(?:[0-9]+(?:\.llvm\.[0-9]+)?|llvm\.[0-9]+)\)$", "", parts[0])
        symbol = re.sub(r"::h[0-9a-f]{16}$", "", raw)
        symbol = re.sub(r"^(r_\w+)\[[0-9a-f]+\]::", r"\1::", symbol)
        if not re.match(r"^r_\w+::", symbol):
            continue
        if symbol in seen:
            raise ValueError(f"ambiguous linked global: {symbol}")
        seen.add(symbol)
    if not seen:
        raise ValueError("missing Rust data symbols, use an unstripped library")
    if seen - approved:
        raise ValueError("unclassified linked globals: " + ", ".join(sorted(seen - approved)))
    return sorted(seen)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("artifact", type=Path)
    parser.add_argument("--nm", default="llvm-nm")
    parser.add_argument("--compiler-artifacts", type=Path,
                        help="also require post-expansion Android compiler evidence")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    artifact = args.artifact.resolve(strict=True)
    check_generator(tomllib.loads((root / "Cargo.lock").read_text()))
    sources = source_graph(root, artifact, artifact.with_suffix(".d"))
    manifest = (root / "docs/android-platform-global-declarations.tsv").read_text()
    output = subprocess.check_output(
        [args.nm, "--format=posix", "--demangle", "--defined-only", artifact],
        text=True,
    )
    approved = identities(root, sources, manifest)
    symbols = check_symbols(output, approved)
    if args.compiler_artifacts:
        if artifact.parent.name != "release" or artifact.parent.parent.name != "aarch64-linux-android":
            raise ValueError("no reviewed production inventory for this target/profile")
        with args.compiler_artifacts.open() as messages:
            units = compiler_units(root, artifact, messages, sources)
        reviewed = reviewed_types((root / "docs/android-platform-global-types.tsv").read_text())
        check_declarations(units, approved, reviewed, immutable_metadata(output))
        print(f"Checked Android MIR storage for {len(approved)} declarations across {len(units)} units.")
    else:
        print("Linked diagnostic only. No compiler evidence was checked.")
    print(f"{len(sources)} Rust inputs, {len(symbols)} named runtime data symbols")
    for symbol in symbols:
        print(symbol)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        sys.exit(f"Android linked-global diagnostic failed: {exc}")
