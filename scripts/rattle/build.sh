#!/usr/bin/env bash
# Build one side at a time so the compilers can live on different hosts.
set -euo pipefail
cd "$(dirname "$0")/../.."
compiler=${1:?expected rust or rattle}
out=${2:?expected output directory}
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -f scripts/rattle/bench.rs crates/r-stats/src/{ansari,splines,stl}.rs "$work/"
zlib=vendor/zlib-bitexact-rs/src/lib.rs

case "$compiler" in
    rust)
        flags=(--edition 2024 --target x86_64-unknown-linux-musl
            -C linker=rust-lld -C opt-level=3 -C target-cpu=x86-64-v3 -C panic=abort)
        if [[ -n ${MUSL_SYSROOT:-} ]]; then
            flags+=(--sysroot "$MUSL_SYSROOT")
        fi
        rustc "${flags[@]}" --crate-name zlib --crate-type rlib "$zlib" -o "$work/libzlib.rlib"
        rustc "${flags[@]}" --extern zlib="$work/libzlib.rlib" "$work/bench.rs" -o "$out/rust-bench"
        ;;
    rattle)
        home=${RATTLE_HOME:?expected a Rattle installation with bin/rattle and lib/*.rti}
        libs=()
        for lib in core os access heap global alloc std; do
            libs+=("$lib=$home/lib/$lib.rti")
        done
        ${RATTLE_RUNNER:+"$RATTLE_RUNNER"} "$home/bin/rattle" build --unproved -O3 \
            --crate-name probe --output "$out/rattle-bench" \
            --library-crates core,os,access,heap,global,alloc,std "${libs[@]}" \
            "zlib=$zlib,core,alloc,std" "probe=$work/bench.rs,core,access,alloc,os,std,zlib"
        chmod +x "$out/rattle-bench"
        ;;
    *)
        echo "expected rust or rattle" >&2
        exit 2
        ;;
esac
