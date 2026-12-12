"""Controls for Cargo inputs and emitted globals outside syn's syntax tree."""

from pathlib import Path
import tempfile
import unittest

from check_android_linked_globals import UNIFFI, check_generator, check_symbols, source_graph


class LinkedGlobals(unittest.TestCase):
    def test_hidden_macro_and_module_collisions(self):
        symbol = "r_core::known::STATE"
        listing = f"{symbol}::h1234567890abcdef d 1234 8\n"
        self.assertEqual(check_symbols(listing, {symbol}), [symbol])
        for candidate in ["r_core::other::STATE", "r_core::generated::COUNTER"]:
            with self.assertRaisesRegex(ValueError, "unclassified linked globals"):
                check_symbols(listing + f"{candidate} b 1238 8\n", {symbol})
        with self.assertRaisesRegex(ValueError, "missing Rust data"):
            check_symbols("r_core::main T 1234 10", {symbol})

    def test_imported_generator_change(self):
        packages = [{"name": k, "checksum": v} for k, v in UNIFFI.items()]
        check_generator({"package": packages})
        packages[0]["checksum"] = "0" * 64
        with self.assertRaisesRegex(ValueError, "unrecognized"):
            check_generator({"package": packages})

    def test_compiler_resolved_inputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            artifact = root / "libr_uniffi.so"
            deps = artifact.with_suffix(".d")
            paths = [f"crates/r-{p}/src/lib.rs" for p in ("uniffi", "runtime", "core", "base")]
            for path in paths + ["generated.rs"]:
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).touch()
            rule = f"{artifact}: " + " ".join(paths)
            deps.write_text(rule)
            self.assertEqual(source_graph(root, artifact, deps), set(paths))
            deps.write_text(rule + " removed-build-watch.R")
            self.assertEqual(source_graph(root, artifact, deps), set(paths))
            deps.write_text(rule + " missing.rs")
            with self.assertRaises(FileNotFoundError):
                source_graph(root, artifact, deps)
            deps.write_text(rule + " generated.rs")
            with self.assertRaisesRegex(ValueError, "outside scanner coverage"):
                source_graph(root, artifact, deps)
            deps.write_text(f"{artifact}: {paths[0]}")
            with self.assertRaisesRegex(ValueError, "incomplete dep-info"):
                source_graph(root, artifact, deps)

    def test_dual_crate_type_rule_requires_identical_compiler_outputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            unit = root / "deps"
            unit.mkdir()
            so = root / "libr_uniffi.so"
            rlib = so.with_suffix(".rlib")
            files = [so, rlib]
            for file in files:
                file.write_bytes(file.name.encode())
                (unit / file.name).write_bytes(file.read_bytes())
            paths = [f"crates/r-{p}/src/lib.rs" for p in ("uniffi", "runtime", "core", "base")]
            for path in paths:
                (root / path).parent.mkdir(parents=True)
                (root / path).touch()
            deps = so.with_suffix(".d")
            deps.write_text(f"{rlib}: " + " ".join(paths))
            rules = unit / "r_uniffi.d"
            rules.write_text("".join(f"{unit / file.name}: {paths[0]}\n" for file in files))
            self.assertEqual(source_graph(root, so, deps), set(paths))
            alias = root / "target"
            alias.symlink_to(root, target_is_directory=True)
            deps.write_text(f"{alias / rlib.name}: " + " ".join(paths))
            rules.write_text("".join(f"{alias / 'deps' / file.name}: {paths[0]}\n" for file in files))
            self.assertEqual(source_graph(root, so, deps), set(paths))
            deps.write_text(f"{alias / 'other.rlib'}: " + " ".join(paths))
            with self.assertRaisesRegex(ValueError, "unexpected Cargo dep-info"):
                source_graph(root, so, deps)
            deps.write_text(f"{rlib}: " + " ".join(paths))
            so.write_bytes(b"unrelated")
            with self.assertRaisesRegex(ValueError, "does not match"):
                source_graph(root, so, deps)
            so.write_bytes((unit / so.name).read_bytes())
            rules.write_text(f"{unit / so.name}: {paths[0]}\n")
            with self.assertRaisesRegex(ValueError, "missing compiler rule"):
                source_graph(root, so, deps)

    def test_llvm_local_suffixes(self):
        for suffix in [" (.0)", " (.llvm.1234)", " (.0.llvm.13580906782937191035)"]:
            name = "r_core::parser::STATE"
            self.assertEqual(check_symbols(f"{name}{suffix} d 1234 4", {name}), [name])
            with self.assertRaisesRegex(ValueError, "unclassified"):
                check_symbols(f"{name}::UNKNOWN{suffix} d 1234 4", {name})

    def test_llvm_suffixes_cannot_hide_ambiguous_or_unknown_symbols(self):
        name = "r_core::parser::STATE"
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            check_symbols(f"{name} (.0) d 1 1\n{name} (.0.llvm.123) d 2 1", {name})
        with self.assertRaisesRegex(ValueError, "unclassified"):
            check_symbols(f"{name} (.0.other.123) d 1 1", {name})


if __name__ == "__main__":
    unittest.main()
