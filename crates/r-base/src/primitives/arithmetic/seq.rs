use super::super::*;
use super::parse_gnu_double;

/// Concatenate vectors exactly as `c()` — same-type fast path, numeric
/// promotion otherwise. Shared by the variadic reduction reshape.
pub fn concat_vectors(heap: &mut Heap, inputs: &[ValueId]) -> Result<ValueId, EvalError> {
    if inputs.len() == 1 {
        return Ok(inputs[0]);
    }
    let all_int = inputs.iter().all(|v| {
        matches!(
            heap.object(*v),
            Some(RObject::Integer(_)) | Some(RObject::Logical(_))
        )
    });
    if all_int {
        let mut out = Vec::new();
        for input in inputs {
            match heap.object(*input) {
                Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
                    out.extend(values.iter().copied());
                }
                _ => {}
            }
        }
        return Ok(heap.alloc(RObject::Integer(out)));
    }
    if inputs
        .iter()
        .any(|v| matches!(heap.object(*v), Some(RObject::Complex(_))))
    {
        let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
        let mut out = Vec::new();
        for input in inputs {
            match heap.object(*input) {
                Some(RObject::Complex(values)) => out.extend(values.iter().copied()),
                Some(RObject::Real(values)) => {
                    for &v in values {
                        if v.is_nan() && v.to_bits() as u32 == r_core::object::NA_REAL_BITS as u32 {
                            out.push(r_core::object::RComplex {
                                r: na_real,
                                i: na_real,
                            });
                        } else {
                            out.push(r_core::object::RComplex { r: v, i: 0.0 });
                        }
                    }
                }
                Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
                    for &v in values {
                        if v == r_core::object::NA_INTEGER {
                            out.push(r_core::object::RComplex {
                                r: na_real,
                                i: na_real,
                            });
                        } else {
                            out.push(r_core::object::RComplex {
                                r: v as f64,
                                i: 0.0,
                            });
                        }
                    }
                }
                _ => {
                    for v in reals_of_value(heap, *input)? {
                        out.push(r_core::object::RComplex { r: v, i: 0.0 });
                    }
                }
            }
        }
        return Ok(heap.alloc(RObject::Complex(out)));
    }
    let mut out = Vec::new();
    for input in inputs {
        out.extend(reals_of_value(heap, *input)?);
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// `x[[i]]` — exact extraction of a single element. Unlike `[`, extraction
/// unboxes list elements (the element itself, not a length-one list) and
/// out-of-range positive indices are errors in GNU, not NA padding.
/// Negative indices count exclusion-invariant positions exactly as GNU's
/// scalar negative subscript — the slice supports positive indices and
/// documents the negative case as future work.
/// The shared droplevels arrangement exactly — unused levels vanish and
/// integer codes compact down, names and class surviving untouched.
pub fn droplevels_impl(heap: &mut Heap, interner: &mut SymbolInterner, x: ValueId) -> EvalResult {
    let levels = match get_attrib(heap, interner, x, "levels") {
        Some(id) => string_vec(heap, interner, id),
        None => return Ok(x),
    };
    let codes: Vec<i32> = match heap.object(x) {
        Some(RObject::Integer(v)) => v.clone(),
        _ => return Ok(x),
    };
    let mut used = vec![false; levels.len()];
    for &c in &codes {
        if c != r_core::object::NA_INTEGER {
            let slot = usize::try_from(c)
                .ok()
                .and_then(|v| v.checked_sub(1))
                .and_then(|i| used.get_mut(i))
                .ok_or(EvalError::TypeError("malformed factor"))?;
            *slot = true;
        }
    }
    let mut remap = vec![0i32; levels.len()];
    let mut next = 1i32;
    let mut kept: Vec<String> = Vec::new();
    for (i, lv) in levels.iter().enumerate() {
        if used[i] {
            remap[i] = next;
            next += 1;
            kept.push(lv.clone());
        }
    }
    // factor(y, exclude=NULL) also creates a trailing NA level when
    // indexing introduced missing codes and the old NA level was unused.
    if codes.contains(&r_core::object::NA_INTEGER)
        && levels.iter().any(|lv| lv == "\0NA")
        && !kept.iter().any(|lv| lv == "\0NA")
    {
        kept.push("\0NA".to_owned());
    }
    // GNU's NA-level recoding exactly — when the kept levels carry an NA
    // entry, missing values code to that level's index exactly as the
    // re-factoring match arranges, rather than remaining bare NA codes.
    let na_level_index: Option<i32> = kept
        .iter()
        .position(|lv| lv == "\0NA")
        .map(|pos| (pos + 1) as i32);
    let new_codes: Vec<i32> = codes
        .iter()
        .map(|&c| {
            if c == r_core::object::NA_INTEGER {
                na_level_index.unwrap_or(c)
            } else {
                remap[(c - 1) as usize]
            }
        })
        .collect();
    let result = heap.alloc(RObject::Integer(new_codes));
    let mut result = result;
    if let Some(names) = get_attrib(heap, interner, x, "names") {
        result = copy_with_attrib(heap, interner, result, "names", names)?;
    }
    let interned: Vec<_> = kept.iter().map(|s| interner.intern_string(s)).collect();
    let levels_obj = heap.alloc(RObject::String(interned));
    result = copy_with_attrib(heap, interner, result, "levels", levels_obj)?;
    if let Some(class) = get_attrib(heap, interner, x, "class") {
        result = copy_with_attrib(heap, interner, result, "class", class)?;
    }
    Ok(result)
}

// In seq.c interpolation is a single C expression, unlike
// seq.default's separate vector multiply and add. The pinned arm64 build
// contracts it to an FMA, including at cancellation near zero.
fn seq_point(x: f64, by: f64, index: usize) -> f64 {
    let i = index as f64;
    if cfg!(any(target_arch = "aarch64", target_feature = "fma")) {
        i.mul_add(by, x)
    } else {
        x + i * by
    }
}

fn scaled_seq_point(start: f64, step: f64, index: usize) -> f64 {
    seq_point(start / 4.0, step / 4.0, index) * 4.0
}

/// seq.int — GNU's three forms relevant here: (from, to, by) stepped
/// sequences and the single-argument form descending to seq_len behavior.
pub fn seq_int_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's seq.int is internally generic on methods for "seq" (not
    // "seq.int"): the first supplied argument probes seq.<class> before
    // the primitive sequence path binds the same promise cells.
    let probe = dispatch_or_eval_probe(heap, interner, "seq", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let bound = bind_formals(
        heap,
        interner,
        probe.promised_args,
        caller_env,
        &["from", "to", "by", "length.out", "along.with"],
    )?;
    let val_len = |heap: &Heap, id: ValueId| -> usize {
        if id == ValueId::NIL || id == ValueId::EMPTY_ENV {
            return 0;
        }
        match heap.object(id) {
            Some(RObject::Nil) => 0,
            Some(RObject::Logical(v)) | Some(RObject::Integer(v)) => v.len(),
            Some(RObject::Real(v)) => v.len(),
            Some(RObject::Complex(v)) => v.len(),
            Some(RObject::String(v)) => v.len(),
            Some(RObject::Raw(v)) => v.len(),
            Some(RObject::List(v)) | Some(RObject::Expression(v)) => v.len(),
            None => 0,
            _ => 1,
        }
    };
    if let Some(by_id) = bound[2]
        && val_len(heap, by_id) != 1
    {
        return Err(EvalError::Condition("'by' must be of length 1".to_string()).into());
    }
    let in_i32 = |v: f64| v.fract() == 0.0 && v >= (i32::MIN + 1) as f64 && v <= i32::MAX as f64;
    let by_given = bound[2].is_some();
    // GNU do_seq selects the length-specified branches before considering
    // the step ratio. A zero step then denotes a constant sequence.
    let length_out = bound[4]
        .map(|v| vector_length(heap, v).unwrap_or_else(|| val_len(heap, v)) as f64)
        .or_else(|| {
            bound[3]
                .filter(|&id| id != ValueId::NIL)
                .map(|v| first_real(heap, v).unwrap_or(f64::NAN))
        });
    if let Some(length) = length_out {
        if !length.is_finite() {
            return Err(EvalError::TypeError("'length.out' must be a finite number").into());
        }
        if length <= -0.5 {
            return Err(EvalError::TypeError("'length.out' must be a non-negative number").into());
        }
        if length.ceil() >= (1u64 << 52) as f64 {
            return Err(EvalError::TypeError("result would be too long a vector").into());
        }
        let n = length.ceil() as usize;
        if n == 0 {
            return Ok(heap.alloc(RObject::Integer(Vec::new())));
        }
        if by_given && bound[0].is_some() && bound[1].is_some() {
            return Err(EvalError::TypeError("too many arguments").into());
        }
        let scalar = |index: usize, default: f64| {
            bound[index].map_or(default, |v| first_real(heap, v).unwrap_or(f64::NAN))
        };
        let start = scalar(0, 1.0);
        let end = scalar(1, 1.0);
        let by = scalar(2, 1.0);
        if !start.is_finite() {
            return Err(EvalError::TypeError("'from' must be a finite number").into());
        }
        if !end.is_finite() {
            return Err(EvalError::TypeError("'to' must be a finite number").into());
        }
        if !by.is_finite() {
            return Err(EvalError::TypeError("'by' must be a finite number").into());
        }
        let intervals = (n - 1) as f64;
        let backward = bound[1].is_some() && bound[0].is_none();
        let first = if backward {
            end - intervals * by
        } else {
            start
        };
        let last = if bound[1].is_some() {
            end
        } else {
            start + intervals * by
        };
        let interpolate = !by_given && bound[0].is_some() && bound[1].is_some();
        let delta = last - first;
        let step = if interpolate && n > 2 {
            if delta.is_finite() {
                delta / intervals
            } else {
                last / intervals - first / intervals
            }
        } else {
            by
        };
        let integer = in_i32(first) && in_i32(last) && in_i32(step);
        // Compute directly in the destination storage. Stepping backward
        // from the supplied endpoint avoids losing a low bit at the end.
        let at = |i: usize| {
            if backward {
                end - (n - 1 - i) as f64 * by
            } else if interpolate && i == 0 {
                first
            } else if interpolate && i == n - 1 {
                last
            } else if interpolate && !delta.is_finite() {
                scaled_seq_point(first, step, i)
            } else if interpolate {
                seq_point(first, step, i)
            } else {
                first + i as f64 * step
            }
        };
        let bytes = if integer {
            size_of::<i32>()
        } else {
            size_of::<f64>()
        };
        heap.check_allocation(n, bytes)?;
        if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / bytes {
            return Err(EvalError::TypeError("allocation is too large").into());
        }
        let result = if integer {
            RObject::Integer((0..n).map(|i| at(i) as i32).collect())
        } else {
            RObject::Real((0..n).map(at).collect())
        };
        return Ok(heap.alloc(result));
    }
    // No explicit length. GNU seq.c computes the interval count once,
    // then evaluates each point by index rather than accumulating steps.
    let scalar = |index: usize, name: &str| -> Result<f64, EvalError> {
        let Some(id) = bound[index] else {
            return Ok(1.0);
        };
        if vector_length(heap, id) != Some(1) {
            return Err(EvalError::Condition(format!(
                "'{name}' must be of length 1"
            )));
        }
        let number = match heap.object(id) {
            Some(RObject::String(v)) => {
                parse_gnu_double(interner.string_text(v[0]).trim()).unwrap_or(f64::NAN)
            }
            Some(RObject::Complex(v)) => v[0].r,
            Some(RObject::Logical(v)) if v[0] == r_core::object::NA_INTEGER => f64::NAN,
            _ => first_real(heap, id).unwrap_or(f64::NAN),
        };
        if index != 2 && !number.is_finite() {
            return Err(EvalError::Condition(format!(
                "'{name}' must be a finite number"
            )));
        }
        Ok(number)
    };
    if let Some(id) = bound[0]
        && bound[1..].iter().all(Option::is_none)
    {
        let len = vector_length(heap, id).unwrap_or_else(|| val_len(heap, id));
        if len == 0 {
            return Ok(heap.alloc(RObject::Integer(Vec::new())));
        }
        let end = if len == 1
            && matches!(
                heap.object(id),
                Some(RObject::Real(_) | RObject::Integer(_))
            ) {
            scalar(0, "from")?
        } else {
            len as f64
        };
        return vectors::seq_colon(heap, 1.0, end);
    }
    let start = scalar(0, "from")?;
    let end = scalar(1, "to")?;
    if !by_given {
        return vectors::seq_colon(heap, start, end);
    }
    let delta = end - start;
    if delta == 0.0
        && end == 0.0
        && let Some(to) = bound[1]
    {
        return Ok(to);
    }
    let by = scalar(2, "by")?;
    if (by == 1.0 && delta > 0.0) || (by == -1.0 && delta < 0.0) {
        return vectors::seq_colon(heap, start, end);
    }
    let steps = if delta.is_finite() {
        delta / by
    } else {
        end / by - start / by
    };
    let first =
        |heap: &mut Heap| bound[0].unwrap_or_else(|| heap.alloc(RObject::Real(vec![start])));
    if !steps.is_finite() {
        if delta == 0.0 && by == 0.0 {
            return Ok(first(heap));
        }
        return Err(EvalError::TypeError("invalid '(to - from)/by'").into());
    }
    if delta.is_finite() && delta.abs() / start.abs().max(end.abs()) < 100.0 * f64::EPSILON {
        return Ok(first(heap));
    }
    const FEPS: f64 = 1e-10;
    let max_steps = if usize::BITS > 32 { 100.0 } else { 1.0 } * f64::from(i32::MAX);
    if steps > max_steps {
        return Err(EvalError::TypeError("'by' argument is much too small").into());
    }
    if steps < -FEPS {
        return Err(EvalError::TypeError("wrong sign in 'by' argument").into());
    }
    let integer = bound[..3]
        .iter()
        .flatten()
        .all(|&id| matches!(heap.object(id), Some(RObject::Integer(_))));
    let last = if integer { steps } else { steps + FEPS } as usize;
    let n = last + 1;
    let size = if integer {
        size_of::<i32>()
    } else {
        size_of::<f64>()
    };
    heap.check_allocation(n, size)?;
    if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / size {
        return Err(EvalError::TypeError("allocation is too large").into());
    }
    if integer {
        let values = (0..n).map(|i| (start + i as f64 * by) as i32).collect();
        return Ok(heap.alloc(RObject::Integer(values)));
    }
    let mut values: Vec<f64> = (0..n)
        .map(|i| {
            if delta.is_finite() {
                start + i as f64 * by
            } else {
                scaled_seq_point(start, by, i)
            }
        })
        .collect();
    if last > 0 && ((by > 0.0 && values[last] > end) || (by < 0.0 && values[last] < end)) {
        values[last] = end;
    }
    Ok(heap.alloc(RObject::Real(values)))
}

// GNU cum.c computes each component first. Only components that end in
// NaN need the second pass to distinguish ordinary NaN from R's NA.
fn cumulative_complex(
    values: &[r_core::object::RComplex],
    product: bool,
) -> Vec<r_core::object::RComplex> {
    use r_core::object::{NA_REAL_BITS, RComplex, is_na_real};

    let mut acc = RComplex {
        r: if product { 1.0 } else { 0.0 },
        i: 0.0,
    };
    let mut out = Vec::with_capacity(values.len());
    for z in values {
        acc = if product {
            RComplex {
                r: z.r * acc.r - z.i * acc.i,
                i: z.r * acc.i + z.i * acc.r,
            }
        } else {
            RComplex {
                r: acc.r + z.r,
                i: acc.i + z.i,
            }
        };
        out.push(acc);
    }
    if acc.r.is_nan() || acc.i.is_nan() {
        let mut missing = None;
        for (z, result) in values.iter().zip(&mut out) {
            if is_na_real(z.r) || is_na_real(z.i) {
                missing = Some(f64::from_bits(NA_REAL_BITS));
            } else if missing.is_none() && (z.r.is_nan() || z.i.is_nan()) {
                missing = Some(f64::NAN);
            }
            if let Some(value) = missing {
                if acc.r.is_nan() {
                    result.r = value;
                }
                if acc.i.is_nan() {
                    result.i = value;
                }
            }
        }
    }
    out
}

pub(in crate::primitives) fn cumsum_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    // GNU's cumulative forms are Math-group internal generics exactly as
    // the elementary unary functions: classed inputs dispatch before the
    // numeric cumulative fallback consumes them.
    if let Some(value) =
        dispatch::group_method(heap, interner, "Math", id, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    if operands[0] == ValueId::NIL || matches!(heap.object(operands[0]), Some(RObject::Nil)) {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    if id == CUMVAR {
        if matches!(heap.object(operands[0]), Some(RObject::Complex(_))) {
            return Err(EvalError::TypeError("'cumvar' not defined for complex numbers").into());
        }
        let input = reals_of_value(heap, operands[0])?;
        let na = f64::from_bits(r_core::object::NA_REAL_BITS);
        let mut sum = 0.0;
        let mut m2 = 0.0;
        let mut missing = false;
        let mut out = Vec::with_capacity(input.len());
        for (i, x) in input.into_iter().enumerate() {
            missing |= x.to_bits() == r_core::object::NA_REAL_BITS;
            let n = i as f64 + 1.0;
            sum += x;
            let variance = if i == 0 || missing {
                na
            } else {
                let delta = n * x - sum;
                m2 += delta * delta / (n * i as f64);
                m2 / i as f64
            };
            out.push(variance);
        }
        let result = heap.alloc(RObject::Real(out));
        return if let Some(names) = get_attrib(heap, interner, operands[0], "names") {
            Ok(copy_with_attrib(heap, interner, result, "names", names)?)
        } else {
            Ok(result)
        };
    }
    let int_input = matches!(
        heap.object(operands[0]),
        Some(RObject::Integer(_)) | Some(RObject::Logical(_))
    );
    if let Some(RObject::Complex(vals)) = heap.object(operands[0]) {
        if id == CUMMIN || id == CUMMAX {
            let name = if id == CUMMIN { "cummin" } else { "cummax" };
            return Err(
                EvalError::Condition(format!("'{name}' not defined for complex numbers")).into(),
            );
        }
        let out = cumulative_complex(vals, id == CUMPROD);
        let result = heap.alloc(RObject::Complex(out));
        // GNU's cumulative attribute rules exactly as do_cum arranges:
        // names ride the accumulated vector while dimensions, class, and
        // every other attribute drop.
        return if let Some(names) = get_attrib(heap, interner, operands[0], "names") {
            Ok(copy_with_attrib(heap, interner, result, "names", names)?)
        } else {
            Ok(result)
        };
    }
    let roots = heap.eval.eval_roots.frame();
    let source = roots.protect(operands[0]);
    let input = if int_input || matches!(heap.object(source), Some(RObject::Real(_))) {
        source
    } else {
        coercion::coerce_double(heap, interner, source, Some(caller_env))?
    };
    // Choose the operation before scanning. Do not build a vector of
    // (value, missing) pairs or round-trip integer extrema through doubles.
    use r_core::object::{NA_INTEGER, NA_REAL_BITS, is_na_real};
    let na = f64::from_bits(NA_REAL_BITS);
    fn scan_real(
        values: &[f64],
        initial: f64,
        arithmetic: bool,
        combine: impl Fn(f64, f64) -> f64,
    ) -> Vec<f64> {
        let mut out = Vec::with_capacity(values.len());
        let mut acc = initial;
        // Keep the dependency chain in input order, but amortize the
        // output capacity check over a block of consecutive values.
        let (blocks, tail) = values.as_chunks::<8>();
        for block in blocks {
            // For extrema each pair can be reduced independently, halving
            // the loop-carried dependency. Keep the rightmost equal value
            // (including signed zero). The missing suffix is repaired below.
            let mut next = [0.; 8];
            if arithmetic {
                next = block.map(|x| {
                    acc = combine(acc, x);
                    acc
                });
            } else {
                for i in (0..8).step_by(2) {
                    let pair = combine(block[i], block[i + 1]);
                    next[i] = combine(acc, block[i]);
                    acc = combine(acc, pair);
                    next[i + 1] = acc;
                }
            }
            out.extend_from_slice(&next);
        }
        for &x in tail {
            acc = combine(acc, x);
            out.push(acc);
        }
        // For sums and products, any input NaN reaches the final
        // accumulator. Extrema can lose a NaN at the next comparison.
        if (if arithmetic {
            acc.is_nan()
        } else {
            super::numeric::contains_nan(values)
        }) && let Some(i) = values.iter().position(|x| x.is_nan())
        {
            let mut missing = values[i];
            for (slot, &v) in out[i..].iter_mut().zip(&values[i..]) {
                if is_na_real(v) {
                    missing = f64::from_bits(NA_REAL_BITS);
                }
                *slot = missing;
            }
        }
        out
    }
    let output = match heap.object(input) {
        Some(RObject::Real(values)) => {
            heap.check_allocation(values.len(), size_of::<f64>())?;
            RObject::Real(match id {
                CUMSUM => scan_real(values, 0.0, true, |a, b| a + b),
                CUMPROD => scan_real(values, 1.0, true, |a, b| a * b),
                CUMMIN => scan_real(
                    values,
                    f64::INFINITY,
                    false,
                    |a, b| if a < b { a } else { b },
                ),
                _ => scan_real(
                    values,
                    f64::NEG_INFINITY,
                    false,
                    |a, b| if a > b { a } else { b },
                ),
            })
        }
        Some(RObject::Integer(values) | RObject::Logical(values)) if id == CUMPROD => {
            heap.check_allocation(values.len(), size_of::<f64>())?;
            let mut product = 1.0;
            let mut out = Vec::with_capacity(values.len());
            for &x in values {
                if x == NA_INTEGER {
                    out.resize(values.len(), na);
                    break;
                }
                product *= f64::from(x);
                out.push(product);
            }
            RObject::Real(out)
        }
        Some(RObject::Integer(values) | RObject::Logical(values)) => {
            heap.check_allocation(values.len(), size_of::<i32>())?;
            let mut out = Vec::with_capacity(values.len());
            let mut acc: i32 = 0;
            let mut overflow = false;
            for (i, &x) in values.iter().enumerate() {
                if x == NA_INTEGER {
                    break;
                }
                acc = match id {
                    CUMSUM => {
                        let Some(sum) = acc.checked_add(x).filter(|&v| v != NA_INTEGER) else {
                            overflow = true;
                            break;
                        };
                        sum
                    }
                    _ if i == 0 => x,
                    CUMMIN => acc.min(x),
                    _ => acc.max(x),
                };
                out.push(acc);
            }
            out.resize(values.len(), NA_INTEGER);
            if overflow {
                signal_warning(
                    heap,
                    interner,
                    "integer overflow in 'cumsum'; use 'cumsum(as.numeric(.))'",
                    caller_env,
                )?;
            }
            RObject::Integer(out)
        }
        _ => return Err(EvalError::TypeError("cumulative requires numeric").into()),
    };
    let result = roots.protect(heap.alloc(output));
    if let Some(names) = get_attrib(heap, interner, source, "names") {
        arithmetic::install_attribute_in_place(heap, interner, result, "names", names);
    }
    Ok(result)
}

pub(in crate::primitives) fn diff_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if let Some(result) = try_method_dispatch(heap, interner, "diff", args, caller_env)? {
        return Ok(result);
    }
    // GNU's diff(x, lag, differences): successive lagged differences
    // with unique-prefix partial matching exactly as matchArgs.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let arg_of = |name: &str, position: usize| -> Option<ValueId> {
        named
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v)
            .or_else(|| {
                let partials: Vec<ValueId> = named
                    .iter()
                    .filter(|(n, _)| !n.is_empty() && name.starts_with(n.as_str()))
                    .map(|(_, v)| *v)
                    .collect();
                if partials.len() == 1 {
                    Some(partials[0])
                } else {
                    None
                }
            })
            .or_else(|| positional.get(position).copied())
    };
    let x_value = arg_of("x", 0).ok_or(EvalError::TypeError("diff requires an input vector"))?;
    // GNU's integer path exactly — integer and logical inputs
    // difference as integers, logicals coercing through
    // their integer coding exactly as the arithmetic arrangement.
    let integer_input: Option<Vec<i32>> = match heap.object(x_value) {
        Some(RObject::Integer(vals)) => Some(vals.clone()),
        Some(RObject::Logical(vals)) => Some(vals.clone()),
        _ => None,
    };
    if let Some(mut xs_int) = integer_input {
        let lag = match arg_of("lag", 1) {
            Some(v) => first_real(heap, v).map_err(RSignal::from)? as usize,
            None => 1,
        }
        .max(1);
        let differences = match arg_of("differences", 2) {
            Some(v) => first_real(heap, v).map_err(RSignal::from)? as usize,
            None => 1,
        };
        for _ in 0..differences {
            if xs_int.len() <= lag {
                xs_int.clear();
                break;
            }
            xs_int = xs_int[lag..]
                .iter()
                .zip(xs_int[..xs_int.len() - lag].iter())
                .map(|(a, b)| {
                    // GNU's overflow rule exactly — the checked
                    // subtraction yielding NA exactly as the integer
                    // arithmetic overflow arrangement.
                    if *a == r_core::object::NA_INTEGER || *b == r_core::object::NA_INTEGER {
                        r_core::object::NA_INTEGER
                    } else {
                        a.checked_sub(*b).unwrap_or(r_core::object::NA_INTEGER)
                    }
                })
                .collect();
        }
        return Ok(heap.alloc(RObject::Integer(xs_int)));
    }
    let mut xs = reals_of_value(heap, x_value).map_err(RSignal::from)?;
    let lag = match arg_of("lag", 1) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)? as usize,
        None => 1,
    }
    .max(1);
    let differences = match arg_of("differences", 2) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)? as usize,
        None => 1,
    };
    for _ in 0..differences {
        if xs.len() <= lag {
            xs.clear();
            break;
        }
        xs = xs[lag..]
            .iter()
            .zip(xs[..xs.len() - lag].iter())
            .map(|(a, b)| a - b)
            .collect();
    }
    Ok(heap.alloc(RObject::Real(xs)))
}
