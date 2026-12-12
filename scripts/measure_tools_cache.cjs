// Usage from the repo root: node scripts/measure_tools_cache.cjs [runtime-dir] [workbench-dir]
// Requires the website Playwright installation and Chromium. This experiment
// never modifies the distribution. Reassemble the exact module before init.
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { readFileSync, readdirSync, statSync } = require('node:fs');
const { createServer } = require('node:http');
const { brotliCompressSync, constants } = require('node:zlib');
const { chromium } = require(require.resolve('@playwright/test', { paths: ['./website'] }));

const pkg = process.argv[2] || 'target/website-runtime';
const workbench = process.argv[3] || 'apps/workbench/webApp/build/dist/wasmJs/productionExecutable';
function totalBytes(dir, skip = '') {
  return readdirSync(dir, { withFileTypes: true }).reduce((sum, item) => {
    if (item.name === skip) return sum;
    const path = dir + '/' + item.name;
    return sum + (item.isDirectory() ? totalBytes(path) : statSync(path).size);
  }, 0);
}
const wasm = readFileSync(pkg + '/r_wasm_bg.wasm');
const glue = readFileSync(pkg + '/r_wasm.js');
const names = ['index.rds', 'tools.rdb', 'exports.rds', 'S3methods.rds'];
const tools = Buffer.concat(names.map(name => readFileSync('crates/r-base/src/assets/packages/tools/' + name)));
const offset = wasm.indexOf(tools);
assert.ok(offset >= 0 && offset === wasm.lastIndexOf(tools), 'expected one contiguous tools package');
const core = Buffer.concat([wasm.subarray(0, offset), wasm.subarray(offset + tools.length)]);
const hash = data => createHash('sha256').update(data).digest('hex');
const files = {};
const metadata = {};
for (const [key, data] of Object.entries({ wasm, glue, core, tools })) {
  const digest = hash(data);
  const path = '/' + key + '-' + digest;
  const encoded = brotliCompressSync(data, { params: { [constants.BROTLI_PARAM_QUALITY]: 9 } });
  files[path] = encoded;
  metadata[key] = { path, digest, raw: data.length, brotli: encoded.length };
}

async function benchmark({ split, assets, offset }) {
  const start = performance.now();
  const store = await caches.open('wasm-asset-test-v1');
  let transferred = 0;
  async function verify(bytes, asset) {
    const hash = await crypto.subtle.digest('SHA-256', bytes);
    const hex = Array.from(new Uint8Array(hash), n => n.toString(16).padStart(2, '0')).join('');
    if (hex !== asset.digest) throw new Error('asset integrity failure');
  }
  async function load(asset) {
    const cached = await store.match(asset.path);
    if (cached) {
      const bytes = await cached.arrayBuffer();
      try {
        await verify(bytes, asset);
        return bytes;
      } catch {
        await store.delete(asset.path);
      }
    }
    const response = await fetch(asset.path, { cache: 'no-store' });
    if (!response.ok) throw new Error('asset unavailable');
    const bytes = await response.arrayBuffer();
    await verify(bytes, asset);
    await store.put(asset.path, new Response(bytes));
    transferred += asset.brotli;
    return bytes;
  }
  const [js, main, extra] = await Promise.all([
    load(assets.glue), load(split ? assets.core : assets.wasm), split && load(assets.tools)
  ]);
  let module = main;
  if (split) {
    const bytes = new Uint8Array(main.byteLength + extra.byteLength);
    bytes.set(new Uint8Array(main, 0, offset));
    bytes.set(new Uint8Array(extra), offset);
    bytes.set(new Uint8Array(main, offset), offset + extra.byteLength);
    module = bytes.buffer;
    await verify(module, assets.wasm);
  }
  const url = URL.createObjectURL(new Blob([js], { type: 'text/javascript' }));
  try {
    const { default: init, WasmRSession } = await import(url);
    await init({ module_or_path: module });
    const session = new WasmRSession();
    try {
      const ready = performance.now();
      const result = session.eval_checked('tools::file_ext("sample.csv")');
      const elapsed = performance.now() - ready;
      if (result !== '[1] "csv"\n') throw new Error(result);
      return { transferred, readyMs: ready - start, firstToolsMs: elapsed };
    } finally {
      session.free();
    }
  } finally {
    URL.revokeObjectURL(url);
  }
}

async function main() {
  const server = createServer((req, res) => {
    if (req.url === '/') return res.writeHead(200, { 'Content-Type': 'text/html' }).end('<!doctype html>');
    if (!Object.hasOwn(files, req.url)) return res.writeHead(404).end();
    res.writeHead(200, { 'Content-Encoding': 'br', 'Content-Length': files[req.url].length });
    res.end(files[req.url]);
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  let browser;
  try {
    browser = await chromium.launch({ headless: true });
    const raw = totalBytes(workbench, 'rust-runtime') + totalBytes(pkg);
    // Charge the full split manifest and loader, even though this prototype
    // injects both from the local test harness and shares the existing glue.
    const overhead = Buffer.byteLength(JSON.stringify({ metadata, offset })) +
      Buffer.byteLength(benchmark.toString());
    const splitBytes = raw - wasm.length + core.length + tools.length + overhead;
    console.log(JSON.stringify({ chromium: browser.version(), metadata, offset,
      workbenchBytes: raw, splitBytes, headroom: 25 * 1024 * 1024 - splitBytes }));
    assert.ok(splitBytes <= 25 * 1024 * 1024, "full workbench exceeds 25 MiB");
    for (let trial = 0; trial < 3; trial++) {
      for (const split of (trial % 2 ? [true, false] : [false, true])) {
        const context = await browser.newContext();
        const page = await context.newPage();
        await page.goto('http://127.0.0.1:' + server.address().port);
        const run = () => page.evaluate(benchmark, { split, assets: metadata, offset });
        const cold = await run();
        assert.equal(cold.transferred, metadata.glue.brotli +
          (split ? metadata.core.brotli + metadata.tools.brotli : metadata.wasm.brotli));
        await page.reload();
        await context.setOffline(true);
        const warm = await run();
        assert.equal(warm.transferred, 0);
        const asset = split ? metadata.tools : metadata.wasm;
        await page.evaluate(async path => {
          const cache = await caches.open('wasm-asset-test-v1');
          await cache.put(path, new Response('corrupt'));
        }, asset.path);
        await assert.rejects(run(), /Failed to fetch/);
        await context.setOffline(false);
        const repaired = await run();
        assert.equal(repaired.transferred, asset.brotli);
        console.log(JSON.stringify({ trial, split, cold, warm, repaired }));
        await context.close();
      }
    }
  } finally {
    await browser?.close();
    server.close();
  }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
