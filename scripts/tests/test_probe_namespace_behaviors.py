"""Behavior evidence requires a successful oracle and an exact observable result."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import probe_namespace_behaviors as probe


class BehaviorProbeTests(unittest.TestCase):
    def test_exact_nonempty_bytes_are_required(self):
        reference = (0, b"1L\n", b"")
        self.assertEqual(probe.classify("gnu", reference, None), "oracle")
        self.assertEqual(probe.classify("wasm", reference, reference), "verified")
        self.assertEqual(probe.classify("native", (0, b"1L", b""), reference), "mismatch")
        for invalid in ((0, b"\n", b""), (1, b"1L\n", b""), (0, b"1L\n", b"warning")):
            self.assertEqual(probe.classify("gnu", invalid, None), "error")
            self.assertEqual(probe.classify("native", invalid, invalid), "error")
            self.assertEqual(probe.classify("wasm", reference, invalid), "unavailable")

    def test_receipt_must_describe_the_actual_optimized_module(self):
        with tempfile.TemporaryDirectory() as tmp:
            wasm = Path(tmp)
            binary = wasm / "r_wasm_bg.wasm"
            binary.write_bytes(b"fixture")
            receipt = wasm / "rust-runtime-optimization.json"
            data = dict(schema_version=1, binaryen_version=probe.VERSION, arguments=["-Oz"],
                        output=dict(bytes=7, sha256=probe.digest(binary)))
            receipt.write_text(json.dumps(data))
            probe.check_optimized(wasm)
            binary.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "does not match"):
                probe.check_optimized(wasm)
            data["arguments"] = []
            receipt.write_text(json.dumps(data))
            with self.assertRaisesRegex(ValueError, "Binaryen"):
                probe.check_optimized(wasm)

    def test_fixed_fixtures_explicitly_call_their_primary_binding(self):
        for filename, (package, name, scope) in probe.CASES.items():
            self.assertEqual(Path(filename).name, filename)
            self.assertTrue(scope)
            source = (probe.FIXTURES / filename).read_text(encoding="utf-8")
            self.assertIn(f"{package}::{name}(", source)
