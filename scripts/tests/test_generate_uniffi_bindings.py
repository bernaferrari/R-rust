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
        self.bindings = self.root / "apps/workbench/app/generated/kotlin"
        self.bindings.mkdir(parents=True)
        (self.bindings / "example.kt").write_text("package example\n")
        self.temp = self.root / "temporary files"
        self.temp.mkdir()
        self.output = self.root / "my bindings"
        self.output.mkdir()
        self.sentinel = self.output / "caller data"
        self.sentinel.write_bytes(b"keep me\n")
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
if [ "${EMPTY_BINDING:-0}" = "1" ]; then
    : > "$2/example.kt"
else
    echo 'package example' > "$2/example.kt"
fi
""")
        bindgen.chmod(0o755)

    def invoke(self, *args, extra_env=None):
        env = dict(os.environ, TMPDIR=str(self.temp),
                   PATH=str(self.script.parent) + os.pathsep + os.environ["PATH"])
        if extra_env:
            env.update(extra_env)
        result = subprocess.run(
            ["bash", self.script, *args],
            cwd=self.root,
            env=env,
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
        self.assertEqual((self.output / "kotlin/example.kt").read_text(), "package example\n")

    def test_check_cleans_up_on_valid_and_empty_output(self):
        result = self.invoke("--check")
        self.assertEqual(result.returncode, 0, result.stderr)
        result = self.invoke("--check", extra_env={"EMPTY_BINDING": "1"})
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing or empty", result.stderr)


    def test_check_rejects_stale_android_bindings_without_replacing_them(self):
        binding = self.bindings / "example.kt"
        binding.write_text("stale\n")
        result = self.invoke("--check")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Refresh Android bindings", result.stderr)
        self.assertEqual(binding.read_text(), "stale\n")
