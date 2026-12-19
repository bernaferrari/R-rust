//! Interactive readline, time/memory/debug runtime controls, and MRG32k3a RNG streams.

use super::super::*;

pub(in crate::primitives) fn readline_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, args, caller_env, 1)?;
    let Some(RObject::String(vals)) = heap.object(ops[0]) else {
        return Err(EvalError::Condition("invalid 'prompt' argument".to_string()).into());
    };
    if vals.len() != 1 {
        return Err(EvalError::Condition("invalid 'prompt' argument".to_string()).into());
    }
    let empty = interner.intern_string("");
    Ok(heap.alloc(RObject::String(vec![empty])))
}

fn parse_nonneg_double_arg(heap: &Heap, val: ValueId) -> Option<f64> {
    match heap.object(val) {
        Some(RObject::Real(v)) if v.len() == 1 && !v[0].is_nan() && v[0] >= 0.0 => Some(v[0]),
        Some(RObject::Integer(v))
            if v.len() == 1 && v[0] != r_core::object::NA_INTEGER && v[0] >= 0 =>
        {
            Some(f64::from(v[0]))
        }
        _ => None,
    }
}

pub(in crate::primitives) fn set_time_limit_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    arity: usize,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, arity)?;
    for &arg in &operands[..2] {
        if parse_nonneg_double_arg(heap, arg).is_none() {
            return Err(EvalError::Condition("invalid time limit".to_string()).into());
        }
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(in crate::primitives) fn mem_max_size_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    is_nsize: bool,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let Some(requested) = parse_nonneg_double_arg(heap, operands[0]) else {
        return Err(EvalError::Condition("invalid memory limit".to_string()).into());
    };
    let slot = if is_nsize {
        &mut heap.eval.mem_max_nsize
    } else {
        &mut heap.eval.mem_max_vsize
    };
    let previous = slot.unwrap_or(f64::INFINITY);
    if requested > 0.0 {
        *slot = if requested.is_infinite() {
            None
        } else {
            Some(requested)
        };
    }
    Ok(heap.alloc(RObject::Real(vec![previous])))
}

pub(in crate::primitives) fn debug_on_off_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let prev = !heap.eval.debugging_disabled;
    if operands[0] != ValueId::NIL && !matches!(heap.object(operands[0]), Some(RObject::Nil)) {
        let flag = r_core::prim::scalar_as_logical(heap, interner, operands[0]);
        if flag == r_core::object::NA_INTEGER {
            return Err(EvalError::Condition("invalid 'on' argument".to_string()).into());
        }
        heap.eval.debugging_disabled = flag == 0;
    }
    Ok(heap.alloc(RObject::Logical(vec![i32::from(prev)])))
}

/// Exact L'Ecuyer (2002) MRG32k3a stream/substream jump in `u128` modular
/// arithmetic, matching GNU R `parallel::nextRNGStream` (`2^127` steps) and
/// `parallel::nextRNGSubStream` (`2^76` steps) bit-for-bit.
fn lecuyer_mat_mul(a: [[u128; 3]; 3], b: [[u128; 3]; 3], m: u128) -> [[u128; 3]; 3] {
    let mut out = [[0u128; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let mut sum = 0u128;
            for k in 0..3 {
                sum = (sum + (a[i][k] * b[k][j]) % m) % m;
            }
            out[i][j] = sum;
        }
    }
    out
}

fn lecuyer_mat_pow2(mut base: [[u128; 3]; 3], log2_exp: u32, m: u128) -> [[u128; 3]; 3] {
    for _ in 0..log2_exp {
        base = lecuyer_mat_mul(base, base, m);
    }
    base
}

fn lecuyer_mat_vec(a: [[u128; 3]; 3], v: [u128; 3], m: u128) -> [u128; 3] {
    let mut out = [0u128; 3];
    for i in 0..3 {
        out[i] = ((a[i][0] * v[0]) % m + (a[i][1] * v[1]) % m + (a[i][2] * v[2]) % m) % m;
    }
    out
}

pub(in crate::primitives) fn next_rng_stream_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    const M1: u128 = 4_294_967_087;
    const M2: u128 = 4_294_944_443;
    const A1: [[u128; 3]; 3] = [[0, 1, 0], [0, 0, 1], [M1 - 810_728, 1_403_580, 0]];
    const A2: [[u128; 3]; 3] = [[0, 1, 0], [0, 0, 1], [M2 - 1_370_589, 0, 527_612]];

    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let seed = match heap.object(operands[0]) {
        Some(RObject::Integer(vals)) => vals.clone(),
        Some(RObject::Real(vals)) => vals.iter().map(|&x| x as i32).collect(),
        _ => return Err(EvalError::Condition("invalid value of 'seed'".to_string()).into()),
    };
    if seed.len() != 7 || seed[0].rem_euclid(100) != 7 {
        return Err(EvalError::Condition("invalid value of 'seed'".to_string()).into());
    }
    let substream = r_core::prim::scalar_as_logical(heap, interner, operands[1]) > 0;
    let log2_steps = if substream { 76 } else { 127 };

    let m1 = lecuyer_mat_pow2(A1, log2_steps, M1);
    let m2 = lecuyer_mat_pow2(A2, log2_steps, M2);
    let s1 = [
        seed[1] as u32 as u128,
        seed[2] as u32 as u128,
        seed[3] as u32 as u128,
    ];
    let s2 = [
        seed[4] as u32 as u128,
        seed[5] as u32 as u128,
        seed[6] as u32 as u128,
    ];
    let n1 = lecuyer_mat_vec(m1, s1, M1);
    let n2 = lecuyer_mat_vec(m2, s2, M2);
    let out = vec![
        seed[0],
        n1[0] as u32 as i32,
        n1[1] as u32 as i32,
        n1[2] as u32 as i32,
        n2[0] as u32 as i32,
        n2[1] as u32 as i32,
        n2[2] as u32 as i32,
    ];
    Ok(heap.alloc(RObject::Integer(out)))
}
