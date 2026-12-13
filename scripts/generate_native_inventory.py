#!/usr/bin/env python3
"""Generate the baked native-registration inventory from vendored R init.c files.

The parser intentionally handles the small macro lattice used by R's package
registration tables rather than attempting to be a C compiler. It resolves the
registration-array macros, the stats distribution-helper arity macros, typed
Fortran entries, and the Unix/Windows preprocessor branches for a non-Windows
host. The output is checked into the repository so runtime builds never depend
on Python or on parsing C at startup.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "crates/r-base/src/native_inventory.rs"

# useDynLib(<pkg>, .registration = TRUE, .fixes = "C_") creates C_<symbol>
# variables for these packages. graphics explicitly lists already-prefixed
# registration variables instead of using .fixes.
C_FIXED_PACKAGES = {"grDevices", "methods", "parallel", "splines", "stats", "tools", "utils"}
BAKED_ORACLE_COUNTS = {
    "stats": {"C": 11, "Call": 184, "Fortran": 14, "External": 15},
    "utils": {"Call": 15, "External": 25},
    "graphics": {"Call": 4, "External": 33},
    "grDevices": {"Call": 20, "External": 32},
    "methods": {"Call": 26},
    "splines": {"Call": 2},
    "tools": {"C": 1, "Call": 19, "External": 2},
}


def preprocess_non_windows(text: str) -> str:
    """Resolve the preprocessor branches that affect registration entries.

    Only the Windows macros are treated as false. Feature-test macros do not
    occur around registration-table entries in the vendored package init.c
    files, so retaining them is the correct non-Windows interpretation here.
    """

    output: list[str] = []
    active_stack: list[bool] = []

    def active() -> bool:
        return all(active_stack)

    for line in text.splitlines():
        stripped = line.strip()
        match = re.match(r"#\s*ifdef\s+(\w+)", stripped)
        if match:
            symbol = match.group(1)
            active_stack.append(symbol not in {"Win32", "_WIN32"})
            continue
        match = re.match(r"#\s*ifndef\s+(\w+)", stripped)
        if match:
            symbol = match.group(1)
            active_stack.append(symbol in {"Win32", "_WIN32"})
            continue
        if re.match(r"#\s*else\b", stripped):
            if active_stack:
                active_stack[-1] = not active_stack[-1]
            continue
        if re.match(r"#\s*endif\b", stripped):
            if active_stack:
                active_stack.pop()
            continue
        if active():
            output.append(line)
    return "\n".join(output)


def parse_init(path: Path) -> dict[str, list[tuple[str, int]]]:
    raw = path.read_text()
    text = preprocess_non_windows(raw)

    macro_arities = {
        match.group(1): int(match.group(2))
        for match in re.finditer(
            r"#define\s+(CALLDEF_\w+)\s*\(name\)\s+CALLDEF_DO\s*\(name\s*,\s*(-?\d+)\s*\)",
            text,
        )
    }
    fortran_types = {
        match.group(1): len(
            re.findall(
                r"\b(?:REALSXP|INTSXP|LGLSXP|STRSXP|CPLXSXP|RAWSXP)\b",
                match.group(2),
            )
        )
        for match in re.finditer(
            r"R_NativePrimitiveArgType\s+(\w+)_types\[\]\s*=\s*\{([^}]*)\}",
            text,
            re.S,
        )
    }

    parsed: dict[str, list[tuple[str, int]]] = {
        "C": [],
        "Call": [],
        "Fortran": [],
        "External": [],
    }
    array_pattern = re.compile(
        r"static\s+const\s+R_(C|Call|Fortran|External)MethodDef\s+\w+\[\]\s*=\s*\{(.*?)\n\};",
        re.S,
    )
    for array_match in array_pattern.finditer(text):
        interface, body = array_match.groups()
        body = re.sub(r"/\*.*?\*/", "", body, flags=re.S)
        lines = []
        for line in body.splitlines():
            line = line.split("//", 1)[0]
            if line.strip():
                lines.append(line)
        clean = "\n".join(lines)
        entries: list[tuple[str, int]] = []

        # Direct records and macro calls can be interleaved. Consume them
        # in source order, as exposed by getDLLRegisteredRoutines().
        def entry(match: re.Match[str]) -> str:
            direct, arity_text, macro, symbol, explicit_arity = match.groups()
            if direct is not None:
                entries.append((direct, int(arity_text)))
                return "\n"
            if explicit_arity is not None:
                arity = int(explicit_arity)
            elif macro in macro_arities:
                arity = macro_arities[macro]
            elif macro == "FDEF":
                arity = fortran_types.get(symbol)
                if arity is None:
                    raise ValueError(f"{path}: typed Fortran entry {symbol} lacks a types array")
            else:
                raise ValueError(f"{path}: unresolved registration macro {macro}({symbol})")
            entries.append((symbol, arity))
            return "\n"

        clean = re.sub(
            r'\{\s*"([^"]+)"\s*,\s*\(DL_FUNC\)\s*[^,}]+,\s*(-?\d+)\s*\}\s*,?|'
            r"\b([A-Z][A-Z0-9_]*)\s*\(\s*([A-Za-z_]\w*)\s*(?:,\s*(-?\d+)\s*)?\)\s*,?",
            entry,
            clean,
        )
        leftovers = " ".join(
            piece.strip()
            for piece in clean.splitlines()
            if piece.strip() and "NULL" not in piece
        )
        if leftovers:
            raise ValueError(f"{path}: unparsed {interface} registration text: {leftovers!r}")
        parsed[interface].extend(entries)
    return parsed


def rust_string(value: str) -> str:
    return '"' + value.replace('\\', '\\\\').replace('"', '\\"') + '"'


def main() -> int:
    inventories: dict[str, dict[str, list[tuple[str, int]]]] = {}
    for path in sorted((ROOT / "r-source/src/library").glob("*/src/init.c")):
        package = path.parts[-3]
        inventories[package] = parse_init(path)
    # GNU splines is small enough that its registration table lives in
    # splines.c rather than a separate init.c translation unit.
    splines_registration = ROOT / "r-source/src/library/splines/src/splines.c"
    if splines_registration.exists():
        inventories["splines"] = parse_init(splines_registration)

    errors = []
    for package, expected in BAKED_ORACLE_COUNTS.items():
        actual = {
            interface: len(entries)
            for interface, entries in inventories[package].items()
            if entries
        }
        if actual != expected:
            errors.append(f"{package}: parsed {actual}, oracle expects {expected}")
    if errors:
        for error in errors:
            print(error, file=sys.stderr)
        return 1

    lines = [
        "// @generated by scripts/generate_native_inventory.py; do not edit by hand.",
        "// Source: vendored r-source/src/library/*/src/init.c registration tables.",
        "",
        "/// One registration-table entry mirrored into the baked runtime. This is",
        "/// deliberately inventory-first: the object records the GNU interface,",
        "/// arity, and package even before every backing adapter is wired.",
        "#[derive(Debug, Clone)]",
        "pub struct NativeRoutineRegistration {",
        "    pub package: &'static str,",
        "    pub binding: &'static str,",
        "    pub symbol: &'static str,",
        "    pub interface: &'static str,",
        "    pub arity: i32,",
        "}",
        "",
    ]

    for package in sorted(inventories):
        const_name = package.upper().replace("-", "_") + "_NATIVE_REGISTRATIONS"
        lines.append(f"pub const {const_name}: &[NativeRoutineRegistration] = &[")
        for interface in ("C", "Call", "Fortran", "External"):
            for symbol, arity in inventories[package][interface]:
                binding = f"C_{symbol}" if package in C_FIXED_PACKAGES else symbol
                lines.extend(
                    [
                        "    NativeRoutineRegistration {",
                        f"        package: {rust_string(package)},",
                        f"        binding: {rust_string(binding)},",
                        f"        symbol: {rust_string(symbol)},",
                        f"        interface: {rust_string(interface)},",
                        f"        arity: {arity},",
                        "    },",
                    ]
                )
        lines.extend(["];", ""])

    lines.extend(
        [
            "pub fn native_inventory_for_package(package: &str) -> &'static [NativeRoutineRegistration] {",
            "    match package {",
        ]
    )
    for package in sorted(inventories):
        const_name = package.upper().replace("-", "_") + "_NATIVE_REGISTRATIONS"
        lines.append(f"        {rust_string(package)} => {const_name},")
    lines.extend(
        [
            "        _ => &[],",
            "    }",
            "}",
            "",
            "pub fn baked_native_inventory() -> impl Iterator<Item = &'static NativeRoutineRegistration> {",
            "    [",
        ]
    )
    for package in ("stats", "utils", "graphics", "grDevices", "methods", "stats4", "tools", "splines"):
        if package in inventories:
            const_name = package.upper().replace("-", "_") + "_NATIVE_REGISTRATIONS"
            lines.append(f"        {const_name},")
    lines.extend(
        [
            "        &[],",
            "    ]",
            "    .into_iter()",
            "    .flat_map(|entries| entries.iter())",
            "}",
            "",
        ]
    )
    OUT.write_text("\n".join(lines))
    total = sum(len(entries) for inv in inventories.values() for entries in inv.values())
    print(f"wrote {OUT.relative_to(ROOT)}: {total} registrations across {len(inventories)} packages")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
