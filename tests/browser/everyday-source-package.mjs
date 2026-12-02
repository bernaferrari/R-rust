import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const [moduleDirectory, fixture, library, outputDirectory] = process.argv.slice(2);
const spec = JSON.parse(readFileSync(join(fixture, 'package.json'), 'utf8'));
const module = readFileSync(join(moduleDirectory, 'r_wasm_bg.wasm'));
const { WasmRSession, initSync } = await import(pathToFileURL(resolve(moduleDirectory, 'r_wasm.js')));
initSync({ module });

const packageDirectory = join(library, spec.name);
const sources = ['DESCRIPTION', 'NAMESPACE', ...readdirSync(join(packageDirectory, 'R'))
  .filter(name => /\.r$/i.test(name)).map(name => 'R/' + name)];
const program = '.libPaths("/library")\n' + readFileSync(join(fixture, 'analysis.R'), 'utf8');
const outputs = [];
for (let run = 0; run < 2; run++) {
  const session = new WasmRSession();
  try {
    for (const source of sources) {
      session.import_file(`library/${spec.name}/${source}`, readFileSync(join(packageDirectory, source)));
    }
    outputs.push(session.eval_checked(program));
    if (spec.pdf) {
      writeFileSync(join(outputDirectory, String(run), spec.pdf), session.export_file(spec.pdf));
    }
    assert.equal(session.eval_checked('1L + 1L'), '[1] 2\n');
  } finally {
    session.free();
  }
}
console.log(JSON.stringify({ wasm_sha256: createHash('sha256').update(module).digest('hex'), outputs }));
