"""Admission checks for function lookup evidence."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import probe_namespace_bindings as probe


class BindingProbeTests(unittest.TestCase):
    def test_local_lookup_never_inherits_and_reexports_use_public_api(self):
        source = probe.probe_source("graphics", [
            {"name": 'a"b\\c', "local_binding": "TRUE"},
            {"name": "plot", "local_binding": "FALSE", "exported": "TRUE"},
        ])
        self.assertIn(r'"a\"b\\c"', source)
        self.assertIn("inherits = FALSE", source)
        self.assertIn("reexports <- c(2)", source)
        self.assertIn('getExportedValue("graphics", key)', source)
        with self.assertRaises(ValueError):
            probe.probe_source("base", [{"name": "x", "local_binding": "FALSE", "exported": "FALSE"}])

    def test_missing_repeated_or_extra_rows_are_errors(self):
        self.assertEqual(probe.parse_output(b"1 closure\n2 absent\n", 2), ["closure", "absent"])
        for data in (b"1 closure\n", b"1 closure\n1 closure\n", b"1 closure\n2 absent\nextra\n"):
            with self.assertRaises(ValueError):
                probe.parse_output(data, 2)

    def test_binding_evidence_never_implies_behavior(self):
        for observed in ("absent", "unavailable", "lookup_error"):
            self.assertEqual(probe.classify("closure", observed), observed)
        self.assertEqual(probe.classify("closure", "builtin"), "different_type")
        self.assertEqual(probe.classify("builtin", "builtin"), "same_type")

    def test_batches_preserve_all_rows_once_per_namespace(self):
        rows = list(probe.batches({"b": [1], "a": [2, 3, 4]}, limit=2))
        self.assertEqual(rows, [("a", [2, 3]), ("a", [4]), ("b", [1])])
