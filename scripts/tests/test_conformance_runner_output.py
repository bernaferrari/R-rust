"""Isolate the production runner's emission contract from interpreter semantics."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]


@unittest.skipUnless(shutil.which("rustc"), "runner requires the Rust compiler")
class RunnerEmissionTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.directory = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.directory.cleanup)
        directory = Path(cls.directory.name)
        stub = directory / "stub.rs"
        # A test double supplies exact pre-captured bytes. It makes no claim
        # about evaluating R; this test checks the real standalone runner's I/O.
        stub.write_text('''
pub mod value {
    pub mod session {
        pub struct Full {
            pub error: Option<()>,
            pub output_bytes: Vec<u8>,
            pub quit_status: Option<i32>,
        }
        pub struct Session { trusted: bool, shutdown: Vec<u8> }
        impl Session {
            pub fn try_new() -> Result<Self, &'static str> {
                if std::env::var_os("STUB_FAIL_BOOTSTRAP").is_some() {
                    return Err("fixture bootstrap failed");
                }
                Ok(Self { trusted: false, shutdown: vec![] })
            }
            pub fn enable_host_process_capabilities(&mut self) { self.trusted = true; }
            pub fn eval_full_bytes(&mut self, code: &[u8]) -> Full {
                assert!(self.trusted, "conformance scripts need explicit host opt-in");
                let (error, transcript) = match code.strip_prefix(b"ERROR:") {
                    Some(bytes) => (Some(()), bytes),
                    None => (None, code),
                };
                let mut output_bytes = transcript.to_vec();
                let marker = b"|EXIT|";
                if let Some(i) = transcript.windows(marker.len()).position(|part| part == marker) {
                    self.shutdown = transcript[i + marker.len()..].to_vec();
                    self.shutdown.push(254);
                    output_bytes.truncate(i);
                }
                if error.is_some() { output_bytes.insert(0, 255); }
                Full { error, output_bytes, quit_status: None }
            }
            pub fn run_exit_finalizers_full(&mut self) -> Full {
                Full { error: None, output_bytes: std::mem::take(&mut self.shutdown), quit_status: None }
            }
        }
    }
}
''', encoding="utf-8")
        subprocess.run(
            ["rustc", "--edition=2024", "--crate-type=rlib", "--crate-name=r_runtime",
             str(stub), "--out-dir", str(directory)], check=True,
        )
        cls.binary = directory / "runner"
        source = Path(os.environ.get(
            "RPORT_CONFORMANCE_RUNNER_SOURCE", str(ROOT / "tests/conformance/src/main.rs"),
        ))
        subprocess.run(
            ["rustc", "--edition=2024", str(source), "--extern",
             f"r_runtime={directory / 'libr_runtime.rlib'}", "-o", str(cls.binary)],
            check=True,
        )

    def invoke(self, payload, *, fail_bootstrap=False):
        case = Path(self.directory.name) / "case.R"
        case.write_bytes(payload)
        env = os.environ.copy()
        env.pop("STUB_FAIL_BOOTSTRAP", None)
        if fail_bootstrap:
            env["STUB_FAIL_BOOTSTRAP"] = "1"
        return subprocess.run([str(self.binary), str(case)], capture_output=True, env=env)

    def test_bootstrap_failure_is_a_runner_error_before_evaluation(self):
        result = self.invoke(b"never emitted", fail_bootstrap=True)
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stdout, b"")
        self.assertEqual(result.stderr, b"failed to initialize R session: fixture bootstrap failed\n")

    def test_stdout_has_no_added_newline_or_trimming(self):
        result = self.invoke(b"output  ")
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"output  ")
        self.assertEqual(result.stderr, b"")

    def test_error_preserves_ordered_native_bytes_and_failure_status(self):
        transcript = b"before\x80\nError: failed  \nwhile evaluating\n"
        result = self.invoke(b"ERROR:" + transcript)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stdout, b"\xff" + transcript)
        self.assertEqual(result.stderr, b"")

    def test_shutdown_follows_the_transcript_and_preserves_script_status(self):
        for prefix, code, marker in [(b"", 0, b""), (b"ERROR:", 1, b"\xff")]:
            with self.subTest(status=code):
                result = self.invoke(prefix + b"body|EXIT|shutdown")
                self.assertEqual(result.returncode, code)
                self.assertEqual(result.stdout, marker + b"bodyshutdown\xfe")
                self.assertEqual(result.stderr, b"")

    def test_missing_case_argument_is_a_usage_error(self):
        result = subprocess.run([str(self.binary)], capture_output=True, check=False)
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stdout, b"")
        self.assertEqual(result.stderr, b"usage: rport-conformance-runner <case-file>\n")

    def test_missing_case_file_is_rejected_before_evaluation(self):
        missing = Path(self.directory.name) / "missing-case.R"
        result = subprocess.run([str(self.binary), str(missing)], capture_output=True, check=False)
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stdout, b"")
        self.assertRegex(result.stderr.decode(),
                         r"\Afailed to read case file .*/missing-case\.R: ")

    def test_an_empty_capture_emits_no_bytes(self):
        result = self.invoke(b"")
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"")
        self.assertEqual(result.stderr, b"")


class NormalizationLocaleTests(unittest.TestCase):
    def normalize(self, function, payload):
        source = (ROOT / "scripts/conformance_parity.sh").read_text()
        functions = source[source.index("normalize_output() {"):source.index("regen_normal_goldens() {")]
        return subprocess.run(["bash", "-c", functions + "\n" + function],
            input=payload, capture_output=True, check=True,
            env={**os.environ, "LC_ALL": "en_US.UTF-8", "LANG": "en_US.UTF-8"}).stdout

    def test_utf8_runtime_profile_preserves_non_ascii_trailing_whitespace(self):
        self.assertEqual(self.normalize("normalize_output", "雪\u2003 \t\r\n\n".encode()),
                         "雪\u2003\n".encode())

    def test_unicode_space_does_not_become_an_ascii_error_continuation(self):
        self.assertEqual(self.normalize("normalize_error_output",
            "Error in f() :\n\u2003payload\nExecution halted\n".encode()),
            "Error in f() :\n\u2003payload\n".encode())


if __name__ == "__main__":
    unittest.main()
