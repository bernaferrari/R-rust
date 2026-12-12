#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUTPUT_ROOT="$ROOT_DIR/target/release-artifacts"
CHECK=0

usage() {
    cat <<'USAGE'
Usage: scripts/package_release_artifacts.sh [OPTIONS]
       scripts/package_release_artifacts.sh --verify BUNDLE_DIR

Builds a local release artifact bundle with docs, Kotlin UniFFI bindings,
Android shared library, size reports, and checksums.

Options:
  --output-dir DIR  Write release bundles under DIR.
  --check           Verify the generated files, inventory and SHA-256 digests.
  --verify DIR      Verify an existing bundle without rebuilding or modifying it.
  -h, --help        Show this help.
USAGE
}

# Compute paths from the bundle itself. Never open paths supplied by a
# manifest, and include files added since the bundle was created.
checksums() (
    cd -- "$1" || exit 1
    export LC_ALL=C
    find . -type f ! -path ./manifest.sha256 -print0 \
        | sort -z \
        | xargs -0 shasum -a 256
)

verify_bundle() (
    cd -- "$1" || exit 1
    local unusual path
    unusual="$(find . ! -type f ! -type d -print -quit)" || exit 1
    if [[ -n "$unusual" ]]; then
        echo "Unexpected release artifact type: $unusual" >&2
        exit 1
    fi
    # Require the binding consumed by the Android app. An empty directory,
    # an unrelated Kotlin source, or an empty generated file must all fail.
    local required=(
        README.md CHANGELOG.md NOTICE.md LICENSE COPYING
        docs/android-embedding-api.md docs/license-provenance.md
        docs/loess-and-portable-graphics.md docs/conformance.md
        docs/performance.md docs/release-gate.md docs/release-packaging.md
        docs/safe-api-audit.md docs/upstream-port-map.md docs/upstream-port-map.tsv
        docs/licenses/DejaVu-LICENSE.txt oracle/r-oracle.json
        bindings/kotlin/com/rport/uniffi/rport.kt
        android/jniLibs/arm64-v8a/libr_uniffi.so
        reports/android-artifact-size.json reports/android-artifact-size.md
        manifest.txt manifest.sha256
    )
    for path in "${required[@]}"; do
        if [[ ! -f "$path" || ! -s "$path" ]]; then
            echo "Missing or empty release artifact: $path" >&2
            exit 1
        fi
    done
    if ! checksums . | cmp -s - manifest.sha256; then
        echo "Release file inventory or SHA-256 digest differs from manifest.sha256" >&2
        exit 1
    fi
)

if [[ "${1:-}" == --verify ]]; then
    if [[ "$#" -ne 2 || -z "${2:-}" ]]; then
        usage >&2
        exit 2
    fi
    verify_bundle "$2"
    echo "Verified release artifact bundle: $2"
    exit 0
fi

while (($# > 0)); do
    case "$1" in
        --output-dir)
            if [[ -z "${2:-}" ]]; then
                usage >&2
                exit 2
            fi
            OUTPUT_ROOT="$2"
            shift 2
            ;;
        --check)
            CHECK=1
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

cd "$ROOT_DIR"

version="$(awk '
    /^\[workspace\.package\]/ { in_workspace = 1; next }
    /^\[/ && in_workspace { in_workspace = 0 }
    in_workspace && $1 == "version" {
        gsub(/"/, "", $3)
        print $3
        exit
    }
' Cargo.toml)"

if [[ -z "$version" ]]; then
    echo "Could not read workspace.package.version from Cargo.toml" >&2
    exit 1
fi

BUNDLE_DIR="$OUTPUT_ROOT/rport-$version"
HOST_TARGET_DIR="$OUTPUT_ROOT/.host-bindgen-target-$version"
rm -rf "$BUNDLE_DIR"
rm -rf "$HOST_TARGET_DIR"
mkdir -p \
    "$BUNDLE_DIR/docs/licenses" \
    "$BUNDLE_DIR/oracle" \
    "$BUNDLE_DIR/bindings" \
    "$BUNDLE_DIR/android/jniLibs/arm64-v8a" \
    "$BUNDLE_DIR/reports"

CARGO_TARGET_DIR="$HOST_TARGET_DIR" scripts/generate_uniffi_bindings.sh --out-dir "$BUNDLE_DIR/bindings"
rm -rf "$HOST_TARGET_DIR"
scripts/android_artifact_size.sh --output-dir "$BUNDLE_DIR/reports" --check

android_so="$ROOT_DIR/target/${ANDROID_TARGET:-aarch64-linux-android}/release/libr_uniffi.so"
if [[ ! -f "$android_so" ]]; then
    echo "Missing Android shared library after build: $android_so" >&2
    exit 1
fi
cp -f "$android_so" "$BUNDLE_DIR/android/jniLibs/arm64-v8a/libr_uniffi.so"

cp -f README.md CHANGELOG.md NOTICE.md LICENSE COPYING "$BUNDLE_DIR/"
cp -f oracle/r-oracle.json "$BUNDLE_DIR/oracle/"
cp -f \
    docs/android-embedding-api.md \
    docs/license-provenance.md \
    docs/loess-and-portable-graphics.md \
    docs/conformance.md \
    docs/performance.md \
    docs/release-gate.md \
    docs/release-packaging.md \
    docs/safe-api-audit.md \
    docs/upstream-port-map.md \
    docs/upstream-port-map.tsv \
    "$BUNDLE_DIR/docs/"
cp -f \
    crates/r-graphics-engine/assets/DejaVu-LICENSE.txt \
    "$BUNDLE_DIR/docs/licenses/"

{
    echo "rport $version"
    echo
    echo "Generated: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "Android target: ${ANDROID_TARGET:-aarch64-linux-android}"
    echo
    (cd -- "$BUNDLE_DIR" && find . -type f | sed 's|^\./||' | LC_ALL=C sort)
} > "$BUNDLE_DIR/manifest.txt"

checksums "$BUNDLE_DIR" > "$BUNDLE_DIR/manifest.sha256"
if [[ "$CHECK" -eq 1 ]]; then
    verify_bundle "$BUNDLE_DIR"
fi

echo "Release artifact bundle: $BUNDLE_DIR"
echo "Manifest: $BUNDLE_DIR/manifest.txt"
echo "Checksums: $BUNDLE_DIR/manifest.sha256"
