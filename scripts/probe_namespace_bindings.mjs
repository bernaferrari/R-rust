// Node adapter for the optimized browser runtime. One fresh session per namespace.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const [directory, script] = process.argv.slice(2);
const { initSync, WasmRSession } = await import(pathToFileURL(join(directory, "r_wasm.js")));
initSync({ module: readFileSync(join(directory, "r_wasm_bg.wasm")) });
const session = new WasmRSession();
try {
  const result = session.eval_interactive(readFileSync(script, "utf8"), 720, 480);
  try {
    if (result.has_error()) throw new Error(result.error());
    process.stdout.write(result.output());
  } finally {
    result.free();
  }
} finally {
  session.free();
}
