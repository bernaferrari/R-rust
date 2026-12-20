use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

use super::super::deparse::{deparse, deparse_with_control};
use super::options::PRINT_LANGUAGE;

/// GNU PrintSpecial's primitive surface: the name is whichever base
/// binding carries this primitive id, the formals prototype comes out of
/// base's `.ArgsEnv` (then `.GenericArgsEnv`) exactly as do_args arranges.
/// A prototype's deparsed first line — `function (...) ` with its trailing
/// space — gains one more space before the `.Primitive("name")` suffix;
/// primitives without a prototype (`if`, `for`, `{`) print the suffix
/// alone.
pub(super) fn format_primitive_value(
    heap: &Heap,
    interner: &SymbolInterner,
    id: crate::primitive_ids::PrimitiveId,
) -> String {
    let Some(base_id) = heap.packages.base_env_id else {
        return "<object>".to_string();
    };
    // The primitive's R name is the base binding holding this exact id.
    let mut found_name: Option<String> = None;
    if let Some(RObject::Environment { frame, .. }) = heap.object(base_id) {
        let mut check = |sym, val| {
            if found_name.is_none()
                && matches!(heap.object(val), Some(RObject::Primitive(pid)) if *pid == id)
            {
                found_name = Some(interner.symbol_name(sym).to_string());
            }
        };
        match frame {
            crate::object::EnvFrame::Hash(map) => {
                for (sym, binding) in map.entries() {
                    check(sym, binding.value);
                }
            }
            other => {
                if let Some(entries) = other.ordered_bindings() {
                    for (sym, binding) in entries {
                        check(*sym, binding.value);
                    }
                }
            }
        }
    }
    let Some(name) = found_name else {
        return "<object>".to_string();
    };
    // The formals prototype lives in `.ArgsEnv` first, then
    // `.GenericArgsEnv` — both frames hang off the base environment.
    for table in [".ArgsEnv", ".GenericArgsEnv"] {
        let Some(table_env) = frame_value_by_name(heap, interner, base_id, table) else {
            continue;
        };
        if let Some(prototype) = frame_value_by_name(heap, interner, table_env, &name)
            && matches!(heap.object(prototype), Some(RObject::Closure { .. }))
        {
            let flat = deparse(heap, interner, prototype);
            let first_line = flat.split('\n').next().unwrap_or("");
            return format!("{first_line} .Primitive(\"{name}\")");
        }
    }
    format!(".Primitive(\"{name}\")")
}

/// `[1] b a b c` over unquoted labels, then `Levels: a b c` — NA codes
/// print as NA without a label exactly as GNU.
/// One frame-local binding read by name without interning a fresh symbol.
/// Namespace detection is part of environment encoding, and print's
/// immutable interner view cannot mint the metadata symbol on demand.
fn frame_value_by_name(
    heap: &Heap,
    interner: &SymbolInterner,
    env: ValueId,
    name: &str,
) -> Option<ValueId> {
    for sym in crate::env::frame_symbols(heap, env) {
        if interner.symbol_name(sym) == name {
            return crate::env::lookup_in_frame(heap, env, sym).map(|binding| binding.value);
        }
    }
    None
}

pub(super) fn display_identity(value: ValueId) -> u64 {
    value.slot_index().map_or(0, |slot| {
        (u64::from(value.generation()) << 32) | slot as u64
    })
}

/// GNU printutils.c's EncodeEnvironment arrangement. Special environments
/// print their canonical names, package environments print their package:
/// label, namespaces print namespace:<spec>, and every other environment
/// prints a process-local hexadecimal identity. rport has no machine
/// addresses for heap objects; the generational handle is the stable
/// process-local identity, which is exactly the part of GNU's output whose
/// digits are unspecified.
pub fn encode_environment(heap: &Heap, interner: &SymbolInterner, env: ValueId) -> String {
    if Some(env) == heap.packages.global_env_id {
        return "<environment: R_GlobalEnv>".to_string();
    }
    if Some(env) == heap.packages.base_env_id {
        return "<environment: base>".to_string();
    }
    if env == ValueId::EMPTY_ENV {
        return "<environment: R_EmptyEnv>".to_string();
    }
    if let Some(name) = crate::attrib::get_attrib(heap, interner, env, "name")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(values)) if !values.is_empty() => {
                Some(interner.string_text(values[0]).to_string())
            }
            _ => None,
        })
        .filter(|name| name.starts_with("package:"))
    {
        return format!("<environment: {name}>");
    }
    if let Some((name, _)) = heap
        .packages
        .package_registry
        .iter()
        .find(|(_, namespace)| **namespace == env)
    {
        return format!("<environment: namespace:{name}>");
    }
    if let Some(info) = frame_value_by_name(heap, interner, env, ".__NAMESPACE__.")
        && let Some(spec) = frame_value_by_name(heap, interner, info, "spec")
        && let Some(RObject::String(values)) = heap.object(spec)
        && let Some(first) = values.first()
    {
        return format!("<environment: namespace:{}>", interner.string_text(*first));
    }
    let identity = display_identity(env);
    format!("<environment: 0x{identity:x}>")
}

/// A non-address identity for imported bytecode or an explicitly compiled
/// function. Automatic JIT entries do not change the source closure.
pub fn closure_bytecode_line(heap: &Heap, closure: ValueId) -> Option<String> {
    let body = match heap.object(closure) {
        Some(RObject::Closure { body, .. }) => *body,
        _ => return None,
    };
    let code = heap.compiled_body(closure).or_else(|| {
        heap.eval
            .jit
            .explicitly_compiled(closure, body)
            .then_some(closure)
    })?;
    Some(format!("<bytecode: 0x{:x}>", display_identity(code)))
}

/// The trailing environment line PrintClosure emits, absent only for a
/// closure whose birth environment is the global environment.
pub fn closure_environment_line(
    heap: &Heap,
    interner: &SymbolInterner,
    closure: ValueId,
) -> Option<String> {
    let Some(RObject::Closure { env, .. }) = heap.object(closure) else {
        return None;
    };
    if Some(*env) == heap.packages.global_env_id {
        None
    } else {
        Some(encode_environment(heap, interner, *env))
    }
}

/// GNU's PrintClosure surface for ordinary source closures. print.c does
/// not reconstruct the signature and brace body itself: PrintClosure calls
/// PrintLanguage, which deparses the closure as one value so the incurly
/// layout state reaches every nested control form. The birth-environment
/// line is the only print-only addition.
pub(super) fn format_closure(
    heap: &Heap,
    interner: &SymbolInterner,
    closure: ValueId,
    env: ValueId,
) -> String {
    // PrintAttributes handles closure metadata once, after the body.
    let mut out = deparse_with_control(heap, interner, closure, PRINT_LANGUAGE);
    if let Some(line) = closure_bytecode_line(heap, closure) {
        out.push('\n');
        out.push_str(&line);
    }
    if Some(env) != heap.packages.global_env_id {
        out.push('\n');
        out.push_str(&encode_environment(heap, interner, env));
    }
    out
}
