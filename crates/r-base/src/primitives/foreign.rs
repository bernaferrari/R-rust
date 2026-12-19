use super::*;

mod ar;
mod input;
mod linpack;
pub(super) mod random;
mod registration;
pub(super) mod stats_sim;
pub(super) use ar::{acf, ar2ma, burg};
mod runmed;
pub(super) use runmed::runmed;
mod series;
pub(super) use series::{intgrt_vec, pp_sum};
mod distance;
pub(super) use distance::cdist;
pub(super) mod nnet;

// asLogical reads only the first element, including for long alpha vectors.
fn alpha_flag(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<bool> {
    match heap.object(value)? {
        RObject::Logical(v) | RObject::Integer(v) => {
            v.first().filter(|&&x| x != i32::MIN).map(|&x| x != 0)
        }
        RObject::Real(v) => v.first().filter(|x| !x.is_nan()).map(|&x| x != 0.0),
        RObject::Complex(v) => v
            .first()
            .filter(|z| !z.r.is_nan() && !z.i.is_nan())
            .map(|z| z.r != 0.0 || z.i != 0.0),
        RObject::Raw(v) => v.first().map(|&x| x != 0),
        RObject::String(v) => match interner.string_text(*v.first()?) {
            "TRUE" | "True" | "true" | "T" => Some(true),
            "FALSE" | "False" | "false" | "F" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// grDevices/src/colors.c: hcl. Preserve all four independently
/// recycled channels across coercion warnings and their handlers.
pub(super) fn hcl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let &[h, c, l, alpha, fixup] = values else {
        return Err(incorrect_foreign_count("hcl", values.len(), 5));
    };
    let roots = heap.eval.eval_roots.frame();
    let mut channels = [h, c, l, alpha];
    let present = if alpha == ValueId::NIL { 3 } else { 4 };
    for id in &mut channels[..present] {
        let input = r_core::prim::materialize_operand(heap, *id)?;
        if !matches!(heap.object(input), Some(RObject::Real(_))) {
            heap.check_allocation(vector_length(heap, input).unwrap_or(0), size_of::<f64>())?;
            *id = roots.protect(coercion::coerce_double(
                heap,
                interner,
                input,
                Some(caller_env),
            )?);
        }
    }
    let flag = r_core::prim::materialize_operand(heap, fixup)?;
    // asLogical(NA) is nonzero in the C fixup test.
    let fixup = alpha_flag(heap, interner, flag).unwrap_or(true);
    let [hs, cs, ls, alphas] = channels.map(|id| match heap.object(id) {
        Some(RObject::Real(v)) => v.as_slice(),
        _ => &[][..],
    });
    let lengths = [hs.len(), cs.len(), ls.len(), alphas.len()];
    let n = if lengths[..present].contains(&0) {
        0
    } else {
        lengths.into_iter().max().unwrap_or(0)
    };
    heap.check_allocation(n, size_of::<r_core::intern::InternedStr>())?;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let a = (alpha != ValueId::NIL).then(|| alphas[i % alphas.len()]);
        let color = r_graphics::hcl_color(
            hs[i % hs.len()],
            cs[i % cs.len()],
            ls[i % ls.len()],
            a,
            fixup,
        )?;
        out.push(interner.intern_string(color.as_deref().unwrap_or("\0NA")));
    }
    Ok(heap.alloc(RObject::String(out)))
}

/// grDevices/src/colors.c: col2rgb. The R wrapper handles factors and the
/// exact string "0" before the native integer coercion and palette lookup.
pub(super) fn col2rgb(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let &[input, alpha] = values else {
        return Err(incorrect_foreign_count("col2rgb", values.len(), 2));
    };
    let roots = heap.eval.eval_roots.frame();
    let alpha = roots.protect(r_core::prim::materialize_operand(heap, alpha)?);
    let alpha =
        alpha_flag(heap, interner, alpha).ok_or(EvalError::TypeError("invalid 'alpha' value"))?;
    let x = roots.protect(r_core::prim::materialize_operand(heap, input)?);
    let n = vector_length(heap, x).unwrap_or(0);
    let colors = match heap.object(x) {
        Some(RObject::Integer(_) | RObject::String(_)) => x,
        Some(RObject::Real(_)) => {
            heap.check_allocation(n, size_of::<i32>())?;
            roots.protect(coercion::coerce_integer(heap, interner, x, caller_env)?)
        }
        _ => {
            heap.check_allocation(n, size_of::<r_core::intern::InternedStr>())?;
            roots.protect(coercion::coerce_character_storage(heap, interner, x)?)
        }
    };
    let columns = vector_length(heap, colors).unwrap_or(0);
    let names = if columns == 0 {
        ValueId::NIL
    } else {
        roots.protect(attributes::raw_names(heap, interner, x)?)
    };
    let rows = 3 + usize::from(alpha);
    let large = EvalError::TypeError("allocation is too large");
    let width = i32::try_from(columns).map_err(|_| large.clone())?;
    let count = columns.checked_mul(rows).ok_or_else(|| large.clone())?;
    heap.check_allocation(count, size_of::<i32>())?;
    let mut cells = Vec::new();
    cells.try_reserve_exact(count).map_err(|_| large)?;
    for i in 0..columns {
        if i % 4096 == 0 {
            heap.check_numerical_limits()?;
        }
        let rgba = r_graphics::color_channels(heap, interner, colors, i)?;
        cells.extend_from_slice(&rgba[..rows]);
    }
    let result = roots.protect(heap.alloc(RObject::Integer(cells)));
    let dim = roots.protect(heap.alloc(RObject::Integer(vec![rows as i32, width])));
    let labels = ["red", "green", "blue", "alpha"][..rows]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let labels = roots.protect(heap.alloc(RObject::String(labels)));
    let dimnames = roots.protect(heap.alloc(RObject::List(vec![labels, names])));
    arithmetic::install_attribute_in_place(heap, interner, result, "dim", dim);
    arithmetic::install_attribute_in_place(heap, interner, result, "dimnames", dimnames);
    Ok(result)
}

fn value_pairlist(heap: &mut Heap, values: &[ValueId]) -> ValueId {
    let mut out = ValueId::NIL;
    for value in values.iter().rev() {
        out = heap.alloc(RObject::Pairlist {
            car: *value,
            cdr: out,
            tag: ValueId::NIL,
        });
    }
    out
}

pub(super) fn raw_args_tagged(heap: &Heap, mut args: ValueId) -> Vec<(ValueId, ValueId)> {
    let mut out = Vec::new();
    for _ in 0..100_000 {
        match heap.object(args) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                out.push((*car, *tag));
                if *cdr == ValueId::NIL {
                    break;
                }
                args = *cdr;
            }
            _ => break,
        }
    }
    out
}

pub(super) fn pairlist_tag_text(heap: &Heap, interner: &SymbolInterner, tag: ValueId) -> String {
    match heap.object(tag) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        Some(RObject::String(values)) => values
            .first()
            .map(|v| interner.string_text(*v).to_string())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn stl_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "stl";
    if values.len() != 17 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 17));
    }
    // Pinned stl.c's actual ABI is one double series, thirteen integer
    // control scalars, and three double output vectors. The registration
    // metadata has no parameterTypes, so reject every other shape before
    // numerical invocation rather than projecting caller memory unsafely.
    let x = foreign_real_arg(heap, values, 0, SYMBOL)?;
    let n = foreign_dimension(heap, values, 1, SYMBOL, 1)?;
    require_foreign_length(SYMBOL, 0, x.len(), n)?;
    let scalar = |index: usize| foreign_scalar_integer(heap, values, index, SYMBOL);
    let np = scalar(2)?.max(0) as usize;
    let ns = scalar(3)?.max(0) as usize;
    let nt = scalar(4)?.max(0) as usize;
    let nl = scalar(5)?.max(0) as usize;
    let isdeg = scalar(6)?;
    let itdeg = scalar(7)?;
    let ildeg = scalar(8)?;
    for index in [9, 10, 11] {
        if scalar(index)? < 1 {
            return Err(EvalError::Condition(format!(
                "stl argument {} dimension must be at least 1",
                index + 1
            ))
            .into());
        }
    }
    let nsjump = scalar(9)? as usize;
    let ntjump = scalar(10)? as usize;
    let nljump = scalar(11)? as usize;
    let ni = foreign_dimension(heap, values, 12, SYMBOL, 0)?;
    let no = foreign_dimension(heap, values, 13, SYMBOL, 0)?;
    let mut rw = foreign_real_arg(heap, values, 14, SYMBOL)?;
    let mut seasonal = foreign_real_arg(heap, values, 15, SYMBOL)?;
    let mut trend = foreign_real_arg(heap, values, 16, SYMBOL)?;
    for (index, actual) in [(14, rw.len()), (15, seasonal.len()), (16, trend.len())] {
        require_foreign_length(SYMBOL, index, actual, n)?;
    }

    let (weights, season_out, trend_out) = r_stats::stl::stl(
        &x[..n],
        np,
        ns,
        nt,
        nl,
        isdeg,
        itdeg,
        ildeg,
        nsjump,
        ntjump,
        nljump,
        ni,
        no,
    );
    rw[..n].copy_from_slice(&weights);
    seasonal[..n].copy_from_slice(&season_out[..n]);
    trend[..n].copy_from_slice(&trend_out[..n]);
    let updates = [
        (14, real_copyback(heap, values[14], rw)),
        (15, real_copyback(heap, values[15], seasonal)),
        (16, real_copyback(heap, values[16], trend)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn hclust_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "hclust";
    if values.len() != 10 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 10));
    }

    // hclust.f's ABI is three integer scalars, four integer/double history
    // and cache vectors of length n, member weights of length n, and the
    // packed dissimilarity vector of length n(n-1)/2. GNU's registration
    // carries no parameterTypes; the pinned Fortran definition does.
    let n = foreign_dimension(heap, values, 0, SYMBOL, 2)?;
    let len = foreign_dimension(heap, values, 1, SYMBOL, 0)?;
    let iopt = foreign_scalar_integer(heap, values, 2, SYMBOL)?;
    if !(1..=8).contains(&iopt) {
        return Err(EvalError::Condition(
            "hclust argument 3 method must be between 1 and 8".to_string(),
        )
        .into());
    }
    let expected_len = n
        .checked_mul(n.saturating_sub(1))
        .map(|value| value / 2)
        .ok_or_else(|| EvalError::Condition("hclust dissimilarity extent overflow".to_string()))?;
    if len != expected_len {
        return Err(EvalError::Condition(format!(
            "hclust argument 2 dimension must be n(n-1)/2, received {len}"
        ))
        .into());
    }
    let mut ia = foreign_integer_arg(heap, values, 3, SYMBOL)?;
    let mut ib = foreign_integer_arg(heap, values, 4, SYMBOL)?;
    let mut crit = foreign_real_arg(heap, values, 5, SYMBOL)?;
    let mut members = foreign_real_arg(heap, values, 6, SYMBOL)?;
    let mut nn = foreign_integer_arg(heap, values, 7, SYMBOL)?;
    let mut disnn = foreign_real_arg(heap, values, 8, SYMBOL)?;
    let mut diss = foreign_real_arg(heap, values, 9, SYMBOL)?;
    for (index, actual) in [
        (3, ia.len()),
        (4, ib.len()),
        (5, crit.len()),
        (6, members.len()),
        (7, nn.len()),
        (8, disnn.len()),
    ] {
        require_foreign_length(SYMBOL, index, actual, n)?;
    }
    require_foreign_length(SYMBOL, 9, diss.len(), len)?;

    r_stats::hclust::hclust(
        n,
        len,
        iopt,
        &mut ia,
        &mut ib,
        &mut crit,
        &mut members,
        &mut nn,
        &mut disnn,
        &mut diss,
    );

    let updates = [
        (3, integer_copyback(heap, values[3], ia)),
        (4, integer_copyback(heap, values[4], ib)),
        (5, real_copyback(heap, values[5], crit)),
        (6, real_copyback(heap, values[6], members)),
        (7, integer_copyback(heap, values[7], nn)),
        (8, real_copyback(heap, values[8], disnn)),
        (9, real_copyback(heap, values[9], diss)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn hcass2_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "hcass2";
    if values.len() != 6 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 6));
    }
    let n = foreign_dimension(heap, values, 0, SYMBOL, 2)?;
    let ia = foreign_integer_arg(heap, values, 1, SYMBOL)?;
    let ib = foreign_integer_arg(heap, values, 2, SYMBOL)?;
    let mut order = foreign_integer_arg(heap, values, 3, SYMBOL)?;
    let mut iia = foreign_integer_arg(heap, values, 4, SYMBOL)?;
    let mut iib = foreign_integer_arg(heap, values, 5, SYMBOL)?;
    for (index, actual) in [
        (1, ia.len()),
        (2, ib.len()),
        (3, order.len()),
        (4, iia.len()),
        (5, iib.len()),
    ] {
        require_foreign_length(SYMBOL, index, actual, n)?;
    }

    r_stats::hclust::hcass2(n, &ia, &ib, &mut order, &mut iia, &mut iib);

    let updates = [
        (3, integer_copyback(heap, values[3], order)),
        (4, integer_copyback(heap, values[4], iia)),
        (5, integer_copyback(heap, values[5], iib)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn foreign_copyback_result(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    updates: &[(usize, ValueId)],
) -> EvalResult {
    let mut result: Vec<ValueId> = values.to_vec();
    for (index, value) in updates {
        if *index < result.len() {
            result[*index] = *value;
        }
    }
    if tagged.iter().all(|(_, tag)| *tag == ValueId::NIL) {
        heap.eval.visible = false;
        return Ok(heap.alloc(RObject::List(result)));
    }
    let names: Vec<_> = tagged
        .iter()
        .map(|(_, tag)| interner.intern_string(&pairlist_tag_text(heap, interner, *tag)))
        .collect();
    let list = heap.alloc(RObject::List(result));
    let names_id = heap.alloc(RObject::String(names));
    let list = copy_with_attrib(heap, interner, list, "names", names_id).map_err(RSignal::from)?;
    heap.eval.visible = false;
    Ok(list)
}

fn replace_real_prefix(heap: &mut Heap, input: ValueId, prefix: &[f64]) -> ValueId {
    let mut values = strict_real_vector(heap, input).unwrap_or_default();
    for (i, value) in prefix.iter().enumerate() {
        if i < values.len() {
            values[i] = *value;
        }
    }
    heap.alloc(RObject::Real(values))
}

fn replace_integer_prefix(heap: &mut Heap, input: ValueId, prefix: &[i32]) -> ValueId {
    let mut values = strict_integer_vector(heap, input).unwrap_or_default();
    for (i, value) in prefix.iter().enumerate() {
        if i < values.len() {
            values[i] = *value;
        }
    }
    heap.alloc(RObject::Integer(values))
}

fn real_arg(heap: &Heap, values: &[ValueId], index: usize) -> Vec<f64> {
    values
        .get(index)
        .and_then(|v| strict_real_vector(heap, *v))
        .unwrap_or_default()
}

fn int_arg(heap: &Heap, values: &[ValueId], index: usize) -> i32 {
    values
        .get(index)
        .map(|v| first_as_integer(heap, *v))
        .unwrap_or(0)
}

fn scalar_real_arg(heap: &Heap, values: &[ValueId], index: usize) -> f64 {
    values
        .get(index)
        .map(|v| scalar_numeric_value(heap, *v))
        .unwrap_or(f64::NAN)
}

fn string_arg(heap: &Heap, interner: &SymbolInterner, values: &[ValueId], index: usize) -> String {
    values
        .get(index)
        .and_then(|v| match heap.object(*v) {
            Some(RObject::String(items)) if !items.is_empty() => {
                Some(interner.string_text(items[0]).to_string())
            }
            _ => None,
        })
        .unwrap_or_default()
}

fn dotcode_naok_value(heap: &Heap, value: ValueId) -> Result<bool, RSignal> {
    let invalid = || -> RSignal { EvalError::Condition("invalid 'naok' value".to_string()).into() };
    match heap.object(value) {
        Some(RObject::Logical(values)) => match values.first().copied() {
            Some(x) if x != r_core::object::NA_INTEGER => Ok(x != 0),
            _ => Err(invalid()),
        },
        Some(RObject::Integer(values)) => match values.first().copied() {
            Some(x) if x != r_core::object::NA_INTEGER => Ok(x != 0),
            _ => Err(invalid()),
        },
        Some(RObject::Real(values)) => match values.first().copied() {
            Some(x) if !x.is_nan() => Ok(x != 0.0),
            _ => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

/// Remove GNU's `.C`/`.Fortran` control arguments after evaluating them for
/// side effects. `NAOK` governs the atomic missing/non-finite admission scan;
/// `DUP` and `PACKAGE` are control-only and never reach the registration's
/// argument count or copy-back result.
fn strip_dotcode_controls(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    caller_env: ValueId,
) -> Result<(Vec<(ValueId, ValueId)>, bool), RSignal> {
    let mut native = Vec::with_capacity(tagged.len());
    let mut naok = false;
    for &(expr, tag) in tagged {
        let name = pairlist_tag_text(heap, interner, tag);
        if matches!(name.as_str(), "NAOK" | "DUP" | "PACKAGE" | "ENCODING") {
            let value = eval(heap, interner, expr, caller_env)?;
            let value = force_if_promise(heap, interner, value)?;
            if name == "NAOK" {
                naok = dotcode_naok_value(heap, value)?;
            } else if name == "ENCODING" {
                conditions::signal_warning(
                    heap,
                    interner,
                    "ENCODING is defunct and will be ignored",
                    caller_env,
                )?;
            }
        } else {
            native.push((expr, tag));
        }
    }
    Ok((native, naok))
}

fn check_dotcode_buffers(
    heap: &Heap,
    interner: &SymbolInterner,
    values: &[ValueId],
    naok: bool,
) -> Result<(), RSignal> {
    for (index, &value) in values.iter().enumerate() {
        match heap.object(value) {
            Some(RObject::Logical(items)) | Some(RObject::Integer(items))
                if !naok && items.contains(&r_core::object::NA_INTEGER) =>
            {
                return Err(EvalError::Condition(format!(
                    "NAs in foreign function call (arg {})",
                    index + 1
                ))
                .into());
            }
            Some(RObject::Real(items)) if !naok && items.iter().any(|x| !x.is_finite()) => {
                return Err(EvalError::Condition(format!(
                    "NA/NaN/Inf in foreign function call (arg {})",
                    index + 1
                ))
                .into());
            }
            // GNU dotcode.c selects float* for a marked REALSXP. No
            // bundled adapter declares an f32 buffer. NAOK can waive
            // only the finite-value check, never this representation.
            Some(RObject::Real(_))
                if r_core::attrib::get_attrib(heap, interner, value, "Csingle").is_some_and(
                    |marker| {
                        !matches!(
                            r_core::prim::scalar_as_logical(heap, interner, marker),
                            0 | r_core::object::NA_INTEGER
                        )
                    },
                ) =>
            {
                return Err(EvalError::Condition(format!(
                    "unsupported single-precision buffer in foreign function call (arg {})",
                    index + 1
                ))
                .into());
            }
            Some(RObject::Complex(items))
                if !naok && items.iter().any(|z| !z.r.is_finite() || !z.i.is_finite()) =>
            {
                return Err(EvalError::Condition(format!(
                    "complex NA/NaN/Inf in foreign function call (arg {})",
                    index + 1
                ))
                .into());
            }
            _ => {}
        }
    }
    Ok(())
}

fn incorrect_foreign_count(symbol: &str, actual: usize, expected: usize) -> RSignal {
    EvalError::Condition(format!(
        "Incorrect number of arguments ({actual}), expecting {expected} for '{symbol}'"
    ))
    .into()
}

// stats/src/family.c. All three transformations return a shallow duplicate
// of the numeric input, including the row names used by predict.glm.
pub(super) fn logit(
    heap: &mut Heap,
    interner: &SymbolInterner,
    symbol: &str,
    values: &[ValueId],
) -> EvalResult {
    let &[input] = values else {
        return Err(incorrect_foreign_count(symbol, values.len(), 1));
    };
    let input = r_core::prim::materialize_operand(heap, input)?;
    let forward = symbol == "logit_link";
    let invalid = || {
        let name = if forward { "mu" } else { "eta" };
        EvalError::Condition(format!("Argument {name} must be a nonempty numeric vector"))
    };
    let n = vector_length(heap, input)
        .filter(|&n| n > 0)
        .ok_or_else(invalid)?;
    heap.check_allocation(n, size_of::<f64>())?;
    let mut data = match heap.object(input) {
        Some(RObject::Real(v)) => v.clone(),
        Some(RObject::Integer(v) | RObject::Logical(v))
            if !forward && !types::is_factor(heap, interner, input) =>
        {
            v.iter()
                .map(|&x| {
                    if x == r_core::object::NA_INTEGER {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        f64::from(x)
                    }
                })
                .collect()
        }
        _ => return Err(invalid().into()),
    };
    for (i, value) in data.iter_mut().enumerate() {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        let x = *value;
        *value = match symbol {
            "logit_link" => {
                if !x.is_nan() && !(0.0..=1.0).contains(&x) {
                    return Err(EvalError::Condition(format!(
                        "Value {} out of range (0, 1)",
                        format_c_g(x, 6)
                    ))
                    .into());
                }
                (x / (1.0 - x)).ln()
            }
            "logit_linkinv" => {
                let e = if x < -30.0 {
                    f64::EPSILON
                } else if x > 30.0 {
                    f64::EPSILON.recip()
                } else {
                    x.exp()
                };
                e / (1.0 + e)
            }
            "logit_mu_eta" if x.abs() > 30.0 => f64::EPSILON,
            "logit_mu_eta" => {
                let e = x.exp();
                let denom = 1.0 + e;
                e / (denom * denom)
            }
            _ => return Err(EvalError::TypeError("invalid logit routine").into()),
        };
    }
    let result = heap.alloc(RObject::Real(data));
    copy_shallow_attributes(heap, input, result);
    Ok(result)
}

fn foreign_type_error(symbol: &str, index: usize, expected: &str) -> RSignal {
    EvalError::Condition(format!(
        "{symbol} argument {} must be {expected}",
        index + 1
    ))
    .into()
}

fn foreign_real_arg(
    heap: &Heap,
    values: &[ValueId],
    index: usize,
    symbol: &str,
) -> Result<Vec<f64>, RSignal> {
    strict_real_vector(heap, values[index])
        .ok_or_else(|| foreign_type_error(symbol, index, "a double vector"))
}

fn foreign_integer_arg(
    heap: &Heap,
    values: &[ValueId],
    index: usize,
    symbol: &str,
) -> Result<Vec<i32>, RSignal> {
    strict_integer_vector(heap, values[index])
        .ok_or_else(|| foreign_type_error(symbol, index, "an integer vector"))
}

fn require_foreign_length(
    symbol: &str,
    index: usize,
    actual: usize,
    needed: usize,
) -> Result<(), RSignal> {
    if actual < needed {
        return Err(EvalError::Condition(format!(
            "{symbol} argument {} needs at least {needed} elements, received {actual}",
            index + 1
        ))
        .into());
    }
    Ok(())
}

fn foreign_scalar_integer(
    heap: &Heap,
    values: &[ValueId],
    index: usize,
    symbol: &str,
) -> Result<i32, RSignal> {
    let data = foreign_integer_arg(heap, values, index, symbol)?;
    require_foreign_length(symbol, index, data.len(), 1)?;
    Ok(data[0])
}

fn foreign_scalar_real(
    heap: &Heap,
    values: &[ValueId],
    index: usize,
    symbol: &str,
) -> Result<f64, RSignal> {
    let data = foreign_real_arg(heap, values, index, symbol)?;
    require_foreign_length(symbol, index, data.len(), 1)?;
    Ok(data[0])
}

fn foreign_dimension(
    heap: &Heap,
    values: &[ValueId],
    index: usize,
    symbol: &str,
    lower: i32,
) -> Result<usize, RSignal> {
    let value = foreign_scalar_integer(heap, values, index, symbol)?;
    if value < lower {
        return Err(EvalError::Condition(format!(
            "{symbol} argument {} dimension must be at least {lower}",
            index + 1
        ))
        .into());
    }
    Ok(value as usize)
}

fn real_copyback(heap: &mut Heap, source: ValueId, data: Vec<f64>) -> ValueId {
    let out = heap.alloc(RObject::Real(data));
    copy_shallow_attributes(heap, source, out);
    out
}

/// tools' Renctest registration exactly as tools/src/init.c arranges: the C
/// routine receives one `char **` whose elements have passed through
/// `translateChar`, prints only the first element, and `.C` copyback turns
/// every returned C string into an encoding-neutral native CHARSXP.
fn renctest_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "Renctest";
    if values.len() != 1 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 1));
    }
    let elements = match heap.object(values[0]) {
        Some(RObject::String(items)) => items.clone(),
        _ => {
            return Err(
                EvalError::TypeError("wrong type for argument 1 in call to Renctest").into(),
            );
        }
    };

    let native = heap.io.native_encoding;
    let mut translated: Vec<Vec<u8>> = Vec::with_capacity(elements.len());
    for element in elements {
        let bytes = interner.string_bytes(element);
        // There is no NA representation in .C's char** ABI: NA_STRING crosses
        // as the two literal bytes "NA" exactly as GNU's Renctest probe shows.
        let input = if bytes == b"\0NA" {
            b"NA".as_slice()
        } else {
            bytes
        };
        match super::native_encoding::translate_char_to_native(
            input,
            interner.enc_mark(element),
            native,
        ) {
            Ok(bytes) => translated.push(bytes),
            Err(message) => return Err(EvalError::Condition(message.to_string()).into()),
        }
    }

    if let Some(first) = translated.first() {
        let mut line = Vec::with_capacity(first.len() + 24);
        line.extend_from_slice(b"'");
        line.extend_from_slice(first);
        line.extend_from_slice(b"', nbytes = ");
        line.extend_from_slice(first.len().to_string().as_bytes());
        line.extend_from_slice(b"\n");
        heap.io.emit_bytes(&line);
    }

    let copied: Vec<_> = translated
        .iter()
        .map(|bytes| super::native_encoding::intern_native_copyback(interner, bytes))
        .collect();
    let out = heap.alloc(RObject::String(copied));
    copy_shallow_attributes(heap, values[0], out);
    foreign_copyback_result(heap, interner, tagged, values, &[(0, out)])
}

/// C printf's `%g` significant-digit layout for the small set of finite and
/// non-finite values the Fortran trace helpers can print. Rust's scientific
/// formatter supplies the correctly rounded significant digits; the layout
/// below applies C's exponent threshold, zero trimming, and two-digit exponent.
fn format_c_g(value: f64, precision: usize) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-inf"
        } else {
            "inf"
        }
        .to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let precision = precision.max(1);
    let rendered = format!("{:.*e}", precision - 1, value);
    let Some((mantissa, exponent)) = rendered.split_once('e') else {
        return rendered;
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let mantissa = mantissa.trim_start_matches(['-', '+']);
    let mut digits: String = mantissa
        .bytes()
        .filter(|&b| b != b'.')
        .map(char::from)
        .collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let sign = if negative { "-" } else { "" };
    if exponent < -4 || exponent >= precision as i32 {
        let mut out = String::new();
        out.push_str(sign);
        out.push(digits.as_bytes()[0] as char);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push_str(&format!("e{exponent:+03}"));
        out
    } else {
        let decimal = exponent + 1;
        if decimal <= 0 {
            format!("{sign}0.{}{digits}", "0".repeat((-decimal) as usize))
        } else if decimal as usize >= digits.len() {
            format!(
                "{sign}{digits}{}",
                "0".repeat(decimal as usize - digits.len())
            )
        } else {
            let split = decimal as usize;
            format!("{sign}{}.{}", &digits[..split], &digits[split..])
        }
    }
}

fn padded(text: String, width: usize) -> String {
    if text.len() >= width {
        text
    } else {
        format!("{}{}", " ".repeat(width - text.len()), text)
    }
}

fn format_supsmu_trace(event: r_stats::supsmu::TraceEvent) -> String {
    match event {
        r_stats::supsmu::TraceEvent::Smooth {
            span,
            iper,
            variance,
            covariance,
        } => format!(
            "smooth(span={}, iper={:+2}) -> (var, cvar) = ({}, {})\n",
            padded(format_c_g(span, 6), 4),
            iper,
            format_c_g(variance, 6),
            format_c_g(covariance, 6)
        ),
        r_stats::supsmu::TraceEvent::Spline {
            df,
            gcvpen,
            ismethod,
            lambda,
            edf,
        } => format!(
            "spline(df={}, g.pen={}, ismeth.={:+2}) -> (lambda, edf) = ({}, {})\n",
            padded(format_c_g(df, 3), 5),
            padded(format_c_g(gcvpen, 6), 11),
            ismethod,
            format_c_g(lambda, 7),
            padded(format!("{edf:.2}"), 5)
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn rcont2_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    const SYMBOL: &str = "rcont2";
    if values.len() != 8 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 8));
    }

    // rcont.c's registered object is unusual: nrow, ncol and ntotal are
    // scalar ints BY VALUE in the public typed C-callable ABI, while the
    // remaining five slots are arrays. Ordinary .C pointer marshalling is
    // therefore not the operative GNU contract; this boundary admits the
    // scalar-value typed surface explicitly instead of projecting pointers.
    let nrow = foreign_dimension(heap, values, 0, SYMBOL, 2)?;
    let ncol = foreign_dimension(heap, values, 1, SYMBOL, 2)?;
    let nrowt = foreign_integer_arg(heap, values, 2, SYMBOL)?;
    let ncolt = foreign_integer_arg(heap, values, 3, SYMBOL)?;
    let ntotal = foreign_scalar_integer(heap, values, 4, SYMBOL)?;
    if ntotal < 0 {
        return Err(EvalError::Condition(
            "rcont2 argument 5 dimension must be at least 0".to_string(),
        )
        .into());
    }
    let total = ntotal as usize;
    let fact = foreign_real_arg(heap, values, 5, SYMBOL)?;
    let mut jwork = foreign_integer_arg(heap, values, 6, SYMBOL)?;
    let mut matrix = foreign_integer_arg(heap, values, 7, SYMBOL)?;
    require_foreign_length(SYMBOL, 2, nrowt.len(), nrow)?;
    require_foreign_length(SYMBOL, 3, ncolt.len(), ncol)?;
    require_foreign_length(SYMBOL, 5, fact.len(), total + 1)?;
    require_foreign_length(SYMBOL, 6, jwork.len(), ncol - 1)?;
    let cells = nrow
        .checked_mul(ncol)
        .ok_or_else(|| EvalError::Condition("rcont2 table size overflow".to_string()))?;
    require_foreign_length(SYMBOL, 7, matrix.len(), cells)?;
    let valid_margins = |margins: &[i32]| {
        margins.iter().all(|&x| x >= 0)
            && margins.iter().map(|&x| x as i64).sum::<i64>() == ntotal as i64
    };
    if !valid_margins(&nrowt[..nrow]) || !valid_margins(&ncolt[..ncol]) {
        return Err(EvalError::Condition(
            "rcont2 margins must be non-negative and sum to total".to_string(),
        )
        .into());
    }
    if fact[..=total].iter().any(|value| !value.is_finite()) {
        return Err(
            EvalError::Condition("rcont2 factorial values must be finite".to_string()).into(),
        );
    }

    r_stats::import_random_seed(heap, interner, caller_env)?;
    {
        let mut uniforms = || heap.rng.unif();
        r_stats::rcont2(
            &mut uniforms,
            nrow,
            ncol,
            &nrowt[..nrow],
            &ncolt[..ncol],
            ntotal,
            &fact,
            &mut jwork,
            &mut matrix,
        );
    }
    r_stats::sync_random_seed(heap, interner, caller_env);

    let updates = [
        (6, integer_copyback(heap, values[6], jwork)),
        (7, integer_copyback(heap, values[7], matrix)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn holtwinters_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "HoltWinters";
    if values.len() != 17 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 17));
    }

    // Check the complete ABI shape before constructing any output. GNU's
    // registration exposes no parameterTypes, so these types come from the
    // pinned HoltWinters.c definition rather than caller conventions.
    let x = foreign_real_arg(heap, values, 0, SYMBOL)?;
    let xl = foreign_dimension(heap, values, 1, SYMBOL, 0)?;
    require_foreign_length(SYMBOL, 0, x.len(), xl)?;
    let alpha = foreign_scalar_real(heap, values, 2, SYMBOL)?;
    let beta = foreign_scalar_real(heap, values, 3, SYMBOL)?;
    let gamma = foreign_scalar_real(heap, values, 4, SYMBOL)?;
    let start_time = foreign_dimension(heap, values, 5, SYMBOL, 1)?;
    let additive = foreign_scalar_integer(heap, values, 6, SYMBOL)? == 1;
    let period = foreign_dimension(heap, values, 7, SYMBOL, 0)?;
    let trend = foreign_scalar_integer(heap, values, 8, SYMBOL)? == 1;
    let seasonal = foreign_scalar_integer(heap, values, 9, SYMBOL)? == 1;
    let initial_level = foreign_scalar_real(heap, values, 10, SYMBOL)?;
    // With beta = FALSE, the stock R wrapper passes as.double(NULL).
    // HoltWinters.c reads *b only when dotrend is set.
    let initial_trend = if trend {
        foreign_scalar_real(heap, values, 11, SYMBOL)?
    } else {
        foreign_real_arg(heap, values, 11, SYMBOL)?;
        0.0
    };
    let seed = foreign_real_arg(heap, values, 12, SYMBOL)?;
    let mut sse_values = foreign_real_arg(heap, values, 13, SYMBOL)?;
    require_foreign_length(SYMBOL, 13, sse_values.len(), 1)?;
    let mut level_values = foreign_real_arg(heap, values, 14, SYMBOL)?;
    let mut trend_values = foreign_real_arg(heap, values, 15, SYMBOL)?;
    let mut season_values = foreign_real_arg(heap, values, 16, SYMBOL)?;

    let parameters = r_stats::holtwinters::Parameters {
        alpha,
        beta,
        gamma,
        start_time,
        period,
        additive,
        trend,
        seasonal,
    };
    parameters
        .validate(r_stats::holtwinters::Lengths {
            x: xl,
            seed: seed.len(),
            level: level_values.len(),
            trend: trend_values.len(),
            season: season_values.len(),
        })
        .map_err(|error| EvalError::Condition(error.to_string()))?;

    r_stats::holtwinters::filter(
        &x[..xl],
        parameters,
        r_stats::holtwinters::Initial {
            level: initial_level,
            trend: initial_trend,
            season: &seed,
        },
        r_stats::holtwinters::Output {
            sse: &mut sse_values[0],
            level: &mut level_values,
            trend: &mut trend_values,
            season: &mut season_values,
        },
    )
    .map_err(|error| EvalError::Condition(error.to_string()))?;

    let updates = [
        (13, real_copyback(heap, values[13], sse_values)),
        (14, real_copyback(heap, values[14], level_values)),
        (15, real_copyback(heap, values[15], trend_values)),
        (16, real_copyback(heap, values[16], season_values)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn integer_copyback(heap: &mut Heap, source: ValueId, data: Vec<i32>) -> ValueId {
    let out = heap.alloc(RObject::Integer(data));
    copy_shallow_attributes(heap, source, out);
    out
}

fn multi_burg_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "multi_burg";
    if values.len() != 11 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 11));
    }

    // The registration object carries no parameterTypes; every type and
    // dimension below is taken from pinned mAR.c's actual definition.
    let n = foreign_dimension(heap, values, 0, SYMBOL, 1)?;
    let mut x = foreign_real_arg(heap, values, 1, SYMBOL)?;
    let max_order = foreign_dimension(heap, values, 2, SYMBOL, 0)?;
    let series = foreign_dimension(heap, values, 3, SYMBOL, 1)?;
    let mut coef = foreign_real_arg(heap, values, 4, SYMBOL)?;
    let mut pacf = foreign_real_arg(heap, values, 5, SYMBOL)?;
    let mut var = foreign_real_arg(heap, values, 6, SYMBOL)?;
    let mut aic = foreign_real_arg(heap, values, 7, SYMBOL)?;
    let mut order = foreign_integer_arg(heap, values, 8, SYMBOL)?;
    require_foreign_length(SYMBOL, 8, order.len(), 1)?;
    let use_aic = foreign_scalar_integer(heap, values, 9, SYMBOL)? != 0;
    let vmethod = foreign_scalar_integer(heap, values, 10, SYMBOL)?;
    // GNU passes *vmethod into burg0 even for order zero, but burg0 reads the
    // value only inside the partial-correlation loop. Preserve that edge.
    let method = if max_order > 0 { vmethod } else { 0 };
    let parameters = r_stats::mar_multi_burg::Parameters {
        n,
        series,
        max_order,
        use_aic,
        method,
    };
    let (data, cube, lags) = parameters
        .lengths()
        .map_err(|error| EvalError::Condition(error.to_string()))?;
    require_foreign_length(SYMBOL, 1, x.len(), data)?;
    for index in [4, 5, 6] {
        let actual = match index {
            4 => coef.len(),
            5 => pacf.len(),
            _ => var.len(),
        };
        require_foreign_length(SYMBOL, index, actual, cube)?;
    }
    require_foreign_length(SYMBOL, 7, aic.len(), lags)?;

    let output = r_stats::mar_multi_burg::fit(parameters, &x[..data], &pacf[..cube])
        .map_err(|error| EvalError::Condition(error.to_string()))?;
    x[..output.residuals.len()].copy_from_slice(&output.residuals);
    coef[..output.coefficients.len()].copy_from_slice(&output.coefficients);
    pacf[..output.partial.len()].copy_from_slice(&output.partial);
    var[..output.variance.len()].copy_from_slice(&output.variance);
    aic[..output.aic.len()].copy_from_slice(&output.aic);
    order[0] = output.order;

    let updates = [
        (1, real_copyback(heap, values[1], x)),
        (4, real_copyback(heap, values[4], coef)),
        (5, real_copyback(heap, values[5], pacf)),
        (6, real_copyback(heap, values[6], var)),
        (7, real_copyback(heap, values[7], aic)),
        (8, integer_copyback(heap, values[8], order)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn pppred_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "pppred";
    if values.len() != 5 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 5));
    }

    // ppr.f's actual ABI is an integer prediction count followed by four
    // double vectors. Registration metadata carries no parameterTypes, so
    // enforce the source-derived types before any slice can be projected.
    let np = foreign_dimension(heap, values, 0, SYMBOL, 0)?;
    let x = foreign_real_arg(heap, values, 1, SYMBOL)?;
    let mut model = foreign_real_arg(heap, values, 2, SYMBOL)?;
    let mut y = foreign_real_arg(heap, values, 3, SYMBOL)?;
    let mut scratch = foreign_real_arg(heap, values, 4, SYMBOL)?;

    let shape = r_stats::ppr_predict::Shape::read(&model)
        .map_err(|error| EvalError::Condition(error.to_string()))?;
    let multiply = |left: usize, right: usize| {
        left.checked_mul(right)
            .ok_or_else(|| EvalError::Condition("packed PPR model extent overflow".to_string()))
    };
    require_foreign_length(SYMBOL, 3, y.len(), multiply(np, shape.responses)?)?;
    if shape.used > 0 {
        require_foreign_length(SYMBOL, 1, x.len(), multiply(np, shape.predictors)?)?;
        require_foreign_length(SYMBOL, 4, scratch.len(), multiply(2, shape.observations)?)?;
    }

    r_stats::ppr_predict::predict(np, &x, &mut model, &mut y, &mut scratch)
        .map_err(|error| EvalError::Condition(error.to_string()))?;

    let updates = [
        (2, real_copyback(heap, values[2], model)),
        (3, real_copyback(heap, values[3], y)),
        (4, real_copyback(heap, values[4], scratch)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn smart_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "smart";
    if values.len() != 16 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 16));
    }

    // ppr.f's actual ABI is five integer dimensions, four double input
    // vectors, then the packed model/workspace extents and buffers. GNU's
    // registration carries no parameterTypes; these types come from the
    // pinned Fortran definition.
    let m = foreign_dimension(heap, values, 0, SYMBOL, 1)?;
    let mu = foreign_dimension(heap, values, 1, SYMBOL, 1)?;
    let p = foreign_dimension(heap, values, 2, SYMBOL, 1)?;
    let q = foreign_dimension(heap, values, 3, SYMBOL, 1)?;
    let n = foreign_dimension(heap, values, 4, SYMBOL, 1)?;
    if mu > m {
        return Err(
            EvalError::Condition("number of ppr terms exceeds max.terms".to_string()).into(),
        );
    }
    let w = foreign_real_arg(heap, values, 5, SYMBOL)?;
    let x = foreign_real_arg(heap, values, 6, SYMBOL)?;
    let y = foreign_real_arg(heap, values, 7, SYMBOL)?;
    let ww = foreign_real_arg(heap, values, 8, SYMBOL)?;
    let mut smod = foreign_real_arg(heap, values, 9, SYMBOL)?;
    let nsmod = foreign_dimension(heap, values, 10, SYMBOL, 0)?;
    let mut sp = foreign_real_arg(heap, values, 11, SYMBOL)?;
    let nsp = foreign_dimension(heap, values, 12, SYMBOL, 0)?;
    let mut dp = foreign_real_arg(heap, values, 13, SYMBOL)?;
    let ndp = foreign_dimension(heap, values, 14, SYMBOL, 0)?;
    let mut edf = foreign_real_arg(heap, values, 15, SYMBOL)?;

    let multiply = |left: usize, right: usize| {
        left.checked_mul(right)
            .ok_or_else(|| EvalError::Condition("native dimension product overflow".to_string()))
    };
    let add = |left: usize, right: usize| {
        left.checked_add(right)
            .ok_or_else(|| EvalError::Condition("native dimension sum overflow".to_string()))
    };
    require_foreign_length(SYMBOL, 5, w.len(), n)?;
    require_foreign_length(SYMBOL, 6, x.len(), multiply(p, n)?)?;
    require_foreign_length(SYMBOL, 7, y.len(), multiply(q, n)?)?;
    require_foreign_length(SYMBOL, 8, ww.len(), q)?;
    let smod_need = add(
        q + 7 + multiply(m, add(add(p, q)?, multiply(2, n)?)?)?,
        15.min(m + 1),
    )?;
    require_foreign_length(SYMBOL, 9, smod.len(), smod_need)?;
    require_foreign_length(SYMBOL, 10, nsmod, smod_need)?;
    let sp_need = add(
        add(add(multiply(q, n)?, multiply(15, n)?)?, q)?,
        multiply(3, p)?,
    )?;
    require_foreign_length(SYMBOL, 11, sp.len(), sp_need)?;
    require_foreign_length(SYMBOL, 12, nsp, sp_need)?;
    let dp_need = add(p * (p + 1) / 2, multiply(6, p)?)?;
    require_foreign_length(SYMBOL, 13, dp.len(), dp_need)?;
    require_foreign_length(SYMBOL, 14, ndp, dp_need)?;
    require_foreign_length(SYMBOL, 15, edf.len(), m)?;
    for (index, data) in [(5, &w), (6, &x), (7, &y), (8, &ww)] {
        if data.iter().any(|value| !value.is_finite()) {
            return Err(EvalError::Condition(format!(
                "smart argument {} must contain only finite values",
                index + 1
            ))
            .into());
        }
    }

    let settings = heap.stats_fortran_common;
    let mut trace_events = Vec::new();
    let result = r_stats::smart::smart(
        settings,
        m,
        mu,
        p,
        q,
        n,
        &w,
        &x,
        &y,
        &ww,
        &mut smod,
        &mut sp,
        &mut dp,
        &mut edf,
        &mut trace_events,
    );
    for event in trace_events {
        heap.emit(&format_supsmu_trace(event));
    }
    result.map_err(EvalError::Condition)?;

    let updates = [
        (9, real_copyback(heap, values[9], smod)),
        (11, real_copyback(heap, values[11], sp)),
        (13, real_copyback(heap, values[13], dp)),
        (15, real_copyback(heap, values[15], edf)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn setppr_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "setppr";
    if values.len() != 6 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 6));
    }
    let span = foreign_scalar_real(heap, values, 0, SYMBOL)?;
    let alpha = foreign_scalar_real(heap, values, 1, SYMBOL)?;
    let optlevel = foreign_scalar_integer(heap, values, 2, SYMBOL)?;
    let ism = foreign_scalar_integer(heap, values, 3, SYMBOL)?;
    let df = foreign_scalar_real(heap, values, 4, SYMBOL)?;
    let gcvpen = foreign_scalar_real(heap, values, 5, SYMBOL)?;
    heap.stats_fortran_common
        .setppr(span, alpha, optlevel, ism, df, gcvpen);
    foreign_copyback_result(heap, interner, tagged, values, &[])
}

fn setsmu_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "setsmu";
    if values.len() != 1 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 1));
    }
    let trace = foreign_scalar_integer(heap, values, 0, SYMBOL)?;
    heap.stats_fortran_common.setsmu(trace);
    foreign_copyback_result(heap, interner, tagged, values, &[])
}

fn supsmu_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "supsmu";
    if values.len() != 10 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 10));
    }

    // ppr.f's actual ABI is integer n, three double observation vectors,
    // integer iper, two double control scalars, and three double output
    // buffers. The registration object has no parameterTypes.
    let n = foreign_dimension(heap, values, 0, SYMBOL, 1)?;
    let x = foreign_real_arg(heap, values, 1, SYMBOL)?;
    require_foreign_length(SYMBOL, 1, x.len(), n)?;
    let y = foreign_real_arg(heap, values, 2, SYMBOL)?;
    let w = foreign_real_arg(heap, values, 3, SYMBOL)?;
    // The constant boundary returns before reading iper, span, alpha, sc, or
    // edf. GNU-valid constant neighbors may therefore pass zero-length unused
    // scalar slots; nonconstant data still requires genuine scalars.
    let constant_boundary = x[n - 1] <= x[0];
    let spline_boundary = !constant_boundary && heap.stats_fortran_common.ismethod != 0;
    let controls_unread = constant_boundary || spline_boundary;
    let integer_control = |index: usize| -> Result<i32, RSignal> {
        let data = foreign_integer_arg(heap, values, index, SYMBOL)?;
        if data.is_empty() && controls_unread {
            Ok(0)
        } else {
            require_foreign_length(SYMBOL, index, data.len(), 1)?;
            Ok(data[0])
        }
    };
    let real_control = |index: usize| -> Result<f64, RSignal> {
        let data = foreign_real_arg(heap, values, index, SYMBOL)?;
        if data.is_empty() && controls_unread {
            Ok(0.0)
        } else {
            require_foreign_length(SYMBOL, index, data.len(), 1)?;
            Ok(data[0])
        }
    };
    let iper = integer_control(4)?;
    let span = real_control(5)?;
    let alpha_data = foreign_real_arg(heap, values, 6, SYMBOL)?;
    let alpha = if alpha_data.is_empty() && (controls_unread || span > 0.0) {
        0.0
    } else {
        require_foreign_length(SYMBOL, 6, alpha_data.len(), 1)?;
        alpha_data[0]
    };
    let mut smo = foreign_real_arg(heap, values, 7, SYMBOL)?;
    let mut sc = foreign_real_arg(heap, values, 8, SYMBOL)?;
    let mut edf = foreign_real_arg(heap, values, 9, SYMBOL)?;
    for (index, actual) in [(2, y.len()), (3, w.len()), (7, smo.len())] {
        require_foreign_length(SYMBOL, index, actual, n)?;
    }

    let common = heap.stats_fortran_common;
    let trace_events = r_stats::supsmu::supsmu_native(
        n, &x, &y, &w, iper, span, alpha, &mut smo, &mut sc, &mut edf, &common,
    )
    .map_err(|error| EvalError::Condition(error.to_string()))?;
    for event in trace_events {
        heap.emit(&format_supsmu_trace(event));
    }

    let updates = [
        (7, real_copyback(heap, values[7], smo)),
        (8, real_copyback(heap, values[8], sc)),
        (9, real_copyback(heap, values[9], edf)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn loess_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    symbol: &str,
) -> EvalResult {
    use r_stats::loess_native::{Workspace, check_workspace};
    let validate = |n: usize, d: usize, x: &[f64], y: &[f64], queries: Option<(usize, &[f64])>| {
        if x.len() < n.saturating_mul(d)
            || y.len() < n
            || queries.is_some_and(|(m, xe)| xe.len() < m.saturating_mul(d))
        {
            return Err(EvalError::TypeError("invalid loess dimensions"));
        }
        Ok(())
    };
    let mut updates: Vec<(usize, ValueId)> = Vec::new();
    match symbol {
        "loess_raw" => {
            if values.len() != 24 {
                return Err(EvalError::TypeError("loess_raw expects 24 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let weights = real_arg(heap, values, 2);
            let robust = real_arg(heap, values, 3);
            let d = int_arg(heap, values, 4).max(1) as usize;
            let n = int_arg(heap, values, 5).max(0) as usize;
            let span = scalar_real_arg(heap, values, 6);
            let degree = int_arg(heap, values, 7).max(0) as usize;
            let cell_effective = scalar_real_arg(heap, values, 11);
            let surf = string_arg(heap, interner, values, 12);
            let setlf = int_arg(heap, values, 23) != 0;
            // The C entry receives span*cell in wv(2). loessf's driver keeps
            // the R-level control cell and performs that multiplication in its
            // ntol calculation, so recover the control value here.
            let cell = if span != 0.0 {
                cell_effective / span
            } else {
                cell_effective
            };
            validate(n, d, &x, &y, None)?;
            check_workspace(
                heap,
                n,
                d,
                if surf.starts_with("interpolate/") {
                    Workspace::Interpolate {
                        span,
                        predictions: 0,
                    }
                } else {
                    Workspace::Direct {
                        queries: n,
                        matrices: if surf.ends_with("/exact") { 3 } else { 1 },
                    }
                },
            )?;
            let out = r_stats::loess_native::raw(
                &y, &x, &weights, &robust, d, n, span, degree, cell, &surf, setlf,
            );
            if let Some(v) = out.fitted {
                updates.push((13, replace_real_prefix(heap, values[13], &v)));
            }
            if let Some(v) = out.parameter {
                updates.push((14, replace_integer_prefix(heap, values[14], &v)));
            }
            if let Some(v) = out.a {
                updates.push((15, replace_integer_prefix(heap, values[15], &v)));
            }
            if let Some(v) = out.xi {
                updates.push((16, replace_real_prefix(heap, values[16], &v)));
            }
            if let Some(v) = out.vert {
                updates.push((17, replace_real_prefix(heap, values[17], &v)));
            }
            if let Some(v) = out.vval {
                updates.push((18, replace_real_prefix(heap, values[18], &v)));
            }
            if let Some(v) = out.diagonal {
                updates.push((19, replace_real_prefix(heap, values[19], &v)));
            }
            if let Some(v) = out.trl {
                updates.push((20, replace_real_prefix(heap, values[20], &[v])));
            }
            if let Some(v) = out.delta1 {
                updates.push((21, replace_real_prefix(heap, values[21], &[v])));
            }
            if let Some(v) = out.delta2 {
                updates.push((22, replace_real_prefix(heap, values[22], &[v])));
            }
        }
        "loess_dfit" => {
            if values.len() != 13 {
                return Err(EvalError::TypeError("loess_dfit expects 13 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let xe = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let span = scalar_real_arg(heap, values, 4);
            let degree = int_arg(heap, values, 5).max(0) as usize;
            let d = int_arg(heap, values, 9).max(1) as usize;
            let n = int_arg(heap, values, 10).max(0) as usize;
            let m = int_arg(heap, values, 11).max(0) as usize;
            validate(n, d, &x, &y, Some((m, &xe)))?;
            check_workspace(
                heap,
                n,
                d,
                Workspace::Direct {
                    queries: m,
                    matrices: 1,
                },
            )?;
            let fit = r_stats::loess_native::dfit(&y, &x, &xe, &weights, span, degree, d, n, m);
            updates.push((12, replace_real_prefix(heap, values[12], &fit)));
        }
        "loess_dfitse" => {
            if values.len() != 16 {
                return Err(EvalError::TypeError("loess_dfitse expects 16 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let xe = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let robust = real_arg(heap, values, 4);
            let family = int_arg(heap, values, 5);
            let span = scalar_real_arg(heap, values, 6);
            let degree = int_arg(heap, values, 7).max(0) as usize;
            let d = int_arg(heap, values, 11).max(1) as usize;
            let n = int_arg(heap, values, 12).max(0) as usize;
            let m = int_arg(heap, values, 13).max(0) as usize;
            validate(n, d, &x, &y, Some((m, &xe)))?;
            check_workspace(
                heap,
                n,
                d,
                Workspace::Direct {
                    queries: m,
                    matrices: 2,
                },
            )?;
            let (fit, l) = r_stats::loess_native::dfitse(
                &y, &x, &xe, &weights, &robust, family, span, degree, d, n, m,
            );
            updates.push((14, replace_real_prefix(heap, values[14], &fit)));
            updates.push((15, replace_real_prefix(heap, values[15], &l)));
        }
        "loess_ifit" => {
            if values.len() != 8 {
                return Err(EvalError::TypeError("loess_ifit expects 8 arguments").into());
            }
            let parameter: Vec<i32> = strict_integer_vector(heap, values[0]).unwrap_or_default();
            let a: Vec<i32> = strict_integer_vector(heap, values[1]).unwrap_or_default();
            let xi = real_arg(heap, values, 2);
            let vert = real_arg(heap, values, 3);
            let vval = real_arg(heap, values, 4);
            let m = int_arg(heap, values, 5).max(0) as usize;
            let xe = real_arg(heap, values, 6);
            let fit = r_stats::loess_native::ifit(&parameter, &a, &xi, &vert, &vval, &xe, m)
                .ok_or_else(|| {
                    EvalError::Condition("invalid or corrupted loess object".to_string())
                })?;
            updates.push((7, replace_real_prefix(heap, values[7], &fit)));
        }
        "loess_ise" => {
            if values.len() != 15 {
                return Err(EvalError::TypeError("loess_ise expects 15 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let xe = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let span = scalar_real_arg(heap, values, 4);
            let degree = int_arg(heap, values, 5).max(0) as usize;
            let cell_effective = scalar_real_arg(heap, values, 9);
            let d = int_arg(heap, values, 10).max(1) as usize;
            let n = int_arg(heap, values, 11).max(0) as usize;
            let m = int_arg(heap, values, 12).max(0) as usize;
            let cell = if span != 0.0 {
                cell_effective / span
            } else {
                cell_effective
            };
            validate(n, d, &x, &y, Some((m, &xe)))?;
            check_workspace(
                heap,
                n,
                d,
                Workspace::Interpolate {
                    span,
                    predictions: m,
                },
            )?;
            let l = r_stats::loess_native::ise(&y, &x, &xe, &weights, span, degree, cell, d, n, m);
            // loess_ise leaves fit untouched and writes only L (argument 14).
            updates.push((14, replace_real_prefix(heap, values[14], &l)));
        }
        _ => return Err(EvalError::TypeError("registered native routine is not wired").into()),
    }
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn loess_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    symbol: &str,
) -> EvalResult {
    let mut updates = Vec::new();
    match symbol {
        "lowesw" => {
            if values.len() != 4 {
                return Err(EvalError::TypeError("lowesw expects 4 arguments").into());
            }
            let resid = real_arg(heap, values, 0);
            let robust = r_stats::loessf::lowesw(&resid);
            updates.push((2, replace_real_prefix(heap, values[2], &robust)));
        }
        "lowesp" => {
            if values.len() != 7 {
                return Err(EvalError::TypeError("lowesp expects 7 arguments").into());
            }
            let y = real_arg(heap, values, 1);
            let fitted = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let robust = real_arg(heap, values, 4);
            let pseudo = r_stats::loessf::lowesp(&y, &fitted, &weights, &robust);
            updates.push((6, replace_real_prefix(heap, values[6], &pseudo)));
        }
        _ => return Err(EvalError::TypeError("registered native routine is not wired").into()),
    }
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn integrate_dqagi_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 7 {
        return Err(EvalError::TypeError("call_dqagi expects 7 arguments").into());
    }
    let closure = values[0];
    let rho = values[1];
    let bound = scalar_numeric_value(heap, values[2]);
    let inf = first_as_integer(heap, values[3]);
    let epsabs = scalar_numeric_value(heap, values[4]);
    let epsrel = scalar_numeric_value(heap, values[5]);
    let limit = first_as_integer(heap, values[6]).max(0) as usize;

    let outcome = {
        let mut integrand = |xs: &mut [f64]| -> Result<(), String> {
            let xv = heap.alloc(RObject::Real(xs.to_vec()));
            let cell = heap.alloc(RObject::Pairlist {
                car: xv,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: closure,
                cdr: cell,
                tag: ValueId::NIL,
            });
            let result = eval(heap, interner, call, rho)
                .map_err(|_| "integrand evaluation error".to_string())?;
            let vals = reals_of_value(heap, result)
                .map_err(|_| "evaluation of function gave a result of wrong type".to_string())?;
            if vals.len() != xs.len() {
                return Err("evaluation of function gave a result of wrong length".to_string());
            }
            if vals.iter().any(|v| !v.is_finite()) {
                return Err("non-finite function value".to_string());
            }
            xs.copy_from_slice(&vals);
            Ok(())
        };
        match r_stats::integrate::rdqagi(&mut integrand, bound, inf, epsabs, epsrel, limit) {
            Ok(outcome) => outcome,
            Err(message) => return Err(EvalError::Condition(message).into()),
        }
    };

    let value = heap.alloc(RObject::Real(vec![outcome.value]));
    let abs_error = heap.alloc(RObject::Real(vec![outcome.abs_error]));
    let subdivisions = heap.alloc(RObject::Integer(vec![outcome.subdivisions]));
    let ierr = heap.alloc(RObject::Integer(vec![outcome.ierr]));
    named_list(
        heap,
        interner,
        vec![
            ("value", value),
            ("abs.error", abs_error),
            ("subdivisions", subdivisions),
            ("ierr", ierr),
        ],
    )
}

fn integrate_dqags_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 7 {
        return Err(EvalError::TypeError("call_dqags expects 7 arguments").into());
    }
    let closure = values[0];
    let rho = values[1];
    let lower = scalar_numeric_value(heap, values[2]);
    let upper = scalar_numeric_value(heap, values[3]);
    let epsabs = scalar_numeric_value(heap, values[4]);
    let epsrel = scalar_numeric_value(heap, values[5]);
    let limit = first_as_integer(heap, values[6]).max(0) as usize;

    let outcome = {
        let mut integrand = |xs: &mut [f64]| -> Result<(), String> {
            let xv = heap.alloc(RObject::Real(xs.to_vec()));
            let cell = heap.alloc(RObject::Pairlist {
                car: xv,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: closure,
                cdr: cell,
                tag: ValueId::NIL,
            });
            let result = eval(heap, interner, call, rho)
                .map_err(|_| "integrand evaluation error".to_string())?;
            let vals = reals_of_value(heap, result)
                .map_err(|_| "evaluation of function gave a result of wrong type".to_string())?;
            if vals.len() != xs.len() {
                return Err("evaluation of function gave a result of wrong length".to_string());
            }
            if vals.iter().any(|v| !v.is_finite()) {
                return Err("non-finite function value".to_string());
            }
            xs.copy_from_slice(&vals);
            Ok(())
        };
        match r_stats::integrate::rdqags(&mut integrand, lower, upper, epsabs, epsrel, limit) {
            Ok(outcome) => outcome,
            Err(message) => return Err(EvalError::Condition(message).into()),
        }
    };

    let value = heap.alloc(RObject::Real(vec![outcome.value]));
    let abs_error = heap.alloc(RObject::Real(vec![outcome.abs_error]));
    let subdivisions = heap.alloc(RObject::Integer(vec![outcome.subdivisions]));
    let ierr = heap.alloc(RObject::Integer(vec![outcome.ierr]));
    named_list(
        heap,
        interner,
        vec![
            ("value", value),
            ("abs.error", abs_error),
            ("subdivisions", subdivisions),
            ("ierr", ierr),
        ],
    )
}

const COUNTFIELDS_EOF: i32 = -1;
const COUNTFIELDS_NO_COMMENT: i32 = 100000;

struct CountfieldsScanner<'a> {
    bytes: &'a [u8],
    position: usize,
    save: i32,
    comment: i32,
}

impl<'a> CountfieldsScanner<'a> {
    fn raw_char(&mut self) -> i32 {
        if self.position >= self.bytes.len() {
            COUNTFIELDS_EOF
        } else {
            let out = self.bytes[self.position] as i32;
            self.position += 1;
            out
        }
    }

    fn scan_char(&mut self, in_quote: bool) -> i32 {
        let mut next = if self.save != 0 {
            let out = self.save;
            self.save = 0;
            out
        } else {
            self.raw_char()
        };
        if next == self.comment && !in_quote {
            loop {
                next = self.raw_char();
                if next == b'\n' as i32 || next == COUNTFIELDS_EOF {
                    break;
                }
            }
        }
        next
    }

    fn unscan(&mut self, c: i32) {
        self.save = c;
    }
}

fn countfields_string_scalar(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    _argument: &str,
) -> Result<String, EvalError> {
    match heap.object(value) {
        Some(RObject::String(values)) if !values.is_empty() => {
            Ok(interner.string_text(values[0]).to_string())
        }
        _ => Err(EvalError::TypeError("invalid scan argument")),
    }
}

fn countfields_integer_scalar(heap: &Heap, value: ValueId) -> i32 {
    match heap.object(value) {
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(i32::MIN),
        Some(RObject::Real(values)) => values
            .first()
            .map(|v| if v.is_nan() { i32::MIN } else { *v as i32 })
            .unwrap_or(i32::MIN),
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(i32::MIN),
        _ => i32::MIN,
    }
}

fn countfields_logical_scalar(heap: &Heap, value: ValueId) -> i32 {
    match heap.object(value) {
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(i32::MIN),
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(i32::MIN),
        _ => i32::MIN,
    }
}

fn countfields_is_space(c: i32) -> bool {
    matches!(c, 9..=13) || c == b' ' as i32
}

fn scan_countfields_bytes(
    bytes: &[u8],
    separator: i32,
    quoteset: &[u8],
    skip: i32,
    blank_lines_skip: i32,
    comment: i32,
) -> Result<Vec<i32>, String> {
    let mut scanner = CountfieldsScanner {
        bytes,
        position: 0,
        save: 0,
        comment,
    };
    let mut counts = Vec::new();
    for _ in 0..skip.max(0) {
        loop {
            let c = scanner.scan_char(false);
            if c == b'\n' as i32 || c == COUNTFIELDS_EOF {
                break;
            }
        }
    }

    let mut nfields: i32 = 0;
    let mut quote: i32 = 0;
    loop {
        let c = scanner.scan_char(quote != 0);
        if c == COUNTFIELDS_EOF {
            if nfields != 0 {
                counts.push(nfields);
            }
            break;
        }
        if c == b'\n' as i32 {
            if quote != 0 {
                counts.push(i32::MIN);
            } else if nfields != 0 || blank_lines_skip == 0 {
                counts.push(nfields);
                nfields = 0;
            }
            continue;
        }
        if separator != 0 {
            if nfields == 0 {
                nfields = 1;
            }
            if quote != 0 && c == quote {
                quote = 0;
            } else if quoteset.iter().any(|&q| q as i32 == c) {
                quote = c;
            }
            if c == separator && quote == 0 {
                nfields = nfields
                    .checked_add(1)
                    .ok_or_else(|| "too many fields in line".to_string())?;
            }
        } else if !countfields_is_space(c) {
            if quoteset.iter().any(|&q| q as i32 == c) {
                let opening_line = counts.len() + 1;
                loop {
                    let c2 = scanner.scan_char(true);
                    if c2 == c {
                        break;
                    }
                    if c2 == COUNTFIELDS_EOF {
                        return Err(format!(
                            "quoted string on line {opening_line} terminated by EOF"
                        ));
                    }
                    if c2 == b'\n' as i32 {
                        counts.push(i32::MIN);
                    }
                }
            } else {
                loop {
                    let c2 = scanner.scan_char(false);
                    if c2 == COUNTFIELDS_EOF {
                        scanner.unscan(b'\n' as i32);
                        break;
                    }
                    if countfields_is_space(c2) {
                        scanner.unscan(c2);
                        break;
                    }
                }
            }
            nfields = nfields
                .checked_add(1)
                .ok_or_else(|| "too many fields in line".to_string())?;
        }
    }
    Ok(counts)
}

/// One central-directory entry of a zip archive exactly as minizip's
/// unz_file_info64 arranges.
struct ZipEntry {
    name: String,
    method: u16,
    compressed_size: u64,
    uncompressed_size: u64,
    local_offset: u64,
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
}

/// Parse the end-of-central-directory and central directory exactly as
/// minizip's unzOpen64 arranges — the record located by scanning the
/// archive's tail for the 0x06054b50 signature.
fn zip_central_directory(bytes: &[u8]) -> Result<Vec<ZipEntry>, ()> {
    let le16 = |at: usize| -> u16 { u16::from_le_bytes([bytes[at], bytes[at + 1]]) };
    let le32 = |at: usize| -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    let tail_start = bytes.len().saturating_sub(65557 + 22);
    let mut eocd = None;
    let mut at = bytes.len().saturating_sub(22);
    loop {
        if bytes.len() >= at + 22 && le32(at) == 0x0605_4b50 {
            eocd = Some(at);
            break;
        }
        if at == tail_start || at == 0 {
            break;
        }
        at -= 1;
    }
    let Some(eocd) = eocd else {
        return Err(());
    };
    let count = le16(eocd + 10) as usize;
    let mut offset = le32(eocd + 16) as usize;
    let mut entries = Vec::new();
    for _ in 0..count {
        if offset.saturating_add(46) > bytes.len() || le32(offset) != 0x0201_4b50 {
            return Err(());
        }
        let method = le16(offset + 10);
        let dos_time = le16(offset + 12) as u32;
        let dos_date = le16(offset + 14) as u32;
        let compressed_size = le32(offset + 20) as u64;
        let uncompressed_size = le32(offset + 24) as u64;
        let name_len = le16(offset + 28) as usize;
        let extra_len = le16(offset + 30) as usize;
        let comment_len = le16(offset + 32) as usize;
        let local_offset = le32(offset + 42) as u64;
        if offset.saturating_add(46 + name_len + extra_len + comment_len) > bytes.len() {
            return Err(());
        }
        let name = String::from_utf8_lossy(&bytes[offset + 46..offset + 46 + name_len]).to_string();
        entries.push(ZipEntry {
            name,
            method,
            compressed_size,
            uncompressed_size,
            local_offset,
            year: (dos_date >> 9) + 1980,
            month: (dos_date >> 5) & 0xF,
            day: dos_date & 0x1F,
            hour: dos_time >> 11,
            minute: (dos_time >> 5) & 0x3F,
        });
        offset += 46 + name_len + extra_len + comment_len;
    }
    Ok(entries)
}

/// Read a single stored or deflate member from a zip archive for `unz()`.
pub(crate) fn read_zip_member(
    heap: &Heap,
    zipfile: &str,
    member: &str,
) -> Result<Vec<u8>, RSignal> {
    let bytes = r_core::vfile::read_file(heap, zipfile).map_err(|_| {
        RSignal::Error(EvalError::Condition(format!(
            "cannot open zip file '{zipfile}'"
        )))
    })?;
    let entries = zip_central_directory(&bytes).map_err(|_| {
        RSignal::Error(EvalError::Condition(format!(
            "cannot open zip file '{zipfile}'"
        )))
    })?;
    let Some(entry) = entries.iter().find(|e| e.name == member) else {
        return Err(EvalError::Condition(format!(
            "cannot open the connection: '{member}' not found in '{zipfile}'"
        ))
        .into());
    };
    let local = entry.local_offset as usize;
    if local.saturating_add(30) > bytes.len() {
        return Err(EvalError::Condition("corrupt zip entry".to_string()).into());
    }
    let le16 = |at: usize| -> u16 { u16::from_le_bytes([bytes[at], bytes[at + 1]]) };
    let le32 = |at: usize| -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    if le32(local) != 0x0403_4b50 {
        return Err(EvalError::Condition("corrupt zip entry".to_string()).into());
    }
    let name_len = le16(local + 26) as usize;
    let extra_len = le16(local + 28) as usize;
    let data_start = local.saturating_add(30 + name_len + extra_len);
    let data_end = data_start.saturating_add(entry.compressed_size as usize);
    if data_end > bytes.len() {
        return Err(EvalError::Condition("corrupt zip entry".to_string()).into());
    }
    heap.check_allocation(entry.uncompressed_size as usize, 1)?;
    match entry.method {
        0 if entry.compressed_size == entry.uncompressed_size => {
            Ok(bytes[data_start..data_end].to_vec())
        }
        8 => {
            use flate2::read::DeflateDecoder;
            use std::io::Read;
            let mut decoder =
                DeflateDecoder::new(&bytes[data_start..data_end]).take(entry.uncompressed_size + 1);
            let mut out = Vec::new();
            decoder
                .read_to_end(&mut out)
                .map_err(|_| EvalError::Condition("corrupt deflate stream in zip".to_string()))?;
            if out.len() as u64 != entry.uncompressed_size {
                return Err(
                    EvalError::Condition("corrupt deflate stream in zip".to_string()).into(),
                );
            }
            Ok(out)
        }
        _ => Err(EvalError::Condition("unsupported zip compression method".to_string()).into()),
    }
}

/// GNU dounzip.c's Runzip exactly — the internal unzip adapter validating
/// its arguments in GNU's order, listing the archive exactly as ziplist
/// arranges, and extracting stored/deflate members exactly as zipunzip
/// arranges.
fn unzip_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let string_scalar = |value: ValueId, what: &str| -> Result<String, RSignal> {
        match heap.object(value) {
            Some(RObject::String(vals)) if vals.len() == 1 => {
                Ok(interner.string_text(vals[0]).to_string())
            }
            _ => Err(EvalError::Condition(format!("invalid '{what}' argument")).into()),
        }
    };
    let logical_scalar = |value: ValueId, what: &str| -> Result<bool, RSignal> {
        let v = match heap.object(value) {
            Some(RObject::Logical(vals)) if vals.len() == 1 => vals[0],
            _ => {
                return Err(EvalError::Condition(format!("invalid '{what}' argument")).into());
            }
        };
        if v == r_core::object::NA_INTEGER {
            return Err(EvalError::Condition(format!("invalid '{what}' argument")).into());
        }
        Ok(v != 0)
    };
    if values.len() != 7 {
        return Err(incorrect_foreign_count("unzip", values.len(), 7));
    }
    let zipfile = match heap.object(values[0]) {
        Some(RObject::String(vals)) if vals.len() == 1 => interner.string_text(vals[0]).to_string(),
        _ => return Err(EvalError::Condition("invalid zip name argument".to_string()).into()),
    };
    let wanted: Vec<String> = match heap.object(values[1]) {
        Some(RObject::Nil) | None => Vec::new(),
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|s| interner.string_text(*s).to_string())
            .collect(),
        _ => return Err(EvalError::Condition("invalid 'files' argument".to_string()).into()),
    };
    let exdir = string_scalar(values[2], "exdir")?;
    let directory_exists = if heap.io.browser_files_enabled {
        r_core::vfile::browser_dir_exists(heap, &exdir)
    } else {
        r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), &exdir)
            .is_some_and(|dir| std::path::Path::new(&dir).is_dir())
    };
    if !directory_exists {
        return Err(EvalError::Condition("'exdir' does not exist".to_string()).into());
    }
    let list = logical_scalar(values[3], "list")?;
    let overwrite = logical_scalar(values[4], "overwrite")?;
    let junkpaths = logical_scalar(values[5], "junkpaths")?;
    let _set_times = logical_scalar(values[6], "setTimes")?;
    let bytes = r_core::vfile::read_file(heap, &zipfile).map_err(|_| {
        RSignal::Error(EvalError::Condition(format!(
            "zip file '{zipfile}' cannot be opened"
        )))
    })?;
    let entries = zip_central_directory(&bytes).map_err(|_| {
        RSignal::Error(EvalError::Condition(format!(
            "zip file '{zipfile}' cannot be opened"
        )))
    })?;
    if list {
        // ziplist exactly — names, uncompressed lengths, and the
        // "%Y-%m-%d %H:%M" date strings the R-level wrapper parses.
        let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
        let lengths: Vec<f64> = entries.iter().map(|e| e.uncompressed_size as f64).collect();
        let dates: Vec<String> = entries
            .iter()
            .map(|e| {
                format!(
                    "{}-{:02}-{:02} {:02}:{:02}",
                    e.year, e.month, e.day, e.hour, e.minute
                )
            })
            .collect();
        let name_ids: Vec<_> = names.iter().map(|n| interner.intern_string(n)).collect();
        let date_ids: Vec<_> = dates.iter().map(|d| interner.intern_string(d)).collect();
        let items = vec![
            heap.alloc(RObject::String(name_ids)),
            heap.alloc(RObject::Real(lengths)),
            heap.alloc(RObject::String(date_ids)),
        ];
        return Ok(heap.alloc(RObject::List(items)));
    }
    // zipunzip exactly — stored and deflate members extracted under exdir,
    // junkpaths flattening the member's directory portion exactly as
    // minizip arranges.
    let mut extracted: Vec<String> = Vec::new();
    let mut missing = false;
    for want in if wanted.is_empty() {
        entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>()
    } else {
        wanted.clone()
    } {
        let Some(entry) = entries.iter().find(|e| e.name == want) else {
            missing = true;
            continue;
        };
        let local = entry.local_offset as usize;
        if local.saturating_add(30) > bytes.len() {
            continue;
        }
        let le16 = |at: usize| -> u16 { u16::from_le_bytes([bytes[at], bytes[at + 1]]) };
        let le32 = |at: usize| -> u32 {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        if le32(local) != 0x0403_4b50 {
            continue;
        }
        let name_len = le16(local + 26) as usize;
        let extra_len = le16(local + 28) as usize;
        let data_start = local.saturating_add(30 + name_len + extra_len);
        let data_end = data_start.saturating_add(entry.compressed_size as usize);
        if data_end > bytes.len() {
            continue;
        }
        heap.check_allocation(entry.uncompressed_size as usize, 1)?;
        let payload: Vec<u8> = match entry.method {
            0 if entry.compressed_size == entry.uncompressed_size => {
                bytes[data_start..data_end].to_vec()
            }
            8 => {
                use flate2::read::DeflateDecoder;
                use std::io::Read;
                let mut decoder = DeflateDecoder::new(&bytes[data_start..data_end])
                    .take(entry.uncompressed_size + 1);
                let mut out = Vec::new();
                if decoder.read_to_end(&mut out).is_err()
                    || out.len() as u64 != entry.uncompressed_size
                {
                    continue;
                }
                out
            }
            _ => continue,
        };
        let relative = if junkpaths {
            entry
                .name
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&entry.name)
                .to_string()
        } else {
            entry.name.clone()
        };
        if entry.name.ends_with('/') {
            continue;
        }
        // Archive members are relative to the extraction directory.
        let member = std::path::Path::new(&relative);
        if member.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        }) {
            return Err(EvalError::TypeError("invalid archive member path").into());
        }
        let target = std::path::Path::new(&exdir).join(member);
        let Some(path) = target.to_str() else {
            continue;
        };
        if !overwrite && r_core::vfile::file_exists(heap, path) {
            continue;
        }
        if heap.io.browser_files_enabled {
            if let Some(parent) = target.parent().and_then(|p| p.to_str())
                && !r_core::vfile::browser_dir_exists(heap, parent)
            {
                let _ = r_core::vfile::browser_create_dir(heap, parent, true);
            }
        } else if let Some(host) =
            r_core::path_policy::resolve_host_write_path(heap.io.path_policy.as_ref(), path)
            && let Some(parent) = std::path::Path::new(&host).parent()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        if r_core::vfile::write_file(heap, path, &payload).is_ok() {
            extracted.push(relative);
        }
    }
    if missing {
        super::conditions::signal_warning(
            heap,
            interner,
            "requested file not found in the zip file",
            caller_env_global(heap),
        )?;
    }
    let name_ids: Vec<_> = extracted
        .iter()
        .map(|n| interner.intern_string(n))
        .collect();
    Ok(heap.alloc(RObject::String(name_ids)))
}

fn caller_env_global(heap: &Heap) -> ValueId {
    heap.eval
        .contexts
        .last()
        .map(|ctx| ctx.frame)
        .unwrap_or(heap.packages.base_env_id.unwrap_or(ValueId::NIL))
}

fn countfields_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "countfields";
    if values.len() != 6 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 6));
    }
    let file = values[0];
    let separator_text = countfields_string_scalar(heap, interner, values[1], "sep")?;
    let quotes_text = countfields_string_scalar(heap, interner, values[2], "quote")?;
    let skip = countfields_integer_scalar(heap, values[3]).max(0);
    let blank_lines_skip = {
        let value = countfields_logical_scalar(heap, values[4]);
        if value == i32::MIN { 1 } else { value }
    };
    let comment_text = countfields_string_scalar(heap, interner, values[5], "comment.char")?;
    if comment_text.len() > 1 {
        return Err(EvalError::TypeError("invalid 'comment.char' argument").into());
    }
    let comment = comment_text
        .as_bytes()
        .first()
        .map_or(COUNTFIELDS_NO_COMMENT, |&byte| i32::from(byte));
    let separator = separator_text
        .as_bytes()
        .first()
        .map_or(0, |&byte| i32::from(byte));
    let quotes = quotes_text.as_bytes()[..quotes_text.len().min(9)].to_vec();

    let was_open = super::connections::with_conn(heap, file, |state| state.open)
        .ok_or(EvalError::TypeError("invalid connection"))?;
    super::connections::ensure_file_read_open(heap, file)?;
    let window = super::connections::read_window(heap, file, super::connections::Request::All)?;
    let outcome = super::connections::with_conn(heap, file, |state| {
        if !state.readable {
            return Err("cannot read from this connection".to_string());
        }
        let bytes = state.remaining(&window);
        let counts =
            scan_countfields_bytes(bytes, separator, &quotes, skip, blank_lines_skip, comment)?;
        state.cursor += bytes.len();
        Ok(counts)
    });
    let counts = match outcome {
        Some(Ok(counts)) => counts,
        Some(Err(message)) => {
            if !was_open {
                let _ = super::connections::with_conn(heap, file, |state| state.close_input());
            }
            return Err(EvalError::Condition(message).into());
        }
        None => return Err(EvalError::TypeError("invalid connection").into()),
    };
    if !was_open {
        let _ = super::connections::with_conn(heap, file, |state| {
            state.close_input();
            state.cursor = 0;
        });
    }
    if counts.is_empty() {
        return Ok(ValueId::NIL);
    }
    Ok(heap.alloc(RObject::Integer(counts)))
}

pub fn foreign_interface_stub(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    primitive: PrimitiveId,
) -> EvalResult {
    registration::invoke(
        heap,
        interner,
        primitive,
        args,
        caller_env,
        |heap, interner, args| {
            if primitive == DOT_CALL
                && let Some((address, data, _)) = pairlist_parts(heap, args)
                && let Some(registration) = native_registration_of(heap, address)
                && registration.package == "base"
            {
                // The checked symbol selected by registration::invoke owns
                // both the interface and arity. Pass only its actual arguments.
                let handler = match registration.symbol {
                    "R_addTaskCallback" => evaluation::add_task_callback_builtin,
                    "R_getTaskCallbackNames" => evaluation::get_task_callback_names_builtin,
                    "R_removeTaskCallback" => evaluation::remove_task_callback_builtin,
                    _ => return Err(EvalError::TypeError("unknown base callback").into()),
                };
                return handler(heap, interner, data, caller_env);
            }
            if matches!(primitive, DOT_CALL | EXTERNAL_GRAPHICS) {
                return super::call_primitive_cold(heap, interner, primitive, args, caller_env);
            }
            dispatch_foreign(heap, interner, args, caller_env, primitive)
        },
    )
}

fn dispatch_foreign(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    primitive: PrimitiveId,
) -> EvalResult {
    if primitive == DOT_EXTERNAL {
        let operands = raw_args(heap, args);
        if !operands.is_empty() {
            let routine_value = eval(heap, interner, operands[0], caller_env)?;
            let routine = force_if_promise(heap, interner, routine_value)?;
            if let Some(registration) = native_registration_of(heap, routine) {
                if registration.package == "utils"
                    && matches!(registration.symbol, "Rprof" | "Rprofmem")
                {
                    // GNU's disabled do_Rprof and do_Rprofmem are registered
                    // routines. .External still evaluates the actuals first,
                    // without inspecting, materializing or opening a filename.
                    let roots = heap.eval.eval_roots.frame();
                    for (index, &expr) in operands.iter().enumerate().skip(1) {
                        if expr == ValueId::MISSING {
                            return Err(EvalError::Condition(format!(
                                "argument {} is empty",
                                index + 1
                            ))
                            .into());
                        }
                        let value = eval(heap, interner, expr, caller_env)?;
                        roots.protect(force_if_promise(heap, interner, value)?);
                    }
                    return Err(EvalError::TypeError(if registration.symbol == "Rprof" {
                        "R profiling is not available on this system"
                    } else {
                        "memory profiling is not available on this system"
                    })
                    .into());
                }
                // stats/src/complete_cases.c consumes the evaluated tail of
                // .External's pairlist. The shared implementation forces each
                // argument once, including promises cached by PACKAGE handling.
                if registration.package == "stats"
                    && registration.interface == "External"
                    && registration.symbol == "compcases"
                {
                    let (_, data, _) =
                        pairlist_parts(heap, args).expect("routine argument evaluated");
                    return dataframe::complete_cases_builtin(heap, interner, data, caller_env);
                }
                if registration.package == "stats"
                    && registration.interface == "External"
                    && matches!(registration.symbol, "doD" | "deriv")
                {
                    if operands.len() - 1 != registration.arity as usize {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            operands.len() - 1,
                            registration.arity as usize,
                        ));
                    }
                    let roots = heap.eval.eval_roots.frame();
                    roots.protect(args);
                    return stats_native::derivative_external(
                        heap,
                        interner,
                        &operands[1..],
                        caller_env,
                    );
                }
                if registration.package == "graphics"
                    && matches!(registration.symbol, "C_convertX" | "C_convertY")
                {
                    let (_, rest, _) =
                        pairlist_parts(heap, args).expect("routine argument evaluated");
                    return r_graphics::grconvert_external(
                        heap,
                        interner,
                        rest,
                        caller_env,
                        registration.symbol == "C_convertX",
                    );
                }
                if registration.package == "grDevices"
                    && registration.interface == "External"
                    && matches!(registration.symbol, "PDF" | "PostScript")
                {
                    let roots = heap.eval.eval_roots.frame();
                    roots.protect(args);
                    roots.protect(caller_env);
                    let (_, rest, _) =
                        pairlist_parts(heap, args).expect("routine argument evaluated");
                    let actual = operands.len() - 1;
                    let values = r_core::prim::eval_args_rooted(
                        heap, interner, rest, caller_env, actual, &roots,
                    )?;
                    if actual != registration.arity as usize {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            actual,
                            registration.arity as usize,
                        ));
                    }
                    return r_graphics::vector_device_external(
                        heap,
                        interner,
                        &values,
                        registration.symbol == "PDF",
                    );
                }
                if registration.package == "grDevices" && registration.symbol == "devsize" {
                    // registration::invoke has already forced any extra actuals
                    // and checked the registered zero arity.
                    return r_graphics::device_size_external(heap, interner, caller_env);
                }
                if registration.package == "grDevices" && registration.symbol == "devcap" {
                    if operands.len() != 2 {
                        return Err(incorrect_foreign_count("devcap", operands.len() - 1, 1));
                    }
                    let template = eval(heap, interner, operands[1], caller_env)?;
                    force_if_promise(heap, interner, template)?;
                    return r_graphics::device_capabilities(heap, interner, caller_env);
                }
                if registration.package == "grDevices"
                    && registration.symbol == "devcontrol"
                    && operands.len() == 2
                {
                    let flag = eval(heap, interner, operands[1], caller_env)?;
                    let flag = gnu_boolean_scalar(heap, interner, flag)?;
                    heap.graphics.set_display_list_recording(flag);
                    heap.eval.visible = false;
                    return Ok(ValueId::NIL);
                }
                if registration.package == "grDevices"
                    && registration.symbol == "devholdflush"
                    && operands.len() == 2
                {
                    // Devices without a holdflush callback answer zero exactly
                    // as GNU's devholdflush fallback. The headless device is
                    // such a device: accepting the call is what lets the
                    // package's R-level plotting methods bracket their output
                    // with dev.hold()/on.exit(dev.flush()).
                    let level = eval(heap, interner, operands[1], caller_env)?;
                    let _ = force_if_promise(heap, interner, level)?;
                    return Ok(heap.alloc(RObject::Integer(vec![0])));
                }
                if registration.package == "utils" && registration.symbol == "unzip" {
                    let mut values = Vec::new();
                    for expr in &operands[1..] {
                        let value = eval(heap, interner, *expr, caller_env)?;
                        values.push(force_if_promise(heap, interner, value)?);
                    }
                    return unzip_native_adapter(heap, interner, &values);
                }
                if registration.package == "utils"
                    && matches!(registration.symbol, "countfields" | "readtablehead")
                {
                    let roots = heap.eval.eval_roots.frame();
                    let mut values = Vec::new();
                    for expr in &operands[1..] {
                        let value = eval(heap, interner, *expr, caller_env)?;
                        values.push(roots.protect(force_if_promise(heap, interner, value)?));
                    }
                    if registration.symbol == "readtablehead" {
                        return super::connections::table_header::read(
                            heap, interner, &values, caller_env,
                        );
                    }
                    return countfields_native_adapter(heap, interner, &values);
                }
                if registration.package == "utils" && registration.symbol == "octsize" {
                    if operands.len() != 2 {
                        return Err(incorrect_foreign_count("octsize", operands.len() - 1, 1));
                    }
                    let val = eval(heap, interner, operands[1], caller_env)?;
                    let val = force_if_promise(heap, interner, val)?;
                    let mut s = first_real(heap, val)?;
                    if !s.is_finite() || s < 0.0 {
                        return Err(EvalError::Condition(
                            "size must be finite and >= 0".to_string(),
                        )
                        .into());
                    }
                    let mut ra = [0u8; 11];
                    for i in 0..11 {
                        let s2 = (s / 8.0).floor();
                        let t = s - 8.0 * s2;
                        s = s2;
                        ra[10 - i] = (48.0 + t) as u8;
                    }
                    return Ok(heap.alloc(RObject::Raw(ra.to_vec())));
                }
                if registration.package == "stats" && registration.symbol == "call_dqags" {
                    let mut values = Vec::new();
                    for expr in &operands[1..] {
                        let value = eval(heap, interner, *expr, caller_env)?;
                        values.push(force_if_promise(heap, interner, value)?);
                    }
                    return integrate_dqags_native_adapter(heap, interner, &values);
                }
                if registration.package == "stats" && registration.symbol == "call_dqagi" {
                    let mut values = Vec::new();
                    for expr in &operands[1..] {
                        let value = eval(heap, interner, *expr, caller_env)?;
                        values.push(force_if_promise(heap, interner, value)?);
                    }
                    return integrate_dqagi_native_adapter(heap, interner, &values);
                }
            }
        }
    }
    if primitive == DOT_EXTERNAL2 {
        let raw = raw_args(heap, args);
        if raw.is_empty() {
            return Err(EvalError::TypeError(".External2 requires a routine").into());
        }
        let first_value = eval(heap, interner, raw[0], caller_env)?;
        let first = force_if_promise(heap, interner, first_value)?;
        if let Some(registration) = native_registration_of(heap, first) {
            let roots = heap.eval.eval_roots.frame();
            roots.protect(first);
            roots.protect(args);
            roots.protect(caller_env);
            let mut values = Vec::new();
            for expr in &raw[1..] {
                let value = eval(heap, interner, *expr, caller_env)?;
                let value = force_if_promise(heap, interner, value)?;
                roots.protect(value);
                values.push(value);
            }
            // .External2 has GNU's PRIMPRINT=2. As in eval.c, initialize
            // visibility after evaluating the arguments. The native entry
            // can then make its own result invisible.
            heap.eval.visible = true;
            return match (registration.package, registration.symbol) {
                ("grDevices", "devAskNewPage") => {
                    let &[ask] = values.as_slice() else {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            values.len(),
                            1,
                        ));
                    };
                    r_graphics::dev_ask_new_page(heap, interner, ask, caller_env)
                }
                ("grDevices", "contourLines") => {
                    if values.len() != 4 {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            values.len(),
                            4,
                        ));
                    }
                    super::contour_grid(heap, interner, &values, caller_env, false)
                }
                ("graphics", "C_locator" | "C_identify") => {
                    input::query(heap, interner, registration.symbol, &values, caller_env)
                }
                ("graphics", "C_plot_new") => {
                    if !values.is_empty() {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            values.len(),
                            0,
                        ));
                    }
                    plot_new_primitive(heap, interner, ValueId::NIL, caller_env)
                }
                ("grDevices", "getGraphicsEventEnv" | "setGraphicsEventEnv") => {
                    let count = registration.arity as usize;
                    if values.len() != count {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            values.len(),
                            count,
                        ));
                    }
                    // Argument evaluation can run R code that closes the requested
                    // device or makes another one current. Resolve the numbered
                    // slot only after forcing every argument, as in gevents.c.
                    let number = first_as_integer(heap, values[0]);
                    if !(2..=64).contains(&number) {
                        return Err(EvalError::TypeError("invalid graphical device number").into());
                    }
                    if !heap.graphics.device_number_open(number as usize) {
                        return Err(EvalError::TypeError("invalid device").into());
                    }
                    // Portable output devices have no mouse, key or idle event
                    // source. They never retain a callback environment.
                    if let Some(&env) = values.get(1) {
                        if !matches!(heap.object(env), Some(RObject::Environment { .. })) {
                            return Err(EvalError::TypeError("internal error").into());
                        }
                        return Err(EvalError::TypeError(
                            "this graphics device does not support event handling",
                        )
                        .into());
                    }
                    Ok(ValueId::NIL)
                }
                ("grDevices", "getSnapshot") if values.is_empty() => {
                    r_graphics::graphics_snapshot(heap, interner)
                }
                ("grDevices", "playSnapshot") if values.len() == 1 => {
                    r_graphics::play_graphics_snapshot(heap, interner, values[0])
                }
                ("utils", "writetable") => write_table::write(heap, interner, &values),
                ("utils", "edit") if values.len() == 4 => {
                    return edit_native_adapter(heap, interner, &values);
                }
                ("tools", "parseRd") => rd::parse_rd_external(heap, interner, &values, caller_env),
                ("stats", "modelmatrix") => {
                    // The terms object is language. Pass the already evaluated
                    // arguments as values and resolve the private implementation
                    // in stats, even if a caller masks its name.
                    let ns = roots.protect(load_namespace_impl(heap, interner, "stats")?);
                    let symbol = interner.intern_symbol(".mm.build");
                    let binding = r_core::env::lookup_in_frame(heap, ns, symbol)
                        .ok_or(EvalError::NotCallable)?;
                    let fun = roots.protect(force_if_promise(heap, interner, binding.value)?);
                    let Some(RObject::Closure { formals, body, env }) = heap.object(fun).cloned()
                    else {
                        return Err(EvalError::NotCallable.into());
                    };
                    // model.c runs in the active R caller. Evaluate the
                    // private algorithm with its own lexical bindings but
                    // without adding a second caller to warnings or traceback.
                    // Both registered arguments are required and already forced.
                    let frame = roots.protect(r_core::env::new_environment(heap, env));
                    let mut params = formals;
                    for &value in &values {
                        let Some((_, next, tag)) = pairlist_parts(heap, params) else {
                            return Err(EvalError::NotCallable.into());
                        };
                        let Some(RObject::Symbol { name, .. }) = heap.object(tag) else {
                            return Err(EvalError::NotCallable.into());
                        };
                        let symbol = *name;
                        r_core::env::define(heap, frame, symbol, value)
                            .map_err(|_| EvalError::NotCallable)?;
                        params = next;
                    }
                    if params != ValueId::NIL {
                        return Err(EvalError::NotCallable.into());
                    }
                    eval(heap, interner, body, frame)
                }
                ("stats", "zeroin2") => {
                    stats_direct::brent::root(heap, interner, &values, caller_env)
                }
                ("stats", "do_fmin") => {
                    stats_direct::brent::minimize(heap, interner, &values, caller_env)
                }
                ("stats", "nlm") if values.len() == 11 => {
                    let call_args = value_pairlist(heap, &values);
                    nlm_fit_primitive(heap, interner, call_args, caller_env)
                }
                ("stats", "optimhess") if values.len() == 4 => {
                    return optimhess_native_adapter(heap, interner, &values, caller_env);
                }
                ("stats", "optim") if values.len() == 7 => {
                    let method = match heap.object(values[3]) {
                        Some(RObject::String(names)) if !names.is_empty() => {
                            interner.string_text(names[0]).to_string()
                        }
                        _ => String::new(),
                    };
                    if method == "Nelder-Mead" {
                        return optim_nm_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method == "CG" {
                        return optim_cg_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method == "SANN" {
                        return optim_sann_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method == "BFGS" {
                        return optim_bfgs_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method != "L-BFGS-B" {
                        return Err(EvalError::TypeError(
                            "registered native routine is not wired for this optim method",
                        )
                        .into());
                    }
                    // GNU's external argument order is par/fn/gr/method/con/lower/upper;
                    // the L-BFGS-B driver consumes par/fn/gr/lower/upper/con.
                    let reordered = [
                        values[0], values[1], values[2], values[5], values[6], values[4],
                    ];
                    let call_args = value_pairlist(heap, &reordered);
                    r_stats::optimlbfgsb::primitive(heap, interner, call_args, caller_env)
                }
                _ => Err(EvalError::TypeError("registered native routine is not wired").into()),
            };
        }
    }
    if primitive == DOT_C {
        let raw_tagged = raw_args_tagged(heap, args);
        if !raw_tagged.is_empty() {
            let first_value = eval(heap, interner, raw_tagged[0].0, caller_env)?;
            let first = force_if_promise(heap, interner, first_value)?;
            if let Some(registration) = native_registration_of(heap, first)
                && ((registration.package == "stats"
                    && matches!(
                        registration.symbol,
                        "loess_raw"
                            | "loess_dfit"
                            | "loess_dfitse"
                            | "loess_ifit"
                            | "loess_ise"
                            | "HoltWinters"
                            | "multi_burg"
                            | "multi_yw"
                            | "rcont2"
                            | "kmeans_Lloyd"
                            | "kmeans_MacQueen"
                    ))
                    || (registration.package == "nnet" && registration.interface == "C")
                    || (registration.package == "tools" && registration.symbol == "Renctest"))
            {
                let (native_tagged, naok) =
                    strip_dotcode_controls(heap, interner, &raw_tagged[1..], caller_env)?;
                let roots = heap.eval.eval_roots.frame();
                let mut values = Vec::new();
                for (expr, _) in &native_tagged {
                    let value = eval(heap, interner, *expr, caller_env)?;
                    let forced = force_if_promise(heap, interner, value)?;
                    roots.protect(forced);
                    values.push(r_core::prim::materialize_operand(heap, forced)?);
                }
                check_dotcode_buffers(heap, interner, &values, naok)?;
                if registration.package == "nnet" {
                    return nnet::call(
                        heap,
                        interner,
                        &native_tagged,
                        &values,
                        registration.symbol,
                    );
                }
                if registration.package == "tools" && registration.symbol == "Renctest" {
                    return renctest_c_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "HoltWinters" {
                    return holtwinters_c_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "multi_yw" {
                    return ar::multi_yw(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "multi_burg" {
                    return multi_burg_c_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "rcont2" {
                    return rcont2_c_native_adapter(
                        heap,
                        interner,
                        &native_tagged,
                        &values,
                        caller_env,
                    );
                }
                if matches!(registration.symbol, "kmeans_Lloyd" | "kmeans_MacQueen") {
                    return kmeans_simple_c_native_adapter(
                        heap,
                        interner,
                        &native_tagged,
                        &values,
                        registration.symbol,
                    );
                }
                return loess_c_native_adapter(
                    heap,
                    interner,
                    &native_tagged,
                    &values,
                    registration.symbol,
                );
            }
        }
    }
    if primitive == DOT_FORTRAN {
        let raw_tagged = raw_args_tagged(heap, args);
        if !raw_tagged.is_empty() {
            let first_value = eval(heap, interner, raw_tagged[0].0, caller_env)?;
            let first = force_if_promise(heap, interner, first_value)?;
            if let Some(registration) = native_registration_of(heap, first)
                && (registration.package == "base"
                    || (registration.package == "KernSmooth" && registration.symbol == "linbin")
                    || (registration.package == "stats"
                        && matches!(
                            registration.symbol,
                            "eureka"
                                | "stl"
                                | "lowesw"
                                | "lowesp"
                                | "pppred"
                                | "supsmu"
                                | "setsmu"
                                | "setppr"
                                | "smart"
                                | "hclust"
                                | "hcass2"
                                | "kmns"
                        )))
            {
                let (native_tagged, naok) =
                    strip_dotcode_controls(heap, interner, &raw_tagged[1..], caller_env)?;
                let roots = heap.eval.eval_roots.frame();
                let mut values = Vec::new();
                for (expr, _) in &native_tagged {
                    let value = eval(heap, interner, *expr, caller_env)?;
                    let forced = force_if_promise(heap, interner, value)?;
                    roots.protect(forced);
                    values.push(roots.protect(r_core::prim::materialize_operand(heap, forced)?));
                }
                check_dotcode_buffers(heap, interner, &values, naok)?;
                if registration.package == "KernSmooth" {
                    return kernsmooth_linbin(heap, interner, &native_tagged, &values);
                }
                if registration.package == "base" {
                    return linpack::dispatch(
                        heap,
                        interner,
                        &native_tagged,
                        &values,
                        registration.symbol,
                    );
                }
                if registration.symbol == "eureka" {
                    return ar::eureka(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "stl" {
                    return stl_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "pppred" {
                    return pppred_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "supsmu" {
                    return supsmu_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "setsmu" {
                    return setsmu_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "setppr" {
                    return setppr_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "smart" {
                    return smart_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "hclust" {
                    return hclust_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "kmns" {
                    return kmns_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "hcass2" {
                    return hcass2_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                return loess_fortran_native_adapter(
                    heap,
                    interner,
                    &native_tagged,
                    &values,
                    registration.symbol,
                );
            }
        }
    }
    let operands = eval_args_up_to(heap, interner, args, caller_env, 1)?;
    let name = operands
        .first()
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_default();
    let family = if primitive == DOT_FORTRAN {
        "Fortran"
    } else {
        "C"
    };
    Err(EvalError::Condition(format!("{family} symbol name \"{name}\" not in load table")).into())
}

fn kernsmooth_linbin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 7 {
        return Err(EvalError::TypeError("linbin expects 7 arguments").into());
    }
    let invalid = || EvalError::TypeError("invalid linbin input");
    let x = strict_real_vector(heap, values[0]).ok_or_else(invalid)?;
    let length = int_arg(heap, values, 1);
    let lower = scalar_real_arg(heap, values, 2);
    let upper = scalar_real_arg(heap, values, 3);
    let count = int_arg(heap, values, 4);
    let truncate = int_arg(heap, values, 5);
    if length < 0
        || length as usize != x.len()
        || count < 2
        || vector_length(heap, values[6]) != Some(count as usize)
        || !matches!(truncate, 0 | 1)
    {
        return Err(invalid().into());
    }
    heap.check_allocation(count as usize, size_of::<f64>())?;
    let mut result = vec![0.0; count as usize];
    r_system_math::kernsmooth_linbin(&x, lower, upper, truncate != 0, &mut result)
        .ok_or_else(invalid)?;
    let bins = heap.alloc(RObject::Real(result));
    foreign_copyback_result(heap, interner, tagged, values, &[(6, bins)])
}

fn coerce_to_real_vec(heap: &Heap, interner: &SymbolInterner, id: ValueId) -> Vec<f64> {
    match heap.object(id) {
        Some(RObject::Real(v)) => v.clone(),
        Some(RObject::Integer(v)) => v
            .iter()
            .map(|&x| if x == i32::MIN { f64::NAN } else { x as f64 })
            .collect(),
        Some(RObject::Logical(v)) => v
            .iter()
            .map(|&x| if x == i32::MIN { f64::NAN } else { x as f64 })
            .collect(),
        Some(RObject::String(v)) => v
            .iter()
            .map(|&s| {
                interner
                    .string_text(s)
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(f64::NAN)
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub(super) fn grdevices_gaxispars_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 3 {
        return Err(incorrect_foreign_count("R_GAxisPars", values.len(), 3));
    }
    let usr = coerce_to_real_vec(heap, interner, values[0]);
    if usr.len() != 2 {
        return Err(EvalError::Condition("'usr' must be numeric of length 2".to_string()).into());
    }
    let mut min = usr[0];
    let mut max = usr[1];
    let logflag = logical_scalar(heap, values[1]);
    let mut n = first_real(heap, values[2])? as i32;
    r_core::graphics::axis_scales::g_axis_pars(
        &mut min,
        &mut max,
        &mut n,
        logflag,
        0,
        &mut Vec::new(),
    )
    .map_err(EvalError::Condition)?;

    let axp = heap.alloc(RObject::Real(vec![min, max]));
    let n_val = heap.alloc(RObject::Integer(vec![n]));
    let ans = heap.alloc(RObject::List(vec![axp, n_val]));
    let names = heap.alloc(RObject::String(vec![
        interner.intern_string("axp"),
        interner.intern_string("n"),
    ]));
    Ok(r_core::prim::copy_with_attrib(
        heap, interner, ans, "names", names,
    )?)
}

pub(super) fn grdevices_create_at_vector_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 4 {
        return Err(incorrect_foreign_count("R_CreateAtVector", values.len(), 4));
    }
    let axp = coerce_to_real_vec(heap, interner, values[0]);
    let usr = coerce_to_real_vec(heap, interner, values[1]);
    if axp.len() != 3 {
        return Err(EvalError::Condition("'axp' must be numeric of length 3".to_string()).into());
    }
    if usr.len() != 2 {
        return Err(EvalError::Condition("'usr' must be numeric of length 2".to_string()).into());
    }
    let nint = first_real(heap, values[2])? as i32;
    let logflag = logical_scalar(heap, values[3]);
    let mut warnings = Vec::new();
    let at = r_core::graphics::axis_scales::create_at_vector(
        [axp[0], axp[1], axp[2]],
        [usr[0], usr[1]],
        nint,
        logflag,
        &mut warnings,
    )
    .map_err(EvalError::Condition)?;
    for message in warnings {
        r_math::error::warn_message_to(&message, &mut heap.math.warnings);
    }
    Ok(heap.alloc(RObject::Real(at)))
}

pub(super) fn stats_bindist_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 5 {
        return Err(incorrect_foreign_count("BinDist", values.len(), 5));
    }
    let x = coerce_to_real_vec(heap, interner, values[0]);
    let w = coerce_to_real_vec(heap, interner, values[1]);
    let xlo = first_real(heap, values[2])?;
    let xhi = first_real(heap, values[3])?;
    let n_f = first_real(heap, values[4])?;
    if !n_f.is_finite() || (n_f as i32) <= 0 {
        return Err(EvalError::Condition("invalid 'n' argument".to_string()).into());
    }
    let n = n_f as usize;
    let mut y = vec![0.0_f64; 2 * n];
    let ixmax = (n as i32) - 2;
    let xdelta = (xhi - xlo) / ((n - 1) as f64);
    for (i, &xi) in x.iter().enumerate() {
        if xi.is_finite() {
            let xpos = (xi - xlo) / xdelta;
            if xpos > i32::MAX as f64 || xpos < i32::MIN as f64 {
                continue;
            }
            let ix = xpos.floor() as i32;
            let fx = xpos - (ix as f64);
            let wi = w.get(i).copied().unwrap_or(0.0);
            if (0..=ixmax).contains(&ix) {
                let u = ix as usize;
                y[u] += (1.0 - fx) * wi;
                y[u + 1] += fx * wi;
            } else if ix == -1 {
                y[0] += fx * wi;
            } else if ix == ixmax + 1 {
                y[ix as usize] += (1.0 - fx) * wi;
            }
        }
    }
    Ok(heap.alloc(RObject::Real(y)))
}

/// GNU `do_edit` (`src/main/edit.c`) for `.External2(C_edit, name, file, title, editor)`.
fn edit_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    system::require_host_process(heap)?;
    let x = values[0];
    let saved_env = match heap.object(x) {
        Some(RObject::Closure { env, .. }) => Some(*env),
        _ => None,
    };
    let filename = match heap.object(values[1]) {
        Some(RObject::String(items)) if !items.is_empty() => {
            let text = interner.string_text(items[0]);
            if text.is_empty() {
                std::env::temp_dir()
                    .join(format!("Redit_{}.R", std::process::id()))
                    .to_string_lossy()
                    .into_owned()
            } else {
                text.to_string()
            }
        }
        _ => return Err(EvalError::TypeError("invalid argument to edit()").into()),
    };
    let editor = match heap.object(values[3]) {
        Some(RObject::String(items)) if !items.is_empty() => {
            let cmd = interner.string_text(items[0]);
            if cmd.is_empty() {
                return Err(EvalError::TypeError("argument 'editor' is not set").into());
            }
            cmd.to_string()
        }
        _ => return Err(EvalError::TypeError("argument 'editor' type not valid").into()),
    };
    #[cfg(target_arch = "wasm32")]
    let _ = &editor;
    if x != ValueId::NIL && !matches!(heap.object(x), Some(RObject::Nil)) {
        let deparsed = r_core::print::deparse_with_width_control(
            heap,
            interner,
            x,
            true,
            60,
            r_core::print::DEFAULT_DEPARSE_OPTS,
        );
        let mut content = deparsed;
        if !content.ends_with('\n') {
            content.push('\n');
        }
        std::fs::write(&filename, content.as_bytes())
            .map_err(|_| EvalError::Condition("unable to open file".to_string()))?;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let shell_quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
        let editcmd = format!("{} {}", shell_quote(&editor), shell_quote(&filename));
        let output = system::child_command(heap, "sh")?
            .arg("-c")
            .arg(&editcmd)
            .output()
            .map_err(|_| EvalError::Condition(format!("problem with running editor {editor}")))?;
        if !output.stdout.is_empty() {
            heap.io.emit_bytes(&output.stdout);
        }
        if !output.stderr.is_empty() {
            heap.io.emit_bytes(&output.stderr);
        }
        if !output.status.success() {
            return Err(
                EvalError::Condition(format!("problem with running editor {editor}")).into(),
            );
        }
    }
    let source = std::fs::read_to_string(&filename)
        .map_err(|_| EvalError::Condition("unable to open file to read".to_string()))?;
    let expressions = r_core::parser::parse_native_expressions(&source, heap, interner)
        .map_err(|error| EvalError::Condition(error.to_string()))?;
    let mut result = ValueId::NIL;
    let global_env = heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV);
    for expr in expressions {
        result = eval(heap, interner, expr, global_env)?;
    }
    if let Some(env) = saved_env
        && let Some(RObject::Closure {
            env: target_env, ..
        }) = heap.object_mut(result)
    {
        *target_env = env;
    }
    Ok(result)
}

/// `.Fortran(C_kmns, x, m, p, centers, k, c1, c2, nc, an1, an2, ncp, D,
///           iTran, live, iter, wss, ifault)` — GNU's AS 136 Hartigan-Wong
/// adapter in `src/library/stats/src/kmns.f`.
fn kmns_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "kmns";
    if values.len() != 17 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 17));
    }
    let a = foreign_real_arg(heap, values, 0, SYMBOL)?;
    let m = foreign_scalar_integer(heap, values, 1, SYMBOL)?;
    let n = foreign_scalar_integer(heap, values, 2, SYMBOL)?;
    let mut c = foreign_real_arg(heap, values, 3, SYMBOL)?;
    let k = foreign_scalar_integer(heap, values, 4, SYMBOL)?;
    let mut ic1 = foreign_integer_arg(heap, values, 5, SYMBOL)?;
    let mut ic2 = foreign_integer_arg(heap, values, 6, SYMBOL)?;
    let mut nc = foreign_integer_arg(heap, values, 7, SYMBOL)?;
    let mut an1 = foreign_real_arg(heap, values, 8, SYMBOL)?;
    let mut an2 = foreign_real_arg(heap, values, 9, SYMBOL)?;
    let mut ncp = foreign_integer_arg(heap, values, 10, SYMBOL)?;
    let mut d = foreign_real_arg(heap, values, 11, SYMBOL)?;
    let mut itran = foreign_integer_arg(heap, values, 12, SYMBOL)?;
    let mut live = foreign_integer_arg(heap, values, 13, SYMBOL)?;
    let mut iter = foreign_scalar_integer(heap, values, 14, SYMBOL)?;
    let mut wss = foreign_real_arg(heap, values, 15, SYMBOL)?;
    let mut ifault = foreign_scalar_integer(heap, values, 16, SYMBOL)?;

    if m <= 0 || n <= 0 || k <= 0 || iter <= 0 {
        return Err(EvalError::Condition("invalid dimensions in 'kmns'".to_string()).into());
    }
    let (m_u, n_u, k_u) = (m as usize, n as usize, k as usize);
    require_foreign_length(SYMBOL, 0, a.len(), m_u.saturating_mul(n_u))?;
    require_foreign_length(SYMBOL, 3, c.len(), k_u.saturating_mul(n_u))?;
    require_foreign_length(SYMBOL, 5, ic1.len(), m_u)?;
    require_foreign_length(SYMBOL, 6, ic2.len(), m_u)?;
    require_foreign_length(SYMBOL, 7, nc.len(), k_u)?;
    require_foreign_length(SYMBOL, 8, an1.len(), k_u)?;
    require_foreign_length(SYMBOL, 9, an2.len(), k_u)?;
    require_foreign_length(SYMBOL, 10, ncp.len(), k_u)?;
    require_foreign_length(SYMBOL, 11, d.len(), m_u)?;
    require_foreign_length(SYMBOL, 12, itran.len(), k_u + 1)?;
    require_foreign_length(SYMBOL, 13, live.len(), k_u)?;
    require_foreign_length(SYMBOL, 15, wss.len(), k_u)?;

    let trace_events = r_stats::kmns::kmns(&mut r_stats::kmns::KmnsState {
        a: &a,
        m: m_u,
        n: n_u,
        c: &mut c,
        k: k_u,
        ic1: &mut ic1,
        ic2: &mut ic2,
        nc: &mut nc,
        an1: &mut an1,
        an2: &mut an2,
        ncp: &mut ncp,
        d: &mut d,
        itran: &mut itran,
        live: &mut live,
        iter: &mut iter,
        wss: &mut wss,
        ifault: &mut ifault,
    });
    for event in trace_events {
        heap.emit(&event.format_gnu());
    }

    let updates = [
        (3, real_copyback(heap, values[3], c)),
        (5, integer_copyback(heap, values[5], ic1)),
        (6, integer_copyback(heap, values[6], ic2)),
        (7, integer_copyback(heap, values[7], nc)),
        (8, real_copyback(heap, values[8], an1)),
        (9, real_copyback(heap, values[9], an2)),
        (10, integer_copyback(heap, values[10], ncp)),
        (11, real_copyback(heap, values[11], d)),
        (12, integer_copyback(heap, values[12], itran)),
        (13, integer_copyback(heap, values[13], live)),
        (14, integer_copyback(heap, values[14], vec![iter])),
        (15, real_copyback(heap, values[15], wss)),
        (16, integer_copyback(heap, values[16], vec![ifault])),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

/// `.C(C_kmeans_Lloyd | C_kmeans_MacQueen, x, m, p, centers, k, c1, iter, nc, wss)`
fn kmeans_simple_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    symbol: &str,
) -> EvalResult {
    if values.len() != 9 {
        return Err(incorrect_foreign_count(symbol, values.len(), 9));
    }
    let x = foreign_real_arg(heap, values, 0, symbol)?;
    let n = foreign_scalar_integer(heap, values, 1, symbol)?;
    let p = foreign_scalar_integer(heap, values, 2, symbol)?;
    let mut cen = foreign_real_arg(heap, values, 3, symbol)?;
    let k = foreign_scalar_integer(heap, values, 4, symbol)?;
    let mut cl = foreign_integer_arg(heap, values, 5, symbol)?;
    let mut maxiter = foreign_scalar_integer(heap, values, 6, symbol)?;
    let mut nc = foreign_integer_arg(heap, values, 7, symbol)?;
    let mut wss = foreign_real_arg(heap, values, 8, symbol)?;

    if n <= 0 || p <= 0 || k <= 0 || k > n || maxiter <= 0 {
        return Err(EvalError::Condition(format!("invalid dimensions in '{symbol}'")).into());
    }
    let (n_u, p_u, k_u) = (n as usize, p as usize, k as usize);
    require_foreign_length(symbol, 0, x.len(), n_u.saturating_mul(p_u))?;
    require_foreign_length(symbol, 3, cen.len(), k_u.saturating_mul(p_u))?;
    require_foreign_length(symbol, 5, cl.len(), n_u)?;
    require_foreign_length(symbol, 7, nc.len(), k_u)?;
    require_foreign_length(symbol, 8, wss.len(), k_u)?;

    let mut state = r_stats::kmns::KmeansSimpleState {
        x: &x,
        n: n_u,
        p: p_u,
        cen: &mut cen,
        k: k_u,
        cl: &mut cl,
        maxiter: &mut maxiter,
        nc: &mut nc,
        wss: &mut wss,
    };
    if symbol == "kmeans_Lloyd" {
        r_stats::kmns::kmeans_lloyd(&mut state);
    } else {
        r_stats::kmns::kmeans_macqueen(&mut state);
    }

    let updates = [
        (3, real_copyback(heap, values[3], cen)),
        (5, integer_copyback(heap, values[5], cl)),
        (6, integer_copyback(heap, values[6], vec![maxiter])),
        (7, integer_copyback(heap, values[7], nc)),
        (8, real_copyback(heap, values[8], wss)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

#[cfg(test)]
mod tests {
    use r_core::locale::NativeEncoding;

    #[test]
    fn renctest_translates_latin1_through_ascii_native_copyback() {
        let mut session = crate::session::Session::new();
        session.heap.io.native_encoding = NativeEncoding::Ascii;
        let full = session.eval_full(
            r#"require("tools", quietly = TRUE)
x <- "a\xE7\xFAcar"
Encoding(x) <- "latin1"
y <- .C(tools:::C_Renctest, x)[[1]]
cat(paste(as.character(charToRaw(y)), collapse = " "), Encoding(y), identical(x, y), "\n")
"#,
        );
        assert!(full.error.is_none(), "error: {:?}", full.error);
        assert_eq!(
            full.stdout_bytes,
            b"'a<e7><fa>car', nbytes = 12\n61 3c 65 37 3e 3c 66 61 3e 63 61 72 unknown FALSE \n"
        );
    }

    #[test]
    fn renctest_preserves_unmarked_native_bytes_byte_exactly() {
        let mut session = crate::session::Session::new();
        session.heap.io.native_encoding = NativeEncoding::Ascii;
        let full = session.eval_full(
            r#"require("tools", quietly = TRUE)
x <- "a\xE7\xFAcar"
y <- .C(tools:::C_Renctest, x)[[1]]
cat(paste(as.character(charToRaw(y)), collapse = " "), Encoding(y), identical(x, y), "\n")
"#,
        );
        assert!(full.error.is_none(), "error: {:?}", full.error);
        let expected = b"'a\xe7\xfacar', nbytes = 6\n61 e7 fa 63 61 72 unknown TRUE \n";
        assert_eq!(full.stdout_bytes, expected);
        // quietly=TRUE suppresses the package startup message.
        assert_eq!(full.output_bytes, expected);
    }

    #[test]
    fn renctest_utf8_native_copyback_is_encoding_neutral() {
        let mut session = crate::session::Session::new();
        session.heap.io.native_encoding = NativeEncoding::Utf8;
        let full = session.eval_full(
            r#"require("tools", quietly = TRUE)
x <- "a\xE7\xFAcar"
Encoding(x) <- "latin1"
y <- .C(tools:::C_Renctest, x)[[1]]
cat(paste(as.character(charToRaw(y)), collapse = " "), Encoding(y), identical(x, y), "\n")
"#,
        );
        assert!(full.error.is_none(), "error: {:?}", full.error);
        assert_eq!(
            full.stdout_bytes,
            "'açúcar', nbytes = 8\n61 c3 a7 c3 ba 63 61 72 unknown TRUE \n".as_bytes()
        );
    }
}
