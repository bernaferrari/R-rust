import { spawnSync } from "node:child_process"
import { readFile, writeFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"
import { resolve } from "node:path"
import { brotliCompressSync, brotliDecompressSync, constants } from "node:zlib"
import { checkBrowserPackage } from "./browser-package.mjs"
import { runtimeProfile } from "./runtime-profile.mjs"

const root = fileURLToPath(new URL("../../", import.meta.url))
const { extended, name, output, packageName } = runtimeProfile(
  process.argv.slice(2)
)
const env = { ...process.env }
const features = new Set(
  (env.RPORT_WASM_FEATURES ?? "").split(/[,\s]+/).filter(Boolean)
)
if (extended) {
  features.delete("browser-analysis-tools")
} else {
  features.add("browser-analysis-tools")
  env.CARGO_PROFILE_RELEASE_OPT_LEVEL ??= "2"
  env.CARGO_PROFILE_RELEASE_LTO ??= "fat"
  env.CARGO_PROFILE_RELEASE_CODEGEN_UNITS ??= "1"
}
env.RPORT_WASM_FEATURES = [...features].join(",")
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
await checkBrowserPackage(output)
const manifest = resolve(output, "package.json")
const metadata = JSON.parse(await readFile(manifest, "utf8"))
metadata.name = packageName
metadata.rRsProfile = name
await writeFile(manifest, JSON.stringify(metadata, null, 2) + "\n")
console.log(`Built ${name} in ${output}`)
if (!extended) {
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
  console.log(
    `R.rs Wasm: ${binary.length} bytes, ${packed.length} with Brotli in ${output}`
  )
  process.env.RPORT_WASM_PKG = output
  await import("./prepare-runtime.mjs")
}
