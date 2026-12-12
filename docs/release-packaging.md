# Release Packaging

The packaging script creates a local bundle and records the build time in
its manifest. Publishing the bundle is a separate step.


## Build A Bundle

From a clean checkout with Rust, Java 17, Android SDK/NDK, and
`uniffi-bindgen` available:

```bash
scripts/release_gate.sh --full
scripts/performance_report.sh --quick --check
scripts/package_release_artifacts.sh --check
```

The package script writes:

```text
target/release-artifacts/rport-<version>/
  README.md
  CHANGELOG.md
  NOTICE.md
  LICENSE
  COPYING
  oracle/r-oracle.json
  docs/
  docs/licenses/DejaVu-LICENSE.txt
  bindings/kotlin/com/rport/uniffi/rport.kt
  android/jniLibs/arm64-v8a/libr_uniffi.so
  reports/android-artifact-size.md
  reports/android-artifact-size.json
  manifest.txt
  manifest.sha256
```

## Versioning

The bundle version comes from `workspace.package.version` in the root
`Cargo.toml`. Crates that do not inherit workspace metadata should use the same
version before a release bundle is cut.

## Android Layout

The Android native library is placed at:

```text
android/jniLibs/arm64-v8a/libr_uniffi.so
```

Kotlin bindings are generated into:

```text
bindings/kotlin/
```

This mirrors the Gradle/Android source-set layout used by the Compose sample.

## Checks

`scripts/package_release_artifacts.sh --check` builds the bundle and requires
nonempty regular files for the generated Kotlin binding, Android library,
reports, oracle metadata, documentation, licenses and manifests. It rejects
symbolic links and special files. It recomputes the SHA-256 digest of every
file except `manifest.sha256` and compares the complete sorted inventory with
that manifest. Missing, extra or modified files cause verification to fail.

Verify a previously built bundle without rebuilding it. Replace the path
with the directory containing its manifests.

```bash
scripts/package_release_artifacts.sh --verify path/to/rport-version
```

These checks detect changes relative to the supplied manifest. Authenticate
that manifest separately if the bundle comes from another party.

Run `scripts/generate_uniffi_bindings.sh --check` independently when changing
the UniFFI API surface. It compares freshly generated bindings against the
checked-in Kotlin sources.
