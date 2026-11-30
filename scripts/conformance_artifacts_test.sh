#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TEST_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/rport-conformance-artifacts.XXXXXX")"
trap 'rm -rf "$TEST_ROOT"' EXIT

ROOT_DIR="$TEST_ROOT/repository"
mkdir -p "$ROOT_DIR/target/debug/deps"
unset CARGO_TARGET_DIR RPORT_CONFORMANCE_PROFILE
source "$SCRIPT_DIR/conformance_artifacts.sh"

[[ "$CARGO_TARGET_DIR" == "$ROOT_DIR/target/conformance" ]]

# A relative target directory resolves against the repository root, never
# against the caller's working directory.
CARGO_TARGET_DIR="isolated-target"
[[ "$(conformance_target_dir)" == "$ROOT_DIR/isolated-target" ]]
[[ "$(conformance_dependency_dir)" == "$ROOT_DIR/isolated-target/debug/deps" ]]

# Absolute target directories are preserved verbatim.
CARGO_TARGET_DIR="$TEST_ROOT/absolute-target"
[[ "$(conformance_target_dir)" == "$CARGO_TARGET_DIR" ]]
[[ "$(conformance_dependency_dir)" == "$CARGO_TARGET_DIR/debug/deps" ]]

# Profile selection is explicit; only debug and release are admissible.
[[ "$(conformance_profile)" == debug ]]
RPORT_CONFORMANCE_PROFILE=release
[[ "$(conformance_profile)" == release ]]
[[ "$(conformance_dependency_dir)" == "$CARGO_TARGET_DIR/release/deps" ]]
RPORT_CONFORMANCE_PROFILE=debug

# Profile selection reaches Cargo as one argument, through the repository
# wrapper. Preserve caller arguments, spaces and RUSTFLAGS in both profiles.
mkdir -p "$ROOT_DIR/scripts"
cat >"$ROOT_DIR/scripts/cargo_dev.sh" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$PWD" "${RUSTFLAGS:-}" "$@" >"$RPORT_TEST_CARGO_RECEIPT"
SH
chmod +x "$ROOT_DIR/scripts/cargo_dev.sh"
export RPORT_TEST_CARGO_RECEIPT="$TEST_ROOT/cargo.args"
RUSTFLAGS="-D warnings" conformance_cargo build -p r-runtime --features "fixture flag"
printf '%s\n' "$(cd "$ROOT_DIR" && pwd)" '-D warnings' build -p r-runtime --features "fixture flag" >"$TEST_ROOT/expected.args"
diff -u "$TEST_ROOT/expected.args" "$RPORT_TEST_CARGO_RECEIPT"
RPORT_CONFORMANCE_PROFILE=release
RUSTFLAGS="-D warnings" conformance_cargo build -p r-runtime --features "fixture flag"
printf '%s\n' "$(cd "$ROOT_DIR" && pwd)" '-D warnings' build --release -p r-runtime --features "fixture flag" >"$TEST_ROOT/expected.args"
diff -u "$TEST_ROOT/expected.args" "$RPORT_TEST_CARGO_RECEIPT"
RPORT_CONFORMANCE_PROFILE=debug

# Invalid profile selection fails; it must not silently fall back.
RPORT_CONFORMANCE_PROFILE=not-a-profile
if conformance_profile >/dev/null 2>&1; then
    echo "invalid profile accepted" >&2
    exit 1
fi
if conformance_dependency_dir >/dev/null 2>&1; then
    echo "invalid profile produced a dependency directory" >&2
    exit 1
fi
RPORT_CONFORMANCE_PROFILE=debug

# Artifact selection admits exactly the library the Cargo receipt reports,
# never a timestamp sibling. The living runners select r_runtime through
# scripts/conformance_cargo_artifact.py with an explicit crate name.
ARTIFACT_DIR="$TEST_ROOT/exact artifact target/debug/deps"
mkdir -p "$ARTIFACT_DIR"
expected="$ARTIFACT_DIR/libr_runtime-cached-correct.rlib"
wrong="$ARTIFACT_DIR/libr_runtime-feature-wrong.rlib"
printf 'cached correct\n' >"$expected"
printf 'different variant\n' >"$wrong"
touch -t 202001010000 "$expected"
touch -t 202101010000 "$wrong"

admit() { # admit <receipt> [crate]
    python3 "$SCRIPT_DIR/conformance_cargo_artifact.py" "$1" "${2:-r_runtime}"
}

python3 - "$expected" >"$TEST_ROOT/valid-output" <<'PYJSON'
import json,sys
print(json.dumps({"reason":"compiler-artifact", "package_id":"path+file:///fixture#r-runtime@0.1.0", "target":{"name":"r_runtime","kind":["lib"],"crate_types":["lib"]}, "filenames":[sys.argv[1]], "profile":{"test":False}, "fresh":True}))
print("0 obsolete binaries, 0 old warning logs; 0.00 GiB apparent size.")
PYJSON
cp -f "$TEST_ROOT/valid-output" "$TEST_ROOT/receipt"
[[ "$(admit "$TEST_ROOT/receipt")" == "$expected" ]]

# Duplicate messages for the same artifact are harmless; distinct variants
# are ambiguous. No-artifact, test/executable and dependency targets cannot win.
cat "$TEST_ROOT/valid-output" >>"$TEST_ROOT/receipt"
[[ "$(admit "$TEST_ROOT/receipt")" == "$expected" ]]
python3 - "$expected" "$wrong" "$TEST_ROOT/receipt" <<'PYJSON'
import json,sys
from pathlib import Path
valid = {"reason":"compiler-artifact", "target":{"name":"r_runtime","kind":["lib"]}, "profile":{"test":False}, "filenames":[sys.argv[1]], "fresh":True}
Path(sys.argv[3]).write_text(json.dumps(valid)+"\n"+json.dumps(dict(valid,filenames=[sys.argv[2]]))+"\n")
PYJSON
if admit "$TEST_ROOT/receipt" >"$TEST_ROOT/selected" 2>"$TEST_ROOT/error"; then
    echo "ambiguous variants admitted" >&2; exit 1
fi
[[ ! -s "$TEST_ROOT/selected" ]]
python3 - "$expected" "$TEST_ROOT/receipt" <<'PYJSON'
import json,sys
from pathlib import Path
base={"reason":"compiler-artifact", "target":{"name":"r_runtime","kind":["lib"]}, "profile":{"test":False}, "filenames":[sys.argv[1]]}
excluded=[dict(base,profile={"test":True}),dict(base,target={"name":"r_runtime","kind":["bin"]}),dict(base,executable="/fixture/test"),dict(base,target={"name":"r_core","kind":["lib"]})]
Path(sys.argv[2]).write_text("\n".join(map(json.dumps,excluded))+"\n")
PYJSON
if admit "$TEST_ROOT/receipt" >"$TEST_ROOT/selected" 2>"$TEST_ROOT/error"; then
    echo "non-library targets admitted" >&2; exit 1
fi
[[ ! -s "$TEST_ROOT/selected" ]]
printf 'pruning receipt only\n' >"$TEST_ROOT/receipt"
if admit "$TEST_ROOT/receipt" >"$TEST_ROOT/selected" 2>"$TEST_ROOT/error"; then
    echo "missing artifact admitted" >&2; exit 1
fi
[[ ! -s "$TEST_ROOT/selected" ]]
printf '{"reason":\n' >"$TEST_ROOT/receipt"
if admit "$TEST_ROOT/receipt" >"$TEST_ROOT/selected" 2>"$TEST_ROOT/error"; then
    echo "invalid JSON admitted" >&2; exit 1
fi
[[ ! -s "$TEST_ROOT/selected" ]]

# An unsuccessful JSON build-finished record also invalidates emitted output.
cp -f "$TEST_ROOT/valid-output" "$TEST_ROOT/receipt"
printf '{"reason":"build-finished","success":false}\n' >>"$TEST_ROOT/receipt"
if admit "$TEST_ROOT/receipt" >"$TEST_ROOT/selected" 2>"$TEST_ROOT/error"; then
    echo "unsuccessful build-finished admitted" >&2; exit 1
fi
[[ ! -s "$TEST_ROOT/selected" ]]
python3 - "$TEST_ROOT/receipt" "$TEST_ROOT/missing.rlib" <<'PYJSON'
import json,sys
from pathlib import Path
Path(sys.argv[1]).write_text(json.dumps({"reason":"compiler-artifact","target":{"name":"r_runtime","kind":["lib"]},"profile":{"test":False},"filenames":[sys.argv[2]]})+"\n")
PYJSON
if admit "$TEST_ROOT/receipt" >"$TEST_ROOT/selected" 2>"$TEST_ROOT/error"; then
    echo "nonexistent emitted file admitted" >&2; exit 1
fi
[[ ! -s "$TEST_ROOT/selected" ]]

# The crate name is explicit: a receipt for another crate's library is not
# runtime evidence, and the graphics engine selection used by the upstream
# runner resolves only its own target.
cp -f "$TEST_ROOT/valid-output" "$TEST_ROOT/receipt"
if admit "$TEST_ROOT/receipt" r_graphics_engine >"$TEST_ROOT/selected" 2>"$TEST_ROOT/error"; then
    echo "mismatched crate admitted as graphics engine" >&2; exit 1
fi
[[ ! -s "$TEST_ROOT/selected" ]]

echo "conformance artifact path checks passed"
