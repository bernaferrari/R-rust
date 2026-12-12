//! GNU bytecode for self-evaluating constants and ordinary variable lookups.
//! These plans require no search-path assumptions or operator specialization.
use super::{EvalError, EvalResult, Heap, RObject, SymbolInterner, ValueId, execute, imported};
use crate::object::{BytecodeChunk, NA_INTEGER};
use std::rc::Rc;

pub fn compile_leaf(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    source: ValueId,
) -> Result<Option<ValueId>, EvalError> {
    // The first constant is always the original expression. Dedicated
    // singletons have no pool operand, GETVAR/LDCONST use index zero.
    let op = match heap.object(source) {
        _ if source == ValueId::NIL => 17,
        Some(RObject::Symbol { name, .. }) => {
            let label = names.symbol_name(*name);
            if label == "..."
                || label
                    .strip_prefix("..")
                    .is_some_and(|suffix| suffix.parse::<u32>().is_ok())
            {
                return Ok(None);
            }
            20
        }
        Some(RObject::Logical(values))
            if values.len() == 1
                && heap.get(source).is_some_and(|s| s.attrib == ValueId::NIL)
                && matches!(values[0], 0 | 1) =>
        {
            if values[0] == 1 {
                18
            } else {
                19
            }
        }
        Some(
            RObject::Logical(_)
            | RObject::Integer(_)
            | RObject::Real(_)
            | RObject::Complex(_)
            | RObject::String(_)
            | RObject::Raw(_),
        ) => 16,
        _ => return Ok(None),
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(source);
    let mut words = vec![crate::gnuser::GNU_BC_VERSION, op];
    if op == 16 || op == 20 {
        words.push(0);
    }
    words.push(1);
    let mut positions = vec![0; words.len()];
    positions[0] = NA_INTEGER;
    let indices = roots.protect(heap.alloc(RObject::Integer(positions)));
    let class = roots.protect(heap.alloc(RObject::String(vec![
        names.intern_string("expressionsIndex"),
    ])));
    let index = roots.protect(crate::prim::copy_with_attrib(
        heap, names, indices, "class", class,
    )?);
    let chunk = BytecodeChunk {
        code: words.into_iter().flat_map(i32::to_le_bytes).collect(),
        constants: vec![source, index],
    };
    let code = roots.protect(heap.alloc(RObject::Bytecode(Rc::new(chunk))));
    heap.register_pool(code)
        .ok_or(EvalError::TypeError("cannot register compiler constants"))?;
    Ok(Some(code))
}

/// Evaluate a standalone code object without interpreting a pool symbol as
/// a variable when the instruction actually loads a literal.
pub fn eval_bytecode(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    code: ValueId,
    env: ValueId,
) -> EvalResult {
    let Some(RObject::Bytecode(chunk)) = heap.object(code) else {
        return Err(EvalError::TypeError("expected bytecode").into());
    };
    let source = *chunk
        .constants
        .first()
        .ok_or(EvalError::TypeError("invalid byte code constant"))?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(code);
    roots.protect(env);
    if !heap.eval.jit.disable_bytecode
        && let Some(plan) = imported::lower(heap, code, source)
    {
        return execute(&plan, heap, names, env);
    }
    crate::eval::eval(heap, names, source, env)
}
