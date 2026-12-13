#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPORT_DIR="$ROOT_DIR/target/pure-r-package-corpus"
CHECK=0

usage() {
    cat <<'USAGE'
Usage: scripts/pure_r_package_corpus.sh [OPTIONS]

Runs the currently migrated pure-R package smoke corpus. This post-split
corpus is intentionally narrower than the historical loader matrix: it covers
baked package inventory, filesystem package loading and evaluation, GNU-shaped
missing-package errors, and package/compiled-method session reuse. Serialized
lazy-data, real dependency installation, and remaining package limitations are
tracked separately and are not claimed here.

Options:
  --check          Fail when any corpus test fails.
  --report DIR     Write summary artifacts to DIR.
  -h, --help       Show this help.
USAGE
}

while (($# > 0)); do
    case "$1" in
        --check)
            CHECK=1
            shift
            ;;
        --report)
            if (($# < 2)); then
                usage >&2
                exit 2
            fi
            REPORT_DIR="$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

cd "$ROOT_DIR"
mkdir -p "$REPORT_DIR"

RUSTFLAGS_FOR_BUILD="${RUSTFLAGS:-}"
if [[ "$RUSTFLAGS_FOR_BUILD" != *"-Awarnings"* ]]; then
    RUSTFLAGS_FOR_BUILD="${RUSTFLAGS_FOR_BUILD:+$RUSTFLAGS_FOR_BUILD }-Awarnings"
fi

LOG="$REPORT_DIR/cargo-test.log"
status=0
if env RUSTFLAGS="$RUSTFLAGS_FOR_BUILD" "$ROOT_DIR/scripts/cargo_dev.sh" test -p r-runtime package -- --nocapture >"$LOG" 2>&1; then
    status=0
else
    status=$?
fi

python3 - "$REPORT_DIR" "$LOG" "$status" <<'PY'
import datetime as dt
import json
import pathlib
import sys

report_dir = pathlib.Path(sys.argv[1])
log_path = pathlib.Path(sys.argv[2])
status = int(sys.argv[3])

scenarios = [
    "baked package inventory reports the expected base package set",
    "filesystem pure-R package loads and evaluates",
    "missing package errors retain the GNU-shaped message",
    "package and compiled-method contracts share one session",
]
limitations = [
    "serialized lazy-data and bytecode package loading remain open compatibility work",
    "real dependency installation is tracked outside this smoke corpus",
]

report = {
    "generated_at_utc": dt.datetime.now(dt.UTC).replace(microsecond=0).isoformat(),
    "status": "pass" if status == 0 else "fail",
    "cargo_status": status,
    "scenarios": scenarios,
    "limitations": limitations,
    "log": str(log_path),
}

(report_dir / "summary.json").write_text(json.dumps(report, indent=2) + "\n")

lines = [
    "# Pure-R Package Corpus Report",
    "",
    f"Generated: `{report['generated_at_utc']}`",
    "",
    f"Status: **{report['status']}**",
    "",
    "## Covered Scenarios",
    "",
]
lines.extend(f"- {scenario}" for scenario in scenarios)
lines.extend(["", "## Explicitly Not Claimed", ""])
lines.extend(f"- {limitation}" for limitation in limitations)
lines.extend([
    "",
    "## Log",
    "",
    f"`{log_path}`",
    "",
])
(report_dir / "summary.md").write_text("\n".join(lines))

print((report_dir / "summary.md").read_text())
PY

if [[ "$status" -ne 0 && "$CHECK" -eq 1 ]]; then
    sed 's/^/  cargo | /' "$LOG" >&2
    exit "$status"
fi

echo "Wrote $REPORT_DIR/summary.md"
echo "Wrote $REPORT_DIR/summary.json"
