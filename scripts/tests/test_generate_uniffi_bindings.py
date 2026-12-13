"""Exercise UniFFI output ownership without building Rust or installing tools."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


GENERATOR = Path(__file__).resolve().parents[1] / "generate_uniffi_bindings.sh"


class BindingOutputTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        scripts = self.root / "scripts"
        scripts.mkdir()
        self.script = scripts / GENERATOR.name
        shutil.copyfile(GENERATOR, self.script)
        self.temp = self.root / "temporary files"
        self.temp.mkdir()
        self.output = self.root / "my bindings"
        self.output.mkdir()
        self.sentinel = self.output / "caller data"
        self.sentinel.write_bytes(b"keep me\n")
        self.checked = self.root / "apps/workbench/app/generated/kotlin/example.kt"
        self.checked.parent.mkdir(parents=True)
        self.checked.write_text("package example\n")
        (self.root / "Cargo.lock").write_text('name = "uniffi"\nversion = "1.2.3"\n')
        (scripts / "conformance_cargo_artifact.py").write_text('print("fixture.so")\n')
        cargo = scripts / "cargo_dev.sh"
        cargo.write_text("#!/bin/sh\ntouch build-started\nexit 0\n")
        cargo.chmod(0o755)
        bindgen = scripts / "uniffi-bindgen"
        bindgen.write_text("""#!/bin/sh
set -eu
if [ "$1" = --version ]; then echo 'uniffi-bindgen 1.2.3'; exit 0; fi
while [ "$1" != --out-dir ]; do shift; done
mkdir -p "$2"
echo 'package example' > "$2/example.kt"
""")
        bindgen.chmod(0o755)

    def invoke(self, *args):
        result = subprocess.run(
            ["bash", self.script, *args],
            cwd=self.root,
            env=dict(os.environ, TMPDIR=str(self.temp),
                     PATH=str(self.script.parent) + os.pathsep + os.environ["PATH"]),
            capture_output=True, text=True, timeout=10,
        )
        self.assertEqual(self.sentinel.read_bytes(), b"keep me\n")
        self.assertEqual(list(self.temp.iterdir()), [])
        return result

    def test_conflicting_modes_rejected_in_either_order_before_generation(self):
        for args in (("--check", "--out-dir", self.output),
                     ("--out-dir", self.output, "--check")):
            with self.subTest(args=args):
                result = self.invoke(*args)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("mutually exclusive", result.stderr)
                self.assertFalse((self.root / "build-started").exists())
                self.assertEqual(list(self.output.iterdir()), [self.sentinel])

    def test_bad_arguments_leave_no_working_directory(self):
        for args in (("--check", "--unknown"), ("--out-dir",), ("--out-dir", ""),
                     ("--language", ".."), ("--language", "../kotlin")):
            with self.subTest(args=args):
                self.assertNotEqual(self.invoke(*args).returncode, 0)
                self.assertFalse((self.root / "build-started").exists())

    def test_explicit_generation_preserves_output(self):
        result = self.invoke("--out-dir", self.output)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.output / "kotlin/example.kt").read_bytes(), self.checked.read_bytes())

    def test_check_cleans_up_on_match_and_mismatch_without_rewriting_source(self):
        result = self.invoke("--check")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.checked.write_text("stale\n")
        result = self.invoke("--check")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("bindings are stale", result.stderr)
        self.assertEqual(self.checked.read_text(), "stale\n")
