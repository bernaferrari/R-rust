"""Positive and fail-closed controls for the compiler-side Android inventory."""

import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

from check_android_linked_globals import identities
from android_mir_globals import (
    MIR_HEADER, check_declarations, compiler_units, declarations, immutable_metadata, reviewed_types,
)


class CompilerInventory(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = root = Path(temp.name).resolve()
        self.artifact = root / "target/aarch64-linux-android/release/libr_uniffi.so"
        deps = self.artifact.parent / "deps"
        deps.mkdir(parents=True)
        self.artifact.touch()
        self.sources, self.messages, self.units = set(), [], {}
        for name in ["r_core", "r_uniffi"]:
            crate = root / "crates" / name.replace("_", "-")
            (crate / "src").mkdir(parents=True)
            (crate / "Cargo.toml").touch()
            (crate / "src/lib.rs").touch()
            source = (crate / "src/lib.rs").relative_to(root).as_posix()
            self.sources.add(source)
            stem = name if name == "r_uniffi" else name + "-abcd"
            library = deps / f"lib{stem}.rlib"
            library.touch()
            mir = deps / f"{stem}.mir"
            self.units[name] = mir
            mir.write_text(MIR_HEADER + "\nfn noop() -> () {\n}\n")
            mir.with_suffix(".d").write_text(f"{library}: {source}\n{mir}: {source}\n")
            files = [str(library)]
            if name == "r_uniffi":
                files.append(str(self.artifact))
            self.messages.append(json.dumps({
                "reason": "compiler-artifact", "manifest_path": str(crate / "Cargo.toml"),
                "target": {"name": name, "kind": ["lib"]},
                "profile": {"test": False}, "filenames": files,
            }))
        self.messages.append(json.dumps({"reason": "build-finished", "success": True}))

    def units_for(self, messages):
        return compiler_units(self.root, self.artifact, messages, self.sources)

    def test_only_current_compilation_counts(self):
        self.units["r_core"].with_name("r_core-1234.mir").write_text("unrelated stale unit")
        self.assertEqual(self.units_for(self.messages), self.units)
        for broken in [self.messages[1:], self.messages[:-1], self.messages[:1] + self.messages]:
            with self.assertRaises(ValueError):
                self.units_for(broken)
        dep = self.units["r_core"].with_suffix(".d")
        dep.write_text(dep.read_text().replace("lib.rs", "other.rs", 1))
        with self.assertRaisesRegex(ValueError, "inconsistent MIR inputs"):
            self.units_for(self.messages)

    def test_symlinked_target_preserves_exact_library_and_mir_pair(self):
        alias = self.root / "shared-build"
        base = self.root / "target"
        alias.symlink_to(base, target_is_directory=True)
        messages = [line.replace(str(base), str(alias)) for line in self.messages]
        for mir in self.units.values():
            dep = mir.with_suffix(".d")
            dep.write_text(dep.read_text().replace(str(base), str(alias)))
        self.assertEqual(self.units_for(messages), self.units)

    def test_real_rustc_expansion_and_renamed_import(self):
        source = self.root / "lib.rs"
        aliases = self.root / "aliases.rs"
        source.write_text("""
            mod aliases;
            use aliases::Counter;
            pub static STATE: Counter = Counter::new(0);
            #[cfg(hidden)]
            mod generated;
        """)
        # An external proc macro can introduce state without any declaration
        # tokens in the consumer's source. The private item need not be linked.
        producer = self.root / "producer.rs"
        producer.write_text("""
            extern crate proc_macro;
            #[proc_macro]
            pub fn emit_state(_: proc_macro::TokenStream) -> proc_macro::TokenStream {
                "static HIDDEN: u32 = 1;".parse().unwrap()
            }
        """)
        flags = ["rustc", "--crate-name", "producer", "--crate-type", "proc-macro"]
        filename = subprocess.check_output(
            [*flags, "--print", "file-names", producer], cwd=self.root, text=True,
        ).strip()
        subprocess.run([*flags, producer], check=True, cwd=self.root, capture_output=True)
        (self.root / "generated.rs").write_text("producer::emit_state!();")
        aliases.write_text("pub use std::sync::atomic::AtomicU32 as Counter;")
        mir = self.root / "r_core.mir"

        def compile_fixture(*flags):
            subprocess.run(
                ["rustc", "--crate-name", "r_core", "--crate-type", "lib",
                 "--edition", "2024", "--emit=mir", "-O", *flags, source],
                check=True, cwd=self.root, capture_output=True,
            )

        compile_fixture()
        with mir.open() as stream:
            [(name, storage)] = declarations(stream)
        self.assertEqual(name, "STATE")
        approved = {"r_core::STATE": storage}
        units = {"r_core": mir}
        check_declarations(units, set(approved), approved)
        compile_fixture("--cfg", "hidden", "--extern", f"producer={filename}")
        with self.assertRaisesRegex(ValueError, "HIDDEN"):
            check_declarations(units, set(approved), approved)
        aliases.write_text("pub use std::sync::atomic::AtomicU64 as Counter;")
        compile_fixture()
        with self.assertRaisesRegex(ValueError, "changed MIR storage"):
            check_declarations(units, set(approved), approved)

    def test_migration_labels_do_not_approve_android_storage(self):
        path = "crates/r-core/src/lib.rs"
        digest = hashlib.sha256((self.root / path).read_bytes()).hexdigest()
        for policy in ["sessionize", "platform-replace", "allow-test", "disabled-android"]:
            manifest = f"{path}\timmutable-static\tSTATE\talias\t{policy}\tissue\treview\t{digest}"
            approved = identities(self.root, self.sources, manifest)
            self.assertFalse(approved)
            self.units["r_core"].write_text(
                MIR_HEADER + "\nstatic STATE: u32 = {\n    let mut _0: u32;\n}\n"
            )
            with self.assertRaisesRegex(ValueError, "unclassified"):
                check_declarations(self.units, approved, {})

    def test_uniffi_metadata_requires_read_only_byte_storage_and_equal_size(self):
        ident = "UNIFFI_META_R_UNIFFI_RECORD_PAYLOAD"
        arrays = immutable_metadata(f"{ident} R ae45 10")
        mir = self.units["r_uniffi"]
        item = f"static {ident}: [u8; 16] = {{\n    let mut _0: [u8; 16];\n}}\n"
        mir.write_text(MIR_HEADER + "\n" + item)
        check_declarations(self.units, set(), {}, arrays)
        for variant in [item.replace("16", "8"), item.replace("static ", "static mut "),
                        item.replace("u8", "u16")]:
            mir.write_text(MIR_HEADER + "\n" + variant)
            with self.assertRaisesRegex(ValueError, "metadata storage"):
                check_declarations(self.units, set(), {}, arrays)
        with self.assertRaisesRegex(ValueError, "metadata symbol"):
            immutable_metadata(f"{ident} D ae45 10")

    def test_unexpected_module_input(self):
        path = self.root / "generated.rs"
        path.touch()
        dep = self.units["r_core"].with_suffix(".d")
        dep.write_text(dep.read_text().replace("lib.rs", "lib.rs generated.rs"))
        with self.assertRaisesRegex(ValueError, "incomplete Android compiler graph"):
            self.units_for(self.messages)

    def test_expansion_alias_and_mutability(self):
        mir = self.units["r_core"]
        approved = {"r_core::a::STATE": "std::sync::atomic::Atomic<u32>"}
        decl = "static STATE: Alias = {\n    let mut _0: std::sync::atomic::Atomic<u32>;\n}\n"
        mir.write_text(MIR_HEADER + "\n" + decl)
        check_declarations(self.units, set(approved), approved)
        for changed in [
            decl.replace("u32", "u64"),
            decl.replace("static ", "static mut "),
            decl + decl.replace("STATE", "GENERATED"),
            decl + decl,
            decl.replace("STATE", "other::STATE"),
            decl + "alloc12 (extern static: FOREIGN)\n",
            decl.replace("let mut _0", "let result"),
            decl + "pub " + decl,
            "",
        ]:
            mir.write_text(MIR_HEADER + "\n" + changed)
            with self.assertRaises(ValueError, msg=changed):
                check_declarations(self.units, set(approved), approved)

    def test_fail_closed_for_unknown_formats_and_collisions(self):
        with self.assertRaisesRegex(ValueError, "unrecognized rustc"):
            list(declarations(["changed compiler format"]))
        with self.assertRaisesRegex(ValueError, "empty or unrecognized"):
            list(declarations([MIR_HEADER]))
        with self.assertRaisesRegex(ValueError, "invalid reviewed"):
            reviewed_types("r_core::STATE\tu32\nr_core::STATE\tu64")
        approved = {"r_core::a::STATE": "u32", "r_core::b::STATE": "u32"}
        self.units["r_core"].write_text(
            MIR_HEADER + "\nstatic STATE: u32 = {\n    let mut _0: u32;\n}\n"
        )
        with self.assertRaisesRegex(ValueError, "ambiguous MIR"):
            check_declarations(self.units, set(approved), approved)


if __name__ == "__main__":
    unittest.main()
