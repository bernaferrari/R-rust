//! Narrow implementations of the ordinary additive cases in stats/model.c.
//! A NULL result sends the already evaluated inputs back to the R algorithm.
use super::*;
use r_core::intern::InternedStr;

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

// Walk the left spine without recursion. Leave dots, transformations, repeats,
// non-syntactic names and changes to the intercept to terms.formula.
fn additive_symbols(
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
        let &RObject::Symbol { name, .. } = heap.object(var)? else {
            return None;
        };
        let text = interner.symbol_name(name);
        if !seen.insert(name)
            || !text.is_ascii()
            || matches!(text, "." | "...")
            || r_core::print::deparse_name(text) != text
        {
            return None;
        }
        names.push(interner.symbol_print_name(name));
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
    let Some((variables, names)) = additive_symbols(heap, interner, x) else {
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
    named_list(
        heap,
        interner,
        vec![
            ("variables", vars),
            ("factors", factors),
            ("term.labels", labels),
            ("order", order),
            ("intercept", one),
            ("response", one),
            ("class", class),
            (".Environment", env),
        ],
    )
}

// Call after S3 dispatch. Subclasses, named or classed columns, matrices,
// ALTREP providers and missing values still go through the R methods.
fn plain_frame(
    heap: &Heap,
    interner: &SymbolInterner,
    frame: ValueId,
    complete: bool,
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
    let n = plain_columns(heap, cols, complete)?;
    let RObject::Integer(rows) = attr("row.names")? else {
        return None;
    };
    if rows.as_slice() != [r_core::object::NA_INTEGER, -(n as i32)]
        && !(rows.len() == n && rows.iter().enumerate().all(|(i, &v)| v == i as i32 + 1))
    {
        return None;
    }
    Some(n)
}

fn plain_columns(heap: &Heap, cols: &[ValueId], complete: bool) -> Option<usize> {
    let n = vector_length(heap, *cols.first()?)?;
    if n == 0 || n > i32::MAX as usize {
        return None;
    }
    for &col in cols {
        if heap.get(col)?.attrib != ValueId::NIL {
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
// environment. Only unclassed vectors with automatic row names qualify.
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
    let Some(n) = plain_columns(heap, cols, false) else {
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

pub(super) fn numeric_frame(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller, 2)?;
    let complete = logical_scalar(heap, operands[1]);
    let valid = plain_frame(heap, interner, operands[0], complete).is_some();
    Ok(heap.alloc(RObject::Logical(vec![i32::from(valid)])))
}

// Accept only a frame already in formula order with an identity block of
// main effects below the response row. Check the actual terms attributes:
// callers can edit terms objects, reorder data or supply a custom frame.
fn numeric_columns(
    heap: &Heap,
    interner: &SymbolInterner,
    terms: ValueId,
    frame: ValueId,
) -> Option<(usize, usize)> {
    let attr = |id, key| get_attrib(heap, interner, id, key);
    let RObject::List(cols) = heap.object(frame)? else {
        return None;
    };
    let len = plain_frame(heap, interner, frame, false)?;
    if cols.len() < 2 {
        return None;
    }
    let RObject::String(names) = heap.object(attr(frame, "names")?)? else {
        return None;
    };
    if names.len() != cols.len() {
        return None;
    }
    for key in ["intercept", "response"] {
        if !matches!(heap.object(attr(terms, key)?), Some(RObject::Integer(v)) if v.as_slice() == [1])
        {
            return None;
        }
    }
    let f = attr(terms, "factors")?;
    let RObject::Integer(factors) = heap.object(f)? else {
        return None;
    };
    let RObject::Integer(dims) = heap.object(attr(f, "dim")?)? else {
        return None;
    };
    let &[nr, nc] = dims.as_slice() else {
        return None;
    };
    let n = usize::try_from(nr).ok()?;
    // model.frame appends weights and offsets after the formula variables.
    // They belong to the fit but must never become design columns.
    if n < 2
        || n > names.len()
        || nc != nr - 1
        || factors.len() != n.checked_mul(n - 1)?
        || names[n..]
            .iter()
            .any(|&name| !matches!(interner.string_text(name), "(weights)" | "(offset)"))
    {
        return None;
    }
    let names = &names[..n];
    let RObject::List(dn) = heap.object(attr(f, "dimnames")?)? else {
        return None;
    };
    if !matches!(heap.object(*dn.first()?), Some(RObject::String(v)) if v == names) {
        return None;
    }
    for (j, col) in factors.chunks_exact(n).enumerate() {
        if col
            .iter()
            .enumerate()
            .any(|(i, &v)| v != i32::from(i == j + 1))
        {
            return None;
        }
    }
    let &RObject::Language { car, mut cdr, .. } = heap.object(attr(terms, "variables")?)? else {
        return None;
    };
    if !matches!(heap.object(car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "list")
    {
        return None;
    }

    let mut seen = std::collections::HashSet::new();
    for &label in names {
        let (var, tail, tag) = pairlist_parts(heap, cdr)?;
        let &RObject::Symbol { name, .. } = heap.object(var)? else {
            return None;
        };
        if tag != ValueId::NIL
            || interner.symbol_name(name) != interner.string_text(label)
            || !seen.insert(name)
        {
            return None;
        }
        cdr = tail;
    }
    (cdr == ValueId::NIL).then_some((len, n))
}

pub(super) fn numeric_design(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller, 3)?;
    let (terms, frame) = (operands[0], operands[1]);
    let Some((n, p)) = numeric_columns(heap, interner, terms, frame) else {
        return Ok(ValueId::NIL);
    };
    // .getXlevels needs only proof that the predictors are numeric.
    if !logical_scalar(heap, operands[2]) {
        return Ok(heap.alloc(RObject::Logical(vec![1])));
    }
    let Some(RObject::List(cols)) = heap.object(frame) else {
        return Ok(ValueId::NIL);
    };
    let cells = n.saturating_mul(p);
    heap.check_allocation(cells, size_of::<f64>())?;
    heap.check_allocation(n, size_of::<InternedStr>())?;
    let mut values = Vec::with_capacity(cells);
    values.resize(n, 1.0);
    for &id in &cols[1..p] {
        heap.check_numerical_limits()?;
        match heap.object(id) {
            Some(RObject::Real(v)) => values.extend_from_slice(v),
            Some(RObject::Integer(v)) => values.extend(v.iter().map(|&i| {
                if i == r_core::object::NA_INTEGER {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    f64::from(i)
                }
            })),
            _ => return Ok(ValueId::NIL),
        }
    }
    let attr = |key| get_attrib(heap, interner, frame, key).and_then(|v| heap.object(v));
    let Some(RObject::String(names)) = attr("names") else {
        return Ok(ValueId::NIL);
    };
    let mut names = names[..p].to_vec();
    names[0] = interner.intern_string("(Intercept)");
    let rows = heap.alloc(RObject::String(
        (1..=n).map(|i| interner.intern_integer(i as i32)).collect(),
    ));
    let labels = heap.alloc(RObject::String(names));
    let dims = heap.alloc(RObject::Integer(vec![n as i32, p as i32]));
    let dn = heap.alloc(RObject::List(vec![rows, labels]));
    let assign = heap.alloc(RObject::Integer((0..p as i32).collect()));
    Ok(with_attributes(
        heap,
        interner,
        RObject::Real(values),
        &[("dim", dims), ("dimnames", dn), ("assign", assign)],
    ))
}
