#!/usr/bin/env bash
# Run Cargo unchanged, then bound obsolete local executable variants.
set -uo pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PRUNE_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
PRUNE_PROFILE="debug"
previous=""
for argument in "$@"; do
    if [[ "$previous" == "--target-dir" ]]; then
        PRUNE_TARGET_DIR="$argument"
    elif [[ "$argument" == --target-dir=* ]]; then
        PRUNE_TARGET_DIR="${argument#--target-dir=}"
    elif [[ "$previous" == "--profile" ]]; then
        PRUNE_PROFILE="$argument"
    elif [[ "$argument" == --profile=* ]]; then
        PRUNE_PROFILE="${argument#--profile=}"
    elif [[ "$argument" == "--release" ]]; then
        PRUNE_PROFILE="release"
    fi
    previous="$argument"
done
case "$PRUNE_PROFILE" in
    dev|test) PRUNE_PROFILE="debug" ;;
    bench) PRUNE_PROFILE="release" ;;
esac
# Bound native math/thread pools so cargo runs stay within ~2-3 cores
# even when Accelerate/vecLib ignores Cargo's jobserver.
export VECLIB_MAXIMUM_THREADS="${VECLIB_MAXIMUM_THREADS:-1}"
export OMP_NUM_THREADS="${OMP_NUM_THREADS:-1}"
export RAYON_NUM_THREADS="${RAYON_NUM_THREADS:-2}"
# rport's tree-walking evaluator nests several large Rust frames per R
# evaluation level, and legitimate package machinery (methods cacheMetaData
# walking S4 metadata over lazy-load reference cascades) recurses dozens of
# R levels deep. The 2 MiB libtest default thread cannot hold that even
# though GNU R handles the same recursion on a normal 8 MiB main thread.
# Give test threads a stack sized for real evaluation depth.
export RUST_MIN_STACK="${RUST_MIN_STACK:-33554432}"
# Cap libtest parallelism as well: runtime tests each spin up evaluator
# sessions, and unbounded test threads exhaust memory on this workstation.
export RUST_TEST_THREADS="${RUST_TEST_THREADS:-3}"

cargo "$@"
result=$?
case "${1:-}" in
    build|check|test|clippy)
        # The cache pruner relies on Unix file locks and executable layouts.
        if [[ "${OS:-}" == Windows_NT ]]; then
            exit "$result"
        fi
        prune_options=(--target-dir "$PRUNE_TARGET_DIR" --profile "$PRUNE_PROFILE" --apply)
        if [[ -n "${RPORT_CARGO_ARTIFACTS_JSON:-}" ]]; then
            prune_options+=(--artifacts-json "$RPORT_CARGO_ARTIFACTS_JSON")
        fi
        python3 "$ROOT_DIR/scripts/prune_build_binaries.py" \
            "${prune_options[@]}" >&2 || \
            echo "Build-cache pruning skipped; Cargo's exit status is unchanged." >&2
        ;;
esac
exit "$result"
