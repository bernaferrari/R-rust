#!/usr/bin/env bash

# Shared artifact-path helpers for the conformance runners.  Cargo resolves a
# relative CARGO_TARGET_DIR from the directory where it is invoked; all
# runners invoke Cargo from ROOT_DIR, so resolve relative values against that
# directory as well.  The default is a conformance-only target so these
# runners do not race ordinary workspace builds in target/debug.  Keeping this
# in one place prevents a configured build from silently falling back to a
# stale repository-level target.

if [[ -z "${CARGO_TARGET_DIR:-}" ]]; then
    export CARGO_TARGET_DIR="$ROOT_DIR/target/conformance"
fi

# Local callers retain the historical debug profile. CI explicitly opts into
# the existing release profile for repeated full-runtime startup; Cargo config
# and the user's compilation settings remain untouched.
conformance_profile() {
    local profile="${RPORT_CONFORMANCE_PROFILE:-debug}"
    case "$profile" in
        debug|release) printf '%s' "$profile" ;;
        *) printf 'Invalid conformance profile: %s\n' "$profile" >&2; return 2 ;;
    esac
}

conformance_cargo() {
    local action="$1"
    shift
    local profile
    profile="$(conformance_profile)" || return
    local options=()
    if [[ "$profile" == release ]]; then options+=(--release); fi
    (cd "$ROOT_DIR" && "$ROOT_DIR/scripts/cargo_dev.sh" "$action" ${options[@]+"${options[@]}"} "$@")
}

# rustc argument files take one argument per line, preserving spaces in paths.
# Cargo may distribute dependencies across per-crate intermediate directories.
conformance_link_paths() {
    python3 "$ROOT_DIR/scripts/conformance_cargo_artifact.py" "$1" --rustc-search-paths >"$2"
}

# Library selection is deliberate per runner: each build helper captures the
# Cargo JSON receipt for its own `-p <crate>` invocation and admits only the
# exact artifact that receipt reports through conformance_cargo_artifact.py
# (see conformance_parity.sh, gc_torture_stress.sh, upstream_core_slices.sh).
# Timestamp- or name-based guesses at deps/libr_*.rlib siblings are not
# evidence of the build that just ran, so no shared finder survives here.
