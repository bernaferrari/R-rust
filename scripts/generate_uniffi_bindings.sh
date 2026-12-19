#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(dirname "$SCRIPT_DIR")"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
OUT_DIR="$TARGET_DIR/bindings"
CHECK_ONLY=0
LANGUAGE="kotlin"
EXPLICIT_OUTPUT=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --check)
            CHECK_ONLY=1
            shift
            ;;
        --out-dir)
            if [[ -z "${2:-}" || "$2" == --* ]]; then
                echo "Error: --out-dir requires a path" >&2
                exit 1
            fi
            EXPLICIT_OUTPUT=1
            OUT_DIR="$2"
            shift 2
            ;;
        --language)
            if [[ ! "${2:-}" =~ ^[a-zA-Z][a-zA-Z0-9_-]*$ ]]; then
                echo "Error: --language requires a language name" >&2
                exit 1
            fi
            LANGUAGE="$2"
            shift 2
            ;;
        *)
            echo "Unknown argument: $1" >&2
            exit 1
            ;;
    esac
done

if [[ "$CHECK_ONLY" -eq 1 && "$EXPLICIT_OUTPUT" -eq 1 ]]; then
    echo "Error: --check and --out-dir are mutually exclusive" >&2
    exit 1
fi

# Cleanup owns only this private directory, never an output path supplied
# by a caller. Create it after parsing so rejected arguments leave no files.
cd "$ROOT_DIR"
WORK_DIR="$(mktemp -d)"
trap 'rm -rf -- "$WORK_DIR"' EXIT
BUILD_RECEIPT="$WORK_DIR/build.json"
if [[ "$CHECK_ONLY" -eq 1 ]]; then
    OUT_DIR="$WORK_DIR/bindings"
fi

echo "Generating UniFFI bindings..."

UNIFFI_VERSION="$({
    awk '
        $0 == "name = \"uniffi\"" { in_uniffi = 1; next }
        in_uniffi && /^version = / {
            gsub(/\"/, "", $3)
            print $3
            exit
        }
    ' "$ROOT_DIR/Cargo.lock"
})"
if [[ -z "$UNIFFI_VERSION" ]]; then
    echo "Error: Could not resolve the UniFFI version from Cargo.lock" >&2
    exit 1
fi

INSTALLED_UNIFFI_VERSION=""
if command -v uniffi-bindgen >/dev/null 2>&1; then
    INSTALLED_UNIFFI_VERSION="$(uniffi-bindgen --version 2>/dev/null | awk '{print $2}')"
fi
if [[ "$INSTALLED_UNIFFI_VERSION" != "$UNIFFI_VERSION" ]]; then
    echo "Installing uniffi-bindgen $UNIFFI_VERSION..."
    "$SCRIPT_DIR/cargo_dev.sh" install --locked --force --version "$UNIFFI_VERSION" uniffi --features cli
fi

RPORT_CARGO_ARTIFACTS_JSON="$BUILD_RECEIPT" \
    "$SCRIPT_DIR/cargo_dev.sh" build -p r-uniffi --lib --message-format=json > "$BUILD_RECEIPT"
LIB_PATH="$(python3 "$SCRIPT_DIR/conformance_cargo_artifact.py" "$BUILD_RECEIPT" r_uniffi --shared)"

mkdir -p "$OUT_DIR"

CRATE_CANDIDATES=(r_uniffi rport r-uniffi)
GENERATED=0
for crate_name in "${CRATE_CANDIDATES[@]}"; do
    if uniffi-bindgen generate --no-format --library "$LIB_PATH" --crate "$crate_name" --language "$LANGUAGE" --out-dir "$OUT_DIR/$LANGUAGE"; then
        echo "Generated $LANGUAGE bindings for crate $crate_name into $OUT_DIR/$LANGUAGE"
        GENERATED=1
        break
    fi
done

if [[ "$GENERATED" -ne 1 ]]; then
    echo "Error: failed to generate UniFFI bindings from $LIB_PATH" >&2
    exit 1
fi

# UniFFI's no-format templates contain trailing spaces and blank lines. Strip
# those unstable details so generation is byte-for-byte reproducible.
while IFS= read -r -d '' generated_file; do
    perl -0777 -pi -e 's/[ \t]+$//mg; s/\s+\z/\n/' "$generated_file"
done < <(find "$OUT_DIR/$LANGUAGE" -type f -print0)

if [[ "$CHECK_ONLY" -eq 1 ]]; then
    if ! find "$OUT_DIR/$LANGUAGE" -type f -size +0c | grep -q .; then
        echo "Error: generated $LANGUAGE UniFFI bindings are missing or empty" >&2
        exit 1
    fi
    ANDROID_BINDINGS="$ROOT_DIR/apps/workbench/app/generated/kotlin"
    if [[ "$LANGUAGE" == kotlin ]] && ! diff -ru "$ANDROID_BINDINGS" "$OUT_DIR/kotlin"; then
        echo "Refresh Android bindings with scripts/generate_uniffi_bindings.sh --out-dir apps/workbench/app/generated" >&2
        exit 1
    fi
    echo "Generated $LANGUAGE UniFFI bindings verified."
fi

echo "Done."
