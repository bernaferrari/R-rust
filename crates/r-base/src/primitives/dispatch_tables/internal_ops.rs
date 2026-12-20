//! Extracted inline handlers for `.Internal` direct-dispatch entries.

use super::super::coercion::{first_as_integer, first_as_logical};
use super::super::conditions::signal_warning;
use super::super::strings::gnu_boolean_scalar;
use super::super::{coercion, packages};
use r_core::attrib::{get_attrib, string_vec};
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{
    eval_args, eval_args_rooted, logical_scalar, named_list, raw_args, string_operand,
    vector_length,
};

pub(super) fn command_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    eval_args(heap, interner, inner_args, caller_env, 0)?;
    heap.check_allocation(
        heap.io.command_args.len(),
        size_of::<r_core::intern::InternedStr>(),
    )?;
    let strings = heap
        .io
        .command_args
        .iter()
        .map(|arg| interner.intern_string(arg))
        .collect();
    Ok(heap.alloc(RObject::String(strings)))
}

pub(super) fn get_symbol_info(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, inner_args, caller_env, 3)?;
    let name = string_operand(heap, interner, ops[0])
        .ok_or(EvalError::TypeError("invalid symbol name"))?;
    let registered = logical_scalar(heap, ops[2]);
    crate::packages::lookup::symbol(heap, interner, &name, ops[1], registered)
}

pub(super) fn get_namespace_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let v = eval_args(heap, interner, inner_args, caller_env, 3)?;
    let package = string_operand(heap, interner, v[0])
        .or_else(|| {
            heap.packages
                .package_registry
                .iter()
                .find_map(|(name, env)| (*env == v[0]).then(|| name.clone()))
        })
        .ok_or(EvalError::TypeError("bad namespace name"))?;
    let name =
        string_operand(heap, interner, v[1]).ok_or(EvalError::TypeError("bad variable name"))?;
    let public = gnu_boolean_scalar(heap, interner, v[2])?;
    packages::namespace_member(heap, interner, package, name, !public)
}

pub(super) fn short_row_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let v = eval_args(heap, interner, inner_args, caller_env, 2)?;
    let rn = get_attrib(heap, interner, v[0], "row.names").unwrap_or(ValueId::NIL);
    let kind = coercion::first_as_integer(heap, v[1]);
    if kind == 0 {
        return Ok(rn);
    }
    if kind != 1 && kind != 2 {
        return Err(EvalError::TypeError("invalid 'type' argument").into());
    }
    let n = match heap.object(rn) {
        Some(RObject::Integer(v)) if v.len() == 2 && v[0] == i32::MIN => v[1],
        _ => vector_length(heap, rn).unwrap_or(0) as i32,
    };
    Ok(heap.alloc(RObject::Integer(vec![if kind == 2 {
        n.saturating_abs()
    } else {
        n
    }])))
}

pub(super) fn rport_can_unload_namespace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ns = eval_args(heap, interner, inner_args, caller_env, 1)?[0];
    let supported = heap
        .packages
        .namespace_runtime
        .values()
        .any(|runtime| runtime.rebuild_on_unload && runtime.namespace_env == Some(ns));
    Ok(heap.alloc(RObject::Logical(vec![i32::from(supported)])))
}

pub(super) fn get_registered_namespace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let value = eval_args(heap, interner, inner_args, caller_env, 1)?[0];
    let name = match heap.object(value) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_owned(),
        _ => string_operand(heap, interner, value)
            .ok_or(EvalError::TypeError("bad namespace name"))?,
    };
    Ok(heap
        .packages
        .package_registry
        .get(&name)
        .copied()
        .unwrap_or(ValueId::NIL))
}

pub(super) fn compiler(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    head: &str,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let count = match head {
        "rportCompileExpression" => 4,
        "rportCompileFunction" => 2,
        _ => 1,
    };
    let ops = eval_args_rooted(heap, interner, inner_args, caller_env, count, &roots)?;
    if head == "rportCompileExpression" {
        let optimize = first_as_integer(heap, ops[1]);
        return Ok(r_core::eval::jit::compile_with_srcref(
            heap,
            interner,
            ops[0],
            ops[2],
            ValueId::NIL,
            optimize,
            ops[3],
        )?
        .unwrap_or(ops[0]));
    }
    if head == "compilePKGS" {
        let enabled = first_as_logical(heap, ops[0]).unwrap_or(r_core::object::NA_INTEGER);
        let old = r_core::eval::jit::set_compile_packages(heap, enabled);
        return Ok(heap.alloc(RObject::Logical(vec![old])));
    }
    if head == "rportCompileFunction" {
        let optimize = first_as_integer(heap, ops[1]);
        return r_core::eval::jit::compile_function_with_options(heap, interner, ops[0], optimize);
    }
    let level = match heap.object(ops[0]) {
        Some(RObject::Integer(v)) => v.first().copied().unwrap_or(-1),
        _ => {
            return Err(EvalError::TypeError("integer JIT level expected").into());
        }
    };
    let old = r_core::eval::jit::set_level(heap, level);
    Ok(heap.alloc(RObject::Integer(vec![old])))
}

pub(super) fn env_profile(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, inner_args, caller_env, 1)?;
    let target = ops.first().copied().unwrap_or(ValueId::NIL);
    let profile = match heap.object(target) {
        Some(RObject::Environment {
            frame: r_core::object::EnvFrame::Hash(hash),
            ..
        }) => Some(hash.gnu_profile(interner)),
        Some(RObject::Environment { .. }) => None,
        _ => {
            return Err(EvalError::TypeError("argument is not an environment").into());
        }
    };
    let Some((size, nchains, counts)) = profile else {
        return Ok(ValueId::NIL);
    };
    let roots = heap.eval.eval_roots.frame();
    let size_val = roots.protect(heap.alloc(RObject::Integer(vec![size])));
    let nchains_val = roots.protect(heap.alloc(RObject::Integer(vec![nchains])));
    let counts_val = roots.protect(heap.alloc(RObject::Integer(counts)));
    named_list(
        heap,
        interner,
        vec![
            ("size", size_val),
            ("nchains", nchains_val),
            ("counts", counts_val),
        ],
    )
}

pub(super) fn debug_mode(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    head: &str,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, inner_args, caller_env, 1)?;
    if head == "undebug" {
        heap.eval.debugged.remove(&ops[0]);
    } else {
        heap.eval.debugged.insert(ops[0]);
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn delayed_assign(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // delayedAssign(name, expr, eval.env,
    // assign.env): the binding enters the
    // target frame as a promise — forcing
    // deferred exactly as GNU's lazy seed.
    let raw_inner = raw_args(heap, inner_args);
    if raw_inner.len() < 4 {
        return Err(EvalError::TypeError("delayedAssign arity").into());
    }
    let name_v = eval(heap, interner, raw_inner[0], caller_env)?;
    let name_v = force_if_promise(heap, interner, name_v)?;
    let name = string_operand(heap, interner, name_v).unwrap_or_default();
    let expr_v = eval(heap, interner, raw_inner[1], caller_env)?;
    let eval_env_v = eval(heap, interner, raw_inner[2], caller_env)?;
    let eval_env_v = force_if_promise(heap, interner, eval_env_v)?;
    let assign_env_v = eval(heap, interner, raw_inner[3], caller_env)?;
    let assign_env_v = force_if_promise(heap, interner, assign_env_v)?;
    let promise = heap.alloc(RObject::Promise {
        expr: expr_v,
        env: eval_env_v,
        value: ValueId::UNBOUND,
    });
    let sym = interner.intern_symbol(&name);
    if let Some(existing) = r_core::env::lookup_in_frame(heap, assign_env_v, sym)
        && existing.locked
    {
        return Err(EvalError::Condition(
            r_core::env::EnvError::LockedBinding.message(interner.symbol_name(sym)),
        )
        .into());
    }
    r_core::env::define(heap, assign_env_v, sym, promise).map_err(|error| {
        RSignal::error(EvalError::Condition(
            error.message(interner.symbol_name(sym)),
        ))
    })?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn file_show(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // file.show(files, header, title,
    // delete.file, pager): contents stream
    // with a trailing blank line, deletion
    // when the fourth argument holds exactly
    // as GNU, NULL invisibly; empty names
    // raise the invalid-specification error.
    let raw_inner = raw_args(heap, inner_args);
    let mut ops: Vec<ValueId> = Vec::new();
    for expr in &raw_inner {
        let v = eval(heap, interner, *expr, caller_env)?;
        ops.push(force_if_promise(heap, interner, v)?);
    }
    let files = string_vec(heap, interner, ops[0]);
    if files.is_empty() {
        return Err(EvalError::Condition("invalid filename specification".to_string()).into());
    }
    let delete = ops.get(3).map(|v| matches!(heap.object(*v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) == 1)).unwrap_or(false);
    for path in &files {
        if let Ok(bytes) = r_core::vfile::read_file(heap, path) {
            let content = String::from_utf8_lossy(&bytes).to_string();
            heap.emit(&content);
            if !content.ends_with('\n') {
                heap.emit("\n");
            }
            heap.emit("\n");
        }
        if delete {
            let _ = r_core::vfile::remove_file(heap, path);
        }
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn warning(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal contract exactly:
    // warning(call., immediate., noBreaks.,
    // message...) — the logical flag triple
    // leads and never enters the message,
    // and the call returns the message
    // string rather than NULL.
    let raw_inner = raw_args(heap, inner_args);
    let mut message = String::new();
    for expr in raw_inner.iter().skip(3) {
        let evaluated = eval(heap, interner, *expr, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        for piece in string_vec(heap, interner, v) {
            if piece != "\0NA" {
                message.push_str(&piece);
            }
        }
    }
    signal_warning(heap, interner, &message, caller_env)?;
    heap.eval.visible = false;
    let text = interner.intern_string(&message);
    Ok(heap.alloc(RObject::String(vec![text])))
}

pub(super) fn dflt_warn(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The default warning handler — buffer
    // the message exactly as warning() does.
    let ops = eval_args(heap, interner, inner_args, caller_env, 1)?;
    let text = string_operand(heap, interner, ops[0]).unwrap_or_default();
    if !heap.conditions.warn_suppressed {
        heap.defer_warning((text, None));
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}
