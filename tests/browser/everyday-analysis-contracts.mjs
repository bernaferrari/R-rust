import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = fileURLToPath(new URL('../..', import.meta.url));
assert.ok(process.argv[2], 'Expected the optimized Wasm package directory');
const packageDirectory = resolve(process.argv[2]);
const module = readFileSync(resolve(packageDirectory, 'r_wasm_bg.wasm'));
const { WasmRSession, initSync } = await import(
  pathToFileURL(resolve(packageDirectory, 'r_wasm.js')).href
);
initSync({ module });
const inventory = JSON.parse(readFileSync(resolve(root, 'tests/everyday-analysis/workflows.json')));
const cases = inventory.workflows.flatMap(workflow => workflow.case ? [workflow.case] : []);
assert.ok(cases.length > 0);
console.log(JSON.stringify({
  wasm_sha256: createHash('sha256').update(module).digest('hex'),
  inventory_version: inventory.version,
}));

let failed = false;
for (let generation = 0; generation < 2; generation++) {
  let passed = 0;
  for (const name of cases) {
    const source = resolve(root, 'tests/conformance/cases', name + '.R');
    const golden = resolve(root, 'tests/conformance/golden', name + '.out');
    const session = new WasmRSession();
    let error;
    const started = performance.now();
    try {
      assert.equal(session.eval_checked(readFileSync(source, 'utf8')), readFileSync(golden, 'utf8'));
      assert.equal(session.eval_checked('1 + 1'), '[1] 2\n');
    } catch (failure) {
      error = failure.message;
    }
    try {
      session.free();
    } catch (failure) {
      error ??= failure.message;
    }
    if (error) failed = true;
    else passed++;
    console.log(JSON.stringify({
      phase: 'public-contract', generation, source, elapsed_ms: performance.now() - started,
      status: error ? 'fail' : 'pass', ...(error && { error }),
    }));
  }
  console.log(JSON.stringify({ generation, contracts_passed: passed, contracts_executed: cases.length }));
}
process.exitCode = Number(failed);
