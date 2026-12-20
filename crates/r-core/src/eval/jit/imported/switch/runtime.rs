//! Runtime helpers and frame structures for executing decoded bytecode blocks.
use super::super::super::{
    EvalError, EvalResult, SymId, SymbolInterner, call, eval_symbol, ids, resolve_call_head,
};
use super::super::{Heap, RObject, ValueId};
use super::ir::{PromSpec, SwitchSpec};
use crate::eval::{RSignal, eval_entry_guard, force_if_promise};
use crate::object::NA_INTEGER;

pub(super) fn invalid_bytecode() -> EvalError {
    EvalError::Condition("invalid byte code constant".into())
}

pub(in crate::eval::jit::imported) fn assign(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    name: ValueId,
    value: ValueId,
) -> Result<(), RSignal> {
    assign_inner(heap, names, env, name, value, false)
}

pub(super) fn assign_inner(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    name: ValueId,
    value: ValueId,
    inherits: bool,
) -> Result<(), RSignal> {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    let promise = heap.alloc(RObject::Promise {
        expr: value,
        env,
        value,
    });
    let tail = heap.alloc(RObject::Pairlist {
        car: promise,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let args = heap.alloc(RObject::Pairlist {
        car: name,
        cdr: tail,
        tag: ValueId::NIL,
    });
    let visible = heap.eval.visible;
    crate::apply::assign_form(heap, names, args, env, inherits)?;
    heap.eval.visible = visible;
    Ok(())
}

pub(super) fn value_is_object(heap: &Heap, names: &SymbolInterner, value: ValueId) -> bool {
    heap.get(value).is_some_and(|slot| slot.flags.s4())
        || matches!(heap.object(value), Some(RObject::S4Object))
        || crate::attrib::get_attrib(heap, names, value, "class").is_some_and(|c| c != ValueId::NIL)
}

pub(super) fn base_guard_holds(heap: &Heap, env: ValueId, sym: SymId) -> bool {
    let base_env = heap.packages.base_env_id;
    let base_ns = heap.packages.base_namespace_id;
    let mut cur = env;
    for _ in 0..256 {
        if cur == ValueId::NIL || cur == ValueId::EMPTY_ENV {
            return false;
        }
        if Some(cur) == base_env || Some(cur) == base_ns {
            return crate::env::lookup_in_frame(heap, cur, sym).is_some();
        }
        if let Some(binding) = crate::env::lookup_in_frame(heap, cur, sym) {
            if binding.active {
                return false;
            }
            if matches!(
                heap.object(binding.value),
                Some(RObject::Closure { .. } | RObject::Primitive(_) | RObject::Promise { .. })
            ) {
                return false;
            }
        }
        cur = match heap.object(cur) {
            Some(RObject::Environment { enclos, .. }) => *enclos,
            _ => return false,
        };
    }
    false
}

pub(super) fn eval_symbol_missok(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    sym: SymId,
    env: ValueId,
) -> EvalResult {
    if let Some((_, binding)) = crate::env::lookup(heap, env, sym)
        && !binding.active
    {
        let is_missing_arg = binding.value == ValueId::MISSING
            || matches!(heap.object(binding.value),
                Some(RObject::Symbol { name, .. }) if names.symbol_name(*name).is_empty());
        if is_missing_arg {
            heap.eval.visible = true;
            return Ok(ValueId::MISSING);
        }
        if let Some(RObject::Promise { expr, value, .. }) = heap.object(binding.value)
            && *value == ValueId::UNBOUND
            && *expr == ValueId::MISSING
        {
            heap.eval.visible = true;
            return Ok(ValueId::MISSING);
        }
    }
    eval_symbol(heap, names, sym, env)
}

pub(super) fn lookup_builtin(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    sym: SymId,
    env: ValueId,
) -> EvalResult {
    for base in [heap.packages.base_env_id, heap.packages.base_namespace_id]
        .into_iter()
        .flatten()
    {
        if let Some(binding) = crate::env::lookup_in_frame(heap, base, sym) {
            let val = force_if_promise(heap, names, binding.value)?;
            if matches!(
                heap.object(val),
                Some(RObject::Primitive(_) | RObject::Closure { .. })
            ) {
                return Ok(val);
            }
        }
    }
    resolve_call_head(heap, names, env, sym, ValueId::NIL)
}

fn is_factor(heap: &Heap, names: &SymbolInterner, value: ValueId) -> bool {
    crate::attrib::get_attrib(heap, names, value, "class")
        .and_then(|id| heap.object(id))
        .is_some_and(|obj| {
            matches!(obj, RObject::String(classes) if classes.iter().any(|&s| names.string_text(s) == "factor"))
        })
}

pub(super) fn short_circuit_scalar(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    value: ValueId,
    side: char,
    operator: &str,
    source: ValueId,
) -> Result<i32, RSignal> {
    let value = force_if_promise(heap, names, value)?;
    let valid = match heap.object(value) {
        Some(RObject::Logical(_) | RObject::Real(_) | RObject::Complex(_)) => true,
        Some(RObject::Integer(_)) => !is_factor(heap, names, value),
        Some(RObject::Altrep(provider)) => match provider.logical_type() {
            crate::object::AltrepLogicalType::Unknown => false,
            crate::object::AltrepLogicalType::Integer => !is_factor(heap, names, value),
            _ => true,
        },
        _ => false,
    };
    if !valid {
        crate::eval::set_error_call(heap, names, source);
        return Err(
            EvalError::Condition(format!("invalid '{side}' type in 'x {operator} y'")).into(),
        );
    }
    let obj = heap.object(value);
    let len = obj.and_then(crate::altrep::vector_len).unwrap_or(0);
    match len {
        0 => Ok(NA_INTEGER),
        1 => {
            let res = match obj {
                Some(RObject::Logical(v)) => v[0],
                Some(RObject::Integer(v)) => {
                    if v[0] == NA_INTEGER {
                        NA_INTEGER
                    } else {
                        i32::from(v[0] != 0)
                    }
                }
                Some(RObject::Real(v)) => {
                    if v[0].is_nan() {
                        NA_INTEGER
                    } else {
                        i32::from(v[0] != 0.0)
                    }
                }
                Some(RObject::Complex(v)) => {
                    if v[0].r.is_nan() || v[0].i.is_nan() {
                        NA_INTEGER
                    } else {
                        i32::from(v[0].r != 0.0 || v[0].i != 0.0)
                    }
                }
                Some(RObject::Altrep(provider)) => match provider.logical_type() {
                    crate::object::AltrepLogicalType::Logical => obj
                        .and_then(|o| crate::altrep::int_elt(o, 0))
                        .unwrap_or(NA_INTEGER),
                    crate::object::AltrepLogicalType::Integer => {
                        match obj
                            .and_then(|o| crate::altrep::int_elt(o, 0))
                            .unwrap_or(NA_INTEGER)
                        {
                            NA_INTEGER => NA_INTEGER,
                            v => i32::from(v != 0),
                        }
                    }
                    crate::object::AltrepLogicalType::Real => {
                        let v = obj
                            .and_then(|o| crate::altrep::real_elt(o, 0))
                            .unwrap_or(f64::NAN);
                        if v.is_nan() {
                            NA_INTEGER
                        } else {
                            i32::from(v != 0.0)
                        }
                    }
                    _ => NA_INTEGER,
                },
                _ => NA_INTEGER,
            };
            Ok(res)
        }
        n => {
            crate::eval::set_error_call(heap, names, source);
            Err(EvalError::Condition(format!("'length = {n}' in coercion to 'logical(1)'")).into())
        }
    }
}

pub(super) fn call_unary_prim(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    id: ids::PrimitiveId,
    value: ValueId,
    source: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let args = roots.protect(heap.alloc(RObject::Pairlist {
        car: value,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    }));
    let primitive = roots.protect(heap.alloc(RObject::Primitive(id)));
    call(heap, names, primitive, args, env, source)
}

pub(super) fn resolve_switch_target(
    spec: &SwitchSpec,
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    selector: ValueId,
) -> Result<usize, RSignal> {
    let roots = heap.eval.eval_roots.frame();
    let selector = roots.protect(force_if_promise(heap, names, selector)?);
    let Some(object) = heap
        .object(selector)
        .filter(|obj| crate::altrep::vector_len(obj) == Some(1))
    else {
        crate::eval::set_error_call(heap, names, spec.source);
        return Err(EvalError::TypeError("EXPR must be a length 1 vector").into());
    };

    if let RObject::String(vals) = object {
        let Some(char_offsets) = &spec.char_offsets else {
            crate::eval::set_error_call(heap, names, spec.source);
            return Err(EvalError::TypeError(
                "numeric EXPR required for 'switch' without named alternatives",
            )
            .into());
        };
        let key = vals[0];
        if let Some(RObject::String(arm_names)) = heap.object(spec.names) {
            // NA_character_ does not match any named alternative; it falls through
            // to the default arm (the last slot in `char_offsets`).
            if names.string_bytes(key) != b"\0NA" {
                let key_text = names.string_text(key);
                if !key_text.is_empty() {
                    for (i, &arm) in arm_names.iter().enumerate() {
                        if names.string_bytes(arm) != b"\0NA" && names.string_text(arm) == key_text
                        {
                            return Ok(char_offsets[i]);
                        }
                    }
                }
            }
        }
        return Ok(char_offsets[char_offsets.len() - 1]);
    }

    // Numeric / non-character EXPR: asInteger is not generic here.
    let n = if let Some(i) = crate::altrep::int_elt(object, 0) {
        if is_factor(heap, names, selector) {
            let msg = concat!(
                "EXPR is a \"factor\", treated as integer.\n",
                " Consider using 'switch(as.character( * ), ...)' instead."
            );
            let warning = crate::apply::make_condition(
                heap,
                names,
                msg,
                spec.source,
                &["simpleWarning", "warning", "condition"],
                None,
            )?;
            call_unary_prim(heap, names, env, ids::WARNING, warning, spec.source)?;
        }
        i
    } else if let RObject::Raw(raw) = object {
        i32::from(raw[0])
    } else if matches!(object, RObject::List(_) | RObject::Expression(_)) {
        0
    } else {
        let bare = heap.alloc(object.clone());
        let value = call_unary_prim(heap, names, env, ids::AS_INTEGER, bare, spec.source)?;
        heap.object(value)
            .and_then(|obj| crate::altrep::int_elt(obj, 0))
            .unwrap_or(0)
    };

    let index = if n > 0 {
        n as usize - 1
    } else {
        spec.num_offsets.len()
    };
    Ok(spec
        .num_offsets
        .get(index)
        .copied()
        .unwrap_or(spec.num_offsets[spec.num_offsets.len() - 1]))
}

pub(super) enum ForElements {
    Integers(Vec<i32>),
    Compact {
        first: i32,
        increment: i32,
        len: usize,
    },
    References(Vec<ValueId>),
}

impl ForElements {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Integers(v) => v.len(),
            Self::Compact { len, .. } => *len,
            Self::References(v) => v.len(),
        }
    }
}

pub(super) struct ForFrame {
    pub(super) symbol: ValueId,
    pub(super) elements: ForElements,
    pub(super) index: usize,
}

#[derive(Clone, Copy)]
pub(super) enum CallFrameKind {
    General(ValueId),
    Internal(ValueId),
    Subset(ids::PrimitiveId, ValueId),
    Subassign(ids::PrimitiveId, ValueId),
}

#[derive(Clone, Copy)]
pub(super) enum CallArgKind {
    Value(ValueId),
    Data(ValueId),
    Const(ValueId),
    Prom(PromSpec),
    Missing,
    Dots,
}

#[derive(Clone, Copy)]
pub(super) struct CallArg {
    pub(super) kind: CallArgKind,
    pub(super) tag: ValueId,
}

pub(super) struct CallFrame {
    pub(super) kind: CallFrameKind,
    pub(super) args: Vec<CallArg>,
}

pub(super) struct LoopCntxt {
    pub(super) next_pc: usize,
    pub(super) end_pc: usize,
    pub(super) stack_depth: usize,
    pub(super) for_depth: usize,
    pub(super) call_depth: usize,
    pub(super) assign_depth: usize,
}

#[derive(Default)]
struct PairlistBuilder {
    head: ValueId,
    last: ValueId,
    len: usize,
}

impl PairlistBuilder {
    fn append(
        &mut self,
        heap: &mut Heap,
        roots: &crate::roots::RootFrame,
        car: ValueId,
        tag: ValueId,
    ) -> Result<(), RSignal> {
        if self.len == crate::eval::MAX_LIST_LENGTH {
            return Err(EvalError::TypeError("too many arguments").into());
        }
        let cell = heap.alloc(RObject::Pairlist {
            car,
            cdr: ValueId::NIL,
            tag,
        });
        if self.len == 0 {
            self.head = roots.protect(cell);
        } else {
            let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(self.last) else {
                return Err(EvalError::TypeError("invalid byte code argument list").into());
            };
            *cdr = cell;
        }
        self.last = cell;
        self.len += 1;
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) struct ArgBuild {
    pub(super) eager: bool,
    pub(super) allow_missing: bool,
    pub(super) raw_const: bool,
}

pub(super) fn build_call_args(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    args: &[CallArg],
    mode: ArgBuild,
    source: ValueId,
) -> EvalResult {
    let ArgBuild {
        eager,
        allow_missing,
        raw_const,
    } = mode;
    let roots = heap.eval.eval_roots.frame();
    let mut builder = PairlistBuilder::default();
    for arg in args {
        match arg.kind {
            CallArgKind::Value(val) => {
                if val == ValueId::MISSING {
                    if !allow_missing && eager {
                        crate::eval::set_error_call(heap, names, source);
                        return Err(EvalError::Condition(format!(
                            "argument {} is empty",
                            builder.len + 1
                        ))
                        .into());
                    }
                    builder.append(heap, &roots, ValueId::MISSING, arg.tag)?;
                } else {
                    let promise = heap.alloc(RObject::Promise {
                        expr: val,
                        env,
                        value: val,
                    });
                    builder.append(heap, &roots, promise, arg.tag)?;
                }
            }
            CallArgKind::Data(val) => {
                let promise = heap.alloc(RObject::Promise {
                    expr: val,
                    env,
                    value: val,
                });
                builder.append(heap, &roots, promise, arg.tag)?;
            }
            CallArgKind::Const(val) => {
                if raw_const {
                    builder.append(heap, &roots, val, arg.tag)?;
                } else {
                    let promise = heap.alloc(RObject::Promise {
                        expr: val,
                        env,
                        value: val,
                    });
                    builder.append(heap, &roots, promise, arg.tag)?;
                }
            }
            CallArgKind::Prom(spec) => {
                if raw_const {
                    let expr = match spec {
                        PromSpec::Variable(sym) => sym,
                        PromSpec::Literal { source: s, .. } => s,
                        PromSpec::Bytecode(code_id) => {
                            crate::eval::unwrap_bytecode_expr(heap, code_id)
                        }
                    };
                    builder.append(heap, &roots, expr, arg.tag)?;
                } else {
                    let (expr, value) = match spec {
                        PromSpec::Variable(sym) => (sym, ValueId::UNBOUND),
                        PromSpec::Literal { source: s, value } => {
                            (s, heap.load_constant(names, value)?)
                        }
                        PromSpec::Bytecode(code_id) => (code_id, ValueId::UNBOUND),
                    };
                    let promise = heap.alloc(RObject::Promise { expr, env, value });
                    builder.append(heap, &roots, promise, arg.tag)?;
                    if eager {
                        force_if_promise(heap, names, promise)?;
                    }
                }
            }
            CallArgKind::Missing => {
                if eager && !allow_missing {
                    crate::eval::set_error_call(heap, names, source);
                    return Err(EvalError::Condition(format!(
                        "argument {} is empty",
                        builder.len + 1
                    ))
                    .into());
                }
                builder.append(heap, &roots, ValueId::MISSING, arg.tag)?;
            }
            CallArgKind::Dots => {
                if raw_const {
                    let dots = names.intern_symbol("...");
                    let dots_sym = heap.install_symbol_object(dots, ValueId::UNBOUND, ValueId::NIL);
                    builder.append(heap, &roots, dots_sym, arg.tag)?;
                    continue;
                }
                let dots = names.intern_symbol("...");
                let invalid = |heap: &mut Heap, names: &SymbolInterner| {
                    crate::eval::set_error_call(heap, names, source);
                    EvalError::TypeError("'...' used in an incorrect context")
                };
                let Some((_, binding)) = crate::env::lookup(heap, env, dots) else {
                    return Err(invalid(heap, names).into());
                };
                let mut cursor = binding.value;
                if cursor == ValueId::MISSING || cursor == ValueId::NIL {
                    continue;
                }
                if !heap.is_dots(cursor) {
                    return Err(invalid(heap, names).into());
                }
                roots.protect(cursor);
                while cursor != ValueId::NIL {
                    eval_entry_guard(heap)?;
                    let Some(&RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) else {
                        return Err(invalid(heap, names).into());
                    };
                    if eager && !allow_missing {
                        if car == ValueId::MISSING {
                            return Err(crate::eval::unnamed_missing_argument(heap, names, env));
                        }
                        force_if_promise(heap, names, car)?;
                    }
                    builder.append(heap, &roots, car, tag)?;
                    cursor = cdr;
                }
            }
        }
    }
    Ok(builder.head)
}

pub(super) fn dispatch_object_subset(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    prim: ids::PrimitiveId,
    source: ValueId,
    lhs: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(lhs);
    let cdr = match heap.object(source) {
        Some(RObject::Language { cdr, .. }) => *cdr,
        _ => ValueId::NIL,
    };
    let (first_expr, first_tag, rest) = match heap.object(cdr) {
        Some(&RObject::Pairlist { car, cdr, tag }) => (car, tag, cdr),
        _ => (lhs, ValueId::NIL, ValueId::NIL),
    };
    let lhs_prom = heap.alloc(RObject::Promise {
        expr: first_expr,
        env,
        value: lhs,
    });
    let args = roots.protect(heap.alloc(RObject::Pairlist {
        car: lhs_prom,
        cdr: rest,
        tag: first_tag,
    }));
    let primitive = roots.protect(heap.alloc(RObject::Primitive(prim)));
    call(heap, names, primitive, args, env, source)
}

pub(super) fn dispatch_object_subassign(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    prim: ids::PrimitiveId,
    source: ValueId,
    lhs: ValueId,
    rhs: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(lhs);
    roots.protect(rhs);
    let mut items: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = match heap.object(source) {
        Some(RObject::Language { cdr, .. }) => *cdr,
        _ => ValueId::NIL,
    };
    while cursor != ValueId::NIL {
        let Some(&RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) else {
            break;
        };
        items.push((car, tag));
        cursor = cdr;
    }
    let mut builder = PairlistBuilder::default();
    let value_sym = {
        let sym = names.intern_symbol("value");
        heap.install_symbol_object(sym, ValueId::UNBOUND, ValueId::NIL)
    };
    if items.is_empty() {
        let lhs_prom = heap.alloc(RObject::Promise {
            expr: lhs,
            env,
            value: lhs,
        });
        let rhs_prom = heap.alloc(RObject::Promise {
            expr: rhs,
            env,
            value: rhs,
        });
        builder.append(heap, &roots, lhs_prom, ValueId::NIL)?;
        builder.append(heap, &roots, rhs_prom, value_sym)?;
    } else {
        let last_idx = items.len() - 1;
        for (i, &(car, tag)) in items.iter().enumerate() {
            if i == 0 {
                let lhs_prom = heap.alloc(RObject::Promise {
                    expr: car,
                    env,
                    value: lhs,
                });
                builder.append(heap, &roots, lhs_prom, tag)?;
            } else if i == last_idx {
                let rhs_prom = heap.alloc(RObject::Promise {
                    expr: car,
                    env,
                    value: rhs,
                });
                let rhs_tag = if tag == ValueId::NIL { value_sym } else { tag };
                builder.append(heap, &roots, rhs_prom, rhs_tag)?;
            } else {
                builder.append(heap, &roots, car, tag)?;
            }
        }
    }
    let primitive = roots.protect(heap.alloc(RObject::Primitive(prim)));
    call(heap, names, primitive, builder.head, env, source)
}

pub(super) fn sync_for_roots(frame: &crate::roots::RootFrame, for_stack: &[ForFrame]) {
    let mut live = Vec::new();
    for entry in for_stack {
        if let ForElements::References(values) = &entry.elements
            && entry.index < values.len()
        {
            live.extend_from_slice(&values[entry.index..]);
        }
    }
    frame.replace_all(&live);
}

pub(super) fn sync_call_roots(frame: &crate::roots::RootFrame, call_stack: &[CallFrame]) {
    let mut live = Vec::new();
    for entry in call_stack {
        if let CallFrameKind::General(fun) = entry.kind {
            live.push(fun);
        }
        for arg in &entry.args {
            if let CallArgKind::Value(v) | CallArgKind::Data(v) | CallArgKind::Const(v) = arg.kind {
                live.push(v);
            }
        }
    }
    frame.replace_all(&live);
}
