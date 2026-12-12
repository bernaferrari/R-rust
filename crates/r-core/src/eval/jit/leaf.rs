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
    let Some(op) = load_op(heap, names, source) else {
        return Ok(None);
    };
    let mut words = vec![crate::gnuser::GNU_BC_VERSION, op];
    if op == 16 || op == 20 {
        words.push(0);
    }
    words.push(1);
    let mut positions = vec![0; words.len()];
    positions[0] = NA_INTEGER;
    finish(heap, names, words, positions, vec![source], None).map(Some)
}

pub(super) fn load_op(heap: &Heap, names: &SymbolInterner, source: ValueId) -> Option<i32> {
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
                return None;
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
        _ => return None,
    };
    Some(op)
}

pub(super) fn finish(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    words: Vec<i32>,
    positions: Vec<i32>,
    mut constants: Vec<ValueId>,
    srcref_index: Option<i32>,
) -> Result<ValueId, EvalError> {
    let roots = heap.eval.eval_roots.frame();
    for &value in &constants {
        roots.protect(value);
    }
    let refs = srcref_index.map(|index| {
        let mut refs = vec![index; words.len()];
        refs[0] = NA_INTEGER;
        refs
    });
    for (class_name, values) in [
        ("expressionsIndex", Some(positions)),
        ("srcrefsIndex", refs),
    ] {
        let Some(values) = values else { continue };
        let indices = roots.protect(heap.alloc(RObject::Integer(values)));
        let class =
            roots.protect(heap.alloc(RObject::String(vec![names.intern_string(class_name)])));
        let index = roots.protect(crate::prim::copy_with_attrib(
            heap, names, indices, "class", class,
        )?);
        constants.push(index);
    }
    let chunk = BytecodeChunk {
        code: words.into_iter().flat_map(i32::to_le_bytes).collect(),
        constants,
    };
    let code = roots.protect(heap.alloc(RObject::Bytecode(Rc::new(chunk))));
    heap.register_pool(code)
        .ok_or(EvalError::TypeError("cannot register compiler constants"))?;
    Ok(code)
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
