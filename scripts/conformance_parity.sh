#!/usr/bin/env bash
set -euo pipefail
# Match browser/Android's UTF-8 text with deterministic C formatting categories.
# LC_ALL would override LC_CTYPE, so remove it before applying the profile.
unset LC_ALL
export LANG=C LC_COLLATE=C LC_MONETARY=C LC_NUMERIC=C LC_TIME=C LC_MESSAGES=C
export LC_CTYPE="${RPORT_CONFORMANCE_CTYPE:-en_US.UTF-8}"
python3 - <<'PYTHON'
import locale
import os
# Fail before collecting evidence if the requested character locale is absent.
locale.setlocale(locale.LC_CTYPE, os.environ["LC_CTYPE"])
PYTHON

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT_DIR/scripts/conformance_artifacts.sh"
CASES_DIR="$ROOT_DIR/tests/conformance/cases"
GOLDEN_DIR="$ROOT_DIR/tests/conformance/golden"
ERROR_CASES_DIR="$ROOT_DIR/tests/conformance/error_cases"
ERROR_GOLDEN_DIR="$ROOT_DIR/tests/conformance/error_golden"
XFAIL_FILE="$ROOT_DIR/tests/conformance/xfail.tsv"
RUST_RUNNER_SRC="$ROOT_DIR/tests/conformance/src/main.rs"

usage() {
    echo "usage: $0 [--check] [--regen-goldens] [--strict] [--case-timeout SECONDS] [--shard-index INDEX --shard-count COUNT] [--report DIR] [--json FILE] [--markdown FILE]" >&2
    exit 2
}

MODE="--check"
REPORT_DIR=""
REPORT_JSON=""
REPORT_MD=""
STRICT=0
SHARD_INDEX=0
SHARD_COUNT=1
CASE_TIMEOUT="${RPORT_CONFORMANCE_CASE_TIMEOUT:-300}"
CASE_TIMEOUT_DETAIL=""

while (($# > 0)); do
    case "$1" in
        --check|check)
            MODE="--check"
            shift
            ;;
        --regen-goldens)
            MODE="--regen-goldens"
            shift
            ;;
        --strict)
            STRICT=1
            shift
            ;;
        --case-timeout)
            if (($# < 2)); then usage; fi
            CASE_TIMEOUT="$2"
            shift 2
            ;;
        --shard-index)
            if (($# < 2)); then usage; fi
            SHARD_INDEX="$2"
            shift 2
            ;;
        --shard-count)
            if (($# < 2)); then usage; fi
            SHARD_COUNT="$2"
            shift 2
            ;;
        --report)
            if (($# < 2)); then
                usage
            fi
            REPORT_DIR="$2"
            shift 2
            ;;
        --json)
            if (($# < 2)); then
                usage
            fi
            REPORT_JSON="$2"
            shift 2
            ;;
        --markdown)
            if (($# < 2)); then
                usage
            fi
            REPORT_MD="$2"
            shift 2
            ;;
        *)
            usage
            ;;
    esac
done

python3 - "$CASE_TIMEOUT" <<'PY'
import math
import sys
try:
    seconds = float(sys.argv[1])
    valid = math.isfinite(seconds) and seconds > 0
except ValueError:
    valid = False
if not valid:
    raise SystemExit("ERROR: case timeout must be a positive finite number")
PY

SHARD_SPEC="$(python3 - "$ROOT_DIR" "$MODE" "$SHARD_INDEX" "$SHARD_COUNT" <<'PYTHON'
import sys
from pathlib import Path
sys.path.insert(0, str(Path(sys.argv[1]) / "scripts"))
from conformance_shards import inventory_at, partition
try:
    index, count = int(sys.argv[3]), int(sys.argv[4])
    if sys.argv[2] == "--regen-goldens" and (index != 0 or count != 1):
        raise ValueError("golden regeneration requires the complete corpus")
    partition(inventory_at(Path(sys.argv[1])), index, count)
    print(index, count)
except ValueError as exc:
    raise SystemExit(f"ERROR: {exc}")
PYTHON
)"
read -r SHARD_INDEX SHARD_COUNT <<<"$SHARD_SPEC"

if [[ -n "$REPORT_DIR" ]]; then
    mkdir -p "$REPORT_DIR"
    REPORT_JSON="${REPORT_JSON:-$REPORT_DIR/summary.json}"
    REPORT_MD="${REPORT_MD:-$REPORT_DIR/summary.md}"
fi

if [[ -n "$REPORT_JSON" ]]; then
    mkdir -p "$(dirname "$REPORT_JSON")"
fi

if [[ -n "$REPORT_MD" ]]; then
    mkdir -p "$(dirname "$REPORT_MD")"
fi

if ! command -v Rscript >/dev/null 2>&1; then
    if [[ "$MODE" == "--regen-goldens" ]]; then
        echo "ERROR: Rscript not found; --regen-goldens regenerates goldens from stock C R." >&2
        exit 1
    elif [[ "$STRICT" -eq 1 ]]; then
        echo "ERROR: Rscript not found; strict conformance parity requires stock GNU R." >&2
        exit 1
    else
        echo "SKIP: Rscript not found; conformance parity checks require stock C R." >&2
        exit 0
    fi
fi

if [[ "${RPORT_REQUIRE_PINNED_ORACLE:-0}" == "1" ]]; then
    python3 "$ROOT_DIR/scripts/validate_r_oracle.py" \
        --runtime "$(command -v Rscript)"
fi

# Engine version: the required CI gate uses the exact pinned oracle. Optional
# drift probes and contributor machines can run older engines whose
# internals legitimately differ (e.g. the R 4.7 .Random.seed kind-word
# layout). Detect major.minor once so version-sensitive cases become
# expected skips instead of hard failures.
R_MAJ_MIN="$(Rscript --vanilla -e 'cat(as.character(getRversion()))' | awk -F. '{ print $1"."$2 }')"

if [[ ! -d "$CASES_DIR" ]]; then
    echo "ERROR: missing cases directory: $CASES_DIR" >&2
    exit 1
fi

if [[ ! -d "$GOLDEN_DIR" ]]; then
    echo "ERROR: missing golden directory: $GOLDEN_DIR" >&2
    exit 1
fi

check_unique_case_numbers() {
    # The numeric prefix of a case file is its ordering identity; two cases
    # sharing one prefix silently reorder history and confuse golden
    # reviews. Error cases keep their own 0xx series, so each directory is
    # checked separately.
    local spec label dir dups duplicates=0
    for spec in "cases:$CASES_DIR" "error_cases:$ERROR_CASES_DIR"; do
        label="${spec%%:*}"
        dir="${spec#*:}"
        [[ -d "$dir" ]] || continue
        dups="$(
            cd "$dir" || exit 1
            ls -1 ./*.R 2>/dev/null | sed 's|.*/||; s/_.*//' | sort | uniq -d
        )"
        if [[ -n "$dups" ]]; then
            echo "ERROR: duplicate case numbers in ${label}:" >&2
            sed 's/^/  /' <<<"$dups" >&2
            duplicates=1
        fi
    done
    if (( duplicates )); then
        echo "ERROR: renumber the newer case (and its golden) to the next free prefix." >&2
        exit 1
    fi
}

check_unique_case_numbers

RUSTFLAGS_FOR_BUILD="${RUSTFLAGS:-}"
if [[ "$RUSTFLAGS_FOR_BUILD" != *"-Awarnings"* ]]; then
    RUSTFLAGS_FOR_BUILD="${RUSTFLAGS_FOR_BUILD:+$RUSTFLAGS_FOR_BUILD }-Awarnings"
fi

# Build the runtime library and select the exact artifact Cargo emitted,
# never a timestamp sibling. A scoped subshell owns the receipt cleanup.
conformance_build_runtime() (
    local receipt status
    receipt="$(mktemp "${TMPDIR:-/tmp}/rport-conformance-cargo.XXXXXX")" || exit
    trap 'rm -f "$receipt"' EXIT
    if conformance_cargo build -p r-runtime "$@" --message-format=json >"$receipt"; then
        if [[ -n "${RPORT_CONFORMANCE_CARGO_RECEIPT:-}" ]]; then
            cp -f "$receipt" "$RPORT_CONFORMANCE_CARGO_RECEIPT"
        fi
        python3 "$ROOT_DIR/scripts/conformance_cargo_artifact.py" "$receipt" r_runtime
    else
        status=$?
        cat "$receipt" >&2
        exit "$status"
    fi
)

if [[ "$MODE" != "--regen-goldens" ]]; then
    echo "INFO: building Rust r-runtime artifact for conformance runner." >&2
    RUST_RLIB="$(RUSTFLAGS="$RUSTFLAGS_FOR_BUILD" conformance_build_runtime)"

    if [[ -z "$RUST_RLIB" ]]; then
        echo "ERROR: Rust r-runtime artifact still missing after build." >&2
        exit 1
    fi

    # Pin a snapshot copy: concurrent `cargo build` runs by siblings can
    # mutate/delete the newest rlib mid-suite and skew per-case results.
    RUNNER_TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/rport-conformance-runner.XXXXXX")"
    RUST_BIN="$RUNNER_TMP_DIR/rust_runner"
    RUST_RLIB_SNAPSHOT="$RUNNER_TMP_DIR/libr_runtime.rlib"
    cp -f "$RUST_RLIB" "$RUST_RLIB_SNAPSHOT"
    RUST_RLIB="$RUST_RLIB_SNAPSHOT"

    cleanup_runner() {
        rm -rf "$RUNNER_TMP_DIR"
    }
    trap cleanup_runner EXIT

    RESULTS_TSV="$RUNNER_TMP_DIR/results.tsv"
    touch "$RESULTS_TSV"
    INVENTORY_TSV="$RUNNER_TMP_DIR/inventory.tsv"
    touch "$INVENTORY_TSV"
    EXECUTION_JSON="$RUNNER_TMP_DIR/execution.json"


    if ! rustc --edition=2024 "$RUST_RUNNER_SRC" -L dependency="$(conformance_dependency_dir)" --extern r_runtime="$RUST_RLIB" -o "$RUST_BIN" >"$RUNNER_TMP_DIR/rustc.log" 2>&1; then
        echo "ERROR: failed to compile Rust conformance runner"
        sed 's/^/  rustc | /' "$RUNNER_TMP_DIR/rustc.log"
        exit 1
    fi
fi

normalize_output() {
    # Runtime text is UTF-8; normalization retains its original C byte rules.
    LC_ALL=C tr -d '\r' |
        LC_ALL=C sed 's/[[:space:]]*$//' |
        LC_ALL=C awk '{ lines[NR] = $0 } END { n = NR; while (n > 0 && lines[n] == "") n--; for (i = 1; i <= n; i++) print lines[i] }'
}

normalize_error_output() {
    # NOTE: golden files under tests/conformance/error_golden/ hold the
    # normalized stock-R output. Regenerate them with
    # `scripts/conformance_parity.sh --regen-goldens` whenever the case set
    # or this normalization changes (CI does not regenerate them — review
    # the diff before committing); do not hand-edit them.
    #
    # We preserve the "Error in <call> :" attribution and normalize only
    # volatile rendering: the message wrapped onto the lines after the call
    # header is re-joined (stock R indents each continuation line after
    # "Error in <call> : " and a long message may span several of them),
    # "Calls:" traceback blocks are dropped, and the "Execution halted"
    # footer is removed.
    normalize_output |
        LC_ALL=C awk '
            /^Error in .* :$/ {
                if (pending != "") print pending
                pending = $0
                next
            }
            pending != "" && /^[[:space:]]+/ {
                sub(/^[[:space:]]+/, "")
                pending = pending " " $0
                next
            }
            {
                if (pending != "") {
                    print pending
                    pending = ""
                }
                print
            }
            END {
                if (pending != "") print pending
            }
        ' |
        LC_ALL=C sed '/^Calls:/d' |
        LC_ALL=C sed '/^Execution halted$/d'
}

regen_normal_goldens() {
    # Regenerate normal-case goldens from stock C R with the current
    # normalize_output. Goldens are reviewed artifacts: this mode is
    # run manually (never by CI) and the resulting diff is committed only
    # after review.
    mkdir -p "$GOLDEN_DIR"

    shopt -s nullglob
    local cases=("$CASES_DIR"/*.R)
    shopt -u nullglob

    if (( ${#cases[@]} == 0 )); then
        echo "ERROR: no conformance cases found in $CASES_DIR" >&2
        exit 1
    fi

    local case_file case_name golden_file raw_out count=0
    for case_file in "${cases[@]}"; do
        case_name="$(basename "$case_file" .R)"
        local reason=""
        if reason="$(engine_skip_reason "$case_name")"; then
            echo "SKIP REGEN ${case_name}: ${reason}; golden left unchanged." >&2
            continue
        fi

        golden_file="$(regen_golden_path "$GOLDEN_DIR" "$case_name")"
        raw_out="$(mktemp "${TMPDIR:-/tmp}/rport-regen.XXXXXX")"
        if ! Rscript --vanilla "$case_file" >"$raw_out" 2>&1; then
            echo "ERROR: ${case_name}: Rscript exited non-zero, expected success; golden left unchanged." >&2
            rm -f "$raw_out"
            exit 1
        fi
        normalize_output <"$raw_out" >"$golden_file"
        rm -f "$raw_out"
        echo "REGEN ${case_name}"
        count=$((count + 1))
    done

    echo "Regenerated ${count} golden files in $GOLDEN_DIR; review the diff before committing."
}

regen_error_goldens() {
    # Regenerate error goldens from stock C R with the current
    # normalize_error_output. Goldens are reviewed artifacts: this mode is
    # run manually (never by CI) and the resulting diff is committed only
    # after review.
    if [[ ! -d "$ERROR_CASES_DIR" ]]; then
        echo "ERROR: missing error cases directory: $ERROR_CASES_DIR" >&2
        exit 1
    fi
    mkdir -p "$ERROR_GOLDEN_DIR"

    shopt -s nullglob
    local error_cases=("$ERROR_CASES_DIR"/*.R)
    shopt -u nullglob

    if (( ${#error_cases[@]} == 0 )); then
        echo "ERROR: no error cases found in $ERROR_CASES_DIR" >&2
        exit 1
    fi

    local case_file case_name golden_file raw_out count=0
    for case_file in "${error_cases[@]}"; do
        case_name="$(basename "$case_file" .R)"
        golden_file="$(regen_golden_path "$ERROR_GOLDEN_DIR" "$case_name")"
        raw_out="$(mktemp "${TMPDIR:-/tmp}/rport-regen.XXXXXX")"
        if Rscript --vanilla "$case_file" >"$raw_out" 2>&1; then
            echo "ERROR: ${case_name}: Rscript succeeded, expected an error; golden left unchanged." >&2
            rm -f "$raw_out"
            exit 1
        fi
        normalize_error_output <"$raw_out" >"$golden_file"
        rm -f "$raw_out"
        echo "REGEN ${case_name}"
        count=$((count + 1))
    done

    echo "Regenerated ${count} error golden files in $ERROR_GOLDEN_DIR; review the diff before committing."
}

is_xfail() {
    local case_name="$1"
    [[ -f "$XFAIL_FILE" ]] && awk -F '\t' -v case_name="$case_name" \
        'NF && $1 !~ /^#/ && $1 == case_name { found = 1 } END { exit found ? 0 : 1 }' \
        "$XFAIL_FILE"
}

version_lt() {
    # Numeric dotted compare: true when $1 < $2 (components padded to 3).
    awk -v a="$1" -v b="$2" 'BEGIN {
        split(a, A, "."); split(b, B, ".")
        for (i = 1; i <= 3; i++) {
            x = A[i] + 0; y = B[i] + 0
            if (x < y) exit 0
            if (x > y) exit 1
        }
        exit 1
    }'
}

# Engine-version-sensitive cases: each entry maps a case name to the
# minimum R major.minor whose engine layout its golden encodes. On older
# engines the case is an expected skip (never counted as FAIL) and its
# golden is left untouched by --regen-goldens. Extend the case statement
# only for goldens that pin engine-version-specific internals.
engine_skip_reason() {
    local case_name="$1"
    if ! version_lt "$R_MAJ_MIN" "4.7"; then
        return 1
    fi
    case "$case_name" in
        534_mersenne_twister_default_stream)
            echo "engine R ${R_MAJ_MIN} predates the 4.7 .Random.seed layout; golden pins the trunk 110403 kind word"
            ;;
        *)
            return 1
            ;;
    esac
}


prepare_execution() {
    python3 - "$ROOT_DIR" "$INVENTORY_TSV" "$EXECUTION_JSON" "$SHARD_INDEX" "$SHARD_COUNT" \
        "${RPORT_CONFORMANCE_PROFILE:-debug}" "$CASE_TIMEOUT" "$STRICT" \
        "${RPORT_REQUIRE_PINNED_ORACLE:-0}" "$R_MAJ_MIN" "$CASES_DIR" "$GOLDEN_DIR" \
        "$ERROR_CASES_DIR" "$ERROR_GOLDEN_DIR" "$XFAIL_FILE" "${RUSTFLAGS_FOR_BUILD:--Awarnings}" "${LC_CTYPE:-en_US.UTF-8}" <<'PYTHON'
import csv
import json
from pathlib import Path
import sys
root = Path(sys.argv[1])
sys.path.insert(0, str(root / "scripts"))
from conformance_shards import capture_contract
with Path(sys.argv[2]).open(newline="") as stream:
    inventory = [{"case": row[0], "kind": row[1]} for row in csv.reader(stream, delimiter="\t") if row]
contract = capture_contract(root, inventory, index=int(sys.argv[4]), count=int(sys.argv[5]),
    profile=sys.argv[6], timeout=float(sys.argv[7]), strict=sys.argv[8] == "1",
    pinned=sys.argv[9] == "1", engine=sys.argv[10], cases=Path(sys.argv[11]),
    golden=Path(sys.argv[12]), errors=Path(sys.argv[13]), error_golden=Path(sys.argv[14]),
    xfail=Path(sys.argv[15]), rustflags=sys.argv[16], ctype=sys.argv[17])
Path(sys.argv[3]).write_text(json.dumps(contract, indent=2, sort_keys=True) + "\n")
PYTHON
}

record_result() {
    local case_name="$1"
    local kind="$2"
    local status="$3"
    local detail="${4:-}"
    printf '%s\t%s\t%s\t%s\n' "$case_name" "$kind" "$status" "$detail" >>"$RESULTS_TSV"
}

write_report() {
    if [[ -z "$REPORT_JSON" && -z "$REPORT_MD" ]]; then
        return 0
    fi

    if ! command -v python3 >/dev/null 2>&1; then
        echo "ERROR: python3 is required when --report/--json/--markdown is used." >&2
        return 1
    fi

    python3 - "$RESULTS_TSV" "${REPORT_JSON:-}" "${REPORT_MD:-}" "$XFAIL_FILE" "$INVENTORY_TSV" "$EXECUTION_JSON" "$ROOT_DIR" <<'PY'
import csv
import datetime as dt
import json
import pathlib
import sys

results_path = pathlib.Path(sys.argv[1])
json_path = pathlib.Path(sys.argv[2]) if sys.argv[2] else None
markdown_path = pathlib.Path(sys.argv[3]) if sys.argv[3] else None
xfail_path = pathlib.Path(sys.argv[4])
inventory_path = pathlib.Path(sys.argv[5])
execution = json.loads(pathlib.Path(sys.argv[6]).read_text())
sys.path.insert(0, str(pathlib.Path(sys.argv[7]) / "scripts"))
from conformance_shards import partition

STATUS_ORDER = ("pass", "fail", "xfail", "xpass", "skip")

DOMAIN_ORDER = (
    "Parser and scalar basics",
    "Evaluator, closures, and control flow",
    "Vectors, lists, attributes, and objects",
    "Base functions, conditions, and platform helpers",
    "Stats, math, and RNG",
    "Packages, namespaces, and S3",
    "Graphics and Android embedding",
    "Error semantics",
)

def domain_for(case: str, kind: str) -> str:
    if kind == "error":
        return "Error semantics"
    name = case[4:] if len(case) > 4 and case[:3].isdigit() else case
    number = int(case[:3]) if len(case) >= 3 and case[:3].isdigit() else None
    if any(token in name for token in (
        "library", "package", "namespace", "S3", "s3",
    )):
        return "Packages, namespaces, and S3"
    if any(token in name for token in (
        "plot", "graphics", "android", "render",
    )):
        return "Graphics and Android embedding"
    # Token checks keep their original priority; extended numeric ranges for
    # cases 161-517 follow them and must stay in sync with
    # tests/conformance/cases/ numbering.
    if any(token in name for token in (
        "dnorm", "pnorm", "qnorm", "dbinom", "pbinom", "dpois", "ppois",
        "dgamma", "pgamma", "qgamma", "dbeta", "pbeta", "qbeta", "dcauchy",
        "pcauchy", "qcauchy", "dt_", "pt_", "qt_", "dchisq", "pchisq",
        "qchisq", "dweibull", "pweibull", "qweibull", "df_", "pf_",
        "qf_", "dnbinom", "pnbinom", "qnbinom", "dgeom", "pgeom",
        "qgeom", "dexp", "pexp", "qexp", "sample", "scalar_math", "mean",
        "sum", "range", "min", "cumsum", "cumprod", "diff",
    )):
        return "Stats, math, and RNG"
    if any(token in name for token in (
        "closure", "missing_arg", "while", "control_flow", "assignment_invisible",
        "infix_newline",
    )):
        return "Evaluator, closures, and control flow"
    if any(token in name for token in (
        "vector", "subset", "list", "names", "factor", "matrix", "class",
        "data_frame", "inherits", "raw", "toString", "setNames",
    )):
        return "Vectors, lists, attributes, and objects"
    if any(token in name for token in (
        "file", "tempdir", "assign", "get", "exists", "rm", "cat", "print",
        "capture", "warning", "message", "tryCatch", "regexpr", "proc_time",
        "system", "ls_", "is_primitive", "is_loaded", "is_unsorted", "sort",
        "unique", "match", "union", "intersect", "setdiff", "setequal",
        "which_", "any", "all", "seq_",
    )):
        return "Base functions, conditions, and platform helpers"
    # Extended numeric ranges for cases 161-517. These run after the token
    # checks above (which keep their original priority) so that, e.g.,
    # "factor"/"matrix" cases numbered in the 400s still land where the token
    # rules place them. Ranges are grouped by domain and must stay in sync
    # with tests/conformance/cases/ numbering.
    if number is not None:
        if (
            200 <= number <= 205 or 201 == number or 221 == number or 327 <= number <= 333
            or 354 <= number <= 356 or number in (360, 362, 365, 366)
            or 379 <= number <= 380 or 413 <= number <= 414
            or number in (418, 420, 424) or 429 <= number <= 433
            or 455 <= number <= 517
        ):
            return "Stats, math, and RNG"
        if number in (
            263, 283, 288, 307, 308, 314, 315, 316, 317, 318, 319,
            337, 338, 415, 416, 422,
        ):
            return "Evaluator, closures, and control flow"
        if number in (
            209, 210, 211, 212, 213, 310, 311, 312, 320, 384, 391, 393, 425,
        ):
            return "Packages, namespaces, and S3"
        if number in (270, 313, 427, 428):
            return "Graphics and Android embedding"
        if number in (215, 216, 217, 219, 264):
            return "Parser and scalar basics"
        # Leftover numbered cases that matched no token rule above.
        if number in (
            161, 162, 163, 164, 165, 166, 167, 168, 172, 173, 174, 175,
            176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 187,
            188, 189, 190, 191, 192, 193, 194, 195, 196, 197, 198, 199,
            206, 207, 208, 220, 222, 225, 226, 227, 228, 229, 230, 231,
            233, 234, 235, 240, 241, 243, 244, 245, 246, 248, 249, 250,
            251, 252, 253, 254, 255, 256, 257, 258, 259, 260, 261, 262,
            265, 266, 267, 268, 269, 271, 272, 273, 274, 275, 277, 278,
            279, 280, 281, 282, 285, 286, 287, 298, 299, 301, 305, 306,
            321, 322, 323, 324, 325, 326, 335, 336, 339, 340, 341, 342,
            343, 344, 345, 346, 347, 348, 349, 350, 351, 352, 353, 357,
            358, 359, 361, 363, 364, 367, 368, 369, 370, 371, 372, 373,
            374, 375, 392, 442, 444, 445, 446, 447, 482,
        ):
            return "Vectors, lists, attributes, and objects"
        if 161 <= number <= 517:
            return "Base functions, conditions, and platform helpers"
    return "Parser and scalar basics"

def empty_counts():
    return {status: 0 for status in STATUS_ORDER}

rows = []
with results_path.open(newline="") as fh:
    reader = csv.reader(fh, delimiter="\t")
    for row in reader:
        if not row:
            continue
        case, kind, status, detail = (row + ["", "", "", ""])[:4]
        rows.append({
            "case": case,
            "kind": kind,
            "status": status,
            "detail": detail,
            "domain": domain_for(case, kind),
        })

totals = empty_counts()
domains = {domain: {"domain": domain, **empty_counts(), "cases": []} for domain in DOMAIN_ORDER}
for row in rows:
    totals[row["status"]] = totals.get(row["status"], 0) + 1
    domain = domains.setdefault(row["domain"], {"domain": row["domain"], **empty_counts(), "cases": []})
    domain[row["status"]] = domain.get(row["status"], 0) + 1
    domain["cases"].append(row)

for domain in domains.values():
    domain["total"] = sum(domain.get(status, 0) for status in STATUS_ORDER)

xfails = []
if xfail_path.exists():
    with xfail_path.open() as fh:
        for line in fh:
            line = line.rstrip("\n")
            if not line or line.startswith("#"):
                continue
            parts = line.split("\t")
            xfails.append({
                "case": parts[0] if len(parts) > 0 else "",
                "owner": parts[1] if len(parts) > 1 else "",
                "reason": parts[2] if len(parts) > 2 else "",
            })

report = {
    "generated_at_utc": dt.datetime.now(dt.UTC).replace(microsecond=0).isoformat(),
    "total": len(rows),
    "passed": totals.get("pass", 0),
    "failed": totals.get("fail", 0),
    "expected_failures": totals.get("xfail", 0),
    "unexpected_passes": totals.get("xpass", 0),
    "skipped": totals.get("skip", 0),
    "status_counts": totals,
    "domains": list(domains.values()),
    "xfails": xfails,
}
with inventory_path.open(newline="") as stream:
    inventory = [{"case": row[0], "kind": row[1]} for row in csv.reader(stream, delimiter="\t") if row]
global_inventory_total = len(inventory)
inventory = partition(inventory, execution["shard"]["index"], execution["shard"]["count"])
attempted = {(row["case"], row["kind"]) for row in rows}
unattempted = [row for row in inventory if (row["case"], row["kind"]) not in attempted]
timed_out = sum(row["detail"].startswith("timeout:") for row in rows)
report.update({
    "execution": execution,
    "global_inventory_total": global_inventory_total,
    "full_inventory_complete": execution["shard"]["count"] == 1 and not unattempted and not timed_out,
    "inventory_total": len(inventory),
    "execution_complete": not unattempted and not timed_out,
    "timed_out": timed_out,
    "unattempted": len(unattempted),
    "unattempted_cases": unattempted,
})

if json_path:
    json_path.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")

if markdown_path:
    lines = [
        "# rport Conformance Report",
        "",
        f"Generated: `{report['generated_at_utc']}`",
        "",
        "## Summary",
        "",
        "| Metric | Count |",
        "| --- | ---: |",
        f"| Full corpus cases | {report['global_inventory_total']} |",
        f"| Selected inventory cases | {report['inventory_total']} |",
        f"| Attempted cases | {report['total']} |",
        f"| Unattempted cases | {report['unattempted']} |",
        f"| Timed out | {report['timed_out']} |",
        f"| Selected execution complete | {report['execution_complete']} |",
        f"| Full inventory complete | {report['full_inventory_complete']} |",
        f"| Passing | {report['passed']} |",
        f"| Failing | {report['failed']} |",
        f"| Expected failures | {report['expected_failures']} |",
        f"| Unexpected passes | {report['unexpected_passes']} |",
        f"| Engine-version skips | {report['skipped']} |",
        "",
        "## Domains",
        "",
        "| Domain | Pass | Fail | XFail | XPass | Skip | Total |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for domain in report["domains"]:
        lines.append(
            f"| {domain['domain']} | {domain.get('pass', 0)} | {domain.get('fail', 0)} | "
            f"{domain.get('xfail', 0)} | {domain.get('xpass', 0)} | {domain.get('skip', 0)} | {domain['total']} |"
        )
    failing = [row for row in rows if row["status"] in {"fail", "xfail", "xpass", "skip"}]

    lines.extend(["", "## Non-Passing Cases", ""])
    if failing:
        lines.extend(["| Case | Domain | Status | Detail |", "| --- | --- | --- | --- |"])
        for row in failing:
            detail = row["detail"].replace("|", "\\|")
            lines.append(f"| `{row['case']}` | {row['domain']} | {row['status']} | {detail} |")
    else:
        lines.append("None.")
    lines.extend([
        "",
        "## Policy",
        "",
        "- `pass`: stock C R, checked-in golden output, and the Rust runtime agree after deterministic normalization.",
        "- `fail`: behavior differs or execution timed out. Timeouts abort the run and cannot be accepted as xfails.",
        "- `xfail`: known accepted gap with an owner bead.",
        "- `xpass`: behavior now passes despite being listed as expected-fail; remove the stale xfail entry.",
        "- `skip`: engine-version-sensitive case not runnable on this R engine (see reason); rerun on the golden-generating engine for the full proof.",

        "",
    ])
    markdown_path.write_text("\n".join(lines))
PY

    if [[ -n "$REPORT_JSON" ]]; then
        echo "INFO: wrote conformance JSON report to $REPORT_JSON"
    fi
    if [[ -n "$REPORT_MD" ]]; then
        echo "INFO: wrote conformance Markdown report to $REPORT_MD"
    fi
}

regen_golden_path() {
    local base="$1" name="$2"
    case "${LC_CTYPE:-en_US.UTF-8}" in
        *UTF-8*|*utf-8*|*UTF8*|*utf8*) base="${base}_utf8" ;;
    esac
    mkdir -p "$base"
    printf '%s\n' "$base/${name}.out"
}

golden_path() {
    local base="$1" name="$2"
    local ctype="${LC_CTYPE:-en_US.UTF-8}"
    case "$ctype" in
        *UTF-8*|*utf-8*|*UTF8*|*utf8*)
            if [[ -f "${base}_utf8/${name}.out" ]]; then
                printf '%s\n' "${base}_utf8/${name}.out"
                return
            fi
            ;;
    esac
    printf '%s\n' "$base/${name}.out"
}

run_with_deadline() {
    local marker="$1"
    shift
    python3 "$ROOT_DIR/scripts/run_parity_case.py" \
        --timeout "$CASE_TIMEOUT" --timeout-marker "$marker" -- "$@"
}

abort_timeout() {
    record_result "$1" "$2" "fail" "$CASE_TIMEOUT_DETAIL"
    write_report
    echo "INCOMPLETE: $CASE_TIMEOUT_DETAIL; remaining cases were not attempted." >&2
    exit 1
}

run_case() {
    local case_file="$1"
    local case_name
    case_name="$(basename "$case_file" .R)"
    CASE_TIMEOUT_DETAIL=""

    local golden_file
    golden_file="$(golden_path "$GOLDEN_DIR" "$case_name")"
    if [[ ! -f "$golden_file" ]]; then
        echo "FAIL ${case_name}: missing golden file $golden_file"
        return 1
    fi

    local tmp_dir
    tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/rport-conformance.XXXXXX")"

    local c_out="$tmp_dir/c.out"
    local r_out="$tmp_dir/r.out"
    local c_norm="$tmp_dir/c.norm"
    local r_norm="$tmp_dir/r.norm"
    local g_norm="$tmp_dir/golden.norm"
    local marker="$tmp_dir/timed-out"

    echo "RUN ${case_name}: GNU R"
    if ! run_with_deadline "$marker" Rscript --vanilla "$case_file" >"$c_out" 2>&1; then
        if [[ -f "$marker" ]]; then CASE_TIMEOUT_DETAIL="timeout: GNU R ${case_name} exceeded ${CASE_TIMEOUT}s"; fi
        echo "FAIL ${case_name}: Rscript exited non-zero"
        sed 's/^/  C | /' "$c_out"
        rm -rf "$tmp_dir"
        return 1
    fi

    echo "RUN ${case_name}: Rust"
    if ! run_with_deadline "$marker" "$RUST_BIN" "$case_file" >"$r_out" 2>&1; then
        if [[ -f "$marker" ]]; then CASE_TIMEOUT_DETAIL="timeout: Rust ${case_name} exceeded ${CASE_TIMEOUT}s"; fi
        echo "FAIL ${case_name}: Rust runner exited non-zero"
        sed 's/^/  R | /' "$r_out"
        rm -rf "$tmp_dir"
        return 1
    fi

    normalize_output <"$c_out" >"$c_norm"
    normalize_output <"$r_out" >"$r_norm"
    normalize_output <"$golden_file" >"$g_norm"

    if ! cmp -s "$c_norm" "$g_norm"; then
        echo "FAIL ${case_name}: C R output diverged from golden"
        diff -u "$g_norm" "$c_norm" || true
        rm -rf "$tmp_dir"
        return 1
    fi

    if ! cmp -s "$r_norm" "$g_norm"; then
        echo "FAIL ${case_name}: Rust output diverged from golden"
        diff -u "$g_norm" "$r_norm" || true
        rm -rf "$tmp_dir"
        return 1
    fi

    echo "PASS ${case_name}"
    rm -rf "$tmp_dir"
}

run_error_case() {
    local case_file="$1"
    local case_name
    case_name="$(basename "$case_file" .R)"
    CASE_TIMEOUT_DETAIL=""

    local golden_file
    golden_file="$(golden_path "$ERROR_GOLDEN_DIR" "$case_name")"
    if [[ ! -f "$golden_file" ]]; then
        echo "FAIL ${case_name}: missing error golden file $golden_file"
        return 1
    fi

    local tmp_dir
    tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/rport-conformance-error.XXXXXX")"

    local c_out="$tmp_dir/c.out"
    local r_out="$tmp_dir/r.out"
    local c_norm="$tmp_dir/c.norm"
    local r_norm="$tmp_dir/r.norm"
    local g_norm="$tmp_dir/golden.norm"
    local marker="$tmp_dir/timed-out"

    echo "RUN ${case_name}: GNU R (expected error)"
    if run_with_deadline "$marker" Rscript --vanilla "$case_file" >"$c_out" 2>&1; then
        echo "FAIL ${case_name}: Rscript succeeded, expected error"
        sed 's/^/  C | /' "$c_out"
        rm -rf "$tmp_dir"
        return 1
    fi
    if [[ -f "$marker" ]]; then
        CASE_TIMEOUT_DETAIL="timeout: GNU R ${case_name} exceeded ${CASE_TIMEOUT}s"
        sed 's/^/  C | /' "$c_out"
        rm -rf "$tmp_dir"
        return 1
    fi

    echo "RUN ${case_name}: Rust (expected error)"
    if run_with_deadline "$marker" "$RUST_BIN" "$case_file" >"$r_out" 2>&1; then
        echo "FAIL ${case_name}: Rust runner succeeded, expected error"
        sed 's/^/  R | /' "$r_out"
        rm -rf "$tmp_dir"
        return 1
    fi
    if [[ -f "$marker" ]]; then
        CASE_TIMEOUT_DETAIL="timeout: Rust ${case_name} exceeded ${CASE_TIMEOUT}s"
        sed 's/^/  R | /' "$r_out"
        rm -rf "$tmp_dir"
        return 1
    fi

    normalize_error_output <"$c_out" >"$c_norm"
    normalize_error_output <"$r_out" >"$r_norm"
    normalize_error_output <"$golden_file" >"$g_norm"

    if ! cmp -s "$c_norm" "$g_norm"; then
        echo "FAIL ${case_name}: C R error diverged from golden"
        diff -u "$g_norm" "$c_norm" || true
        rm -rf "$tmp_dir"
        return 1
    fi

    if ! cmp -s "$r_norm" "$g_norm"; then
        echo "FAIL ${case_name}: Rust error diverged from golden"
        diff -u "$g_norm" "$r_norm" || true
        rm -rf "$tmp_dir"
        return 1
    fi

    echo "PASS ${case_name}"
    rm -rf "$tmp_dir"
}

main() {
    local total=0
    local passed=0
    local xfailed=0
    local xpassed=0
    local failed=0
    local skipped=0

    if [[ "$MODE" == "--regen-goldens" ]]; then
        regen_normal_goldens
        regen_error_goldens
        return 0
    fi

    shopt -s nullglob
    local cases=("$CASES_DIR"/*.R)
    local error_cases=("$ERROR_CASES_DIR"/*.R)
    shopt -u nullglob

    if (( ${#cases[@]} == 0 )); then
        echo "ERROR: no conformance cases found in $CASES_DIR" >&2
        exit 1
    fi

    local case_file
    for case_file in "${cases[@]}"; do
        printf '%s\tnormal\n' "$(basename "$case_file" .R)" >>"$INVENTORY_TSV"
    done
    for case_file in "${error_cases[@]}"; do
        printf '%s\terror\n' "$(basename "$case_file" .R)" >>"$INVENTORY_TSV"
    done

    prepare_execution
    local ordinal=0
    for case_file in "${cases[@]}"; do
        ordinal=$((ordinal + 1))
        if (( (ordinal - 1) % SHARD_COUNT != SHARD_INDEX )); then continue; fi
        total=$((total + 1))
        local case_name
        case_name="$(basename "$case_file" .R)"
        local skip_reason=""
        if skip_reason="$(engine_skip_reason "$case_name")"; then
            echo "SKIP ${case_name}: ${skip_reason}"
            record_result "$case_name" "normal" "skip" "$skip_reason"
            skipped=$((skipped + 1))
            continue
        fi

        if run_case "$case_file"; then
            if is_xfail "$case_name"; then
                echo "XPASS ${case_name}: remove from $XFAIL_FILE or fix the owner bead"
                record_result "$case_name" "normal" "xpass" "listed in xfail.tsv but now passes"
                xpassed=$((xpassed + 1))
                failed=$((failed + 1))
            else
                record_result "$case_name" "normal" "pass"
                passed=$((passed + 1))
            fi
        elif [[ -n "$CASE_TIMEOUT_DETAIL" ]]; then
            abort_timeout "$case_name" "normal"
        elif is_xfail "$case_name"; then
            echo "XFAIL ${case_name}"
            record_result "$case_name" "normal" "xfail" "listed in xfail.tsv"
            xfailed=$((xfailed + 1))
        else
            record_result "$case_name" "normal" "fail"
            failed=$((failed + 1))
        fi
    done

    for case_file in "${error_cases[@]}"; do
        ordinal=$((ordinal + 1))
        if (( (ordinal - 1) % SHARD_COUNT != SHARD_INDEX )); then continue; fi
        total=$((total + 1))
        local case_name
        case_name="$(basename "$case_file" .R)"
        local skip_reason=""
        if skip_reason="$(engine_skip_reason "$case_name")"; then
            echo "SKIP ${case_name}: ${skip_reason}"
            record_result "$case_name" "error" "skip" "$skip_reason"
            skipped=$((skipped + 1))
            continue
        fi

        if run_error_case "$case_file"; then
            if is_xfail "$case_name"; then
                echo "XPASS ${case_name}: remove from $XFAIL_FILE or fix the owner bead"
                record_result "$case_name" "error" "xpass" "listed in xfail.tsv but now passes"
                xpassed=$((xpassed + 1))
                failed=$((failed + 1))
            else
                record_result "$case_name" "error" "pass"
                passed=$((passed + 1))
            fi
        elif [[ -n "$CASE_TIMEOUT_DETAIL" ]]; then
            abort_timeout "$case_name" "error"
        elif is_xfail "$case_name"; then
            echo "XFAIL ${case_name}"
            record_result "$case_name" "error" "xfail" "listed in xfail.tsv"
            xfailed=$((xfailed + 1))
        else
            record_result "$case_name" "error" "fail"
            failed=$((failed + 1))
        fi
    done

    echo "Summary: ${passed}/${total} cases passed, ${xfailed} expected failures, ${skipped} engine-version skips"

    if (( xpassed > 0 )); then
        echo "Unexpected passes: ${xpassed}"
    fi
    if [[ "$STRICT" -eq 1 && "$skipped" -gt 0 ]]; then
        echo "Strict mode: ${skipped} engine-version skips did not run on R ${R_MAJ_MIN}; full parity proof needs R >= 4.7."
    fi
    if [[ "$STRICT" -eq 1 && "$xfailed" -gt 0 ]]; then
        echo "Strict mode: ${xfailed} expected failures remain; fix them or remove --strict."
        failed=$((failed + xfailed))
    fi
    write_report
    if (( failed > 0 )); then
        exit 1
    fi
}

main "$@"
