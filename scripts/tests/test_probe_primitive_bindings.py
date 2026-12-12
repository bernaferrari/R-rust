"""Admission and interpretation of primitive lookup evidence."""
import argparse
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import probe_primitive_bindings as probe


class PrimitiveProbeTests(unittest.TestCase):
    def test_local_nonactive_lookup_and_closed_internal_source(self):
        self.assertLess(probe.PRIMITIVES.index("bindingIsActive(key, ns)) next"),
                        probe.PRIMITIVES.index("get(key, envir = ns, inherits = FALSE)"))
        self.assertIn("is.primitive(value)", probe.PRIMITIVES)
        source = probe.lookup_source(['a"b\\c', 'if', 'stop()'])
        self.assertIn(r'"a\"b\\c"', source)
        self.assertIn('"stop()"', source)
        self.assertIn(".Primitive(keys[[i]])", source)
        self.assertNotIn(".Internal(", source)
        self.assertEqual(probe.INTERNALS.count(".Internal("), 1)
        self.assertIn(".Internal(builtins(TRUE))", probe.INTERNALS)
        for key in ("", "a\nb", "a\tb", "a\0b"):
            with self.assertRaises(ValueError):
                probe.lookup_source([key])

    def test_inventory_is_framed_unique_and_typed(self):
        self.assertEqual(probe.inventory(b"1\nif\tspecial\n", primitives=True), {"if": "special"})
        self.assertEqual(probe.inventory(b"0\n", primitives=False), {})
        for raw in (b"", b"0\n", b"1\n", b"1\na\tbuiltin\nextra\n", b"1\na\tclosure\n",
                    b"2\na\tbuiltin\na\tspecial\n", b"1\n\tspecial\n"):
            with self.assertRaises(ValueError):
                probe.inventory(raw, primitives=True)
        for raw in (b"1\na\tbuiltin\n", b"2\na\na\n", b"1\n\n"):
            with self.assertRaises(ValueError):
                probe.inventory(raw, primitives=False)

    def test_lookup_requires_one_valid_response_per_key_in_order(self):
        self.assertEqual(probe.parse_lookup(b"1\tabsent\n2\tlookup_error\n", ["a", "b"]),
                         {"a": "absent", "b": "lookup_error"})
        for raw in (b"", b"1\tbuiltin\n", b"1\tbuiltin\n1\tspecial\n",
                    b"2\tspecial\n1\tbuiltin\n", b"1\tunknown\n2\tbuiltin\n",
                    b"1\tbuiltin\n2\tspecial\nextra\n"):
            with self.assertRaises(ValueError):
                probe.parse_lookup(raw, ["a", "b"])

    def test_disagreement_extras_and_absence_remain_explicit(self):
        rows, advertised = probe.join(
            {"gnu": {"if": "special", "+": "builtin"},
             "native": {"if": "builtin", "+": "absent"},
             "wasm": {"if": "special", "+": "lookup_error"}},
            {"gnu": {"f": ""}, "native": {"extra": ""}, "wasm": {"f": ""}})
        self.assertEqual([row["name"] for row in rows], ["+", "if"])
        self.assertEqual(rows[0]["native_lookup"], "absent")
        self.assertEqual(rows[0]["wasm_lookup"], "lookup_error")
        self.assertEqual(rows[1]["native_lookup"], "different_type")
        self.assertEqual(rows[1]["wasm_lookup"], "same_type")
        self.assertEqual([row["name"] for row in advertised], ["extra", "f"])
        self.assertEqual(advertised[0]["gnu_advertised"], "FALSE")
        self.assertEqual(advertised[1]["native_advertised"], "FALSE")
        self.assertTrue(all(r["dispatch_status"] == "not_probed" for r in advertised))
        self.assertTrue(all(r["behavior_status"] == "not_tested" for r in rows + advertised))

    def test_failed_probe_or_artifact_change_never_publishes(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            args = argparse.Namespace(runner=root / "native", wasm_dir=root,
                                      output=root / "report", runtime=root / "gnu")
            with patch.object(probe.shutil, "which", return_value="/node"), \
                    patch.object(probe, "digest", return_value="digest") as digest, \
                    patch.object(probe, "verify_runtime"), patch.object(probe, "check_optimized"), \
                    patch.object(probe, "execute") as execute:
                execute.return_value = (0, b"1\nif\tspecial\n", b"warning")
                with self.assertRaisesRegex(ValueError, "probe failed"):
                    probe.run(args)
                self.assertFalse(args.output.exists())

                def results(command, script):
                    source = script.read_text()
                    if source == probe.PRIMITIVES:
                        return 0, b"1\nif\tspecial\n", b""
                    if source == probe.INTERNALS:
                        return 0, b"1\nf\n", b""
                    digest.return_value = "changed"
                    return 0, b"1\tspecial\n", b""

                execute.side_effect = results
                with self.assertRaisesRegex(ValueError, "artifacts changed"):
                    probe.run(args)
                self.assertFalse(args.output.exists())
