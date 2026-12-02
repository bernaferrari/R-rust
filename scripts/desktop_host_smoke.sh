#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CRATE="${HOST_SMOKE_CRATE:-r-host-cli}"

cd "$ROOT_DIR"
exec scripts/cargo_dev.sh test -p "$CRATE" --test piped_input
