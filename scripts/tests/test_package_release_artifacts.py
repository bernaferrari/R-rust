"""Exercise release verification without a Rust or Android build."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


PACKAGE = Path(__file__).resolve().parents[1] / "package_release_artifacts.sh"
KOTLIN = Path("bindings/kotlin/com/rport/uniffi/rport.kt")


class ReleaseBundleTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.script = self.root / "scripts" / PACKAGE.name
        self.script.parent.mkdir()
        shutil.copyfile(PACKAGE, self.script)
        self.output = self.root / "release #1"
        self.bundle = self.output / "rport-1.2.3"

        self.write("Cargo.toml", '[workspace.package]\nversion = "1.2.3"\n')
        for filename in (
            "README.md", "CHANGELOG.md", "NOTICE.md", "LICENSE", "COPYING",
            "oracle/r-oracle.json", "crates/r-graphics-engine/assets/DejaVu-LICENSE.txt",
            "docs/android-embedding-api.md", "docs/license-provenance.md",
            "docs/loess-and-portable-graphics.md", "docs/conformance.md",
            "docs/performance.md", "docs/release-gate.md", "docs/release-packaging.md",
            "docs/safe-api-audit.md", "docs/upstream-port-map.md", "docs/upstream-port-map.tsv",
            "target/aarch64-linux-android/release/libr_uniffi.so",
        ):
            self.write(filename, "fixture\n")

        self.stub("android_artifact_size.sh", """
            echo '{}' > "$2/android-artifact-size.json"
            echo 'Android size report' > "$2/android-artifact-size.md"
        """)
        self.stub("generate_uniffi_bindings.sh", """
            mkdir -p "$2/kotlin/com/rport/uniffi"
            case "$BINDINGS" in
                generated) echo 'package com.rport.uniffi' > "$2/kotlin/com/rport/uniffi/rport.kt" ;;
                empty) : > "$2/kotlin/com/rport/uniffi/rport.kt" ;;
                unrelated) echo 'package other' > "$2/kotlin/other.kt" ;;
                none) ;;
            esac
        """)

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        return path

    def stub(self, name, body):
        self.write("scripts/" + name, "#!/usr/bin/env bash\nset -eu\n" + body).chmod(0o755)

    def invoke(self, *args, bindings="generated", error=None):
        result = subprocess.run(
            ["bash", self.script, *args],
            cwd=self.root,
            env=dict(os.environ, BINDINGS=bindings, ANDROID_TARGET="aarch64-linux-android"),
            capture_output=True,
            text=True,
            timeout=20,
        )
        if error is None:
            self.assertEqual(result.returncode, 0, result.stderr)
        else:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(error, result.stderr)

    def build_fixture(self, **kwargs):
        self.invoke("--output-dir", self.output, "--check", **kwargs)

    def test_valid_bundle_round_trips_and_is_shasum_compatible(self):
        self.build_fixture()
        self.invoke("--verify", self.bundle)
        subprocess.run(
            ["shasum", "-a", "256", "-c", "manifest.sha256"],
            cwd=self.bundle, check=True, capture_output=True,
        )

    def test_missing_or_empty_generated_binding_fails_even_with_matching_hashes(self):
        for state in ("none", "empty", "unrelated"):
            with self.subTest(state=state):
                self.build_fixture(bindings=state, error=str(KOTLIN))

    def test_changed_payload_or_manifest_fails_without_rebuilding(self):
        for name in (KOTLIN, "manifest.txt", "manifest.sha256"):
            with self.subTest(name=name):
                self.build_fixture()
                path = self.bundle / name
                path.write_bytes(b"changed\n")
                self.invoke("--verify", self.bundle, error="manifest.sha256")
                self.assertEqual(path.read_bytes(), b"changed\n")

    def test_removed_checksum_or_unlisted_file_fails(self):
        self.build_fixture()
        manifest = self.bundle / "manifest.sha256"
        original = manifest.read_bytes()
        first = b"1" if original.startswith(b"0") else b"0"
        manifest.write_bytes(first + original[1:])
        self.invoke("--verify", self.bundle, error="manifest.sha256")
        manifest.write_bytes(original.split(b"\n", 1)[1])
        self.invoke("--verify", self.bundle, error="manifest.sha256")
        manifest.write_bytes(original)
        (self.bundle / "unlisted file").write_text("extra")
        self.invoke("--verify", self.bundle, error="manifest.sha256")

    def test_symbolic_link_fails_even_if_contents_match(self):
        self.build_fixture()
        path = self.bundle / "README.md"
        path.unlink()
        path.symlink_to(self.root / "README.md")
        self.invoke("--verify", self.bundle, error="Unexpected release artifact type")


if __name__ == "__main__":
    unittest.main()
