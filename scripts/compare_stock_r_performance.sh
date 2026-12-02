#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT_DIR/scripts/conformance_artifacts.sh"
OUTPUT_DIR="$ROOT_DIR/target/stock-r-performance"
ITERATIONS=5
CHECK=0
STRICT=0
RUST_RUNNER_SRC="$ROOT_DIR/tests/conformance/src/main.rs"

usage() {
    cat <<'USAGE'
Usage: scripts/compare_stock_r_performance.sh [OPTIONS]

Compares stock C R (Rscript) with the Rust runtime on small overlapping R
programs. The harness checks output parity first, then reports wall time and
resident-memory measurements where /usr/bin/time exposes them.

Options:
  --iterations N        Process runs per runtime and case, default 5.
  --quick               Use 3 iterations for release-gate smoke.
  --output-dir DIR      Write report artifacts to DIR.
  --check               Fail on output mismatch or benchmark execution errors.
  --strict              Require stock GNU R instead of skipping when Rscript is missing.
  -h, --help            Show this help.
USAGE
}

while (($# > 0)); do
    case "$1" in
        --iterations)
            ITERATIONS="$2"
            shift 2
            ;;
        --quick)
            ITERATIONS=3
            shift
            ;;
        --output-dir)
            OUTPUT_DIR="$2"
            shift 2
            ;;
        --check)
            CHECK=1
            shift
            ;;
        --strict)
            STRICT=1
            shift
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

if ! [[ "$ITERATIONS" =~ ^[0-9]+$ ]] || [[ "$ITERATIONS" -eq 0 ]]; then
    echo "--iterations must be a positive integer" >&2
    exit 2
fi

if ! command -v Rscript >/dev/null 2>&1; then
    if [[ "$STRICT" -eq 1 ]]; then
        echo "ERROR: Rscript not found; strict stock C R comparison requires GNU R." >&2
        exit 1
    else
        echo "SKIP: Rscript not found; stock C R comparison requires GNU R." >&2
        exit 0
    fi
fi

mkdir -p "$OUTPUT_DIR"

RUSTFLAGS_FOR_BUILD="${RUSTFLAGS:-}"
if [[ "$RUSTFLAGS_FOR_BUILD" != *"-Awarnings"* ]]; then
    RUSTFLAGS_FOR_BUILD="${RUSTFLAGS_FOR_BUILD:+$RUSTFLAGS_FOR_BUILD }-Awarnings"
fi

RUNNER_TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/rport-stock-r-bench-runner.XXXXXX")"
RUST_BIN="$RUNNER_TMP_DIR/rust_runner"
cleanup_runner() {
    rm -rf "$RUNNER_TMP_DIR"
}
trap cleanup_runner EXIT

echo "INFO: building Rust r-runtime artifact for benchmark runner." >&2

# Admit only the exact library emitted by this build, never a timestamp
# sibling; the receipt survives in the runner scratch directory.
if ! RUSTFLAGS="$RUSTFLAGS_FOR_BUILD" conformance_cargo build -p r-runtime --message-format=json >"$RUNNER_TMP_DIR/cargo-build.json" 2>"$RUNNER_TMP_DIR/cargo-build.err"; then
    echo "ERROR: Rust r-runtime build failed" >&2
    sed 's/^/  cargo | /' "$RUNNER_TMP_DIR/cargo-build.err" >&2
    exit 1
fi

RUST_RLIB="$(python3 "$ROOT_DIR/scripts/conformance_cargo_artifact.py" "$RUNNER_TMP_DIR/cargo-build.json" r_runtime)"
if [[ -z "$RUST_RLIB" || ! -f "$RUST_RLIB" ]]; then
    echo "ERROR: Rust r-runtime artifact missing after build." >&2
    exit 1
fi

# Pin a snapshot copy: concurrent Cargo invocations by siblings can mutate
# the newest rlib mid-benchmark.
cp -f "$RUST_RLIB" "$RUNNER_TMP_DIR/libr_runtime.rlib"

conformance_link_paths "$RUNNER_TMP_DIR/cargo-build.json" "$RUNNER_TMP_DIR/link-paths"
if ! rustc --edition=2024 "$RUST_RUNNER_SRC" "@$RUNNER_TMP_DIR/link-paths" --extern r_runtime="$RUNNER_TMP_DIR/libr_runtime.rlib" -o "$RUST_BIN" >"$RUNNER_TMP_DIR/rustc.log" 2>&1; then
    echo "ERROR: failed to compile Rust benchmark runner"
    sed 's/^/  rustc | /' "$RUNNER_TMP_DIR/rustc.log"
    exit 1
fi

python3 - "$ITERATIONS" "$OUTPUT_DIR" "$RUST_BIN" "$ROOT_DIR" "$CHECK" <<'PY'
import json
import platform
import re
import statistics
import subprocess
import sys
import time
from pathlib import Path

iterations = int(sys.argv[1])
output_dir = Path(sys.argv[2])
rust_bin = Path(sys.argv[3])
root_dir = Path(sys.argv[4])
check = sys.argv[5] == "1"

case_dir = output_dir / "cases"
case_dir.mkdir(parents=True, exist_ok=True)

cases = {
    "startup_scalar": "print(1 + 1)\n",
    "vector_summary": "x <- 1:10000\nprint(c(sum(x), length(unique(c(x, x))), min(x), max(x)))\n",
    "vector_arithmetic": "x <- 1:20000\ny <- x + x * 2\nprint(c(length(y), sum(y), y[100], y[20000]))\n",
    "matrix_transpose": "m <- matrix(1:2000, nrow = 40)\ntm <- t(m)\nprint(c(dim(tm), tm[1, 2], sum(diag(matrix(1:400, nrow = 20)))))\n",
    "closure_lapply": "f <- function(x) x * x + 1\nprint(unlist(lapply(1:200, f))[c(1, 100, 200)])\n",
    "data_frame_with": "d <- data.frame(a = 1:200, b = 201:400)\nprint(nrow(d))\nprint(sum(with(d, a + b)))\nprint(mean(d$a))\n",
    "condition_handling": "print(tryCatch(stop('boom'), error = function(e) conditionMessage(e)))\n",
    "numeric_edges": (
        "print(c(1 / 0, -1 / 0, 0 / 0))\n"
        "print(suppressWarnings(c(1 %% 0, 1L %% 0L, 1 %/% 0, 1.5 %/% 0.0)))\n"
    ),
}

def normalize(text: str) -> str:
    lines = [line.rstrip() for line in text.replace("\r\n", "\n").replace("\r", "\n").splitlines()]
    return "\n".join(lines).strip()

def write_cases():
    written = {}
    for name, code in cases.items():
        path = case_dir / f"{name}.R"
        path.write_text(code)
        written[name] = path
    return written

def parse_time_stderr(stderr: str):
    rss_bytes = None
    if platform.system() == "Darwin":
        match = re.search(r"^\s*(\d+)\s+maximum resident set size$", stderr, re.MULTILINE)
        if match:
            rss_bytes = int(match.group(1))
    else:
        match = re.search(r"Maximum resident set size \(kbytes\):\s*(\d+)", stderr)
        if match:
            rss_bytes = int(match.group(1)) * 1024
    return rss_bytes

def timed_run(command):
    timer = Path("/usr/bin/time")
    if timer.exists():
        if platform.system() == "Darwin":
            command = [str(timer), "-l", *command]
        else:
            command = [str(timer), "-v", *command]

    started = time.perf_counter()
    completed = subprocess.run(command, cwd=root_dir, text=True, capture_output=True)
    elapsed = time.perf_counter() - started
    rss_bytes = parse_time_stderr(completed.stderr)
    return {
        "returncode": completed.returncode,
        "stdout": completed.stdout,
        "stderr": completed.stderr,
        "elapsed_ms": elapsed * 1000.0,
        "rss_bytes": rss_bytes,
    }

def summarize(samples):
    elapsed = [sample["elapsed_ms"] for sample in samples]
    rss = [sample["rss_bytes"] for sample in samples if sample["rss_bytes"] is not None]
    return {
        "iterations": len(samples),
        "avg_ms": statistics.fmean(elapsed),
        "min_ms": min(elapsed),
        "max_ms": max(elapsed),
        "median_ms": statistics.median(elapsed),
        "avg_rss_bytes": int(statistics.fmean(rss)) if rss else None,
        "max_rss_bytes": max(rss) if rss else None,
    }

case_paths = write_cases()
rows = []
failures = []

stock_r_version = subprocess.run(
    ["Rscript", "--version"],
    text=True,
    capture_output=True,
)
stock_r_version_text = stock_r_version.stderr.strip() or stock_r_version.stdout.strip()

for case, path in case_paths.items():
    runtimes = {
        "stock_c_r": ["Rscript", "--vanilla", str(path)],
        "rust_port": [str(rust_bin), str(path)],
    }
    outputs = {}
    runtime_samples = {}
    for runtime, command in runtimes.items():
        samples = []
        for _ in range(iterations):
            sample = timed_run(command)
            samples.append(sample)
            if sample["returncode"] != 0:
                failures.append(f"{case}/{runtime}: exited {sample['returncode']}")
        runtime_samples[runtime] = samples
        outputs[runtime] = normalize(samples[-1]["stdout"]) if samples else ""

    parity = outputs["stock_c_r"] == outputs["rust_port"]
    if not parity:
        failures.append(f"{case}: output mismatch")

    stock_summary = summarize(runtime_samples["stock_c_r"])
    rust_summary = summarize(runtime_samples["rust_port"])
    rows.append({
        "case": case,
        "parity": parity,
        "stock_c_r": stock_summary,
        "rust_port": rust_summary,
        "rust_vs_stock_avg_ratio": (
            rust_summary["avg_ms"] / stock_summary["avg_ms"]
            if stock_summary["avg_ms"] > 0.0
            else None
        ),
        "stock_output": outputs["stock_c_r"],
        "rust_output": outputs["rust_port"],
    })

report = {
    "iterations": iterations,
    "host": {
        "system": platform.system(),
        "machine": platform.machine(),
        "python": platform.python_version(),
    },
    "stock_r": stock_r_version_text,
    "cases": rows,
    "failures": failures,
}

json_path = output_dir / "stock-r-performance-summary.json"
json_path.write_text(json.dumps(report, indent=2) + "\n")

lines = [
    "# Stock C R vs Rust Runtime Performance",
    "",
    "These measurements compare only R programs that both runtimes can execute and whose output matches.",
    "Wall time includes process startup, parsing, evaluation, and printing.",
    "Resident memory is collected from `/usr/bin/time` when the host exposes it.",
    "",
    f"- Iterations per runtime/case: `{iterations}`",
    f"- Host: `{report['host']['system']} {report['host']['machine']}`",
    f"- Stock R: `{report['stock_r']}`",
    "",
    "| Case | Parity | Stock C R avg ms | Rust avg ms | Rust/Stock | Stock RSS | Rust RSS |",
    "| --- | --- | ---: | ---: | ---: | ---: | ---: |",
]

def rss_text(value):
    if value is None:
        return "n/a"
    return f"{value / (1024 * 1024):.1f} MiB"

for row in rows:
    stock = row["stock_c_r"]
    rust = row["rust_port"]
    ratio = row["rust_vs_stock_avg_ratio"]
    lines.append(
        "| `{case}` | {parity} | {stock_ms:.3f} | {rust_ms:.3f} | {ratio} | {stock_rss} | {rust_rss} |".format(
            case=row["case"],
            parity="yes" if row["parity"] else "no",
            stock_ms=stock["avg_ms"],
            rust_ms=rust["avg_ms"],
            ratio=f"{ratio:.2f}x" if ratio is not None else "n/a",
            stock_rss=rss_text(stock["avg_rss_bytes"]),
            rust_rss=rss_text(rust["avg_rss_bytes"]),
        )
    )

if failures:
    lines.extend(["", "## Failures", ""])
    lines.extend(f"- {failure}" for failure in failures)

markdown = "\n".join(lines) + "\n"
md_path = output_dir / "stock-r-performance-summary.md"
md_path.write_text(markdown)
print(markdown)
print(f"Wrote {md_path}")
print(f"Wrote {json_path}")

if failures and check:
    raise SystemExit(1)
PY
