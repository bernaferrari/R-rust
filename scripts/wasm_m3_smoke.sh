#!/usr/bin/env bash
# M3 smoke test (docs/web-architecture.md): build the r-wasm boundary with
# wasm-pack and run the real oracle assertions under Node.
#
#   eval("1+1") === "[1] 2"
#   is_input_complete("1 + 1") === true
#   is_input_complete("f <- function(x) {") === false
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CRATE_DIR="$ROOT_DIR/crates/r-wasm"

if ! command -v wasm-pack >/dev/null 2>&1; then
    echo "wasm-pack is required for the M3 smoke test (cargo install wasm-pack)" >&2
    exit 2
fi
if ! command -v node >/dev/null 2>&1; then
    echo "node is required for the M3 smoke test" >&2
    exit 2
fi

rustup target add wasm32-unknown-unknown >/dev/null 2>&1 || true

cd "$ROOT_DIR"
echo "Building r-wasm with wasm-pack (nodejs target)..."
NODE_PKG="$ROOT_DIR/target/node-runtime"
bash scripts/build_wasm_runtime.sh --target nodejs --release --out-dir "$NODE_PKG"

echo "Running node smoke test..."
cd "$CRATE_DIR"
node smoke.mjs "$NODE_PKG"

# Binary-connection coverage for the current artifact. The pre-split fixtures
# (the pre-split runtime filename-wasm.cjs and anonymous-wasm.cjs contracts) validated the
# virtual file store against R binary connections and per-session isolation.
# They were deleted with the monolith, so the equivalent coverage is embedded
# here. The current runtime ports the explicit file() connection surface;
# seek() and anonymous connections are not implemented yet, so byte roundtrips
# are validated through explicit connections instead of cursor rewinds.
CONNECTION_SMOKE="$(mktemp "${TMPDIR:-/tmp}/rport-wasm-connections-XXXXXX.cjs")"
trap 'rm -f "$CONNECTION_SMOKE"' EXIT
cat > "$CONNECTION_SMOKE" <<'EOF'
const path = require('path');
const wasm = require(path.resolve(process.argv[2], 'r_wasm.js'));
const { WasmRSession } = wasm;

const inputBytes = [0, 1, 127, 128, 255, 0];
const rightBytes = [3, 4];

function assert(condition, label) {
    if (!condition) throw new Error(label);
    console.log(`ok: ${label}`);
}

function evalTruth(session, code, label) {
    assert(session.eval(code) === '[1] TRUE\n', label);
}

const left = new WasmRSession();
const right = new WasmRSession();
try {
    left.import_file('binary/input.bin', Uint8Array.from(inputBytes));
    right.import_file('binary/input.bin', Uint8Array.from(rightBytes));

    // Explicit binary connections read the imported virtual file byte-exactly.
    evalTruth(left, "{con<-file('binary/input.bin','rb');x<-readBin(con,'raw',6L);close(con);identical(x,as.raw(c(0,1,127,128,255,0)))}",
        'explicit file connection roundtrips imported bytes');
    evalTruth(right, "{con<-file('binary/input.bin','rb');x<-readBin(con,'raw',6L);close(con);identical(x,as.raw(c(3,4)))}",
        'sibling session reads its own virtual file at the same path');

    // writeBin output roundtrips through the store and exports byte-exactly.
    evalTruth(left, "{writeBin(as.raw(c(7,8)),'binary/output.bin');con<-file('binary/output.bin','rb');x<-readBin(con,'raw',2L);close(con);identical(x,as.raw(c(7,8)))}",
        'writeBin output roundtrips through an explicit connection');
    assert(Array.from(left.export_file('binary/output.bin')).join(',') === '7,8',
        'export_file returns the written bytes verbatim');
    let isolated = false;
    try { right.export_file('binary/output.bin'); } catch { isolated = true; }
    assert(isolated, 'sibling session cannot see the written virtual file');

    // GNU R warns before the catchable open error. Check the complete
    // transcript, including the successful computation after the error.
    const missing = left.eval("{failed<-tryCatch({con<-file('binary/missing.bin','rb');readBin(con,'raw',1L)},error=function(e)TRUE);identical(failed,TRUE)&&identical(1L+1L,2L)}");
    const expected = [
        '[1] TRUE',
        'Warning message:',
        'In file("binary/missing.bin", "rb") :',
        "  cannot open file 'binary/missing.bin': No such file or directory",
        '',
    ].join('\n');
    assert(missing === expected, 'missing binary input warns and errors without corrupting the session');
} finally {
    left.close();
    right.close();
}
console.log('binary connection smoke: all assertions passed');
EOF
node "$CONNECTION_SMOKE" "$NODE_PKG"

node serialization-files-smoke.cjs "$NODE_PKG"
node loess-isolation-smoke.mjs "$NODE_PKG"
