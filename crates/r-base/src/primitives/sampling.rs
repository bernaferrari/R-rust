//! Sampling internals used by the bundled GNU R sample() and sample.int() wrappers.

use std::collections::{HashMap, HashSet};

use super::*;

fn seed_type_name(object: Option<&RObject>) -> &'static str {
    match object {
        Some(RObject::Nil) | None => "NULL",
        Some(RObject::Logical(_)) => "logical",
        Some(RObject::Integer(_)) => "integer",
        Some(RObject::Real(_)) => "double",
        Some(RObject::Complex(_)) => "complex",
        Some(RObject::String(_)) => "character",
        Some(RObject::Raw(_)) => "raw",
        Some(RObject::List(_)) => "list",
        Some(RObject::Expression(_)) => "expression",
        Some(RObject::Closure { .. }) => "closure",
        Some(RObject::Environment { .. }) => "environment",
        Some(RObject::Symbol { .. }) => "symbol",
        Some(RObject::Pairlist { .. }) => "pairlist",
        Some(RObject::Language { .. }) => "language",
        Some(RObject::Promise { .. }) => "promise",
        _ => "unknown",
    }
}

fn invalid_seed_warning(
    heap: &Heap,
    interner: &mut SymbolInterner,
) -> Option<String> {
    let (global, sym) = r_core::rng::seed_binding(heap, interner)?;
    let binding = r_core::env::lookup_in_frame(heap, global, sym)?;
    let object = heap.object(binding.value);
    let Some(RObject::Integer(values)) = object else {
        return Some(format!(
            "'.Random.seed' is not an integer vector but of type '{}', so ignored",
            seed_type_name(object)
        ));
    };
    let kinds = values.first().copied().unwrap_or(r_core::object::NA_INTEGER);
    if kinds == r_core::object::NA_INTEGER || kinds < 0 {
        return Some("'.Random.seed[1]' is not a valid integer, so ignored".to_string());
    }
    let generator = kinds.rem_euclid(100);
    let normal = (kinds / 100).rem_euclid(100);
    let sample_kind = (kinds / 10000).rem_euclid(10);
    let binom_kind = (kinds / 100000).rem_euclid(10);
    if normal > 5 || sample_kind > 1 || binom_kind > 1 {
        return Some(
            "'.Random.seed[1]' is not a valid Normal | Sample | Binom type, so ignored"
                .to_string(),
        );
    }
    // A length-one header is GNU's reseed-on-first-use form. Accept every
    // valid GNU generator ordinal there even when this runtime's full lattice
    // importer supports only Wichmann-Hill and Mersenne-Twister; no lattice
    // is read before the later PutRNGstate replaces the header.
    if values.len() == 1 && matches!(generator, 0..=7) {
        return None;
    }
    // This runtime implements Wichmann-Hill and Mersenne-Twister full state
    // lattices. Other legacy ordinals are GNU-valid but cannot round-trip
    // here, so treat their full lattices as corrupt rather than refusing the
    // otherwise valid sample call.
    if !matches!(generator, 0 | 3) {
        return Some("'.Random.seed[1]' is not a valid RNG kind so ignored".to_string());
    }
    None
}

/// GetRNGstate's position inside GNU do_sample: scalar size/replace shape
/// validates first, then the workspace seed imports before population, size,
/// probability, or draw validation. Corrupt seed headers consequently repair
/// and write a valid lattice even when the sample call subsequently errors.
fn import_sample_rng_state(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
) -> Result<(), RSignal> {
    if let Some(message) = invalid_seed_warning(heap, interner) {
        // GNU signals this warning before the invalid-header fallback runs;
        // warn>=2 therefore escapes before any state repair, while a muffled
        // or deferred warning still reaches Randomize/PutRNGstate below.
        signal_warning(heap, interner, &message, env)?;
        // Randomize is clock-dependent in GNU. The portable runtime uses its
        // deterministic uninitialized Mersenne lattice instead; structurally
        // the same full-length valid .Random.seed is written before sampling
        // validation continues.
        heap.rng = r_core::rng::PureRng::default();
        r_core::rng::sync_random_seed(heap, interner);
        return Ok(());
    }
    import_random_seed(heap, interner, env)
}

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
    import_sample_rng_state(heap, interner, env)?;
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
