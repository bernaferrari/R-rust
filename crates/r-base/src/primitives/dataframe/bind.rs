use super::bind_matrix::bind_matrix;
use super::*;

/// bind.c measures non-vector language objects by their pairlist chain and
/// every other non-vector object as one scalar cell in the list-matrix
/// path. The shared vector_length helper deliberately covers vector
/// objects and calls; bind's fallback supplies the remaining object shapes.
pub(super) fn bind_operand_length(heap: &Heap, value: ValueId) -> usize {
    if let Some(len) = vector_length(heap, value) {
        return len;
    }
    match heap.object(value) {
        Some(RObject::Pairlist { .. }) => {
            let mut count = 0usize;
            let mut cursor = value;
            let mut seen = std::collections::HashSet::new();
            while cursor != ValueId::NIL && seen.insert(cursor) {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { cdr, .. }) => {
                        count += 1;
                        cursor = *cdr;
                    }
                    _ => break,
                }
            }
            count
        }
        Some(RObject::Nil) | None if value == ValueId::NIL => 0,
        Some(_) => 1,
        None => 0,
    }
}

/// Extract one list-matrix cell from a language or pairlist operand after
/// GNU's coerceVector(..., VECSXP): the call head followed by every argument
/// becomes one list element. Ordinary vector/list operands are handled by
/// their direct storage lanes at the use site.
pub(super) fn bind_language_cell(heap: &Heap, operand: ValueId, index: usize) -> Option<ValueId> {
    match heap.object(operand) {
        Some(RObject::Language { car, cdr, .. }) => {
            if index == 0 {
                return Some(*car);
            }
            let mut ordinal = index;
            let mut cursor = *cdr;
            while ordinal > 0 {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => {
                        if ordinal == 1 {
                            return Some(*car);
                        }
                        ordinal -= 1;
                        cursor = *cdr;
                    }
                    _ => return None,
                }
            }
            None
        }
        Some(RObject::Pairlist { .. }) => {
            let mut ordinal = index;
            let mut cursor = operand;
            loop {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => {
                        if ordinal == 0 {
                            return Some(*car);
                        }
                        ordinal -= 1;
                        cursor = *cdr;
                    }
                    _ => return None,
                }
            }
        }
        _ => None,
    }
}

/// GNU bind.c's deparse1line(..., abbrev = TRUE) rendering exactly: the
/// expression deparses under SIMPLEDEPARSE at MAX_Cutoff, then a label
/// longer than ten bytes becomes those ten bytes plus an ellipsis. Rust
/// strings cannot carry the invalid UTF-8 a byte-wise cut inside a
/// multibyte sequence would create in GNU, so the cut retreats to the
/// containing character boundary; ASCII labels — the cases the upstream
/// regression suite exercises — are byte-exact.
fn bind_deparse1line_abbrev(heap: &Heap, interner: &SymbolInterner, expr: ValueId) -> String {
    const MAX_CUTOFF: usize = 500; // GNU deparse.c: BUFSIZE (512) - 12.
    let text = r_core::print::deparse_with_width_control(heap, interner, expr, true, MAX_CUTOFF, 0);
    if text.len() <= 10 {
        return text;
    }
    let mut end = 10;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

/// The untagged vector label in GNU cbind/rbind exactly: level 1 names
/// only symbols and uses their full PRINTNAME, level 2 deparses every
/// expression through the abbreviated one-line format, and every other
/// level leaves the margin label empty.
fn bind_expression_label(
    heap: &Heap,
    interner: &SymbolInterner,
    mut expr: ValueId,
    deparse_level: i32,
) -> Option<String> {
    while let Some(RObject::Promise { expr: inner, .. }) = heap.object(expr) {
        expr = *inner;
    }
    if deparse_level == 2 {
        return Some(bind_deparse1line_abbrev(heap, interner, expr));
    }
    if deparse_level == 1
        && let Some(RObject::Symbol { name, .. }) = heap.object(expr)
    {
        let text = interner.symbol_name(*name).to_string();
        if !text.is_empty() {
            return Some(text);
        }
    }
    None
}

/// `.Internal(cbind(deparse.level, ...))` / `.Internal(rbind(deparse.level, ...))`:
/// GNU's `do_bind` takes `deparse.level` as its first positional argument (so
/// `methods::cbind2`/`rbind2`'s `.Internal(cbind(-1L, x, y))` passes negative
/// `deparse.level` to disable S4 re-dispatch without infinite recursion).
pub fn bind_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    inner_call: ValueId,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let Some((dl_expr, rest, _)) = pairlist_parts(heap, inner_args) else {
        return Ok(ValueId::NIL);
    };
    let dl_missing = matches!(
        heap.object(dl_expr),
        Some(RObject::Symbol { name, .. })
            if r_core::env::lookup_in_frame(heap, caller_env, *name).is_some_and(|b| b.omitted)
    );
    let (deparse_level, dl_value) = if dl_expr == ValueId::MISSING {
        (1, None)
    } else {
        let evaluated = eval(heap, interner, dl_expr, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        let integer = coerce_integer(heap, interner, value, caller_env)?;
        (
            first_as_integer(heap, integer),
            if dl_missing { None } else { Some(value) },
        )
    };
    let data_args = crate::primitives::splice_internal_dots(heap, interner, rest, caller_env);
    let result = bind_primitive_with_deparse_level(
        heap,
        interner,
        op,
        data_args,
        caller_env,
        Some((deparse_level, dl_value)),
        inner_call,
    )?;
    // GNU do_bind returns visibly exactly — assignment operands
    // clearing the flag along the way never sticking past the call.
    heap.eval.visible = true;
    Ok(result)
}

/// `cbind`/`rbind` — atomic operands recycle to the longest length and
/// bind into a column-major matrix exactly as GNU; tags become column or
/// row names; mixed types coerce to the highest in the hierarchy.
pub fn bind_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let result = bind_primitive_with_deparse_level(
        heap,
        interner,
        op,
        args,
        caller_env,
        None,
        heap.eval.primitive_call,
    )?;
    heap.eval.visible = true;
    Ok(result)
}

fn bind_primitive_with_deparse_level(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
    explicit_dl: Option<(i32, Option<ValueId>)>,
    method_call: ValueId,
) -> EvalResult {
    // GNU exposes cbind/rbind as function(..., deparse.level = 1). Because
    // the control formal follows dots, match.c consumes exact deparse.level
    // tags only; partial names such as deparse=2 remain tagged data in the
    // dots. Match before any evaluation so a repeated exact control errors
    // before operand promises run, exactly as the outer closure arranges.
    let mut raw_args: Vec<(ValueId, Option<String>)> = Vec::new();
    let mut control_positions: Vec<usize> = Vec::new();
    let mut control_cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, control_cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if explicit_dl.is_none() && tag_name.as_deref() == Some("deparse.level") {
            control_positions.push(raw_args.len());
        }
        raw_args.push((car, tag_name));
        if cdr == ValueId::NIL {
            break;
        }
        control_cursor = cdr;
    }
    if control_positions.len() > 1 {
        return Err(EvalError::Condition(
            "formal argument \"deparse.level\" matched by multiple actual arguments".to_string(),
        )
        .into());
    }
    let control_position = control_positions.first().copied();
    let (deparse_level, dl_value) = match explicit_dl {
        Some((dl, val)) => (dl, val),
        None => match control_position {
            Some(position) => {
                let control_expr = raw_args[position].0;
                if control_expr == ValueId::MISSING {
                    (1, None)
                } else {
                    let evaluated = eval(heap, interner, control_expr, caller_env)?;
                    let value = force_if_promise(heap, interner, evaluated)?;
                    let integer = coerce_integer(heap, interner, value, caller_env)?;
                    (first_as_integer(heap, integer), Some(value))
                }
            }
            None => (1, None),
        },
    };

    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    if let Some(v) = dl_value {
        roots.protect(v);
    }
    let mut operands = Vec::new();
    let mut operand_exprs: Vec<ValueId> = Vec::new();
    let mut explicit_tags: Vec<Option<String>> = Vec::new();
    let mut tags: Vec<Option<String>> = Vec::new();
    for (position, (car, tag_name)) in raw_args.iter().enumerate() {
        if Some(position) == control_position {
            continue;
        }
        let explicit_tag = tag_name.clone().filter(|name| !name.is_empty());
        let expression_label = if explicit_tag.is_none() {
            bind_expression_label(heap, interner, *car, deparse_level)
        } else {
            None
        };
        let value = eval(heap, interner, *car, caller_env)?;
        operands.push(roots.protect(force_if_promise(heap, interner, value)?));
        operand_exprs.push(*car);
        explicit_tags.push(explicit_tag.clone());
        tags.push(explicit_tag.or(expression_label));
    }
    // GNU do_bind takes the first registered method in operand order.
    // Preserve the promises for substitute() in .makeNamesTs, and never
    // evaluate operands again when forwarding them to the method.
    let generic = if op == CBIND { "cbind" } else { "rbind" };
    let search_env = if explicit_dl.is_some() {
        heap.eval
            .contexts
            .last()
            .map(|ctx| ctx.callenv)
            .unwrap_or(caller_env)
    } else {
        caller_env
    };
    let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let s3_table = heap
        .packages
        .base_env_id
        .and_then(|env| r_core::env::lookup_in_frame(heap, env, table_sym))
        .map(|b| b.value);
    let mut method = None;
    'search: for &operand in &operands {
        let Some(RObject::String(classes)) =
            get_attrib(heap, interner, operand, "class").and_then(|id| heap.object(id))
        else {
            continue;
        };
        let classes = classes.clone();
        for class in classes {
            let name = interner.string_text(class);
            if name == "data.frame" {
                // cbind.data.frame / rbind.data.frame are handled below.
                break 'search;
            }
            let sym = interner.intern_symbol(&format!("{generic}.{name}"));
            if let Some((_, binding)) = r_core::env::lookup(heap, search_env, sym) {
                method = Some(binding.value);
                break 'search;
            }
            if let Some(table_env) = s3_table
                && let Some(binding) = r_core::env::lookup_in_frame(heap, table_env, sym)
            {
                method = Some(binding.value);
                break 'search;
            }
        }
    }
    if method.is_none()
        && deparse_level >= 0
        && !heap.eval.methods_dispatch_disabled
        && operands
            .iter()
            .any(|&v| heap.get(v).is_some_and(|slot| slot.flags.s4()))
        && let Some(&methods_ns) = heap.packages.package_registry.get("methods")
    {
        let sym = interner.intern_symbol(generic);
        method = r_core::env::lookup_in_frame(heap, methods_ns, sym).map(|binding| binding.value);
    }
    if let Some(method) = method {
        let method = force_if_promise(heap, interner, method)?;
        if let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned() {
            let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
            for ((&orig_expr, &val), tag_opt) in operand_exprs
                .iter()
                .zip(operands.iter())
                .zip(explicit_tags.iter())
            {
                let (pexpr, penv) = match heap.object(orig_expr) {
                    Some(RObject::Promise { expr, env, .. }) => (*expr, *env),
                    _ => (orig_expr, caller_env),
                };
                let promise = heap.alloc(RObject::Promise {
                    expr: pexpr,
                    env: penv,
                    value: val,
                });
                let tag = match tag_opt {
                    Some(name) => {
                        let sym = interner.intern_symbol(name);
                        evaluation::name_sym_obj(heap, interner, sym)
                    }
                    None => ValueId::NIL,
                };
                cells.push((promise, tag));
            }
            let dl_sym = interner.intern_symbol("deparse.level");
            if let Some(dl_val) = dl_value {
                let dl_prom = heap.alloc(RObject::Promise {
                    expr: dl_val,
                    env: caller_env,
                    value: dl_val,
                });
                let dl_tag = evaluation::name_sym_obj(heap, interner, dl_sym);
                cells.push((dl_prom, dl_tag));
            }
            let mut call_args = ValueId::NIL;
            for (car, tag) in cells.into_iter().rev() {
                call_args = heap.alloc(RObject::Pairlist {
                    car,
                    cdr: call_args,
                    tag,
                });
            }
            let roots = heap.eval.eval_roots.frame();
            roots.protect(call_args);
            return r_core::eval::apply_closure_dispatched(
                heap,
                interner,
                formals,
                body,
                env,
                call_args,
                caller_env,
                method,
                method_call,
            );
        }
    }
    if operands.is_empty()
        || operands.iter().all(|operand| {
            *operand == ValueId::NIL || matches!(heap.object(*operand), Some(RObject::Nil))
        })
    {
        return Ok(ValueId::NIL);
    }
    for &operand in &operands {
        materialize_operand(heap, operand)?;
    }
    // GNU's cbind.data.frame and rbind.data.frame dispatch: when any operand
    // is a data.frame, delegate to base::cbind.data.frame / base::rbind.data.frame
    // with already-evaluated promises so matrix/array/S3 column expansion,
    // smart row.names, factor level unioning, column permutation, and
    // make.row.names/stringsAsFactors match GNU R verbatim.
    if (op == CBIND || op == RBIND)
        && operands
            .iter()
            .any(|o| data_frame_shape(heap, interner, *o).is_some())
    {
        let method_name = if op == CBIND {
            "cbind.data.frame"
        } else {
            "rbind.data.frame"
        };
        let method_sym = interner.intern_symbol(method_name);
        if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, method_sym) {
            let method = force_if_promise(heap, interner, binding.value)?;
            if let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned() {
                let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
                for ((&orig_expr, &val), tag_opt) in operand_exprs
                    .iter()
                    .zip(operands.iter())
                    .zip(explicit_tags.iter())
                {
                    let (pexpr, penv) = match heap.object(orig_expr) {
                        Some(RObject::Promise { expr, env, .. }) => (*expr, *env),
                        _ => (orig_expr, caller_env),
                    };
                    let promise = heap.alloc(RObject::Promise {
                        expr: pexpr,
                        env: penv,
                        value: val,
                    });
                    let tag = match tag_opt {
                        Some(name) => {
                            let sym = interner.intern_symbol(name);
                            evaluation::name_sym_obj(heap, interner, sym)
                        }
                        None => ValueId::NIL,
                    };
                    cells.push((promise, tag));
                }
                if let Some(dl_val) = dl_value {
                    let dl_sym = interner.intern_symbol("deparse.level");
                    let dl_prom = heap.alloc(RObject::Promise {
                        expr: dl_val,
                        env: caller_env,
                        value: dl_val,
                    });
                    let dl_tag = evaluation::name_sym_obj(heap, interner, dl_sym);
                    cells.push((dl_prom, dl_tag));
                }
                let mut call_args = ValueId::NIL;
                for (car, tag) in cells.into_iter().rev() {
                    call_args = heap.alloc(RObject::Pairlist {
                        car,
                        cdr: call_args,
                        tag,
                    });
                }
                let roots = heap.eval.eval_roots.frame();
                roots.protect(call_args);
                return r_core::eval::apply_closure_dispatched(
                    heap,
                    interner,
                    formals,
                    body,
                    env,
                    call_args,
                    caller_env,
                    method,
                    method_call,
                );
            }
        }
    }
    if op == RBIND && data_frame_shape(heap, interner, operands[0]).is_some() {
        let frame = operands[0];
        let (frame_rows, ncol) = data_frame_shape(heap, interner, frame).unwrap_or((0, 0));
        let frame_columns: Vec<ValueId> = match heap.object(frame) {
            Some(RObject::List(items)) => items.clone(),
            _ => Vec::new(),
        };
        let col_names: Vec<String> = get_attrib(heap, interner, frame, "names")
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default();
        // Gather per-column entries: the frame's columns to start, then
        // each vector operand's contribution row by row.
        let mut column_entries: Vec<Vec<ValueId>> =
            frame_columns.iter().take(ncol).map(|c| vec![*c]).collect();
        let mut row_count = frame_rows;
        // GNU's row-name rules exactly — the frame's own row names ride
        // first, each contributing operand's names appending in order.
        let leading_row_names = get_attrib(heap, interner, frame, "row.names");
        let leading_automatic_row_names =
            leading_row_names.is_some_and(|id| match heap.object(id) {
                Some(RObject::Integer(values)) if values.len() == 2 => {
                    values[0] == r_core::object::NA_INTEGER && values[1] == -(frame_rows as i32)
                }
                Some(RObject::Integer(values)) => {
                    values.len() == frame_rows
                        && values
                            .iter()
                            .enumerate()
                            .all(|(index, value)| *value == index as i32 + 1)
                }
                _ => false,
            });
        let mut row_names: Vec<String> = leading_row_names
            .map(|id| string_vec(heap, interner, id))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| (1..=frame_rows).map(|i| i.to_string()).collect());
        for (pos, operand) in operands.iter().enumerate().skip(1) {
            let len = vector_length(heap, *operand).unwrap_or(0);
            if len == 0 {
                continue;
            }
            // GNU's frame-operand arrangement exactly — a data frame
            // operand contributes its rows whole, columns matching the
            // leading frame by name exactly as rbind.data.frame arranges,
            // row names reading the operand's own.
            if data_frame_shape(heap, interner, *operand).is_some() {
                let (op_rows, _op_ncol) =
                    data_frame_shape(heap, interner, *operand).unwrap_or((0, 0));
                let op_columns: Vec<ValueId> = match heap.object(*operand) {
                    Some(RObject::List(items)) => items.clone(),
                    _ => Vec::new(),
                };
                let op_names: Vec<String> = get_attrib(heap, interner, *operand, "names")
                    .map(|id| string_vec(heap, interner, id))
                    .unwrap_or_default();
                for (j, entry) in column_entries.iter_mut().enumerate() {
                    let source = op_names
                        .iter()
                        .position(|n| col_names.get(j).map(|c| c == n).unwrap_or(false))
                        .and_then(|p| op_columns.get(p).copied());
                    if let Some(col) = source {
                        entry.push(col);
                    } else {
                        // GNU's missing-column arrangement exactly — NA
                        // padding across the operand's row count.
                        let na_pad =
                            heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER; op_rows]));
                        entry.push(na_pad);
                    }
                }
                let op_row_names: Vec<String> = get_attrib(heap, interner, *operand, "row.names")
                    .map(|id| string_vec(heap, interner, id))
                    .unwrap_or_default();
                row_count += op_rows;
                for r in 0..op_rows {
                    row_names.push(
                        op_row_names
                            .get(r)
                            .cloned()
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| row_count.to_string()),
                    );
                }
                continue;
            }
            // GNU rbind.data.frame treats every atomic vector operand as
            // exactly one row, recycling or truncating it across the frame's
            // columns with rep_len; vector length never contributes multiple
            // rows on its own.
            let rows_here = 1usize;
            for row in 0..rows_here {
                for (j, entry) in column_entries.iter_mut().enumerate() {
                    let flat = row * ncol + j;
                    if flat < len {
                        let cell = extract_elements(heap, interner, *operand, &[flat])
                            .map_err(RSignal::from)?;
                        entry.push(cell);
                    }
                }
                row_count += 1;
                // rbind.data.frame names rows from names(list(...)) alone,
                // never from deparse.level. GNU's autoRnms rule discards
                // atomic tags when the leading frame still carries automatic
                // row names; once custom row names have switched that flag
                // off, an atomic tag names its single row.
                let tag_name = if leading_automatic_row_names {
                    None
                } else {
                    explicit_tags.get(pos).cloned().flatten()
                };
                row_names.push(tag_name.unwrap_or_else(|| row_count.to_string()));
            }
        }
        // Unify each column at its highest type rank exactly as c() arranges.
        let mut built_columns: Vec<ValueId> = Vec::new();
        for entries in column_entries.iter() {
            // Rows beyond the frame contribute single cells; assemble the
            // column by concatenating the entries' elements.
            let mut rank = 0u8;
            for e in entries {
                rank = rank.max(match heap.object(*e) {
                    Some(RObject::Logical(_)) => 1,
                    Some(RObject::Integer(_)) => 2,
                    Some(RObject::Real(_)) => 3,
                    Some(RObject::Complex(_)) => 4,
                    Some(RObject::String(_)) => 5,
                    _ => 0,
                });
            }
            let total_len: usize = entries
                .iter()
                .map(|e| vector_length(heap, *e).unwrap_or(0))
                .sum();
            let column = match rank {
                5 => {
                    let mut out: Vec<r_core::intern::InternedStr> = Vec::with_capacity(total_len);
                    for e in entries {
                        let ss = strings_of_value(heap, interner, *e).map_err(RSignal::from)?;
                        out.extend(ss.iter());
                    }
                    heap.alloc(RObject::String(out))
                }
                3 | 4 => {
                    let mut out: Vec<f64> = Vec::with_capacity(total_len);
                    for e in entries {
                        let rs = reals_of_value(heap, *e).unwrap_or_default();
                        out.extend(rs.iter());
                    }
                    heap.alloc(RObject::Real(out))
                }
                2 => {
                    let mut out: Vec<i32> = Vec::with_capacity(total_len);
                    for e in entries {
                        match heap.object(*e) {
                            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                                out.extend(vals.iter())
                            }
                            _ => {
                                let rs = reals_of_value(heap, *e).unwrap_or_default();
                                out.extend(rs.iter().map(|x| *x as i32));
                            }
                        }
                    }
                    heap.alloc(RObject::Integer(out))
                }
                1 => {
                    let mut out: Vec<i32> = Vec::with_capacity(total_len);
                    for e in entries {
                        match heap.object(*e) {
                            Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
                                out.extend(vals.iter())
                            }
                            _ => {}
                        }
                    }
                    heap.alloc(RObject::Logical(out))
                }
                _ => heap.alloc(RObject::Logical(Vec::new())),
            };
            built_columns.push(column);
        }
        let built = build_data_frame(heap, interner, built_columns, col_names)?;
        let interned: Vec<r_core::intern::InternedStr> = row_names
            .iter()
            .map(|n| interner.intern_string(n))
            .collect();
        let rn = heap.alloc(RObject::String(interned));
        return copy_with_attrib(heap, interner, built, "row.names", rn).map_err(RSignal::from);
    }

    bind_matrix(heap, interner, op, &operands, &tags, caller_env)
}
