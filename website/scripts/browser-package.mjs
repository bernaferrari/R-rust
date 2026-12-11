import { readFile } from "node:fs/promises"
import { join } from "node:path"
import { assertBoundedMemory } from "./wasm-memory-limit.mjs"

// Both wasm-pack targets have the same filenames. Check the worker's imports
// without executing glue from an externally supplied package during the build.
export async function checkBrowserPackage(directory) {
  const glue = await readFile(join(directory, "r_wasm.js"), "utf8")
  if (
    !/^export\s+class\s+WasmRSession\b/m.test(glue) ||
    !/^export\s+(?:default\b|\{[^}]*\bas\s+default\b)/m.test(glue)
  )
    throw new Error(
      `Expected wasm-pack --target web bindings in ${directory}. Run pnpm build:runtime to prepare the browser package.`
    )
  assertBoundedMemory(await readFile(join(directory, "r_wasm_bg.wasm")))
}
