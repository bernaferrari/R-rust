import { cp, mkdir, readFile } from "node:fs/promises"
import { existsSync } from "node:fs"
import { checkBrowserPackage } from "./browser-package.mjs"
import { runtimeProfile } from "./runtime-profile.mjs"
import { dirname, join, resolve } from "node:path"
import { fileURLToPath } from "node:url"

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..")
const destination = join(root, "website/src/runtime/assets")
const configured = process.env.RPORT_WASM_PKG
const required = [
  "r_wasm.js",
  "r_wasm_bg.wasm",
  "r_wasm.d.ts",
  "r_wasm_bg.wasm.d.ts",
]
// Only an explicit override may select Extended. An earlier preview must
// never shadow the default package in the next production build.
const standard = runtimeProfile([])
const source = configured ? resolve(configured) : standard.output
if (!required.every((file) => existsSync(join(source, file)))) {
  if (configured)
    throw new Error(
      `RPORT_WASM_PKG=${configured} is missing ${required.join(" or ")}.`
    )
  throw new Error(
    "Run pnpm build:runtime or set RPORT_WASM_PKG to a browser package."
  )
}
const manifest = join(source, "package.json")
const metadata = existsSync(manifest)
  ? JSON.parse(await readFile(manifest, "utf8"))
  : undefined
if (!configured && metadata?.rRsProfile !== standard.name)
  throw new Error("Rebuild the default R.rs package with pnpm build:runtime.")
await checkBrowserPackage(source)
if (resolve(source) !== destination) {
  await mkdir(destination, { recursive: true })
  for (const file of required)
    await cp(join(source, file), join(destination, file))
  if (metadata) await cp(manifest, join(destination, "package.json"))
}
if (metadata && metadata.type !== "module")
  console.warn(
    "Wasm package does not declare type=module. Vite may need ESM bindings."
  )
console.log(`Prepared R Wasm runtime from ${source}`)
