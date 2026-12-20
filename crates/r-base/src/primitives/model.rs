//! Narrow implementations of the ordinary additive cases in stats/model.c.
//! A NULL result sends the already evaluated inputs back to the R algorithm.
use super::*;
use r_core::intern::InternedStr;

mod design;
mod fit;
pub(super) use design::{additive_design, numeric_response, prediction_design};
pub(super) use fit::lm_result;

// Build attributes before publishing a fresh object. copy_with_attrib
// would duplicate its entire payload for each dimension or label change.
fn with_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    body: RObject,
    attrs: &[(&str, ValueId)],
) -> ValueId {
    let mut chain = ValueId::NIL;
    for &(key, car) in attrs.iter().rev() {
        let tag = heap.install_symbol_object(
            interner.intern_symbol(key),
            ValueId::UNBOUND,
            ValueId::UNBOUND,
        );
        chain = heap.alloc(RObject::Pairlist {
            car,
            cdr: chain,
            tag,
        });
    }
    let result = heap.alloc(body);
    if let Some(slot) = heap.get_mut(result) {
        slot.attrib = chain;
    }
    result
}

fn binary(
    heap: &Heap,
    interner: &SymbolInterner,
    call: ValueId,
    op: &str,
) -> Option<(ValueId, ValueId)> {
    let &RObject::Language { car, cdr, .. } = heap.object(call)? else {
        return None;
    };
    let &RObject::Symbol { name, .. } = heap.object(car)? else {
        return None;
    };
    if interner.symbol_name(name) != op {
        return None;
    }
    let (left, tail, tag) = pairlist_parts(heap, cdr)?;
    let (right, end, second_tag) = pairlist_parts(heap, tail)?;
    (tag == ValueId::NIL && second_tag == ValueId::NIL && end == ValueId::NIL)
        .then_some((left, right))
}

// Formula operators carry special meaning at the top level. Ordinary
// function calls are single variables. Keep the expression intact so R
// evaluates it in the data mask and dispatches makepredictcall as usual.
fn variable_label(heap: &Heap, interner: &mut SymbolInterner, var: ValueId) -> Option<InternedStr> {
    match *heap.object(var)? {
        RObject::Symbol { name, .. } => {
            let text = interner.symbol_name(name);
            if !text.is_ascii()
                || matches!(text, "." | "...")
                || r_core::print::deparse_name(text) != text
            {
                return None;
            }
            Some(interner.symbol_print_name(name))
        }
        RObject::Language { car, .. } => {
            let &RObject::Symbol { name, .. } = heap.object(car)? else {
                return None;
            };
            let head = interner.symbol_name(name);
            if !head.as_bytes().first()?.is_ascii_alphabetic()
                || head == "offset"
                || r_core::print::deparse_name(head) != head
            {
                return None;
            }
            let text = r_core::print::try_deparse_with_width_control(
                heap,
                interner,
                var,
                true,
                500,
                r_core::print::DEFAULT_DEPARSE_OPTS,
            )
            .ok()?;
            // Multiline labels use different separators in terms and model.frame.
            if text.contains('\n') || !text.is_ascii() || text.len() >= 500 {
                return None;
            }
            Some(interner.intern_string(&text))
        }
        _ => None,
    }
}

// Walk the left spine without recursion. Leave dots, repeats and changes
// to the intercept to terms.formula.
fn additive_variables(
    heap: &Heap,
    interner: &mut SymbolInterner,
    formula: ValueId,
) -> Option<(Vec<ValueId>, Vec<InternedStr>)> {
    let (response, mut term) = binary(heap, interner, formula, "~")?;
    let mut variables = Vec::new();
    while let Some((left, right)) = binary(heap, interner, term, "+") {
        if variables.len() >= heap.live_object_count() {
            return None;
        }
        variables.push(right);
        term = left;
    }
    variables.extend([term, response]);
    variables.reverse();
    let mut names = Vec::with_capacity(variables.len());
    let mut seen = std::collections::HashSet::new();
    for &var in &variables {
        let label = variable_label(heap, interner, var)?;
        if !seen.insert(label) {
            return None;
        }
        names.push(label);
    }
    Some((variables, names))
}

pub(super) fn additive_terms(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let x = eval_args(heap, interner, args, caller, 1)?[0];
    let Some(env) = get_attrib(heap, interner, x, ".Environment") else {
        return Ok(ValueId::NIL);
    };
    let Some((variables, names)) = additive_variables(heap, interner, x) else {
        return Ok(ValueId::NIL);
    };
    let n = names.len();
    let p = n - 1;
    let cells = n.saturating_mul(p);
    heap.check_allocation(cells, size_of::<i32>())?;
    let mut factors = vec![0; cells];
    for j in 0..p {
        factors[j * n + j + 1] = 1;
    }
    let labels = heap.alloc(RObject::String(names[1..].to_vec()));
    let rows = heap.alloc(RObject::String(names));
    let dims = heap.alloc(RObject::Integer(vec![n as i32, p as i32]));
    let dimnames = heap.alloc(RObject::List(vec![rows, labels]));
    let factors = with_attributes(
        heap,
        interner,
        RObject::Integer(factors),
        &[("dim", dims), ("dimnames", dimnames)],
    );
    let mut cdr = ValueId::NIL;
    for &car in variables.iter().rev() {
        cdr = heap.alloc(RObject::Pairlist {
            car,
            cdr,
            tag: ValueId::NIL,
        });
    }
    let list = heap.install_symbol_object(
        interner.intern_symbol("list"),
        ValueId::UNBOUND,
        ValueId::UNBOUND,
    );
    let vars = heap.alloc(RObject::Language {
        car: list,
        cdr,
        tag: ValueId::NIL,
    });
    let order = heap.alloc(RObject::Integer(vec![1; p]));
    let one = heap.alloc(RObject::Integer(vec![1]));
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("terms"),
        interner.intern_string("formula"),
    ]));
    let Some(body @ RObject::Language { .. }) = heap.object(x).cloned() else {
        return Ok(ValueId::NIL);
    };
    Ok(with_attributes(
        heap,
        interner,
        body,
        &[
            ("variables", vars),
            ("factors", factors),
            ("term.labels", labels),
            ("order", order),
            ("intercept", one),
            ("response", one),
            ("class", class),
            (".Environment", env),
        ],
    ))
}

// na.omit and na.exclude also subset classed columns when no rows are
// missing. Only unclassed complete vectors can skip those R methods.
#[derive(Clone, Copy)]
enum FrameKind {
    CompleteNumeric,
    Model,
}

fn plain_frame(
    heap: &Heap,
    interner: &SymbolInterner,
    frame: ValueId,
    kind: FrameKind,
) -> Option<usize> {
    let attr = |key| heap.object(get_attrib(heap, interner, frame, key)?);
    let RObject::List(cols) = heap.object(frame)? else {
        return None;
    };
    let RObject::String(classes) = attr("class")? else {
        return None;
    };
    if classes.len() != 1 || interner.string_text(classes[0]) != "data.frame" {
        return None;
    }
    let n = plain_columns(heap, interner, cols, kind)?;
    // Subsetting can leave explicit row labels in the original order.
    // The design matrix must carry those labels through to predictions.
    match attr("row.names")? {
        RObject::Integer(rows) if matches!(rows.as_slice(), [r_core::object::NA_INTEGER, count] if count.unsigned_abs() as usize == n) =>
            {}
        RObject::Integer(rows) if rows.len() == n && rows.iter().all(|&v| v > 0) => {}
        RObject::String(rows)
            if rows.len() == n && rows.iter().all(|&v| interner.string_text(v) != "\0NA") => {}
        _ => return None,
    }
    Some(n)
}

fn plain_columns(
    heap: &Heap,
    interner: &SymbolInterner,
    cols: &[ValueId],
    kind: FrameKind,
) -> Option<usize> {
    let n = vector_length(heap, *cols.first()?)?;
    if n == 0 || n > i32::MAX as usize {
        return None;
    }
    let complete = matches!(kind, FrameKind::CompleteNumeric);
    for &col in cols {
        if heap.get(col)?.attrib != ValueId::NIL
            && (complete || factor_levels(heap, interner, col).is_none())
        {
            return None;
        }
        match heap.object(col)? {
            RObject::Real(v) if v.len() == n && (!complete || !v.iter().any(|x| x.is_nan())) => {}
            RObject::Integer(v)
                if v.len() == n && (!complete || !v.contains(&r_core::object::NA_INTEGER)) => {}
            _ => return None,
        }
    }
    Some(n)
}

// The variables and any extras have already been evaluated in the formula
// environment. Only plain vectors and factors with automatic row names qualify.
pub(super) fn frame_from_columns(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let vars = eval_args(heap, interner, args, caller, 1)?[0];
    let Some(RObject::List(cols)) = heap.object(vars) else {
        return Ok(ValueId::NIL);
    };
    let Some(names) = get_attrib(heap, interner, vars, "names") else {
        return Ok(ValueId::NIL);
    };
    if !matches!(heap.object(names), Some(RObject::String(v)) if v.len() == cols.len())
        || get_attrib(heap, interner, vars, "class").is_some()
        || get_attrib(heap, interner, vars, "dim").is_some()
    {
        return Ok(ValueId::NIL);
    }
    let Some(n) = plain_columns(heap, interner, cols, FrameKind::Model) else {
        return Ok(ValueId::NIL);
    };
    let body = RObject::List(cols.clone());
    let class = heap.alloc(RObject::String(vec![interner.intern_string("data.frame")]));
    let rows = heap.alloc(RObject::Integer(vec![
        r_core::object::NA_INTEGER,
        -(n as i32),
    ]));
    Ok(with_attributes(
        heap,
        interner,
        body,
        &[("names", names), ("class", class), ("row.names", rows)],
    ))
}

/// One IRLS working set for a dense model. The caller has already
/// evaluated and validated the family functions. Rows with zero weight,
/// non-finite data and classed vectors need the full R subsetting rules.
pub(super) fn glm_working(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller, 9, &roots)?;
    let Some((n, p)) = matrix_rows_cols(heap, interner, values[0]) else {
        return Ok(ValueId::NIL);
    };
    let Some(RObject::Real(design)) = heap.object(values[0]) else {
        return Ok(ValueId::NIL);
    };
    if n == 0
        || p == 0
        || n.checked_mul(p) != Some(design.len())
        || get_attrib(heap, interner, values[0], "class").is_some()
        || !matches!(heap.object(values[8]),Some(RObject::Logical(mask)) if mask.len()==n && mask.iter().all(|&x|x==1))
        || values[1..].iter().any(|&id| {
            get_attrib(heap, interner, id, "class").is_some()
                || get_attrib(heap, interner, id, "dim").is_some()
                || heap.get(id).is_some_and(|s| s.flags.s4())
        })
    {
        return Ok(ValueId::NIL);
    }
    let dense = |i: usize| match heap.object(values[i]) {
        Some(RObject::Real(v)) if v.len() == n => Some(v.as_slice()),
        _ => None,
    };
    let (Some(y), Some(eta), Some(offset), Some(mu), Some(slope), Some(prior), Some(var)) = (
        dense(1),
        dense(2),
        dense(3),
        dense(4),
        dense(5),
        dense(6),
        dense(7),
    ) else {
        return Ok(ValueId::NIL);
    };
    heap.check_allocation(
        design.len().saturating_add(n.saturating_mul(2)),
        size_of::<f64>(),
    )?;
    let mut weights = Vec::with_capacity(n);
    let mut response = Vec::with_capacity(n);
    for i in 0..n {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        let z = (eta[i] - offset[i]) + (y[i] - mu[i]) / slope[i];
        let w = (prior[i] * (slope[i] * slope[i]) / var[i]).sqrt();
        if !w.is_finite() || !z.is_finite() {
            return Ok(ValueId::NIL);
        }
        weights.push(w);
        response.push(z * w);
    }
    let mut weighted = Vec::with_capacity(design.len());
    for col in design.chunks_exact(n) {
        heap.check_numerical_limits()?;
        weighted.extend(col.iter().zip(&weights).map(|(x, w)| x * w));
    }
    let w = roots.protect(heap.alloc(RObject::Real(weights)));
    let wx = roots.protect(heap.alloc(RObject::Real(weighted)));
    // Matrix row selection keeps dimensions and labels, dropping the
    // model matrix's assign and contrasts attributes before QR.
    for key in ["dim", "dimnames"] {
        if let Some(attr) = get_attrib(heap, interner, values[0], key) {
            arithmetic::install_attribute_in_place(heap, interner, wx, key, attr);
        }
    }
    let wz = roots.protect(heap.alloc(RObject::Real(response)));
    Ok(heap.alloc(RObject::List(vec![w, wx, wz])))
}

pub(super) fn numeric_frame(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let frame = eval_args(heap, interner, args, caller, 1)?[0];
    let valid = plain_frame(heap, interner, frame, FrameKind::CompleteNumeric).is_some();
    Ok(heap.alloc(RObject::Logical(vec![i32::from(valid)])))
}

// Use the same renderer as terms, without evaluating the variables again.
pub(super) fn variable_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let vars = eval_args(heap, interner, args, caller, 1)?[0];
    let Some(&RObject::Language { car, mut cdr, .. }) = heap.object(vars) else {
        return Ok(ValueId::NIL);
    };
    if !matches!(heap.object(car),Some(RObject::Symbol {name,..}) if interner.symbol_name(*name)=="list")
    {
        return Ok(ValueId::NIL);
    }
    let mut names = Vec::new();
    while cdr != ValueId::NIL {
        let Some((var, tail, tag)) = pairlist_parts(heap, cdr) else {
            return Ok(ValueId::NIL);
        };
        if tag != ValueId::NIL || names.len() >= heap.live_object_count() {
            return Ok(ValueId::NIL);
        }
        let Some(label) = variable_label(heap, interner, var) else {
            return Ok(ValueId::NIL);
        };
        names.push(label);
        cdr = tail;
    }
    Ok(heap.alloc(RObject::String(names)))
}

// Classify the final frame, after subset and na.action. Fall back if a
// level must be dropped, because that can change contrasts and warnings.
pub(super) fn frame_classes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let frame = eval_args(heap, interner, args, caller, 1)?[0];
    if plain_frame(heap, interner, frame, FrameKind::Model).is_none() {
        return Ok(ValueId::NIL);
    }
    let Some(RObject::List(cols)) = heap.object(frame) else {
        return Ok(ValueId::NIL);
    };
    let Some(names) = get_attrib(heap, interner, frame, "names") else {
        return Ok(ValueId::NIL);
    };
    if !matches!(heap.object(names), Some(RObject::String(v)) if v.len() == cols.len()) {
        return Ok(ValueId::NIL);
    }
    let mut classes = vec![interner.intern_string("numeric"); cols.len()];
    for (i, &col) in cols.iter().enumerate() {
        if let Some(levels) = get_attrib(heap, interner, col, "levels") {
            let Some(RObject::Integer(v)) = heap.object(col) else {
                return Ok(ValueId::NIL);
            };
            let Some(RObject::String(labels)) = heap.object(levels) else {
                return Ok(ValueId::NIL);
            };
            // factor_levels has already checked every code against the levels.
            heap.check_allocation(labels.len(), 1)?;
            let mut used = vec![false; labels.len()];
            for &code in v {
                used[code as usize - 1] = true;
            }
            if used.contains(&false) {
                return Ok(ValueId::NIL);
            }
            classes[i] = interner.intern_string("factor");
        }
    }
    Ok(with_attributes(
        heap,
        interner,
        RObject::String(classes),
        &[("names", names)],
    ))
}

// A bare factor may carry levels and the factor class only. Subclasses,
// contrast attributes and nonstandard encodings retain R method dispatch.
pub(super) fn factor_levels(
    heap: &Heap,
    interner: &SymbolInterner,
    id: ValueId,
) -> Option<ValueId> {
    let RObject::Integer(codes) = heap.object(id)? else {
        return None;
    };
    let mut attrs = heap.get(id)?.attrib;
    let mut levels = None;
    let mut factor = false;
    for _ in 0..2 {
        let (value, tail, tag) = pairlist_parts(heap, attrs)?;
        let RObject::Symbol { name, .. } = heap.object(tag)? else {
            return None;
        };
        let RObject::String(v) = heap.object(value)? else {
            return None;
        };
        if heap.get(value)?.attrib != ValueId::NIL {
            return None;
        }
        match interner.symbol_name(*name) {
            "class" if v.len() == 1 && interner.string_text(v[0]) == "factor" => factor = true,
            "levels" if v.len() >= 2 && v.len() <= codes.len() => {
                if v.iter().any(|&level| {
                    let text = interner.string_text(level);
                    !text.is_ascii() || text.contains('\0')
                }) || codes
                    .iter()
                    .any(|&code| code <= 0 || code as usize > v.len())
                {
                    return None;
                }
                levels = Some(value);
            }
            _ => return None,
        }
        attrs = tail;
    }
    if factor && attrs == ValueId::NIL {
        levels
    } else {
        None
    }
}
