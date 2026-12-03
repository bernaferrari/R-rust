//! Sampling internals used by the bundled GNU R sample() and sample.int() wrappers.

use std::collections::{HashMap, HashSet};

use super::*;

pub(super) fn sample(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    env: ValueId,
    use_hash: bool,
) -> EvalResult {
    let values = eval_args(heap, interner, args, env, if use_hash { 2 } else { 4 })?;
    let n_arg = values[0];
    let size_arg = values[1];
    let invalid_size = || EvalError::TypeError("invalid 'size' argument");
    let invalid_n = || EvalError::TypeError("invalid first argument");
    if vector_length(heap, size_arg) != Some(1) {
        return Err(invalid_size().into());
    }

    let (replace, probability) = if use_hash {
        (false, ValueId::NIL)
    } else {
        let invalid_replace = || EvalError::TypeError("invalid 'replace' argument");
        if vector_length(heap, values[2]) != Some(1) {
            return Err(invalid_replace().into());
        }
        let logical = coerce_logical(heap, interner, values[2]).map_err(|_| invalid_replace())?;
        let replace = match first_as_logical(heap, logical) {
            Some(value) if value != r_core::object::NA_INTEGER => value != 0,
            _ => return Err(invalid_replace().into()),
        };
        (replace, values[3])
    };
    let weighted =
        probability != ValueId::NIL && !matches!(heap.object(probability), Some(RObject::Nil));
    let read = |value| match heap.object(value) {
        Some(RObject::String(text)) => text
            .first()
            .and_then(|&id| parse_gnu_double(interner.string_text(id))),
        Some(RObject::Logical(bits)) if bits.first() == Some(&r_core::object::NA_INTEGER) => None,
        _ => r_core::prim::first_real(heap, value).ok(),
    };
    let mut n = read(n_arg).unwrap_or(f64::NAN);
    let mut size = read(size_arg).unwrap_or(f64::NAN);
    if weighted || use_hash {
        size = r_integer(size);
        if weighted {
            n = r_integer(n);
        }
    } else {
        match heap.object(size_arg) {
            Some(RObject::Integer(_)) if size.is_nan() => {
                return Err(EvalError::TypeError("vector size cannot be NA").into());
            }
            Some(RObject::Real(_) | RObject::String(_)) if size.is_nan() => {
                return Err(EvalError::TypeError("vector size cannot be NA/NaN").into());
            }
            Some(RObject::Real(_) | RObject::String(_)) if size.is_infinite() => {
                return Err(EvalError::TypeError("vector size cannot be infinite").into());
            }
            Some(RObject::Real(_) | RObject::String(_) | RObject::Integer(_)) => {
                if size > 4_503_599_627_370_496.0 {
                    return Err(EvalError::TypeError("vector size specified is too large").into());
                }
                size = size.trunc();
            }
            _ => size = f64::NAN,
        }
    }
    if (use_hash && vector_length(heap, n_arg) != Some(1))
        || !n.is_finite()
        || !(0.0..=4.5e15).contains(&n)
        || (n == 0.0 && size > 0.0)
    {
        return Err(invalid_n().into());
    }
    if !size.is_finite() || size < 0.0 {
        return Err(invalid_size().into());
    }
    if use_hash && size > n / 2.0 {
        return Err(EvalError::TypeError("This algorithm is for size <= n/2").into());
    }
    if !replace && size > n {
        return Err(EvalError::TypeError(
            "cannot take a sample larger than the population when 'replace = FALSE'",
        )
        .into());
    }
    let long = n > f64::from(i32::MAX) || size > f64::from(i32::MAX);
    let size = usize::try_from(size as u64)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(
        size,
        if long {
            size_of::<f64>()
        } else {
            size_of::<i32>()
        },
    )?;

    import_random_seed(heap, interner, env)?;
    let result = if weighted {
        let probability = coerce_real(heap, interner, probability)?;
        let Some(RObject::Real(probability)) = heap.object(probability) else {
            return Err(EvalError::TypeError("invalid probability vector").into());
        };
        if probability.len() != n as usize {
            return Err(EvalError::TypeError("incorrect number of probabilities").into());
        }
        let probability = probability.clone();
        let indices = weighted_sample_indices_pure(heap, &probability, size, replace)?;
        RObject::Integer(indices.into_iter().map(|index| index as i32 + 1).collect())
    } else {
        let indices = uniform_indices(heap, n, size, replace, use_hash, long)?;
        if long {
            RObject::Real(
                indices
                    .into_iter()
                    .map(|index| index as f64 + 1.0)
                    .collect(),
            )
        } else {
            RObject::Integer(indices.into_iter().map(|index| index as i32 + 1).collect())
        }
    };
    sync_random_seed(heap, interner, env);
    Ok(heap.alloc(result))
}

fn r_integer(value: f64) -> f64 {
    let value = value.trunc();
    if value > f64::from(i32::MIN) && value <= f64::from(i32::MAX) {
        value
    } else {
        f64::NAN
    }
}

fn uniform_indices(
    heap: &mut Heap,
    n: f64,
    size: usize,
    replace: bool,
    use_hash: bool,
    long: bool,
) -> Result<Vec<u64>, EvalError> {
    let mut output = Vec::new();
    let too_large = |_| EvalError::TypeError("allocation is too large");
    heap.check_allocation(size, size_of::<u64>())?;
    output.try_reserve_exact(size).map_err(too_large)?;
    if use_hash {
        let mut seen = HashSet::new();
        heap.check_allocation(size, 2 * size_of::<u64>())?;
        seen.try_reserve(size).map_err(too_large)?;
        for _ in 0..size {
            let mut value = 0;
            for _ in 0..100 {
                value = r_core::rng::unif_index(heap, n) as u64;
                if seen.insert(value) {
                    break;
                }
            }
            output.push(value);
        }
    } else if replace || (!long && size < 2) {
        let n = if long { n } else { n.trunc() };
        output.extend((0..size).map(|_| r_core::rng::unif_index(heap, n) as u64));
    } else if !long && size as f64 >= n / 8.0 {
        let mut remaining = n as u32;
        heap.check_allocation(remaining as usize, size_of::<u32>())?;
        let mut pool = Vec::new();
        pool.try_reserve_exact(remaining as usize)
            .map_err(too_large)?;
        pool.extend(0..remaining);
        for _ in 0..size {
            let index = r_core::rng::unif_index(heap, f64::from(remaining)) as usize;
            output.push(u64::from(pool[index]));
            remaining -= 1;
            pool[index] = pool[remaining as usize];
        }
    } else {
        // Copy-out Fisher-Yates with an implicit identity pool. Only moved
        // positions need storage, so a small draw never allocates 1:n.
        let mut moved = HashMap::new();
        heap.check_allocation(size, 3 * size_of::<u64>())?;
        moved.try_reserve(size).map_err(too_large)?;
        let mut remaining = n as u64;
        for _ in 0..size {
            let index = r_core::rng::unif_index(heap, remaining as f64) as u64;
            output.push(moved.remove(&index).unwrap_or(index));
            remaining -= 1;
            if index != remaining {
                let tail = moved.remove(&remaining).unwrap_or(remaining);
                moved.insert(index, tail);
            }
        }
    }
    Ok(output)
}
