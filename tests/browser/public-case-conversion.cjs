#!/usr/bin/env node
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
if (process.argv.length !== 3) throw new Error('Usage: node public-case-conversion.cjs WASM_PACKAGE');
const { WasmRSession } = require(path.join(path.resolve(process.argv[2]), 'r_wasm.js'));
const fixture = fs.readFileSync(path.join(__dirname, '../../crates/r-runtime/tests/fixtures/public-case-conversion-contract.R'), 'utf8');
const cases = fixture.split('\n').filter(line => line.startsWith('stopifnot('));
assert.equal(cases.length, 21);
let checks = 0;
for (let generation = 0; generation < 2; generation++) {
  const session = new WasmRSession();
  try {
    for (const code of cases) {
      assert.equal(session.eval_checked(code + '\nTRUE'), '[1] TRUE\n'); checks++;
    }
    assert.equal(session.eval_checked(fixture), '[1] TRUE\n'); checks++;
    assert.equal(session.eval_checked('1L+1L'), '[1] 2\n'); checks++;
  } finally { session.close(); session.free(); }
}
assert.equal(checks, 46);
console.log(`PUBLIC_CASE_CONVERSION_WASM_COMPLETE checks=${checks} failures=0`);
