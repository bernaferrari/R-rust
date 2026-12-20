import { fileURLToPath } from "node:url"

// Build and pack must agree on the directory. Extended never replaces the
// website's prepared runtime or the default npm tarball.
export function runtimeProfile(args) {
  if (args.some((arg) => arg !== "--extended"))
    throw new Error(
      "Use no arguments for R.rs or --extended for R.rs Extended."
    )
  const extended = args.includes("--extended")
  const directory = extended ? "website-runtime-extended" : "website-runtime"
  return {
    extended,
    name: extended ? "R.rs Extended" : "R.rs",
    packageName: extended ? "r-wasm-extended" : "r-wasm",
    output: fileURLToPath(
      new URL(`../../target/${directory}/`, import.meta.url)
    ),
  }
}
