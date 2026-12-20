import { spawnSync } from "node:child_process"
import { readFile, writeFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"
import { resolve } from "node:path"
import { brotliCompressSync, brotliDecompressSync, constants } from "node:zlib"
import { checkBrowserPackage } from "./browser-package.mjs"

const root = fileURLToPath(new URL("../../", import.meta.url))
const slim = process.argv.includes("--slim")
const output = resolve(root, slim ? "target/website-runtime-slim" : "target/website-runtime")
const env = { ...process.env }
if (slim) {
  env.RPORT_WASM_FEATURES = [env.RPORT_WASM_FEATURES, "browser-analysis-tools"]
    .filter(Boolean)
    .join(",")
  env.CARGO_PROFILE_RELEASE_OPT_LEVEL ??= "z"
  env.CARGO_PROFILE_RELEASE_LTO ??= "fat"
  env.CARGO_PROFILE_RELEASE_CODEGEN_UNITS ??= "1"
}
const result = spawnSync(
  "bash",
  [
    resolve(root, "scripts/build_wasm_runtime.sh"),
    "--target",
    "web",
    "--out-dir",
    output,
  ],
  { cwd: root, stdio: "inherit", env }
)
if (result.error) throw result.error
if (result.status !== 0) process.exit(result.status ?? 1)
if (slim) {
  // Keep the full website and npm builds independent of the optional profile.
  await checkBrowserPackage(output)
  const path = resolve(output, "r_wasm_bg.wasm")
  const binary = await readFile(path)
  const packed = brotliCompressSync(binary, {
    params: {
      [constants.BROTLI_PARAM_QUALITY]: 11,
      [constants.BROTLI_PARAM_SIZE_HINT]: binary.length,
    },
  })
  if (!brotliDecompressSync(packed).equals(binary))
    throw new Error("Brotli verification failed")
  await writeFile(path + ".br", packed)
  console.log(`Slim Wasm: ${binary.length} bytes, ${packed.length} with Brotli in ${output}`)
} else {
  process.env.RPORT_WASM_PKG = output
  await import("./prepare-runtime.mjs")
}
