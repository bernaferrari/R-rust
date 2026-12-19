use super::*;

/// `<-` / `=` and `<<-` — assignment special forms. The left operand is an
/// unevaluated symbol; the right evaluates in the caller's environment and
/// is itself the value of the assignment expression, exactly GNU.
pub fn assign_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    super_assign: bool,
) -> EvalResult {
    let parts = raw_args(heap, args);
    if parts.len() != 2 {
        return Err(EvalError::UnsupportedForm("assignment arity").into());
    }
    let sym = match heap.object(parts[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        Some(RObject::Language { .. }) => {
            // Replacement desugar: `x[i] <- v` is the replacement call
            // `x <- `[<-`(x, i, v)` — the evaluator recognizes the target's
            // call shape exactly as GNU's eval does.
            return assign_replacement(
                heap,
                interner,
                parts[0],
                parts[1],
                caller_env,
                super_assign,
            );
        }
        // GNU's quoted-target form exactly: `">.bar" <- f` assigns the
        // symbol named by the one-element character literal — the idiom
        // non-syntactic method names register through.
        Some(RObject::String(values)) if values.len() == 1 => {
            let text = interner.string_text(values[0]).to_string();
            interner.intern_symbol(&text)
        }
        _ => {
            return Err(EvalError::TypeError("assignment target must be a symbol").into());
        }
    };
    let value = eval(heap, interner, parts[1], caller_env)?;
    let value = force_if_promise(heap, interner, value)?;
    // Active-binding write interception — GNU fires the binding's closure
    // with the assigned value instead of replacing the binding, in both
    // the frame-local and chain-walking forms. Binding locks fire first.
    {
        let found = if super_assign {
            r_core::env::lookup(heap, caller_env, sym)
        } else {
            r_core::env::lookup_in_frame(heap, caller_env, sym).map(|b| (caller_env, b))
        };
        if let Some((_, binding)) = found {
            if binding.locked {
                return Err(EvalError::Condition(format!(
                    "cannot change value of locked binding for '{}'",
                    interner.symbol_name(sym)
                ))
                .into());
            }
            if binding.active {
                invoke_active_write(heap, interner, binding.value, value, caller_env)?;
                heap.eval.visible = false;
                return Ok(value);
            }
        }
    }
    if super_assign {
        // GNU's <<- discipline exactly as eval.c's applydefine: the search
        // walks the ENCLOSING environments — the current activation frame
        // never eligible, so a shadowing parameter or local binding is
        // never the rewrite target — and a fruitless search falls back to
        // defining in the global environment rather than the frame.
        let search_start = r_core::env::enclosure_of(heap, caller_env).unwrap_or(caller_env);
        match r_core::env::assign(heap, search_start, sym, value) {
            Ok(r_core::env::AssignOutcome::Assigned)
            | Ok(r_core::env::AssignOutcome::ReplacedActiveBinding) => {}
            Ok(r_core::env::AssignOutcome::NoExistingBinding) => {
                // GNU's fallback exactly — the binding defining in the
                // global environment exactly as the arrangement arranges,
                // the .GlobalEnv indirection resolving exactly as the
                // session bootstrap arranges.
                let global = {
                    let marker = interner.intern_symbol(".GlobalEnv");
                    match r_core::env::lookup(heap, caller_env, marker) {
                        Some((_, binding)) => binding.value,
                        None => {
                            // The chain terminal exactly — the deepest
                            // environment before the empty sentinel.
                            let mut cursor = caller_env;
                            for _ in 0..1000 {
                                match r_core::env::enclosure_of(heap, cursor) {
                                    Some(next) if next != cursor && !next.is_sentinel() => {
                                        cursor = next
                                    }
                                    _ => break,
                                }
                            }
                            cursor
                        }
                    }
                };
                r_core::env::define(heap, global, sym, value).map_err(|_| {
                    RSignal::Error(EvalError::UnsupportedForm("superassign define"))
                })?;
            }
            Err(_) => {
                return Err(EvalError::TypeError("cannot change value of locked binding").into());
            }
        }
    } else {
        r_core::env::define(heap, caller_env, sym, value)
            .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("assign define")))?;
    }
    Ok(value)
}

/// `return(value)` — evaluate the operand and signal the unwinding.
pub fn return_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let parts = raw_args(heap, args);
    let value = match parts.len() {
        0 => ValueId::NIL,
        1 => {
            let value = eval(heap, interner, parts[0], caller_env)?;
            force_if_promise(heap, interner, value)?
        }
        _ => {
            let call = heap.eval.primitive_call;
            r_core::eval::set_error_call(heap, interner, call);
            return Err(EvalError::TypeError("multi-argument returns are not permitted").into());
        }
    };
    if !heap
        .eval
        .contexts
        .iter()
        .any(|context| context.frame == caller_env)
        && !heap.eval.exiting_frames.contains(&caller_env)
    {
        return Err(
            EvalError::TypeError("no function to return from, jumping to top level").into(),
        );
    }
    Err(RSignal::Return(value, Some(caller_env)))
}

/// A loop jump belongs to the environment evaluating the expression.
/// A promise may cross helper closures on its way back to that loop.
/// A break written in the helper's own body has no such target.
pub fn loop_jump_or_site_error(heap: &Heap, caller_env: ValueId, is_break: bool) -> EvalResult {
    if heap.eval.loop_frames.contains(&caller_env) {
        return Err(if is_break {
            RSignal::Break(caller_env)
        } else {
            RSignal::Next(caller_env)
        });
    }
    Err(RSignal::from(EvalError::Condition(
        "no loop for break/next, jumping to top level".to_string(),
    )))
}

/// Ordered-factor class membership — the class vector carries "ordered".
pub fn is_ordered_classed(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match get_attrib(heap, interner, value, "class") {
        Some(class_id) => string_vec(heap, interner, class_id)
            .iter()
            .any(|c| c == "ordered"),
        None => false,
    }
}

/// `function (formals) body` — closure construction. Neither operand
/// evaluates: the formals pairlist and body expression capture verbatim
/// alongside the defining environment, exactly GNU's `mkClosure`.
pub fn function_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let parts = raw_args(heap, args);
    // The parser emits an optional third environment operand (NIL when
    // absent); explicit environments are outside the migration slice.
    if parts.len() < 2 || parts.len() > 3 {
        return Err(EvalError::UnsupportedForm("function arity").into());
    }
    let fun = heap.alloc(RObject::Closure {
        formals: parts[0],
        body: parts[1],
        env: caller_env,
    });
    if let Some(&srcref) = parts.get(2)
        && srcref != ValueId::NIL
    {
        return Ok(copy_with_attrib(heap, interner, fun, "srcref", srcref)?);
    }
    Ok(fun)
}

/// Evaluate every argument in an internal positional call. GNU's internal
/// entries do not match names; their pairlist is positional exactly as the
/// do_* contracts consume it.
pub(super) fn eval_internal_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<Vec<ValueId>, RSignal> {
    let raw = raw_args(heap, args);
    let mut out = Vec::with_capacity(raw.len());
    for expr in raw {
        let value = eval(heap, interner, expr, caller_env)?;
        out.push(force_if_promise(heap, interner, value)?);
    }
    Ok(out)
}

/// Pairlist cells in order exactly as the chain arranges — (car, tag,
/// keep) triples, the keep flag letting the language replacement lattice
/// mark removals without index surgery.
pub(super) fn collect_pairlist_cells(
    heap: &Heap,
    mut cursor: ValueId,
) -> Vec<(ValueId, ValueId, bool)> {
    let mut cells = Vec::new();
    for _ in 0..100_000 {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                cells.push((*car, *tag, true));
                if *cdr == ValueId::NIL {
                    break;
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    cells
}

/// Invoke an R generic in the caller's environment with already
/// evaluated data. Pre-forced promises preserve class dispatch without
/// executing a language object as a new expression.
pub(super) fn eval_call_with_values(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    name: &str,
    values: &[ValueId],
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let head = roots.protect(heap.alloc(RObject::Symbol {
        name: interner.intern_symbol(name),
        value: ValueId::NIL,
        internal: ValueId::NIL,
    }));
    let args = roots.protect(promise_args(heap, values, env));
    let call = roots.protect(heap.alloc(RObject::Language {
        car: head,
        cdr: args,
        tag: ValueId::NIL,
    }));
    eval(heap, interner, call, env)
}

/// A bare unbound symbol object exactly as pairlist tags arrange.
pub(super) fn name_sym_obj(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    sym: r_core::intern::SymId,
) -> ValueId {
    heap.alloc(RObject::Symbol {
        name: sym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    })
}

/// `tryCatch(expr, error=handler)` — GNU's condition handling shape: the
/// expression evaluates inside the protection; an error condition invokes
/// the handler with a condition object and the handler's value becomes the
/// result. Non-error control flow (break/next/return) propagates exactly —
/// it is not a condition.
pub fn trycatch_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    r_core::apply::trycatch_form(heap, interner, args, caller_env, heap.eval.primitive_call)
}

/// pkg::name / pkg:::name — namespace access exactly as GNU: both
/// operands arrive as literal symbols, never evaluated. The package must
/// be registered in the loaded-namespaces registry; the name resolves in
/// the package's namespace frame alone — no chain walk, since a namespace
/// encloses only its imports exactly as GNU's namespace discipline pins.
/// (The exports-versus-everything distinction between :: and ::: lands
/// with real package metadata; the machinery slice resolves both through
/// the one namespace frame.)
/// alist(...) — the arguments as an unevaluated pairlist exactly as GNU:
/// primitives already receive the raw pairlist, so the implementation is
/// the identity on it — empty slots keep the missing sentinel, tags ride
/// along, and as.list() reads the same shape formals() reports.
pub fn alist_primitive(
    _heap: &mut Heap,
    _interner: &mut SymbolInterner,
    args: ValueId,
    _caller_env: ValueId,
) -> EvalResult {
    Ok(args)
}

/// switch — GNU's selection form. Numeric input selects positionally;
/// character input matches alternative names with empty-alternative
/// fall-through to the next non-empty named alternative, and the final
/// unnamed alternative as default. Arguments evaluate lazily — only the
/// selected branch is forced.
pub fn switch_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let selection = heap.enter_opaque_primitive();
    // Read the raw pairlist — the selector is the first argument, the
    // alternatives follow with their tags.
    let mut cursor = args;
    let mut entries: Vec<(Option<String>, ValueId)> = Vec::new();
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        entries.push((tag_name, car));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if entries.is_empty() {
        return Err(EvalError::TypeError("'EXPR' is missing").into());
    }
    let selector_evaluated = eval(heap, interner, entries[0].1, caller_env)?;
    let selector = force_if_promise(heap, interner, selector_evaluated)?;
    if heap.object(selector).and_then(r_core::altrep::vector_len) != Some(1) {
        return Err(EvalError::TypeError("EXPR must be a length 1 vector").into());
    }
    let selector = materialize_operand(heap, selector)?;
    if is_factor(heap, interner, selector) {
        super::conditions::signal_warning_with_call(
            heap,
            interner,
            concat!(
                "EXPR is a \"factor\", treated as integer.\n",
                " Consider using 'switch(as.character( * ), ...)' instead."
            ),
            caller_env,
            heap.eval.primitive_call,
        )?;
    }
    let alternatives = &entries[1..];
    if alternatives.is_empty() {
        // GNU's warningcall lattice exactly — the bare-selector switch
        // warns with the primitive's own attribution exactly as do_switch
        // arranges, answering NULL invisibly.
        super::conditions::signal_warning_with_call(
            heap,
            interner,
            "'switch' with no alternatives",
            caller_env,
            heap.eval.primitive_call,
        )?;
        heap.eval.visible = false;
        return Ok(ValueId::NIL);
    }
    let selected: Option<usize> = match heap.object(selector) {
        Some(RObject::Real(vals)) if !vals.is_empty() => {
            let n = vals[0].max(0.0) as usize;
            if n >= 1 && n <= alternatives.len() {
                // Empty numeric alternatives error exactly as GNU.
                if alternatives[n - 1].1 == ValueId::MISSING {
                    return Err(EvalError::Condition(
                        "empty alternative in numeric switch".to_string(),
                    )
                    .into());
                }
                Some(n - 1)
            } else {
                None
            }
        }
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) if !vals.is_empty() => {
            let n = vals[0].max(0) as usize;
            if n >= 1 && n <= alternatives.len() {
                if alternatives[n - 1].1 == ValueId::MISSING {
                    return Err(EvalError::Condition(
                        "empty alternative in numeric switch".to_string(),
                    )
                    .into());
                }
                Some(n - 1)
            } else {
                None
            }
        }
        Some(RObject::String(vals)) if !vals.is_empty() => {
            let key = interner.string_text(vals[0]).to_string();
            // Named match with empty-alternative fall-through.
            let mut hit: Option<usize> = None;
            for (i, (tag, car)) in alternatives.iter().enumerate() {
                if tag.as_deref() == Some(key.as_str()) {
                    if *car != ValueId::MISSING {
                        hit = Some(i);
                        break;
                    }
                    // Empty alternative — scan forward for the next non-empty
                    // named alternative exactly as GNU's fall-through.
                    for (j, (tag2, car2)) in alternatives.iter().enumerate().skip(i + 1) {
                        if tag2.is_some() && *car2 != ValueId::MISSING {
                            hit = Some(j);
                            break;
                        }
                        if tag2.is_some() {
                            continue;
                        }
                        break;
                    }
                    if hit.is_none() {
                        // Fall to the unnamed default if one rides along.
                        hit = alternatives
                            .iter()
                            .position(|(tag2, car2)| tag2.is_none() && *car2 != ValueId::MISSING);
                    }
                    break;
                }
            }
            if hit.is_none() {
                hit = alternatives
                    .iter()
                    .position(|(tag2, car2)| tag2.is_none() && *car2 != ValueId::MISSING);
            }
            hit
        }
        _ => None,
    };
    match selected {
        Some(i) => {
            // Only the selected expression remains live, rooted by eval.
            drop(selection);
            let value = eval(heap, interner, alternatives[i].1, caller_env)?;
            force_if_promise(heap, interner, value)
        }
        None => {
            heap.eval.visible = false;
            Ok(ValueId::NIL)
        }
    }
}

/// Allocate the symbol object pairlist tags require.
fn pairlist_tag_symbol(heap: &mut Heap, interner: &mut SymbolInterner, text: &str) -> ValueId {
    let sym = interner.intern_symbol(text);
    heap.alloc(RObject::Symbol {
        name: sym,
        value: ValueId::UNBOUND,
        internal: ValueId::UNBOUND,
    })
}

/// Build an evaluated-argument pairlist, preserving empty argument names
/// as NIL tags exactly as a do.call-constructed argument lattice does.
pub(super) fn evaluated_pairlist(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    entries: &[(ValueId, String)],
) -> ValueId {
    let mut node = ValueId::NIL;
    for (value, name) in entries.iter().rev() {
        let tag = if name.is_empty() {
            ValueId::NIL
        } else {
            pairlist_tag_symbol(heap, interner, name)
        };
        node = heap.alloc(RObject::Pairlist {
            car: *value,
            cdr: node,
            tag,
        });
    }
    node
}

/// Report current Ncells/Vcells and request collection. The next rooted
/// evaluator safepoint may run it inside a loop or block. Opaque primitives
/// defer it until a safe point after they unwind or a statement boundary.
pub fn gc_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    // A primitive can hold unrooted evaluator temporaries. Report occupancy
    // now and let the next safe point service the collection request.
    heap.arena.gc_requested = true;
    if logical_scalar(heap, operands[1]) {
        heap.reset_peak_live_count();
        heap.reset_peak_payload_bytes();
    }
    // GNU's wrapper reshapes seven pairs, dropping the limit column when
    // both limits are NA. Use actual slot sizes and eight-byte vector cells.
    let node_bytes = std::mem::size_of::<r_core::heap::SlotState>();
    let mb = |bytes: usize| (10.0 * bytes as f64 / 1_048_576.0).ceil() / 10.0;
    let node_mb = |n: usize| mb(n.saturating_mul(node_bytes));
    let cells = |bytes: usize| bytes.div_ceil(8) as f64;
    let nodes = heap.live_count();
    let bytes = heap.payload_bytes();
    let trigger = heap.gc_allocation_threshold();
    let byte_trigger = heap.gc_byte_threshold();
    let peak = heap.peak_live_count();
    let peak_bytes = heap.peak_payload_bytes();
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    let stats = vec![
        nodes as f64,
        cells(bytes),
        node_mb(nodes),
        mb(bytes),
        trigger as f64,
        cells(byte_trigger),
        node_mb(trigger),
        mb(byte_trigger),
        heap.limits.node_cap.map_or(na, node_mb),
        heap.limits.memory_cap_bytes.map_or(na, mb),
        peak as f64,
        cells(peak_bytes),
        node_mb(peak),
        mb(peak_bytes),
    ];
    Ok(heap.alloc(RObject::Real(stats)))
}

/// Force one unevaluated argument exactly once through the caller
/// environment — the tiny helper the RBG entrypoints order their
/// validation forcing with.
pub(super) fn force_arg(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    caller_env: ValueId,
) -> Result<ValueId, RSignal> {
    let evaluated = eval(heap, interner, expr, caller_env)?;
    force_if_promise(heap, interner, evaluated)
}

/// Coerce one option value to a logical scalar exactly as GNU's
/// asLogical-arranged coercion: zero length and oversized vectors are
/// coercion errors, NA answers None. Real values test nonzero directly —
/// 0.5 is TRUE exactly as as.logical arranges.
pub(super) fn coerce_logical_scalar(
    heap: &Heap,
    value: ValueId,
) -> Result<Option<bool>, EvalError> {
    if value == ValueId::NIL {
        return Err(EvalError::TypeError("argument is of length zero"));
    }
    let probe = match heap.object(value) {
        Some(RObject::Logical(v)) => v
            .first()
            .map(|x| if *x == i32::MIN { None } else { Some(*x != 0) }),
        Some(RObject::Integer(v)) => v
            .first()
            .map(|x| if *x == i32::MIN { None } else { Some(*x != 0) }),
        Some(RObject::Real(v)) => v
            .first()
            .map(|x| if x.is_nan() { None } else { Some(*x != 0.0) }),
        _ => None,
    };
    let len = match heap.object(value) {
        Some(RObject::Logical(v)) => v.len(),
        Some(RObject::Integer(v)) => v.len(),
        Some(RObject::Real(v)) => v.len(),
        _ => {
            return Err(EvalError::TypeError(
                "argument is not interpretable as logical",
            ));
        }
    };
    if len == 0 {
        return Err(EvalError::TypeError("argument is of length zero"));
    }
    if len > 1 {
        return Err(EvalError::Condition(format!(
            "'length = {len}' in coercion to 'logical(1)'"
        )));
    }
    Ok(probe.flatten())
}

/// Reconstruct the call text for warning attribution exactly as GNU's
/// deparse arranges — the head name riding tagged arguments deparsed
/// from the unevaluated pairlist.
/// Warning attribution for a primitive reached through `.Internal`: GNU's
/// internal bridge is transparent, so the nearest visible closure activation
/// supplies the user's own call (`complex("x")`) rather than the synthesized
/// inner formals (`complex(length.out, real, imaginary)`).
pub fn internal_transparent_call_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> Option<String> {
    let primitive_call = heap.eval.primitive_call;
    let internal_bridge = matches!(
        heap.object(primitive_call),
        Some(RObject::Language { car, .. }) if matches!(
            heap.object(*car),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == ".Internal"
        )
    );
    if !internal_bridge {
        return None;
    }
    heap.eval.contexts
        .iter()
        .rev()
        .map(|ctx| ctx.call)
        .find(|call| {
            matches!(heap.object(*call), Some(RObject::Language { .. }))
                && !matches!(
                    heap.object(*call),
                    Some(RObject::Language { car, .. }) if matches!(
                        heap.object(*car),
                        Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == ".Internal"
                    )
                )
        })
        .map(|call| r_core::print::deparse(heap, interner, call))
}

pub fn reconstruct_call_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    head: &str,
    args: ValueId,
) -> String {
    let mut pieces: Vec<String> = Vec::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let value_text = r_core::print::deparse(heap, interner, car);
        let piece = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                let tag_text = interner.symbol_name(*name).to_string();
                format!("{} = {}", tag_text, value_text)
            }
            _ => value_text,
        };
        pieces.push(piece);
        if next == ValueId::NIL {
            break;
        }
        cursor = next;
    }
    format!("{}({})", head, pieces.join(", "))
}

/// `parse(text=, file=)` — source text parses through the legacy parser
/// inside a thread-local session, each top-level expression importing
/// into the new heap exactly as the sweep harness's upfront import does.
/// The dependency on the legacy parser is a migration bridge: the parse
/// tree crosses into ValueId form immediately, so evaluation stays
/// entirely in the new world.
pub fn parse_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "file",
            "n",
            "text",
            "prompt",
            "keep.source",
            "srcfile",
            "encoding",
        ],
    )?;
    let string_values = |heap: &Heap, interner: &SymbolInterner, v: ValueId| -> Vec<String> {
        match heap.object(v) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect(),
            _ => Vec::new(),
        }
    };
    // text beats file; explicit NULL text falls through to file exactly
    // as GNU's argument resolution arranges.
    let ascii = heap.io.native_encoding == r_core::locale::NativeEncoding::Ascii;
    let utf8_literals = slots[6]
        .and_then(|v| string_operand(heap, interner, v))
        .as_deref()
        == Some("UTF-8");
    let file_strings = slots[0].map(|v| string_values(heap, interner, v));
    let (mut source, filename, is_file) = if let Some(v) = slots[2].filter(|&v| v != ValueId::NIL) {
        let Some(RObject::String(lines)) = heap.object(v) else {
            return Ok(heap.alloc(RObject::Expression(Vec::new())));
        };
        if lines.is_empty() {
            return Ok(heap.alloc(RObject::Expression(Vec::new())));
        }
        let mut source = Vec::new();
        for (i, &id) in lines.iter().enumerate() {
            // The text connection converts marked characters to the native
            // encoding before scanning. Explicit UTF-8 bypasses translation.
            let bytes = interner.string_bytes(id);
            let mark = interner.enc_mark(id);
            let native = heap.io.native_encoding;
            let visit = |emit: &mut dyn FnMut(&[u8])| -> Result<(), EvalError> {
                if (ascii && utf8_literals) || native == r_core::locale::NativeEncoding::Latin1 {
                    emit(if ascii {
                        bytes
                    } else {
                        interner.string_text(id).as_bytes()
                    });
                } else {
                    r_core::locale::visit_native_bytes(bytes, mark, native, |chunk| {
                        emit(chunk);
                        true
                    })
                    .map_err(EvalError::TypeError)?;
                }
                Ok(())
            };
            let mut extra = usize::from(i != 0);
            visit(&mut |part| extra = extra.saturating_add(part.len()))?;
            heap.check_allocation(source.len().saturating_add(extra), 1)?;
            source
                .try_reserve(extra)
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            if i != 0 {
                source.push(b'\n');
            }
            visit(&mut |part| source.extend_from_slice(part))?;
        }
        (source, "<text>".to_string(), false)
    } else if let Some(f) = file_strings {
        let path = f.first().cloned().unwrap_or_default();
        if path.is_empty() {
            return Err(EvalError::Condition("cannot open file ''".to_string()).into());
        }
        let content = r_core::vfile::read_to_string(heap, &path).map_err(|_| {
            RSignal::from(EvalError::Condition(format!("cannot open file '{path}'")))
        })?;
        (content.into_bytes(), path, true)
    } else {
        (Vec::new(), "<text>".to_string(), false)
    };
    // CRLF normalizes to one newline before lexing and positions exactly
    // as the native scanner consumes it.
    if source.contains(&b'\r') {
        let mut out = 0;
        for i in 0..source.len() {
            if source[i] == b'\r' && source.get(i + 1) == Some(&b'\n') {
                continue;
            }
            source[out] = source[i];
            out += 1;
        }
        source.truncate(out);
    }

    // keep.source resolution exactly as GNU — the explicit argument
    // winning, the option defaulting FALSE in the noninteractive runtime.
    let keep = match slots[4] {
        Some(v) => logical_scalar(heap, v),
        None => match lookup_option(heap, interner, "keep.source") {
            Some(v) => logical_scalar(heap, v),
            None => false,
        },
    };
    let n_limit = match slots[1] {
        Some(v) => match heap.object(v) {
            Some(RObject::Real(vv)) if !vv.is_empty() => {
                if vv[0].is_nan() || vv[0] < 0.0 {
                    None
                } else {
                    Some(Some(vv[0] as usize))
                }
            }
            Some(RObject::Integer(vv)) if !vv.is_empty() => {
                if vv[0] == i32::MIN || vv[0] < 0 {
                    None
                } else {
                    Some(Some(vv[0] as usize))
                }
            }
            _ => None,
        },
        None => None,
    };
    if let Some(Some(0)) = n_limit {
        return Ok(heap.alloc(RObject::Expression(Vec::new())));
    }
    let n_limit = n_limit.flatten();

    // srcfile resolution exactly as GNU — an explicit environment flags
    // metadata even with keep.source FALSE, a character never creating
    // one, the default synthesizing a srcfilecopy when keeping source.
    let given_env = match slots[5] {
        Some(v) if matches!(heap.object(v), Some(RObject::Environment { .. })) => Some(v),
        _ => None,
    };
    // explicit NULL or character srcfile suppresses metadata even with
    // keep.source TRUE exactly as GNU's srcfile argument arranges — GNU
    // distinguishes at the R wrapper level, where a missing srcfile is
    // minted into a srcfilecopy before reaching the internal parse.
    let suppress_env = matches!(slots[5], Some(v) if v == ValueId::NIL || matches!(heap.object(v), Some(RObject::String(_))));
    let srcfile = if let Some(env) = given_env {
        Some(env)
    } else if keep && !suppress_env {
        // text lines preserving trailing empties exactly as splitlines
        // arranges; files dropping the single final terminator piece as
        // readLines arranges.
        let source = String::from_utf8_lossy(&source);
        let mut lines: Vec<String> = source.split('\n').map(|s| s.to_string()).collect();
        if is_file && source.ends_with('\n') {
            lines.pop();
        }
        Some(make_srcfilecopy(
            heap, interner, &filename, &lines, is_file, &source,
        ))
    } else {
        None
    };

    let warning_start = heap.conditions.parse_warning_schedule.len();
    let keep_data = srcfile.is_some()
        && lookup_option(heap, interner, "keep.parse.data")
            .is_some_and(|value| logical_scalar(heap, value));
    let diagnostic_filename = if let Some(env) = srcfile {
        let symbol = interner.intern_symbol("filename");
        r_core::env::lookup_in_frame(heap, env, symbol)
            .and_then(|b| string_operand(heap, interner, b.value))
            .unwrap_or_default()
    } else if let Some(value) = slots[5] {
        string_operand(heap, interner, value).unwrap_or_default()
    } else {
        filename
    };
    let mut parser = if ascii {
        r_core::parser::Parser::from_ascii_bytes(&source, utf8_literals, heap, interner)
    } else {
        r_core::parser::Parser::new(&String::from_utf8_lossy(&source), heap, interner)
    };
    parser.set_diagnostic_filename(diagnostic_filename);
    if let Some(env) = srcfile {
        parser.set_srcfile(env);
    }
    parser.set_file_input(is_file);
    let parsed = if srcfile.is_some() || n_limit.is_some() {
        parser.parse_with_srcrefs(n_limit).and_then(|value| {
            if keep_data {
                parser.record_parse_data()?;
            }
            Ok(value)
        })
    } else {
        parser
            .parse_top_level_expressions()
            .map(|items| heap.alloc(RObject::Expression(items)))
    };
    // An explicit parse() emits its own literal warnings in the current
    // handler scope. Its expression numbers do not belong to the outer
    // script's deferred warning schedule.
    if heap.conditions.parse_warning_schedule.len() > warning_start {
        let warnings = heap
            .conditions
            .parse_warning_schedule
            .split_off(warning_start);
        let roots = heap.eval.eval_roots.frame();
        // Warning handlers may collect before parse() returns or signals
        // a syntax error discovered after a completed expression.
        match &parsed {
            Ok(value) => {
                roots.protect(*value);
            }
            Err(r_core::parser::ParseError(_, Some(info))) => {
                roots.protect(info.call);
            }
            Err(_) => {}
        }
        for (_, message) in warnings {
            // Literal warnings belong to the public parse() closure, not
            // its private .parse_prim invocation with forwarded arguments.
            super::conditions::signal_warning(heap, interner, &message, caller_env)?;
        }
    }
    let error = match parsed {
        Ok(value) => return Ok(value),
        Err(error) => error,
    };
    // The C scanner consumes one byte of an invalid token. The context
    // can therefore end with a partial UTF-8 sequence. Keep its bytes.
    if ascii
        && error.1.is_none()
        && let Some((header, context)) = error.0.split_once('\n')
        && !context.is_ascii()
    {
        let mut message = header.as_bytes().to_vec();
        message.push(b'\n');
        message.extend(context.chars().map(|ch| ch as u8));
        return Err(EvalError::ByteCondition(message).into());
    }
    if let Some(info) = error.1 {
        let message = heap.alloc(RObject::String(vec![interner.intern_string(&error.0)]));
        let filename = heap.alloc(RObject::String(vec![
            interner.intern_string(&info.filename),
        ]));
        let value = match info.value {
            r_core::parser::ParseValue::Null => ValueId::NIL,
            r_core::parser::ParseValue::Name(name) => heap.alloc(RObject::String(vec![name])),
            r_core::parser::ParseValue::Integer(n) => heap.alloc(RObject::Integer(vec![n])),
            r_core::parser::ParseValue::Character(c) => heap.alloc(RObject::String(vec![
                interner.intern_string(&c.to_string()),
            ])),
        };
        let line = heap.alloc(RObject::Integer(vec![info.line as i32]));
        let column = heap.alloc(RObject::Integer(vec![info.column as i32]));
        let object = r_core::prim::named_list(
            heap,
            interner,
            vec![
                ("message", message),
                ("call", info.call),
                ("value", value),
                ("filename", filename),
                ("lineno", line),
                ("colno", column),
            ],
        )?;
        let classes = heap.alloc(RObject::String(
            [info.subclass, "parseError", "error", "condition"]
                .iter()
                .map(|s| interner.intern_string(s))
                .collect(),
        ));
        let condition = r_core::prim::copy_with_attrib(heap, interner, object, "class", classes)?;
        heap.retain_error_message(error.0.as_bytes())?;
        if info.call == ValueId::NIL {
            heap.conditions.error_call = ValueId::NO_CALL;
        } else {
            r_core::eval::set_error_call(heap, interner, info.call);
        }
        r_core::apply::signal_condition(heap, interner, condition, caller_env)?;
        heap.conditions.error_signaled = true;
    } else {
        // Ordinary syntax errors are attributed to parse(), not its
        // private .parse_prim call with the forwarded arguments.
        let call = r_core::apply::condition_call(heap, interner);
        r_core::eval::set_error_call(heap, interner, call);
    }
    Err(EvalError::Condition(error.0).into())
}

/// The synthesized srcfile environment exactly as parse.R's srcfilecopy
/// arranges — empty parent, the source lines and provenance fields,
/// classed c('srcfilecopy','srcfile'). The parser adds parseData after success.
pub(crate) fn make_srcfilecopy(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    filename: &str,
    lines: &[String],
    is_file: bool,
    source: &str,
) -> ValueId {
    let _ = source;
    let env = r_core::env::new_environment(heap, ValueId::EMPTY_ENV);
    let bind = |heap: &mut Heap,
                interner: &mut SymbolInterner,
                env: ValueId,
                name: &str,
                value: RObject| {
        let id = heap.alloc(value);
        let sym = interner.intern_symbol(name);
        let _ = r_core::env::define(heap, env, sym, id);
    };
    let filename_id = interner.intern_string(filename);
    bind(
        heap,
        interner,
        env,
        "filename",
        RObject::String(vec![filename_id]),
    );
    let line_ids: Vec<_> = lines.iter().map(|l| interner.intern_string(l)).collect();
    bind(heap, interner, env, "lines", RObject::String(line_ids));
    bind(
        heap,
        interner,
        env,
        "isFile",
        RObject::Logical(vec![is_file as i32]),
    );
    bind(
        heap,
        interner,
        env,
        "fixedNewlines",
        RObject::Logical(vec![1]),
    );
    let enc_id = interner.intern_string("unknown");
    bind(heap, interner, env, "Enc", RObject::String(vec![enc_id]));
    // the virtual cwd exactly as GETWD arranges under a path policy —
    // the host cwd never leaking through the sandbox.
    let wd = if heap.io.browser_files_enabled {
        r_core::vfile::browser_getwd(heap)
    } else if let Some(policy) = &heap.io.path_policy {
        policy.working_directory().to_owned()
    } else {
        std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let wd_id = interner.intern_string(&wd);
    bind(heap, interner, env, "wd", RObject::String(vec![wd_id]));
    let stamp = if is_file
        && (heap.io.browser_files_enabled || heap.io.browser_files.contains_key(filename))
    {
        0.0
    } else if is_file {
        r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), filename)
            .and_then(|host| std::fs::metadata(&host).ok())
            .and_then(|md| md.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    } else {
        web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    };
    let stamp_id = heap.alloc(RObject::Real(vec![stamp]));
    let ts_class = heap.alloc(RObject::String(vec![
        interner.intern_string("POSIXct"),
        interner.intern_string("POSIXt"),
    ]));
    let stamp_id =
        copy_with_attrib(heap, interner, stamp_id, "class", ts_class).unwrap_or(stamp_id);
    let ts_sym = interner.intern_symbol("timestamp");
    let _ = r_core::env::define(heap, env, ts_sym, stamp_id);
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("srcfilecopy"),
        interner.intern_string("srcfile"),
    ]));
    copy_with_attrib(heap, interner, env, "class", class).unwrap_or(env)
}

/// GNU's brace-block deparsing exactly — nested braces and if/else
/// lattices rendering across lines with four-space indentation, the
/// keyword prefixes riding the emission exactly as deparse.c arranges.
pub(super) fn format_block_stmt(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    depth: usize,
    prefix: &str,
    lines: &mut Vec<String>,
) {
    let indent = "    ".repeat(depth);
    let head_name = match heap.object(obj) {
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        },
        _ => None,
    };
    if head_name.as_deref() == Some("{") {
        lines.push(format!("{indent}{prefix}{{"));
        if let Some(RObject::Language { cdr, .. }) = heap.object(obj) {
            let mut cursor = *cdr;
            for _ in 0..10_000 {
                if cursor == ValueId::NIL {
                    break;
                }
                let step = match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => Some((*car, *cdr)),
                    _ => None,
                };
                match step {
                    Some((car, cdr)) => {
                        format_block_stmt(heap, interner, car, depth + 1, "", lines);
                        cursor = cdr;
                    }
                    _ => break,
                }
            }
        }
        lines.push(format!("{indent}}}"));
        return;
    }
    if head_name.as_deref() == Some("if") {
        let cells: Vec<ValueId> = match heap.object(obj) {
            Some(RObject::Language { cdr, .. }) => {
                let mut out = Vec::new();
                let mut cursor = *cdr;
                for _ in 0..10_000 {
                    if cursor == ValueId::NIL {
                        break;
                    }
                    match heap.object(cursor) {
                        Some(RObject::Pairlist { car, cdr, .. }) => {
                            out.push(*car);
                            cursor = *cdr;
                        }
                        _ => break,
                    }
                }
                out
            }
            _ => Vec::new(),
        };
        if cells.len() >= 2 {
            let cond = r_core::print::deparse(heap, interner, cells[0]);
            let header = format!("{prefix}if ({cond}) ");
            let body = cells[1];
            let body_braced = match heap.object(body) {
                Some(RObject::Language { car, .. }) => match heap.object(*car) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "{",
                    _ => false,
                },
                _ => false,
            };
            if body_braced {
                format_block_stmt(heap, interner, body, depth, &header, lines);
            } else {
                lines.push(format!("{indent}{header}"));
                format_block_stmt(heap, interner, body, depth + 1, "", lines);
            }
            if let Some(alt) = cells.get(2) {
                format_block_stmt(heap, interner, *alt, depth, "else ", lines);
            }
            return;
        }
    }
    let stmt = r_core::print::deparse(heap, interner, obj);
    lines.push(format!("{indent}{prefix}{stmt}"));
}

/// Parse source text into the expression vector through the new world's
/// own parser — no legacy session, no bridge import: the migration's
/// canonical path. Syntax errors surface as conditions exactly as GNU's
/// parse() raises them.
pub fn parse_source(heap: &mut Heap, interner: &mut SymbolInterner, source: &str) -> EvalResult {
    // Empty source parses to the empty expression vector exactly as GNU.
    if source.trim().is_empty() {
        return Ok(heap.alloc(RObject::Expression(Vec::new())));
    }
    let expressions = r_core::parser::parse_native_expressions(source, heap, interner)
        .map_err(|error| RSignal::from(EvalError::Condition(error.0)))?;
    Ok(heap.alloc(RObject::Expression(expressions)))
}

/// `substitute(expr, env)` — GNU's matchArgs matrix in miniature for the
/// two formals, then symbol substitution through the expression tree
/// exactly as substitute does for list environments.
pub fn substitute_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Collect tagged/untagged actuals in order.
    struct Actual {
        car: ValueId,
        tag: Option<String>,
        index: usize,
    }
    let mut actuals = Vec::new();
    let mut cursor = args;
    for i in 0..100_000usize {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        actuals.push(Actual {
            car,
            tag: tag_name,
            index: i,
        });
        cursor = next;
    }
    let formals = ["expr", "env"];
    let mut bound: [Option<ValueId>; 2] = [None, None];
    let mut exact_taken = [false; 2];
    let mut partial_taken = [false; 2];
    let mut used = vec![false; actuals.len()];
    // Pass 1: exact names.
    for (ai, actual) in actuals.iter().enumerate() {
        if let Some(tag) = &actual.tag
            && let Some(fi) = formals.iter().position(|f| f == tag)
        {
            if exact_taken[fi] || partial_taken[fi] || bound[fi].is_some() {
                return Err(EvalError::Condition(format!(
                    "formal argument \"{}\" matched by multiple actual arguments",
                    formals[fi]
                ))
                .into());
            }
            bound[fi] = Some(actual.car);
            exact_taken[fi] = true;
            used[ai] = true;
        }
    }
    // Pass 2: partial matching among non-exact-bound formals.
    for (ai, actual) in actuals.iter().enumerate() {
        if used[ai] {
            continue;
        }
        if let Some(tag) = &actual.tag {
            if tag.is_empty() {
                continue;
            }
            let matches: Vec<usize> = (0..2)
                .filter(|&fi| !exact_taken[fi] && formals[fi].starts_with(tag.as_str()))
                .collect();
            if matches.len() > 1 {
                return Err(EvalError::Condition(format!(
                    "argument {} matches multiple formal arguments",
                    actual.index + 1
                ))
                .into());
            }
            if matches.len() == 1 {
                let fi = matches[0];
                if partial_taken[fi] {
                    return Err(EvalError::Condition(format!(
                        "formal argument \"{}\" matched by multiple actual arguments",
                        formals[fi]
                    ))
                    .into());
                }
                bound[fi] = Some(actual.car);
                partial_taken[fi] = true;
                used[ai] = true;
            }
        }
    }
    // Pass 3: untagged actuals fill unbound formals in order.
    for (ai, actual) in actuals.iter().enumerate() {
        if used[ai] || actual.tag.is_some() {
            continue;
        }
        if let Some(fi) = (0..2).find(|&fi| bound[fi].is_none()) {
            bound[fi] = Some(actual.car);
            used[ai] = true;
        }
    }
    // Leftovers error with their deparsed actuals exactly as GNU.
    for (ai, actual) in actuals.iter().enumerate() {
        if used[ai] {
            continue;
        }
        let rendered = r_core::print::deparse(heap, interner, actual.car);
        let detail = match &actual.tag {
            Some(tag) => format!("{tag} = {rendered}"),
            None => rendered,
        };
        return Err(EvalError::Condition(format!("unused argument ({detail})")).into());
    }
    let expr = bound[0].unwrap_or(ValueId::NIL);
    // The environment argument evaluates exactly as any argument does.
    let env_value = match bound[1] {
        Some(env_expr) => {
            let evaluated = eval(heap, interner, env_expr, caller_env)?;
            force_if_promise(heap, interner, evaluated)?
        }
        None => caller_env,
    };
    Ok(substitute_in_tree(heap, interner, expr, env_value))
}

/// Recursive symbol substitution through a language tree — symbols named
/// in the environment list replace with their values exactly as GNU's
/// substitute; everything else rebuilds structurally.
pub fn substitute_in_tree(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env: ValueId,
) -> ValueId {
    if let Some(RObject::Symbol { name, .. }) = heap.object(expr) {
        let text = interner.symbol_name(*name).to_string();
        if let Some(RObject::List(items)) = heap.object(env) {
            let names = get_attrib(heap, interner, env, "names")
                .map(|id| string_vec(heap, interner, id))
                .unwrap_or_default();
            for (i, item) in items.clone().iter().enumerate() {
                if names.get(i).map(|n| n == &text).unwrap_or(false) {
                    return *item;
                }
            }
        }
        // GNU's frame semantics (coerce.c): in R_GlobalEnv symbols are left
        // untouched; in any other environment a promise substitutes its
        // unevaluated expression, and any other bound value substitutes
        // directly.
        if matches!(heap.object(env), Some(RObject::Environment { .. }))
            && Some(env) != heap.packages.global_env_id
        {
            let sym = interner.intern_symbol(&text);
            if let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) {
                if let Some(RObject::Promise {
                    expr: promise_expr, ..
                }) = heap.object(binding.value)
                {
                    let unwrapped = match heap.object(*promise_expr) {
                        Some(RObject::Bytecode(chunk)) => {
                            chunk.constants.first().copied().unwrap_or(*promise_expr)
                        }
                        _ => *promise_expr,
                    };
                    return unwrapped;
                } else if binding.value != ValueId::UNBOUND {
                    // A missing formal binds R_MissingArg, which GNU's
                    // substitute returns as-is: the empty symbol.
                    return binding.value;
                }
            }
        }
        return expr;
    }
    if let Some(RObject::Language { car, cdr, tag }) = heap.object(expr).cloned() {
        if cdr == ValueId::NIL
            && matches!(heap.object(car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "...")
            && r_core::eval::dots_cells(heap, interner, env).is_some()
        {
            // substitute(...()) captures the tagged promises as a pairlist.
            let dots = heap.alloc(RObject::Pairlist { car, cdr, tag });
            return substitute_in_tree(heap, interner, dots, env);
        }
        let new_car = substitute_in_tree(heap, interner, car, env);
        let new_cdr = substitute_in_tree(heap, interner, cdr, env);
        return heap.alloc(RObject::Language {
            car: new_car,
            cdr: new_cdr,
            tag,
        });
    }
    if let Some(RObject::Pairlist { car, cdr, tag, .. }) = heap.object(expr).cloned() {
        // substitute() splices a bare ... cell into the surrounding
        // pairlist exactly as GNU's dots capture arranges. Promise cells
        // contribute their unevaluated expressions — this is what makes
        // substitute(list(...)) inside a variadic closure reconstruct the
        // actual call lattice rather than the literal symbol "...". The
        // table() generic's list.names depends on that exact shape.
        let is_dots = matches!(heap.object(car), Some(RObject::Symbol { name, .. })
            if interner.symbol_name(*name) == "...");
        if is_dots
            && matches!(heap.object(env), Some(RObject::Environment { .. }))
            && let Some(cells) = r_core::eval::dots_cells(heap, interner, env)
        {
            let new_cdr = substitute_in_tree(heap, interner, cdr, env);
            let mut expanded: Vec<(ValueId, ValueId)> = Vec::new();
            for (dot_car, dot_tag) in cells {
                // GNU's substituteList(h, R_NilValue) (`coerce.c:2866`):
                // splice each dot promise's unevaluated expression directly
                // without re-substituting in `env` (which would recurse
                // infinitely when a dot expression itself contains `...`).
                let mut value = dot_car;
                while let Some(RObject::Promise {
                    expr: promise_expr, ..
                }) = heap.object(value)
                {
                    if *promise_expr == ValueId::MISSING {
                        break;
                    }
                    value = match heap.object(*promise_expr) {
                        Some(RObject::Bytecode(chunk)) => {
                            chunk.constants.first().copied().unwrap_or(*promise_expr)
                        }
                        _ => *promise_expr,
                    };
                }
                expanded.push((value, dot_tag));
            }
            let mut tail = new_cdr;
            for (expanded_car, expanded_tag) in expanded.iter().rev() {
                tail = heap.alloc(RObject::Pairlist {
                    car: *expanded_car,
                    cdr: tail,
                    tag: *expanded_tag,
                });
            }
            return tail;
        }
        let new_car = substitute_in_tree(heap, interner, car, env);
        let new_cdr = substitute_in_tree(heap, interner, cdr, env);
        return heap.alloc(RObject::Pairlist {
            car: new_car,
            cdr: new_cdr,
            tag,
        });
    }
    expr
}

/// Decompose a language object into its element list exactly as GNU's
/// pairlist reading arranges — the head at position one, the argument
/// cars following in order.
pub fn language_elements(heap: &Heap, value: ValueId) -> Vec<ValueId> {
    let mut out = Vec::new();
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(value) {
        out.push(*car);
        let mut cursor = *cdr;
        for _ in 0..1000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, .. }) => {
                    out.push(*car);
                    cursor = *cdr;
                }
                _ => break,
            }
        }
    }
    out
}

/// Rebuild a language object from its element list exactly as the
/// decomposition inverts — the first element the head, the rest the
/// argument chain.
pub fn language_rebuild(heap: &mut Heap, elements: &[ValueId]) -> ValueId {
    if elements.is_empty() {
        return ValueId::NIL;
    }
    let mut chain = ValueId::NIL;
    for item in elements[1..].iter().rev() {
        chain = heap.alloc(RObject::Pairlist {
            car: *item,
            cdr: chain,
            tag: ValueId::NIL,
        });
    }
    heap.alloc(RObject::Language {
        car: elements[0],
        cdr: chain,
        tag: ValueId::NIL,
    })
}

/// The defaults refer to the function whose call is being inspected and to
/// its calling environment, where forwarded dots were originally supplied.
pub fn matchcall_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut slots = r_core::eval::match_fixed_arguments(
        heap,
        interner,
        args,
        r_core::eval::MATCH_CALL_FORMALS,
    )?;
    let roots = heap.eval.eval_roots.frame();
    for value in slots.iter_mut().flatten() {
        let evaluated = eval(heap, interner, *value, caller_env)?;
        *value = roots.protect(force_if_promise(heap, interner, evaluated)?);
    }
    let context = heap
        .eval
        .contexts
        .iter()
        .rev()
        // eval and stopifnot reuse the caller's frame for diagnostics.
        // Only a closure activation supplies the defaults for match.call.
        .find(|ctx| ctx.frame == caller_env && ctx.closure != ValueId::NIL)
        .copied();
    let definition = slots[0]
        .filter(|v| *v != ValueId::NIL)
        .or_else(|| context.map(|c| c.closure))
        .unwrap_or_else(|| {
            // At top level GNU sys.parent() is zero, so match.call
            // describes its own invocation, preserving the user's alias.
            if heap.packages.global_env_id == Some(caller_env) {
                heap.alloc(RObject::Primitive(MATCHCALL))
            } else {
                ValueId::NIL
            }
        });
    let call = slots[1]
        .or_else(|| context.map(|c| c.call))
        .unwrap_or(heap.eval.primitive_call);
    let expand = match slots[2] {
        Some(value) => coerce_logical_scalar(heap, value)?
            .ok_or(EvalError::TypeError("invalid 'expand.dots' argument"))?,
        None => true,
    };
    let env = slots[3]
        .or_else(|| context.map(|c| c.callenv))
        .unwrap_or(caller_env);
    r_core::eval::reconstruct_call(heap, interner, definition, call, expand, env)
}

pub(super) fn missing_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // An omitted default is missing in its own frame. A caller forwarding
    // that default supplies a promise, which may itself point to a missing
    // argument. Inspect the chain without forcing it.
    let raw = raw_args(heap, args);
    let [first] = raw.as_slice() else {
        return Err(EvalError::Condition(format!(
            "{} arguments passed to 'missing' which requires 1",
            raw.len()
        ))
        .into());
    };
    let sym = match heap.object(*first) {
        Some(RObject::Symbol { name, .. }) => *name,
        Some(RObject::String(values)) if values.len() == 1 => {
            if interner.string_text(values[0]).is_empty() {
                let call = r_core::apply::condition_call(heap, interner);
                r_core::eval::set_error_call(heap, interner, call);
                return Err(
                    EvalError::TypeError("attempt to use zero-length variable name").into(),
                );
            }
            interner.intern_native_symbol(values[0])
        }
        _ => return Err(EvalError::TypeError("invalid use of 'missing'").into()),
    };
    let dots = interner.intern_symbol("...");
    let lookup = if r_core::eval::parse_dotdot_index(interner.symbol_name(sym)).is_some() {
        dots
    } else {
        sym
    };
    if r_core::env::lookup_in_frame(heap, caller_env, lookup).is_none() {
        let call = r_core::apply::condition_call(heap, interner);
        r_core::eval::set_error_call(heap, interner, call);
        return Err(EvalError::Condition(r_core::diagnostic::checked_message(
            heap,
            [
                "'missing(",
                interner.symbol_name(lookup),
                ")' did not find an argument",
            ],
        )?)
        .into());
    }
    let mut missing = false;
    let mut frame = caller_env;
    let mut name = sym;
    let mut visited = std::collections::HashSet::new();
    while visited.insert((frame, name)) {
        let value = if let Some(index) =
            r_core::eval::parse_dotdot_index(interner.symbol_name(name))
                .and_then(|n| n.checked_sub(1))
        {
            let Some(binding) = r_core::env::lookup_in_frame(heap, frame, dots) else {
                break;
            };
            let first = pairlist_parts(heap, binding.value);
            std::iter::successors(first, |(_, tail, _)| pairlist_parts(heap, *tail))
                .nth(index)
                .map_or(ValueId::MISSING, |(argument, _, _)| argument)
        } else if let Some(binding) = r_core::env::lookup_in_frame(heap, frame, name) {
            if binding.omitted && (frame, name) == (caller_env, sym) {
                missing = true;
                break;
            }
            binding.value
        } else {
            break;
        };
        // GNU's R_MissingArg lattice exactly — the empty-name
        // symbol itself counting as missing wherever it lands,
        // directly or inside an already-forced promise, exactly
        // as methods::elNamed surfacing formals without defaults.
        let value_is_missing = |value: ValueId| {
            if value == ValueId::MISSING {
                return true;
            }
            if matches!(heap.object(value), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty())
            {
                return true;
            }
            if let Some(RObject::Promise { value: pval, .. }) = heap.object(value)
                && *pval != ValueId::UNBOUND
            {
                return *pval == ValueId::MISSING
                    || matches!(heap.object(*pval), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty());
            }
            false
        };
        if value_is_missing(value) {
            missing = true;
            break;
        }
        let Some(RObject::Promise { expr, env, value }) = heap.object(value) else {
            break;
        };
        if *value != ValueId::UNBOUND {
            break;
        }
        let Some(RObject::Symbol { name: next, .. }) = heap.object(*expr) else {
            break;
        };
        frame = *env;
        name = *next;
    }
    // GNU's missing(...) lattice exactly — TRUE exactly when
    // the frame's dots pairlist carries no arguments.
    if sym == dots {
        // GNU's missing(...) exactly — the dots cells empty
        // exactly as the frame arrangement arranges.
        missing = match r_core::eval::dots_cells(heap, interner, caller_env) {
            Some(cells) => cells.is_empty(),
            None => true,
        };
    }
    Ok(heap.alloc(RObject::Logical(vec![missing as i32])))
}

pub(super) fn withvisible_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // withVisible captures the evaluation's own visibility into a
    // two-element named list exactly as GNU.
    let raw = raw_args(heap, args);
    let expr = match raw.first() {
        Some(e) => *e,
        None => {
            return Err(EvalError::TypeError("withVisible requires an expression").into());
        }
    };
    let value = eval(heap, interner, expr, caller_env)?;
    let visible = heap.eval.visible;
    let visible_flag = heap.alloc(RObject::Logical(vec![visible as i32]));
    let result = heap.alloc(RObject::List(vec![value, visible_flag]));
    let names_obj = heap.alloc(RObject::String(vec![
        interner.intern_string("value"),
        interner.intern_string("visible"),
    ]));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

/// GNU's .Internal(Recall(...)) lattice. The public Recall closure's own
/// activation supplies the replacement argument promises; the closure
/// activation immediately beneath it is the recursive target.
pub(super) fn recall_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
) -> EvalResult {
    let recall_error = || {
        RSignal::Error(EvalError::Condition(
            "'Recall' called from outside a closure".to_string(),
        ))
    };
    let Some(recall_idx) = heap
        .eval
        .contexts
        .iter()
        .rposition(|ctx| ctx.frame == caller_env)
    else {
        return Err(recall_error());
    };
    let recall_ctx = heap.eval.contexts[recall_idx];
    let Some(&target_ctx) = heap.eval.contexts[..recall_idx]
        .iter()
        .rev()
        .find(|ctx| ctx.frame == recall_ctx.callenv)
    else {
        return Err(recall_error());
    };
    let Some(RObject::Closure { formals, body, env }) = heap.object(target_ctx.closure).cloned()
    else {
        return Err(recall_error());
    };
    r_core::eval::apply_closure_with_bindings(
        heap,
        interner,
        formals,
        body,
        env,
        recall_ctx.supplied,
        target_ctx.callenv,
        target_ctx.call,
        target_ctx.closure,
        Some(target_ctx.callenv),
        &[],
    )
}

/// GNU Exec(expr, envir) without a tail-call jump target: evaluate the
/// call expression in the requested environment exactly as the non-jump
/// fallback in do_tailcall arranges.
pub(super) fn exec_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let matched = eval_matched_args(heap, interner, args, caller_env, &["expr", "envir"])?;
    let mut expr = matched[0]
        .filter(|v| *v != ValueId::MISSING)
        .ok_or(EvalError::TypeError(
            "argument \"expr\" is missing, with no default",
        ))?;
    if let Some(RObject::Expression(items)) = heap.object(expr)
        && items.len() == 1
    {
        expr = items[0];
    }
    if !matches!(heap.object(expr), Some(RObject::Language { .. })) {
        return Err(EvalError::TypeError("\"expr\" must be a call expression").into());
    }
    let env = matched[1].unwrap_or(caller_env);
    if !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("invalid 'envir' argument").into());
    }
    eval(heap, interner, expr, env)
}

/// GNU Tailcall(FUN, ...): jump out of the target closure frame (bypassing
/// intermediate expressions and `.Internal(eval())` frames), forward symbol
/// promises / missing arguments from `caller_env`, and run `FUN` with the
/// target closure's `callenv` as its `parent.frame()`.
pub(super) fn tailcall_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let Some((fun, tail, _)) = pairlist_parts(heap, args) else {
        return Err(EvalError::TypeError("argument \"FUN\" is missing, with no default").into());
    };
    if fun == ValueId::MISSING {
        return Err(EvalError::TypeError("argument \"FUN\" is missing, with no default").into());
    }
    let target_ctx = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == caller_env && ctx.closure != ValueId::NIL)
        .map(|ctx| (ctx.frame, ctx.callenv));
    let call = heap.alloc(RObject::Language {
        car: fun,
        cdr: tail,
        tag: ValueId::NIL,
    });
    let fun_val = eval(heap, interner, fun, caller_env)?;
    let fun_val = force_if_promise(heap, interner, fun_val)?;
    let value = if let (Some((_, target_callenv)), Some(RObject::Closure { formals, body, env })) =
        (target_ctx, heap.object(fun_val).cloned())
    {
        // Build argument pairlist forwarding promises and missing-arg markers
        // from `caller_env` so `substitute()` and default arguments work as in GNU R.
        let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
        let mut cursor = tail;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            let forwarded = if car == ValueId::MISSING {
                ValueId::MISSING
            } else if let Some(RObject::Symbol { name, .. }) = heap.object(car) {
                let sym = *name;
                if sym == interner.intern_symbol("...") {
                    if let Some(dot_cells) = r_core::eval::dots_cells(heap, interner, caller_env) {
                        for (dcar, dtag) in dot_cells {
                            cells.push((dcar, dtag));
                        }
                    }
                    cursor = cdr;
                    continue;
                }
                match r_core::env::lookup_in_frame(heap, caller_env, sym) {
                    Some(binding) if binding.value == ValueId::MISSING => ValueId::MISSING,
                    Some(binding)
                        if matches!(heap.object(binding.value), Some(RObject::Promise { .. })) =>
                    {
                        binding.value
                    }
                    _ => heap.alloc(RObject::Promise {
                        expr: car,
                        env: caller_env,
                        value: ValueId::UNBOUND,
                    }),
                }
            } else {
                heap.alloc(RObject::Promise {
                    expr: car,
                    env: caller_env,
                    value: ValueId::UNBOUND,
                })
            };
            cells.push((forwarded, tag));
            cursor = cdr;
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
        roots.protect(fun_val);
        roots.protect(call_args);
        roots.protect(call);
        r_core::eval::apply_closure_dispatched(
            heap,
            interner,
            formals,
            body,
            env,
            call_args,
            target_callenv,
            fun_val,
            call,
        )?
    } else {
        eval(heap, interner, call, caller_env)?
    };
    if let Some((target_frame, _)) = target_ctx {
        return Err(RSignal::Tailcall(value, target_frame));
    }
    Ok(value)
}

/// GNU serialize.c::do_lazyLoadDBfetch. Force each argument once
/// without materializing a potentially huge compact key or compression flag.
pub(super) fn lazyloaddbfetch_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    let mut values = [ValueId::NIL; 4];
    let mut cursor = args;
    for (i, slot) in values.iter_mut().enumerate() {
        let (expr, next, _) =
            pairlist_parts(heap, cursor).ok_or(EvalError::TypeError("wrong argument count"))?;
        if expr == ValueId::MISSING {
            return Err(EvalError::Condition(format!("argument {} is empty", i + 1)).into());
        }
        *slot = roots.protect(force_arg(heap, interner, expr, caller_env)?);
        cursor = next;
    }
    if cursor != ValueId::NIL {
        return Err(EvalError::TypeError("wrong argument count").into());
    }
    let [key, file, flag, hook] = values;
    let compressed = match heap.object(flag) {
        Some(RObject::String(v)) => v
            .first()
            .and_then(|id| interner.string_text(*id).trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .map_or(1, |v| v as i32),
        Some(RObject::Raw(v)) => v.first().copied().map_or(1, i32::from),
        Some(RObject::Complex(v)) => v
            .first()
            .filter(|z| z.r.is_finite())
            .map_or(1, |z| z.r as i32),
        Some(obj @ RObject::Altrep(_)) => r_core::altrep::int_elt(obj, 0)
            .or_else(|| {
                r_core::altrep::real_elt(obj, 0)
                    .filter(|v| v.is_finite())
                    .map(|v| v as i32)
            })
            .unwrap_or(1),
        _ => first_as_integer(heap, flag),
    };
    let mode = match compressed {
        0 | 2 | 3 => compressed,
        _ => 1,
    };
    let Some(RObject::String(paths)) = heap.object(file) else {
        return Err(EvalError::TypeError("not a proper file name").into());
    };
    let path = paths
        .first()
        .ok_or(EvalError::TypeError("not a proper file name"))?;
    let path = interner.utf8_text(*path);
    let path = if path == "\0NA" { "NA" } else { path.as_ref() };
    let _name = heap.reserve_diagnostic(path.len())?;
    let path = path.to_owned();
    let bad_key = EvalError::TypeError("bad offset/length argument");
    if types::type_name(heap, key) != "integer" {
        return Err(bad_key.into());
    }
    let key = heap.object(key).ok_or_else(|| bad_key.clone())?;
    if r_core::altrep::vector_len(key) != Some(2) {
        return Err(bad_key.into());
    }
    let offset = r_core::altrep::int_elt(key, 0).ok_or_else(|| bad_key.clone())?;
    let length = r_core::altrep::int_elt(key, 1).ok_or_else(|| bad_key.clone())?;
    let length = u32::try_from(length)
        .map_err(|_| EvalError::TypeError("negative length vectors are not allowed"))?;
    let offset = u32::try_from(offset).map_err(|_| bad_key)?;
    crate::lazyload::fetch_record(
        heap,
        interner,
        &path,
        (offset, length),
        mode,
        hook,
        caller_env,
    )
}

pub(super) fn as_call_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch_or_eval_probe(heap, interner, "as.call", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let value = eval_args(heap, interner, probe.promised_args, caller_env, 1)?[0];
    let (head, tail) = match heap.object(value) {
        Some(RObject::Language { .. }) => return Ok(value),
        Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
        Some(RObject::List(items) | RObject::Expression(items)) => {
            if items.is_empty() {
                return Err(EvalError::TypeError("invalid length 0 argument").into());
            }
            let chain = named_vector_to_pairlist(heap, interner, value, items.clone());
            r_core::prim::pairlist_car_cdr(heap, chain)
                .ok_or(EvalError::TypeError("invalid argument list"))?
        }
        Some(RObject::String(_)) => {
            return Err(EvalError::TypeError(
                "as.call(<character>) not feasible; consider str2lang(<char.>)",
            )
            .into());
        }
        _ => return Err(EvalError::TypeError("invalid argument list").into()),
    };
    Ok(heap.alloc(RObject::Language {
        car: head,
        cdr: tail,
        tag: ValueId::NIL,
    }))
}

pub(super) fn call_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Call construction exactly as GNU — the name heads the call,
    // remaining arguments carrying their tags unevaluated.
    let parts = raw_args(heap, args);
    if parts.is_empty() {
        return Err(EvalError::TypeError("call requires a name").into());
    }
    let head_value = eval(heap, interner, parts[0], caller_env)?;
    let head_value = force_if_promise(heap, interner, head_value)?;
    let head_text = string_operand(heap, interner, head_value).unwrap_or_default();
    let head_sym = interner.intern_symbol(&head_text);
    let head = heap.alloc(RObject::Symbol {
        name: head_sym,
        value: ValueId::NIL,
        internal: ValueId::NIL,
    });
    // GNU's evaluation lattice exactly — every trailing argument
    // evaluating before insertion, the constructed call carrying
    // the values exactly as call() arranges.
    let mut chain = ValueId::NIL;
    let mut tail_nodes: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = match heap.object(args) {
        Some(RObject::Pairlist { cdr, .. }) => *cdr,
        _ => ValueId::NIL,
    };
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        tail_nodes.push((forced, tag));
        cursor = next;
    }
    for (car, tag) in tail_nodes.iter().rev() {
        chain = heap.alloc(RObject::Pairlist {
            car: *car,
            cdr: chain,
            tag: *tag,
        });
    }
    Ok(heap.alloc(RObject::Language {
        car: head,
        cdr: chain,
        tag: ValueId::NIL,
    }))
}

pub(super) fn dots_length_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // An empty dots binding is valid. No binding at all is a context
    // error, with ...elt reporting the requested index after coercion.
    let cells = r_core::eval::dots_cells(heap, interner, caller_env);
    if cells.is_none() && id != DOTS_ELT {
        return Err(EvalError::TypeError(
            "incorrect context: the current call has no '...' to look in",
        )
        .into());
    }
    let cells = cells.unwrap_or_default();
    match id {
        DOTS_LENGTH => Ok(heap.alloc(RObject::Integer(vec![cells.len() as i32]))),
        DOTS_NAMES => {
            let mut any_named = false;
            let names: Vec<_> = cells
                .iter()
                .map(|(_, tag)| match heap.object(*tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        let sym = interner.symbol_name(*name).to_string();
                        if !sym.is_empty() {
                            any_named = true;
                        }
                        interner.intern_string(&sym)
                    }
                    _ => interner.intern_string(""),
                })
                .collect();
            if !any_named {
                return Ok(ValueId::NIL);
            }
            Ok(heap.alloc(RObject::String(names)))
        }
        _ => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let raw_idx = first_real(heap, operands[0]).map_err(RSignal::from)?;
            if !raw_idx.is_finite() {
                return Err(
                    EvalError::Condition("indexing '...' with invalid index".to_string()).into(),
                );
            }
            let idx = raw_idx.trunc() as i64;
            if idx <= 0 {
                return Err(EvalError::Condition(format!(
                    "indexing '...' with non-positive index {idx}"
                ))
                .into());
            }
            let Some(dot_cells) = r_core::eval::dots_cells_in(heap, interner, caller_env, true)
            else {
                return Err(EvalError::Condition(format!(
                    "..{idx} used in an incorrect context, no ... to look in"
                ))
                .into());
            };
            let index = idx as usize;
            let Some(&(cell, _)) = dot_cells.get(index - 1) else {
                return Err(EvalError::Condition(format!(
                    "the ... list contains fewer than {index} element{}",
                    if index == 1 { "" } else { "s" }
                ))
                .into());
            };
            // The index expression does not control visibility. A fresh
            // promise may change it, while a cached value is visible.
            heap.eval.visible = true;
            if cell == ValueId::MISSING {
                return Err(EvalError::MissingArgument(format!("..{index}")).into());
            }
            force_if_promise(heap, interner, cell)
        }
    }
}

/// Unwrap nested promise chains (e.g. from `...` forwarding) to the innermost
/// promise, returning `(innermost_expr, innermost_env, any_forced)`.
fn unwrap_promise_chain(heap: &Heap, mut cur: ValueId) -> Option<(ValueId, ValueId, bool)> {
    let mut any_forced = false;
    let mut last_expr = ValueId::NIL;
    let mut last_env = ValueId::NIL;
    let mut is_promise = false;
    for _ in 0..1000 {
        match heap.object(cur) {
            Some(RObject::Promise { expr, env, value }) => {
                is_promise = true;
                if *value != ValueId::UNBOUND {
                    any_forced = true;
                }
                last_expr = *expr;
                last_env = *env;
                if matches!(heap.object(*expr), Some(RObject::Promise { .. })) {
                    cur = *expr;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    is_promise.then_some((last_expr, last_env, any_forced))
}

fn binding_introspection_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(r_core::intern::SymId, ValueId), RSignal> {
    let operands = eval_internal_args(heap, interner, args, caller_env)?;
    if operands.len() != 2 {
        return Err(EvalError::TypeError("wrong number of arguments").into());
    }
    let sym = match heap.object(operands[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        Some(RObject::String(v)) if !v.is_empty() => {
            let text = interner.string_text(v[0]).to_owned();
            interner.intern_symbol(&text)
        }
        _ => return Err(EvalError::TypeError("not a symbol").into()),
    };
    let env = operands[1];
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("not an environment").into());
    }
    Ok((sym, env))
}

fn dot_introspection_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(usize, ValueId, bool), RSignal> {
    let operands = eval_internal_args(heap, interner, args, caller_env)?;
    if operands.len() != 3 {
        return Err(EvalError::TypeError("wrong number of arguments").into());
    }
    let raw_idx = first_real(heap, operands[0]).map_err(RSignal::from)?;
    if !raw_idx.is_finite() {
        return Err(EvalError::Condition("indexing '...' with invalid index".to_string()).into());
    }
    let idx = raw_idx.trunc() as i64;
    if idx <= 0 {
        return Err(
            EvalError::Condition(format!("indexing '...' with non-positive index {idx}")).into(),
        );
    }
    let env = operands[1];
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("not an environment").into());
    }
    let inherits = first_as_integer(heap, operands[2]) != 0;
    Ok((idx as usize, env, inherits))
}

fn dots_env_inherits_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(ValueId, bool), RSignal> {
    let operands = eval_internal_args(heap, interner, args, caller_env)?;
    if operands.len() != 2 {
        return Err(EvalError::TypeError("wrong number of arguments").into());
    }
    let env = operands[0];
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("not an environment").into());
    }
    let inherits = first_as_integer(heap, operands[1]) != 0;
    Ok((env, inherits))
}

/// `.Internal(getBindingType(sym, env))` (R 4.6+).
pub(super) fn get_binding_type_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (sym, env) = binding_introspection_args(heap, interner, args, caller_env)?;
    let kind = match r_core::env::lookup_in_frame(heap, env, sym) {
        None => "unbound",
        Some(binding) if binding.active => "active",
        Some(binding) if binding.value == ValueId::MISSING => "missing",
        Some(binding) => match unwrap_promise_chain(heap, binding.value) {
            Some((expr, _, false)) if expr == ValueId::MISSING => "missing",
            Some((_, _, false)) => "delayed",
            Some((_, _, true)) => "forced",
            None => "value",
        },
    };
    let s = interner.intern_string(kind);
    Ok(heap.alloc(RObject::String(vec![s])))
}

/// `.Internal(delayedBindingExpression(sym, env))` (R 4.6+).
pub(super) fn delayed_binding_expr_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (sym, env) = binding_introspection_args(heap, interner, args, caller_env)?;
    let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) else {
        return Err(EvalError::TypeError("binding is not delayed").into());
    };
    if binding.active {
        return Err(EvalError::TypeError("binding is not delayed").into());
    }
    match unwrap_promise_chain(heap, binding.value) {
        Some((expr, _, false)) => Ok(expr),
        _ => Err(EvalError::TypeError("binding is not delayed").into()),
    }
}

/// `.Internal(delayedBindingEnvironment(sym, env))` (R 4.6+).
pub(super) fn delayed_binding_env_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (sym, env) = binding_introspection_args(heap, interner, args, caller_env)?;
    let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) else {
        return Err(EvalError::TypeError("binding is not delayed").into());
    };
    if binding.active {
        return Err(EvalError::TypeError("binding is not delayed").into());
    }
    match unwrap_promise_chain(heap, binding.value) {
        Some((_, penv, false)) => Ok(penv),
        _ => Err(EvalError::TypeError("binding is not delayed").into()),
    }
}

/// `.Internal(forcedBindingExpression(sym, env))` (R 4.6+).
pub(super) fn forced_binding_expr_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (sym, env) = binding_introspection_args(heap, interner, args, caller_env)?;
    let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) else {
        return Err(EvalError::TypeError("binding is not forced").into());
    };
    if binding.active {
        return Err(EvalError::TypeError("binding is not forced").into());
    }
    match unwrap_promise_chain(heap, binding.value) {
        Some((expr, _, true)) => Ok(expr),
        _ => Err(EvalError::TypeError("binding is not forced").into()),
    }
}

fn dot_cell_checked(
    heap: &Heap,
    interner: &mut SymbolInterner,
    index: usize,
    env: ValueId,
    inherits: bool,
) -> Result<ValueId, RSignal> {
    let Some(cells) = r_core::eval::dots_cells_in(heap, interner, env, inherits) else {
        return Err(EvalError::Condition(format!(
            "..{index} used in an incorrect context, no ... to look in"
        ))
        .into());
    };
    cells.get(index - 1).map(|&(car, _)| car).ok_or_else(|| {
        EvalError::Condition(format!(
            "the ... list contains fewer than {index} element{}",
            if index == 1 { "" } else { "s" }
        ))
        .into()
    })
}

/// `.Internal(getDotType(i, env, inherits))` (R 4.6+).
pub(super) fn get_dot_type_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (index, env, inherits) = dot_introspection_args(heap, interner, args, caller_env)?;
    let cell = dot_cell_checked(heap, interner, index, env, inherits)?;
    let kind = if cell == ValueId::MISSING {
        "missing"
    } else {
        match unwrap_promise_chain(heap, cell) {
            Some((expr, _, false)) if expr == ValueId::MISSING => "missing",
            Some((_, _, false)) => "delayed",
            Some((_, _, true)) => "forced",
            None => "value",
        }
    };
    let s = interner.intern_string(kind);
    Ok(heap.alloc(RObject::String(vec![s])))
}

/// `.Internal(dotDelayedExpression(i, env, inherits))` (R 4.6+).
pub(super) fn dot_delayed_expr_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (index, env, inherits) = dot_introspection_args(heap, interner, args, caller_env)?;
    let cell = dot_cell_checked(heap, interner, index, env, inherits)?;
    match unwrap_promise_chain(heap, cell) {
        Some((expr, _, false)) => Ok(expr),
        _ => Err(EvalError::TypeError("dot element is not delayed").into()),
    }
}

/// `.Internal(dotDelayedEnvironment(i, env, inherits))` (R 4.6+).
pub(super) fn dot_delayed_env_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (index, env, inherits) = dot_introspection_args(heap, interner, args, caller_env)?;
    let cell = dot_cell_checked(heap, interner, index, env, inherits)?;
    match unwrap_promise_chain(heap, cell) {
        Some((_, penv, false)) => Ok(penv),
        _ => Err(EvalError::TypeError("dot element is not delayed").into()),
    }
}

/// `.Internal(dotForcedExpression(i, env, inherits))` (R 4.6+).
pub(super) fn dot_forced_expr_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (index, env, inherits) = dot_introspection_args(heap, interner, args, caller_env)?;
    let cell = dot_cell_checked(heap, interner, index, env, inherits)?;
    match unwrap_promise_chain(heap, cell) {
        Some((expr, _, true)) => Ok(expr),
        _ => Err(EvalError::TypeError("dot element is not forced").into()),
    }
}

/// `.Internal(dotsExist(env, inherits))` (R 4.6+).
pub(super) fn dots_exist_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (env, inherits) = dots_env_inherits_args(heap, interner, args, caller_env)?;
    let exists = r_core::eval::dots_cells_in(heap, interner, env, inherits).is_some();
    Ok(heap.alloc(RObject::Logical(vec![i32::from(exists)])))
}

/// `.Internal(dotsLength(env, inherits))` (R 4.6+).
pub(super) fn dots_length_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (env, inherits) = dots_env_inherits_args(heap, interner, args, caller_env)?;
    let Some(cells) = r_core::eval::dots_cells_in(heap, interner, env, inherits) else {
        return Err(EvalError::TypeError(
            "incorrect context: the current call has no '...' to look in",
        )
        .into());
    };
    Ok(heap.alloc(RObject::Integer(vec![cells.len() as i32])))
}

/// `.Internal(dotsNames(env, inherits))` (R 4.6+).
pub(super) fn dots_names_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (env, inherits) = dots_env_inherits_args(heap, interner, args, caller_env)?;
    let Some(cells) = r_core::eval::dots_cells_in(heap, interner, env, inherits) else {
        return Err(EvalError::TypeError(
            "incorrect context: the current call has no '...' to look in",
        )
        .into());
    };
    let mut any_named = false;
    let names: Vec<_> = cells
        .iter()
        .map(|(_, tag)| match heap.object(*tag) {
            Some(RObject::Symbol { name, .. }) => {
                let sym = interner.symbol_name(*name).to_string();
                if !sym.is_empty() {
                    any_named = true;
                }
                interner.intern_string(&sym)
            }
            _ => interner.intern_string(""),
        })
        .collect();
    if !any_named {
        return Ok(ValueId::NIL);
    }
    Ok(heap.alloc(RObject::String(names)))
}

/// `.Internal(dotsElt(i, env, inherits))` (R 4.6+).
pub(super) fn dots_elt_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (index, env, inherits) = dot_introspection_args(heap, interner, args, caller_env)?;
    let cell = dot_cell_checked(heap, interner, index, env, inherits)?;
    heap.eval.visible = true;
    if cell == ValueId::MISSING {
        return Err(EvalError::MissingArgument(format!("..{index}")).into());
    }
    force_if_promise(heap, interner, cell)
}

pub(super) fn pairlist_ctor_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // pairlist(...) links its evaluated arguments into the chain,
    // argument tags riding exactly as GNU's dotted-pair shape.
    let mut nodes: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let vpre = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, vpre)?;
        nodes.push((v, tag));
        cursor = next;
    }
    let mut chain = ValueId::NIL;
    for (v, tag) in nodes.into_iter().rev() {
        chain = heap.alloc(RObject::Pairlist {
            car: v,
            cdr: chain,
            tag,
        });
    }
    Ok(chain)
}

pub(super) fn as_pairlist_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // List/vector-to-pairlist conversion — the names attribute becomes the
    // node tags exactly as GNU.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let obj = operands[0];
    as_pairlist_value(heap, interner, obj)
}

pub(super) fn as_pairlist_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
) -> EvalResult {
    if heap.is_dots(obj) {
        return Err(
            EvalError::TypeError("cannot coerce type '...' to vector of type 'pairlist'").into(),
        );
    }
    if obj == ValueId::NIL || matches!(heap.object(obj), Some(RObject::Nil)) {
        return Ok(ValueId::NIL);
    }
    if matches!(heap.object(obj), Some(RObject::Pairlist { .. })) {
        return Ok(obj);
    }
    if let Some(&RObject::Language { car, cdr, tag }) = heap.object(obj) {
        return Ok(heap.alloc(RObject::Pairlist { car, cdr, tag }));
    }
    let list = matches!(
        heap.object(obj),
        Some(RObject::List(_) | RObject::Expression(_))
    );
    let len = vector_length(heap, obj).unwrap_or(0);
    if heap.limits.node_cap.is_some_and(|cap| {
        len.saturating_mul(if list { 1 } else { 2 }) > cap.saturating_sub(heap.live_count())
    }) {
        return Err(EvalError::Condition("arena node limit exceeded".into()).into());
    }
    let items = match heap.object(obj) {
        Some(RObject::List(vals) | RObject::Expression(vals)) => {
            heap.check_allocation(len, size_of::<ValueId>())?;
            vals.clone()
        }
        Some(body) if r_core::altrep::vector_len(body).is_some() => {
            coercion::scalar_items(heap, obj, false)?
        }
        _ => return Err(EvalError::TypeError("as.pairlist requires a list").into()),
    };
    let chain = named_vector_to_pairlist(heap, interner, obj, items);
    if list && chain != ValueId::NIL {
        copy_shallow_attributes(heap, obj, chain);
        return copy_with_attrib(heap, interner, chain, "names", ValueId::NIL).map_err(Into::into);
    }
    Ok(chain)
}

fn named_vector_to_pairlist(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    items: Vec<ValueId>,
) -> ValueId {
    let names = get_attrib(heap, interner, value, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    let mut chain = ValueId::NIL;
    for (index, item) in items.iter().enumerate().rev() {
        let tag = names
            .get(index)
            .filter(|name| !name.is_empty())
            .map_or(ValueId::NIL, |name| {
                pairlist_tag_symbol(heap, interner, name)
            });
        chain = heap.alloc(RObject::Pairlist {
            car: *item,
            cdr: chain,
            tag,
        });
    }
    chain
}

pub(super) fn on_exit_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's exit-handler registration: the expression stays
    // UNEVALUATED until the enclosing frame exits. Plain on.exit
    // replaces; add=TRUE appends; after=FALSE prepends; a NULL
    // expression without add clears the handlers outright.
    let matched = r_core::prim::match_raw_args(heap, interner, args, &["expr", "add", "after"])?;
    let expr = matched[0].unwrap_or(ValueId::NIL);
    let add = if let Some(add_expr) = matched[1] {
        let v = eval(heap, interner, add_expr, caller_env)?;
        let v = force_if_promise(heap, interner, v)?;
        logical_scalar(heap, v)
    } else {
        false
    };
    let after = if let Some(after_expr) = matched[2] {
        let v = eval(heap, interner, after_expr, caller_env)?;
        let v = force_if_promise(heap, interner, v)?;
        logical_scalar(heap, v)
    } else {
        true
    };
    let is_null_expr = expr == ValueId::NIL || matches!(heap.object(expr), Some(RObject::Nil));
    let handlers = heap.eval.exit_handlers.entry(caller_env).or_default();
    if is_null_expr && !add {
        handlers.clear();
    } else if is_null_expr {
        // on.exit(NULL, add=TRUE) is a no-op exactly as GNU.
    } else if !add {
        handlers.clear();
        handlers.push(expr);
    } else if after {
        handlers.push(expr);
    } else {
        handlers.insert(0, expr);
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// A promise can be forced by a deeper helper. Only closure frames
/// through the environment evaluating the expression are visible to sys.*.
fn visible_contexts(heap: &Heap, caller_env: ValueId) -> Vec<r_core::heap::ContextFrame> {
    let mut contexts: Vec<_> = heap
        .eval
        .contexts
        .iter()
        .copied()
        .filter(|ctx| ctx.closure != ValueId::NIL)
        .collect();
    let depth = contexts
        .iter()
        .rposition(|ctx| ctx.frame == caller_env)
        .map(|i| i + 1)
        .unwrap_or_else(|| {
            if Some(caller_env) == heap.packages.global_env_id {
                0
            } else {
                contexts.len()
            }
        });
    contexts.truncate(depth);
    contexts
}

pub(super) fn sys_stack(heap: &mut Heap, wrapper: ValueId, frames: bool) -> ValueId {
    let caller = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == wrapper && ctx.closure != ValueId::NIL)
        .map_or(wrapper, |ctx| ctx.callenv);
    let mut stack = ValueId::NIL;
    for ctx in visible_contexts(heap, caller).into_iter().rev() {
        let entry = if frames { ctx.frame } else { ctx.call };
        if entry != ValueId::NIL {
            stack = heap.alloc(RObject::Pairlist {
                car: entry,
                cdr: stack,
                tag: ValueId::NIL,
            });
        }
    }
    stack
}

pub(super) fn sys_parents(heap: &mut Heap, wrapper: ValueId) -> ValueId {
    let caller = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == wrapper && ctx.closure != ValueId::NIL)
        .map_or(wrapper, |ctx| ctx.callenv);
    let contexts = visible_contexts(heap, caller);
    let mut parents = Vec::with_capacity(contexts.len());
    for (idx, ctx) in contexts.iter().enumerate() {
        let parent_pos = contexts[..idx]
            .iter()
            .rposition(|cand| cand.frame == ctx.callenv)
            .map_or(0, |j| (j + 1) as i32);
        parents.push(parent_pos);
    }
    heap.alloc(RObject::Integer(parents))
}

pub(super) fn sys_context_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let which = if let Some(expr) = raw_args(heap, args).first() {
        let value = eval(heap, interner, *expr, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let n = first_real(heap, value)?;
        if !n.is_finite() {
            return Err(EvalError::TypeError("invalid frame number").into());
        }
        n as i64
    } else {
        i64::from(id == SYS_PARENT)
    };
    let contexts = visible_contexts(heap, caller_env);
    let depth = contexts.len();
    if id == SYS_NFRAME {
        return Ok(heap.alloc(RObject::Integer(vec![depth as i32])));
    }
    if id == SYS_PARENT {
        let mut position = depth;
        for _ in 0..which {
            if position == 0 {
                break;
            }
            let parent = contexts[position - 1].callenv;
            position = contexts[..position - 1]
                .iter()
                .rposition(|ctx| ctx.frame == parent)
                .map_or(0, |i| i + 1);
        }
        return Ok(heap.alloc(RObject::Integer(vec![position as i32])));
    }
    let n = if which < 0 || (which == 0 && id != SYS_FRAME) {
        depth as i64 + which
    } else {
        which
    };
    if n < 0 || n > depth as i64 {
        return Err(EvalError::TypeError("not that many frames on the stack").into());
    }
    if n == 0 {
        return Ok(if id == SYS_FRAME {
            heap.packages.global_env_id.unwrap_or(caller_env)
        } else {
            ValueId::NIL
        });
    }
    let ctx = &contexts[n as usize - 1];
    Ok(match id {
        SYS_FRAME => ctx.frame,
        SYS_CALL => ctx.call,
        _ => ctx.closure,
    })
}

pub(super) fn parent_frame_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 1)?;
    let mut n = match operands.first() {
        None => 1,
        Some(&value) => {
            let integer = coerce_integer(heap, interner, value, caller_env)?;
            match heap.object(integer) {
                Some(RObject::Integer(values)) => values.first().copied().unwrap_or(0),
                _ => 0,
            }
        }
    };
    if n < 1 {
        return Err(EvalError::TypeError("invalid 'n' value").into());
    }
    // A promise may be forced inside a later function. Start at the environment
    // evaluating parent.frame(), then follow each activation's recorded caller.
    let mut env = caller_env;
    for frame in heap.eval.contexts.iter().rev() {
        // GNU's CTXT_FUNCTION discipline exactly — non-closure contexts
        // (eval's CCODE frame) carry no frame identity and never answer
        // the walk exactly as the oracle's callflag scan arranges.
        if frame.closure == ValueId::NIL {
            continue;
        }
        if frame.frame == env {
            env = frame.callenv;
            n -= 1;
            if n == 0 {
                return Ok(env);
            }
        }
    }
    Ok(heap.packages.global_env_id.unwrap_or(caller_env))
}

pub(super) fn cstack_info_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The public closure rejects unused arguments before evaluation. Direct
    // .Internal calls evaluate their arguments before the GNU arity check.
    if args != ValueId::NIL {
        let count = eval_internal_args(heap, interner, args, caller_env)?.len();
        let suffix = if count == 1 { "" } else { "s" };
        return Err(EvalError::Condition(format!(
            "{count} argument{suffix} passed to .Internal(Cstack_info) which requires 0"
        ))
        .into());
    }
    // A named integer vector exactly as GNU — not a list. rport measures
    // native evaluation consumption against the outermost statement's
    // watermark; that measured high-water mark, rather than a constant,
    // is what makes deeper recursive calls report larger current usage.
    let configured = heap
        .limits
        .eval_stack_budget
        .unwrap_or(r_core::eval::DEFAULT_EVAL_STACK_BUDGET);
    let size = match heap.limits.eval_stack_thread_remaining {
        0 => configured,
        remaining => {
            configured.min(remaining.saturating_sub(r_core::eval::EVAL_STACK_THREAD_MARGIN))
        }
    };
    let clamp = |value: usize| i32::try_from(value).unwrap_or(i32::MAX);
    let entries: [(&str, i32); 4] = [
        ("size", clamp(size)),
        ("current", clamp(heap.limits.eval_stack_high_water)),
        ("direction", 1),
        ("eval_depth", clamp(heap.limits.eval_depth)),
    ];
    let result = heap.alloc(RObject::Integer(entries.iter().map(|(_, v)| *v).collect()));
    let names: Vec<_> = entries
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(super) fn forceandcall_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_forceAndCall: the call `FUN(...)` evaluates exactly as an
    // ordinary call in the caller frame — the trailing arguments keep
    // their tags, `...` expands through the standard matching lattice,
    // and the callee receives promises (strict forcing of the first `n`
    // follows from the callee's own evaluation).
    let raw = raw_args(heap, args);
    if raw.len() < 2 {
        return Err(EvalError::TypeError("forceAndCall requires arguments").into());
    }
    let mut call_args = args;
    for _ in 0..2 {
        call_args = match heap.object(call_args) {
            Some(RObject::Pairlist { cdr, .. }) => *cdr,
            _ => ValueId::NIL,
        };
    }
    let fun = eval(heap, interner, raw[1], caller_env)?;
    let fun = force_if_promise(heap, interner, fun)?;
    if !matches!(
        heap.object(fun),
        Some(RObject::Closure { .. } | RObject::Primitive(_))
    ) {
        return Err(EvalError::TypeError(r_core::diagnostic::NOT_CALLABLE).into());
    }
    // The call head keeps the caller's FUN expression when it is a symbol
    // naming this very function (so sys.call() answers `FUN(...)` as GNU
    // does); any other head carries the evaluated function itself.
    let head = match heap.object(raw[1]) {
        Some(RObject::Symbol { .. }) => raw[1],
        _ => fun,
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(fun);
    let call = heap.alloc(RObject::Language {
        car: head,
        cdr: call_args,
        tag: ValueId::NIL,
    });
    roots.protect(call);
    eval(heap, interner, call, caller_env)
}

pub(super) fn do_call_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_docall exactly — do.call(what, args, envir)
    // positional: what a function object or a length-one string,
    // args a list or NULL, envir an environment. The internal
    // constructs the call object verbatim — the string installing
    // to a symbol, the elements embedding as the arguments with
    // the names riding as tags — and evaluates the construction
    // in envir exactly as GNU's eval(call, envir) arranges, so
    // symbol and language elements resolve there exactly as they
    // do for GNU.
    // Function, list and environment evaluation can hold unrooted
    // intermediate objects. Only the fully assembled call is transparent.
    let construction = heap.enter_opaque_primitive();
    let raw = raw_args(heap, args);
    if raw.len() < 2 {
        return Err(EvalError::Condition(
            "'what' must be a function or character string".to_string(),
        )
        .into());
    }
    let fun_evaled = eval(heap, interner, raw[0], caller_env)?;
    let fun = force_if_promise(heap, interner, fun_evaled)?;
    let is_fun = matches!(
        heap.object(fun),
        Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
    );
    let fun_name: Option<String> = match heap.object(fun) {
        Some(RObject::String(vals)) if vals.len() == 1 => {
            Some(interner.string_text(vals[0]).to_string())
        }
        _ => None,
    };
    if !is_fun && fun_name.is_none() {
        return Err(EvalError::Condition(
            "'what' must be a function or character string".to_string(),
        )
        .into());
    }
    let list_evaled = eval(heap, interner, raw[1], caller_env)?;
    let list_val = force_if_promise(heap, interner, list_evaled)?;
    let items: Vec<ValueId> = match heap.object(list_val) {
        Some(RObject::List(items)) => items.clone(),
        _ if list_val == ValueId::NIL => Vec::new(),
        _ => {
            return Err(EvalError::Condition("'args' must be a list".to_string()).into());
        }
    };
    let envir_v = match raw.get(2) {
        Some(expr) => {
            let v = eval(heap, interner, *expr, caller_env)?;
            force_if_promise(heap, interner, v)?
        }
        // Legacy two-position direct calls answer the calling
        // frame exactly as the pre-conversion arrangement did.
        None => caller_env,
    };
    if !matches!(heap.object(envir_v), Some(RObject::Environment { .. })) {
        return Err(EvalError::Condition("'envir' must be an environment".to_string()).into());
    }
    let head = match (&fun_name, is_fun) {
        (Some(name), false) => {
            if name == ".Internal" {
                return Err(EvalError::Condition("illegal usage".to_string()).into());
            }
            let sym = interner.intern_symbol(name);
            heap.alloc(RObject::Symbol {
                name: sym,
                value: ValueId::NIL,
                internal: ValueId::NIL,
            })
        }
        _ => fun,
    };
    let tags: Vec<String> = match get_attrib(heap, interner, list_val, "names") {
        Some(id) => string_vec(heap, interner, id),
        None => Vec::new(),
    };
    let mut arg_node = ValueId::NIL;
    for (i, item) in items.iter().enumerate().rev() {
        let tag = match tags.get(i) {
            Some(s) if !s.is_empty() && s != "\0NA" => {
                let sym = interner.intern_symbol(s);
                heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                })
            }
            _ => ValueId::NIL,
        };
        // A missing argument stored in a list is represented by the empty
        // symbol. Convert it back before matching formals and building promises.
        let car = if super::subset::is_missing_arg(heap, interner, *item) {
            ValueId::MISSING
        } else {
            *item
        };
        arg_node = heap.alloc(RObject::Pairlist {
            car,
            cdr: arg_node,
            tag,
        });
    }
    let call_obj = heap.alloc(RObject::Language {
        car: head,
        cdr: arg_node,
        tag: ValueId::NIL,
    });
    // eval roots both handles before entering user code. Any opaque
    // activation outside do.call retains its own guard.
    drop(construction);
    eval(heap, interner, call_obj, envir_v)
}

pub(super) fn quote_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
) -> EvalResult {
    // The argument returns unevaluated exactly as GNU — quote is
    // the fundamental capture primitive, and its arity discipline
    // counts empty arguments exactly as the oracle pins.
    let count = raw_args(heap, args).len();
    if count != 1 {
        return Err(EvalError::Condition(format!(
            "{count} arguments passed to 'quote' which requires 1"
        ))
        .into());
    }
    match heap.object(args) {
        Some(RObject::Pairlist { car, tag, .. }) => {
            // A supplied name must match the sole formal exactly as
            // GNU's hand-rolled matching in quote.
            if *tag != ValueId::NIL
                && let Some(RObject::Symbol { name, .. }) = heap.object(*tag)
            {
                let tag_name = interner.symbol_name(*name).to_string();
                if tag_name != "expr" {
                    return Err(EvalError::Condition(format!(
                        "supplied argument name '{tag_name}' does not match 'expr'"
                    ))
                    .into());
                }
            }
            Ok(*car)
        }
        _ => Ok(ValueId::NIL),
    }
}

pub(super) fn tilde_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_tilde first asks whether the call being evaluated is
    // already an object.  Terms objects are formula-shaped calls carrying
    // class, predvars, and dataClasses attributes; re-evaluating one while
    // model.frame.lm reconstructs a call must duplicate that object as-is,
    // not manufacture a fresh bare formula and drop the prediction lattice.
    let primitive_call = heap.eval.primitive_call;
    let is_tilde_call = match heap.object(primitive_call) {
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "~",
            _ => false,
        },
        _ => false,
    };
    if is_tilde_call && get_attrib(heap, interner, primitive_call, "class").is_some() {
        let (body, attrib, flags) = match heap.get(primitive_call) {
            Some(slot) => (slot.body.clone(), slot.attrib, slot.flags),
            None => return Err(EvalError::UnsupportedForm("dangling formula call").into()),
        };
        let duplicate = heap.alloc(body);
        if let Some(slot) = heap.get_mut(duplicate) {
            slot.attrib = attrib;
            slot.flags = flags;
        }
        return Ok(duplicate);
    }

    // The formula constructor captures both sides unevaluated as a
    // language object, stamped with the formula class and the
    // calling environment exactly as GNU's ~ evaluation.
    let tilde_sym = heap.alloc(RObject::Symbol {
        name: interner.intern_symbol("~"),
        value: ValueId::UNBOUND,
        internal: ValueId::UNBOUND,
    });
    let call = heap.alloc(RObject::Language {
        car: tilde_sym,
        cdr: args,
        tag: ValueId::NIL,
    });
    let class = heap.alloc(RObject::String(vec![interner.intern_string("formula")]));
    let env_val = caller_env;
    let with_class =
        copy_with_attrib(heap, interner, call, "class", class).map_err(RSignal::from)?;
    copy_with_attrib(heap, interner, with_class, ".Environment", env_val).map_err(RSignal::from)
}

pub(super) fn expression_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
) -> EvalResult {
    // The argument expressions capture unevaluated exactly as GNU's
    // expression vector constructor; argument tags attach as the
    // names attribute.
    let raw = raw_args(heap, args);
    let mut tags: Vec<String> = Vec::new();
    let mut any_tag = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let _ = car;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                let text = interner.symbol_name(*name).to_string();
                if !text.is_empty() {
                    any_tag = true;
                }
                tags.push(text);
            }
            _ => tags.push(String::new()),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let result = heap.alloc(RObject::Expression(raw));
    if any_tag {
        let interned: Vec<_> = tags.iter().map(|n| interner.intern_string(n)).collect();
        let names_obj = heap.alloc(RObject::String(interned));
        return copy_with_attrib(heap, interner, result, "names", names_obj).map_err(Into::into);
    }
    Ok(result)
}

pub(super) fn eval_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // eval of an expression vector evaluates every element in
    // order and yields the last value exactly as GNU; a bare
    // language object evaluates directly. The envir argument is
    // load-bearing exactly as GNU — eval(quote(x), e) evaluates
    // inside e, which is the entire machinery of the report and
    // capture idioms; without it the explicit environment was
    // silently ignored and evaluation happened in the caller's
    // frame instead.
    let operands = eval_args_up_to(heap, interner, args, caller_env, 3)?;
    if operands.is_empty() {
        return Err(EvalError::TypeError("eval requires an expression").into());
    }
    let eval_env = r_core::apply::eval_environment(heap, interner, &operands, caller_env)?;
    match heap.object(operands[0]) {
        Some(RObject::Bytecode(_)) => {
            r_core::eval::jit::eval_bytecode(heap, interner, operands[0], eval_env)
        }
        Some(RObject::Expression(items)) => {
            let items = items.clone();
            let mut last = ValueId::NIL;
            for item in items {
                last = r_core::eval::eval(heap, interner, item, eval_env)?;
            }
            Ok(last)
        }
        _ => r_core::eval::eval(heap, interner, operands[0], eval_env),
    }
}

/// GNU's `.Internal(args(name))`: closures answer an argument display
/// shell with the same formals, a NULL body, and R_GlobalEnv as the
/// environment. Primitive functions first consult base's `.ArgsEnv` and
/// then `.GenericArgsEnv` prototype tables exactly as do_args does.
pub(super) fn args_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut operands = eval_args(heap, interner, args, caller_env, 1)?;
    if let Some(RObject::String(values)) = heap.object(operands[0])
        && values.len() == 1
    {
        let name = interner.string_text(values[0]).to_string();
        let sym = interner.intern_symbol(&name);
        let mut cursor = caller_env;
        let mut found = None;
        for _ in 0..r_core::env::MAX_CHAIN_DEPTH {
            if cursor == ValueId::EMPTY_ENV || cursor.is_sentinel() {
                break;
            }
            if let Some(binding) = r_core::env::lookup_in_frame(heap, cursor, sym) {
                let value = force_if_promise(heap, interner, binding.value)?;
                if matches!(
                    heap.object(value),
                    Some(RObject::Closure { .. } | RObject::Primitive(_))
                ) {
                    found = Some(value);
                    break;
                }
            }
            let Some(parent) = r_core::env::enclosure_of(heap, cursor) else {
                break;
            };
            cursor = parent;
        }
        let Some(value) = found else {
            return Err(EvalError::Condition(format!("could not find function \"{name}\"")).into());
        };
        operands[0] = value;
    }

    let global_env = heap.packages.global_env_id.unwrap_or(caller_env);
    match heap.object(operands[0]) {
        Some(RObject::Closure { formals, .. }) => Ok(heap.alloc(RObject::Closure {
            formals: *formals,
            body: ValueId::NIL,
            env: global_env,
        })),
        Some(RObject::Primitive(id)) => {
            let primitive_name = crate::primitives::primitive_names()
                .iter()
                .copied()
                .find(|name| primitive_id_for_name(name) == Some(*id));
            let Some(primitive_name) = primitive_name else {
                return Ok(ValueId::NIL);
            };
            let Some(base) = heap.packages.base_env_id else {
                return Ok(ValueId::NIL);
            };
            let primitive_sym = interner.intern_symbol(primitive_name);
            for table_name in [".ArgsEnv", ".GenericArgsEnv"] {
                let table_sym = interner.intern_symbol(table_name);
                let Some(table_binding) = r_core::env::lookup_in_frame(heap, base, table_sym)
                else {
                    continue;
                };
                let table = force_if_promise(heap, interner, table_binding.value)?;
                let Some(prototype) = r_core::env::lookup_in_frame(heap, table, primitive_sym)
                else {
                    continue;
                };
                if let Some(RObject::Closure { formals, .. }) = heap.object(prototype.value) {
                    let formals = *formals;
                    return Ok(heap.alloc(RObject::Closure {
                        formals,
                        body: ValueId::NIL,
                        env: global_env,
                    }));
                }
            }
            Ok(ValueId::NIL)
        }
        _ => Ok(ValueId::NIL),
    }
}

fn resolve_fun_by_name(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    start_env: ValueId,
) -> EvalResult {
    let sym = interner.intern_symbol(name);
    let mut env = start_env;
    for _ in 0..10_000 {
        if env == ValueId::NIL || env == ValueId::EMPTY_ENV {
            break;
        }
        if let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) {
            let value = read_binding(heap, interner, binding, env)?;
            if matches!(
                heap.object(value),
                Some(RObject::Closure { .. } | RObject::Primitive(_))
            ) {
                return Ok(value);
            }
        }
        match heap.object(env) {
            Some(RObject::Environment { enclos, .. }) => env = *enclos,
            _ => break,
        }
    }
    Err(EvalError::Condition(format!("object '{name}' of mode 'function' was not found")).into())
}

fn caller_enclosing_closure(heap: &Heap, caller_env: ValueId) -> ValueId {
    heap.eval
        .contexts
        .iter()
        .rev()
        // Transparent primitive contexts (notably eval forcing its first
        // argument) reuse the caller frame but have no enclosing closure.
        .find(|ctx| {
            ctx.frame == caller_env
                && matches!(heap.object(ctx.closure), Some(RObject::Closure { .. }))
        })
        .map(|ctx| ctx.closure)
        .unwrap_or(ValueId::NIL)
}

pub(super) fn body_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let matched = eval_matched_args(heap, interner, args, caller_env, &["fun"])?;
    let mut fun = matched[0].unwrap_or_else(|| caller_enclosing_closure(heap, caller_env));
    if let Some(name) = string_operand(heap, interner, fun) {
        fun = resolve_fun_by_name(heap, interner, &name, caller_env)?;
    }
    match heap.object(fun) {
        Some(RObject::Closure { body, .. }) => Ok(*body),
        Some(RObject::Primitive(_)) => Ok(ValueId::NIL),
        _ => {
            signal_warning(heap, interner, "argument is not a function", caller_env)?;
            Ok(ValueId::NIL)
        }
    }
}

pub(super) fn formals_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's formals(fun = sys.function(sys.parent()), envir = parent.frame()):
    // string `fun` resolves via `get(fun, mode = "function", envir = envir)`;
    // closures return their formals pairlist; primitives silently return NULL;
    // any other non-function warns "argument is not a function" and returns NULL.
    let matched = eval_matched_args(heap, interner, args, caller_env, &["fun", "envir"])?;
    let envir = matched[1].unwrap_or(caller_env);
    let mut fun = matched[0].unwrap_or_else(|| caller_enclosing_closure(heap, caller_env));
    if let Some(name) = string_operand(heap, interner, fun) {
        fun = resolve_fun_by_name(heap, interner, &name, envir)?;
    }
    match heap.object(fun) {
        Some(RObject::Closure { formals, .. }) => {
            let formals = *formals;
            if formals == ValueId::NIL {
                return Ok(ValueId::NIL);
            }
            // GNU surfaces a missing default as the empty symbol in the
            // formals pairlist. rport's closure spine carries the internal
            // MISSING sentinel for lazy missingness accounting, so copy the
            // spine and materialize those cells exactly as GNU's public
            // formals object does.
            let mut cells = Vec::new();
            let mut cursor = formals;
            for _ in 0..100_000 {
                let Some((raw_car, raw_cdr, raw_tag)) =
                    heap.object(cursor).and_then(|object| match object {
                        RObject::Pairlist { car, cdr, tag } => Some((*car, *cdr, *tag)),
                        _ => None,
                    })
                else {
                    break;
                };
                let car = if raw_car == ValueId::MISSING {
                    let empty = interner.intern_symbol("");
                    heap.alloc(RObject::Symbol {
                        name: empty,
                        value: ValueId::NIL,
                        internal: ValueId::NIL,
                    })
                } else {
                    raw_car
                };
                cells.push((car, raw_tag));
                if raw_cdr == ValueId::NIL {
                    break;
                }
                cursor = raw_cdr;
            }
            let mut out = ValueId::NIL;
            for (car, tag) in cells.iter().rev() {
                out = heap.alloc(RObject::Pairlist {
                    car: *car,
                    cdr: out,
                    tag: *tag,
                });
            }
            Ok(out)
        }
        Some(RObject::Primitive(_)) => Ok(ValueId::NIL),
        _ => {
            signal_warning(heap, interner, "argument is not a function", caller_env)?;
            Ok(ValueId::NIL)
        }
    }
}

pub(super) fn as_function_default(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let [list, env] = operands[..] else {
        unreachable!()
    };
    let Some(RObject::List(items)) = heap.object(list) else {
        return Err(EvalError::TypeError("list argument expected").into());
    };
    let items = items.clone();
    let Some((&body, defaults)) = items.split_last() else {
        return Err(EvalError::TypeError("argument must have length at least 1").into());
    };
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("invalid environment").into());
    }
    if matches!(
        heap.object(body),
        Some(
            RObject::Closure { .. }
                | RObject::Primitive(_)
                | RObject::Environment { .. }
                | RObject::External(_)
                | RObject::WeakRef { .. }
        )
    ) {
        return Err(EvalError::TypeError("invalid body for function").into());
    }
    let names = attrib_names(heap, interner, list);
    let mut formals = ValueId::NIL;
    for (i, &default) in defaults.iter().enumerate().rev() {
        let name = names
            .get(i)
            .filter(|s| !s.is_empty())
            .ok_or(EvalError::TypeError(
                "invalid formal argument list for \"as.function\"",
            ))?;
        let tag = heap.alloc(RObject::Symbol {
            name: interner.intern_symbol(name),
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        let default = if matches!(heap.object(default), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty())
        {
            ValueId::MISSING
        } else {
            default
        };
        formals = heap.alloc(RObject::Pairlist {
            car: default,
            cdr: formals,
            tag,
        });
    }
    Ok(heap.alloc(RObject::Closure { formals, body, env }))
}

/// Wrapper stored inside `RObject::External` by `.Internal(address(x))` so
/// `identical()` compares object identities accurately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ValueAddress(pub ValueId);

/// Keep metadata-only operations independent of the vector's dense size.
pub(super) fn identity_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    name: &str,
) -> EvalResult {
    let (count, first) = types::diagnostic_arguments(heap, interner, args, caller_env)?;
    let (1, Some(value)) = (count, first) else {
        return Err(EvalError::Condition(format!(
            "{count} arguments passed to .Internal({name}) which requires 1"
        ))
        .into());
    };
    if name == "address" {
        Ok(heap.alloc(RObject::External(std::rc::Rc::new(ValueAddress(value)))))
    } else {
        // The tracing collector does not maintain GNU's reference counts.
        Ok(heap.alloc(RObject::Integer(vec![1])))
    }
}

pub(super) fn inspect_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (_, first) = types::diagnostic_arguments(heap, interner, args, caller_env)?;
    let obj = first.unwrap_or(ValueId::NIL);
    let len = vectors::storage_length(heap, obj)?;
    let kind = types::type_name(heap, obj);
    let line = format!("rport <{kind}> (len={len})\n");
    heap.io.emit(&line);
    Ok(obj)
}

pub(super) fn return_value_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 1)?;
    if let Some(rv) = heap.eval.exit_return_value {
        return Ok(rv);
    }
    Ok(operands.first().copied().unwrap_or(ValueId::NIL))
}

pub(super) fn sys_on_exit_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let _ = eval_args_up_to(heap, interner, args, caller_env, 0)?;
    // GNU do_sys(case 7): `sys.on.exit()` is a closure calling
    // `.Internal(sys.on.exit())`, so the target frame is `sys.on.exit`'s
    // calling environment (`ctx.callenv`).
    let target_env = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == caller_env && ctx.closure != ValueId::NIL)
        .map(|ctx| ctx.callenv)
        .unwrap_or(caller_env);
    let Some(handlers) = heap.eval.exit_handlers.get(&target_env).cloned() else {
        return Ok(ValueId::NIL);
    };
    match handlers.as_slice() {
        [] => Ok(ValueId::NIL),
        [single] => Ok(*single),
        many => {
            let mut cdr = ValueId::NIL;
            for &expr in many.iter().rev() {
                cdr = heap.alloc(RObject::Pairlist {
                    car: expr,
                    cdr,
                    tag: ValueId::NIL,
                });
            }
            let brace_sym = interner.intern_symbol("{");
            let brace = heap.alloc(RObject::Symbol {
                name: brace_sym,
                value: ValueId::UNBOUND,
                internal: ValueId::NIL,
            });
            Ok(heap.alloc(RObject::Language {
                car: brace,
                cdr,
                tag: ValueId::NIL,
            }))
        }
    }
}

pub(crate) fn build_traceback_pairlist(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    entries: &[(ValueId, ValueId)],
) -> EvalResult {
    let mut out = ValueId::NIL;
    for &(call, srcref) in entries.iter().rev() {
        let deparsed = r_core::print::deparse(heap, interner, call);
        let lines: Vec<_> = deparsed
            .split('\n')
            .map(|line| interner.intern_string(line))
            .collect();
        let mut elem = heap.alloc(RObject::String(lines));
        if srcref != ValueId::NIL {
            elem = r_core::prim::copy_with_attrib(heap, interner, elem, "srcref", srcref)?;
        }
        out = heap.alloc(RObject::Pairlist {
            car: elem,
            cdr: out,
            tag: ValueId::NIL,
        });
    }
    Ok(out)
}

pub(super) fn traceback_internal_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let skip_val = match heap.object(operands[0]) {
        Some(RObject::String(_)) => {
            let value = coerce_integer(heap, interner, operands[0], caller_env)?;
            first_as_integer(heap, value) as f64
        }
        _ => first_real(heap, operands[0]).unwrap_or(f64::NAN).trunc(),
    };
    if !(0.0..=f64::from(i32::MAX)).contains(&skip_val) {
        return Err(EvalError::Condition("invalid 'skip' value".to_string()).into());
    }
    let skip = skip_val as usize;
    let entries: Vec<(ValueId, ValueId)> = heap
        .eval
        .contexts
        .iter()
        .rev()
        .filter_map(|ctx| {
            if ctx.call == ValueId::NIL {
                return None;
            }
            if let Some(RObject::Language { car, .. }) = heap.object(ctx.call)
                && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
            {
                let name = interner.symbol_name(*name);
                if name.starts_with(".rbg_") || name.starts_with(".rport") {
                    return None;
                }
            }
            Some((ctx.call, ctx.srcref))
        })
        .skip(skip)
        .collect();
    build_traceback_pairlist(heap, interner, &entries)
}

pub(super) fn add_task_callback_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 4, &roots)?;
    let func = operands[0];
    let data = operands[1];
    let use_data = logical_scalar(heap, operands[2]);
    let name_arg = operands[3];
    let supplied_name = match heap.object(name_arg) {
        Some(RObject::String(vals)) if !vals.is_empty() => {
            Some(interner.string_text(vals[0]).to_string())
        }
        _ => None,
    };
    heap.eval.next_task_callback_id += 1;
    let id = heap.eval.next_task_callback_id;
    // GNU names anonymous handlers by their current one-based position.
    // The session ID remains unique for removing a handler after execution.
    let zero_based_pos = heap.eval.task_callbacks.len() as i32;
    let name = supplied_name.unwrap_or_else(|| (zero_based_pos + 1).to_string());
    heap.eval
        .task_callbacks
        .push(r_core::heap::TaskCallbackEntry {
            id,
            name: name.clone(),
            func,
            data: if use_data { Some(data) } else { None },
        });
    let idx = heap.alloc(RObject::Integer(vec![zero_based_pos]));
    let names = heap.alloc(RObject::String(vec![interner.intern_string(&name)]));
    Ok(r_core::prim::copy_with_attrib(
        heap, interner, idx, "names", names,
    )?)
}

pub(super) fn remove_task_callback_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let which = operands[0];
    let removed = match heap.object(which) {
        Some(RObject::String(vals)) => {
            if let Some(&first) = vals.first() {
                let target = interner.string_text(first).to_string();
                if let Some(pos) = heap
                    .eval
                    .task_callbacks
                    .iter()
                    .position(|cb| cb.name == target)
                {
                    heap.eval.task_callbacks.remove(pos);
                    true
                } else {
                    false
                }
            } else {
                false
            }
        }
        _ => {
            let id = match heap.object(which) {
                Some(RObject::Integer(vals)) => vals.first().copied().unwrap_or(i32::MIN),
                Some(RObject::Real(vals)) => vals
                    .first()
                    .copied()
                    .filter(|v| v.is_finite())
                    .map(|v| v as i32)
                    .unwrap_or(i32::MIN),
                _ => i32::MIN,
            };
            if id == i32::MIN {
                false
            } else if id < 1 {
                return Err(EvalError::Condition(
                    "negative index passed to R_removeTaskCallbackByIndex".to_string(),
                )
                .into());
            } else {
                let idx = (id - 1) as usize;
                if idx < heap.eval.task_callbacks.len() {
                    heap.eval.task_callbacks.remove(idx);
                    true
                } else {
                    false
                }
            }
        }
    };
    Ok(heap.alloc(RObject::Logical(vec![i32::from(removed)])))
}

pub(super) fn get_task_callback_names_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let _ = eval_args_up_to(heap, interner, args, caller_env, 0)?;
    let names: Vec<_> = heap
        .eval
        .task_callbacks
        .iter()
        .map(|cb| interner.intern_string(&cb.name))
        .collect();
    Ok(heap.alloc(RObject::String(names)))
}

#[cfg(test)]
mod native_parse_tests {
    #[test]
    fn native_labels_survive_deparse_parse_in_c_locale() {
        let mut session = crate::session::Session::new();
        session.heap.io.native_encoding = r_core::locale::NativeEncoding::Ascii;
        let result = session.eval_full(
            r#"x <- setNames(3.5^(1:3), paste0("3½^",1:3))
names(x)[2] <- ""
s <- deparse(x, backtick=TRUE, control="all")
dput(Encoding(s))
dput(identical(eval(parse(text=s)), x))
"#,
        );
        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(result.stdout_bytes, b"\"unknown\"\nTRUE\n");
    }

    #[test]
    fn parse_c_locale_translates_marked_text_and_rejects_raw_symbol_bytes() {
        let mut session = crate::session::Session::new();
        session.heap.io.native_encoding = r_core::locale::NativeEncoding::Ascii;
        let result = session.eval_full(r##"x <- rawToChar(as.raw(c(195,169)))
check <- function(s,enc="unknown") tryCatch(dput(parse(text=s, encoding=enc)), error=function(e)dput(conditionMessage(e)))
check(x)
check(paste0("a",x))
check(paste0('"',x,'"'))
check(paste0("#",x,"\n2"))
Encoding(x) <- "UTF-8"
check(paste0(x," <- 2"))
check(paste0('"',x,'"'))
check(x,"UTF-8")
Encoding(x) <- "bytes"
check(x)
"##);
        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(
            result.stdout_bytes,
            br##""<text>:1:1: unexpected invalid token\n1: \303\n    ^"
"<text>:1:2: unexpected invalid token\n1: a\303\n     ^"
expression("\303\251")
expression(2)
"<text>:1:1: unexpected '<'\n1: <\n    ^"
expression("<U+00E9>")
"<text>:1:1: unexpected invalid token\n1: \303\n    ^"
"translating strings with \"bytes\" encoding is not allowed"
"##
        );
    }
}
