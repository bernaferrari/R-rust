//! `NextMethod()` dispatch, argument patching (`patchArgsByActuals`), and primitive fallbacks.

use super::super::*;
use super::group::group_next_method;
use super::s3_lookup::{s3_apply, s3_apply_args_named_with_call};

/// Primitive fallback for an exhausted concatenation or extraction NextMethod
/// walk. GNU's internal generic has no `[.default` closure: once the class
/// methods are exhausted, control returns to the primitive's own extraction
/// code with the method invocation's original argument list. Rebuild
/// that argument list from the active method frame, replacing only the object
/// with a class-stripped pre-forced promise so the recursive primitive call
/// cannot redispatch into the same S3 method chain.
fn nextmethod_primitive_fallback(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    caller_env: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    if !matches!(generic, "c" | "[" | "[[" | "[<-" | "[[<-" | "$" | "$<-") {
        return Ok(None);
    }
    let method_context = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == caller_env)
        .map(|ctx| (ctx.supplied, ctx.closure, ctx.call));
    let Some((supplied, closure, method_call)) = method_context else {
        return Ok(None);
    };
    // GNU's primitive fallback receives the same patched argument list a method
    // would: applyMethod hands the primitive matchedarg unchanged, so a
    // formal the method rebound before NextMethod is what the extraction
    // sees, exactly as the oracle's class-stripped mutation arranges.
    let supplied = match heap.object(closure) {
        Some(RObject::Closure { formals, .. }) => {
            patch_args_by_actuals(heap, interner, *formals, supplied, caller_env)
        }
        _ => supplied,
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(supplied);
    if generic == "c" {
        return concat_primitive_inner(heap, interner, supplied, caller_env).map(Some);
    }
    let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = supplied;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        cells.push((car, tag));
        cursor = cdr;
    }
    let Some((first_cell, _)) = cells.first().copied() else {
        return Ok(None);
    };
    let first = force_if_promise(heap, interner, first_cell)?;
    // GNU's extraction/replacement asymmetry exactly: extraction subsets
    // drop the class with the object structure, while replacement must
    // observe the intact host — do_subassign's default arrangement
    // preserves the attributes across element assignment, so the
    // replacement walk keeps the object whole and answers the default
    // implementation directly rather than re-entering the dispatching entry.
    let replacement = matches!(generic, "[<-" | "[[<-" | "$<-");
    let stripped = if replacement {
        first
    } else {
        copy_with_attrib(heap, interner, first, "class", ValueId::NIL).map_err(RSignal::from)?
    };
    // Never install the bare object as the call argument: a classed
    // language object would evaluate as a call on the recursive path. The
    // pre-forced promise is a transparent value cell exactly as GNU's
    // dispatch promises.
    let stripped_cell = heap.alloc(RObject::Promise {
        expr: stripped,
        env: caller_env,
        value: stripped,
    });
    let mut rebuilt = ValueId::NIL;
    for (index, (car, tag)) in cells.iter().copied().enumerate().rev() {
        rebuilt = heap.alloc(RObject::Pairlist {
            car: if index == 0 { stripped_cell } else { car },
            cdr: rebuilt,
            tag,
        });
    }
    roots.protect(rebuilt);
    let result = match generic {
        "[" => subset_primitive(heap, interner, rebuilt, caller_env, false).inspect_err(|_| {
            if heap.conditions.error_call == ValueId::NIL {
                let call =
                    r_core::eval::rewrite_call_head(heap, interner, method_call, "[.default");
                r_core::eval::set_error_call(heap, interner, call);
            }
        })?,
        "[[" => extract_primitive(heap, interner, rebuilt, caller_env)?,
        "$" => dollar_primitive(heap, interner, rebuilt, caller_env)?,
        "[<-" => {
            let raw = raw_args(heap, rebuilt);
            super::super::subassign::subset_assign_default(heap, interner, &raw, caller_env)?
        }
        _ => {
            let operands = eval_args_up_to(heap, interner, rebuilt, caller_env, 3)?;
            if operands.len() < 3 {
                return Err(EvalError::TypeError("replacement requires three arguments").into());
            }
            let object = force_if_promise(heap, interner, operands[0])?;
            let index_v = force_if_promise(heap, interner, operands[1])?;
            let value = force_if_promise(heap, interner, operands[2])?;
            if generic == "$<-" {
                let bare = copy_with_attrib(heap, interner, object, "class", ValueId::NIL)
                    .map_err(RSignal::from)?;
                let bare_prom = heap.alloc(RObject::Promise {
                    expr: bare,
                    env: caller_env,
                    value: bare,
                });
                let val_prom = heap.alloc(RObject::Promise {
                    expr: value,
                    env: caller_env,
                    value,
                });
                let node3 = {
                    let mut node = heap.alloc(RObject::Pairlist {
                        car: val_prom,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    });
                    node = heap.alloc(RObject::Pairlist {
                        car: index_v,
                        cdr: node,
                        tag: ValueId::NIL,
                    });
                    heap.alloc(RObject::Pairlist {
                        car: bare_prom,
                        cdr: node,
                        tag: ValueId::NIL,
                    })
                };
                let inner = dollar_assign_primitive(heap, interner, node3, caller_env)?;
                let mut restored = inner;
                for aname in ["tsp", "class", "levels"] {
                    if get_attrib(heap, interner, restored, aname).is_none()
                        && let Some(avalue) = get_attrib(heap, interner, object, aname)
                    {
                        restored = copy_with_attrib(heap, interner, restored, aname, avalue)
                            .unwrap_or(restored);
                    }
                }
                restored
            } else {
                // [[<- — the single-element default arrangement reaches
                // the same path through the unclassed host, matching
                // do_subassign2 arranges.
                let bare = copy_with_attrib(heap, interner, object, "class", ValueId::NIL)
                    .map_err(RSignal::from)?;
                let node3 = {
                    let mut node = heap.alloc(RObject::Pairlist {
                        car: value,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    });
                    node = heap.alloc(RObject::Pairlist {
                        car: index_v,
                        cdr: node,
                        tag: ValueId::NIL,
                    });
                    heap.alloc(RObject::Pairlist {
                        car: bare,
                        cdr: node,
                        tag: ValueId::NIL,
                    })
                };
                let inner = subset2_assign_primitive(heap, interner, node3, caller_env)?;
                // Preserve the host's attributes across single-element replacement,
                // matching do_subassign2's default behavior.
                let mut restored = inner;
                for aname in ["tsp", "class", "levels"] {
                    if get_attrib(heap, interner, restored, aname).is_none()
                        && let Some(avalue) = get_attrib(heap, interner, object, aname)
                    {
                        restored = copy_with_attrib(heap, interner, restored, aname, avalue)
                            .unwrap_or(restored);
                    }
                }
                restored
            }
        }
    };
    Ok(Some(result))
}

/// GNU match.c's `pmatch` over two single names exactly: exact matching is
/// byte equality; partial matching accepts when the supplied tag is a byte
/// prefix of the formal's name (equality included, the empty tag always).
fn psmatch_formal_tag(formal: &str, tag: &str, exact: bool) -> bool {
    if exact {
        formal == tag
    } else {
        formal.starts_with(tag)
    }
}

/// GNU match.c's patchArgsByActuals — builds the argument list NextMethod
/// forwards to the next method. The original promargs order and tags
/// survive unchanged, but every actual matched by one of the current
/// method's formals has its cell replaced by a promise reading that
/// formal's name in the CURRENT method frame. Because the invocation bound
/// unmodified formals to the very promise cells the argument list originally
/// carried, forcing the patched cell chains into the original promise and
/// shares its cache — laziness and the evaluate-at-most-once discipline
/// survive — while a formal the method rebound reads the replacement
/// value instead, which is exactly how `x <- x[-1]` before NextMethod
/// reaches the next method. Actuals absorbed by `...` never match a
/// formal and keep their original cells untouched.
///
/// The three passes transcribe GNU's matching order exactly: exact tags
/// first across every non-dots formal, partial prefix matching over the
/// remaining pre-dots formals (exact again once the first `...` is seen),
/// positional filling last with the same parallel-walk alignment. The
/// missing-argument tracking mirrors GNU's fstype states: a missing actual
/// whose frame binding is still missing stays missing, while one the
/// method replaced with a local value patches like a present actual, and
/// the positional pass blanks a positional cell rather than supplying the
/// same formal twice.
fn patch_args_by_actuals(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formals: ValueId,
    supplied: ValueId,
    cloenv: ValueId,
) -> ValueId {
    const FS_UNMATCHED: u8 = 0;
    const FS_MATCHED_PRESENT: u8 = 1;
    const FS_MATCHED_MISSING: u8 = 2;
    const FS_MATCHED_LOCAL: u8 = 3;

    // Shallow-duplicate the supplied pairlist: fresh spine cells, keeping the
    // original cars and tags as the patching baseline.
    let mut cars: Vec<ValueId> = Vec::new();
    let mut tags: Vec<ValueId> = Vec::new();
    let mut cursor = supplied;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        cars.push(car);
        tags.push(tag);
        cursor = cdr;
    }
    if cars.is_empty() {
        return supplied;
    }

    // The formals in declaration order: symbol name and dotsness. GNU
    // indexes farg over the formals pairlist positions exactly.
    let mut formal_names: Vec<(r_core::intern::SymId, bool)> = Vec::new();
    let dots_name = interner.intern_symbol("...");
    let mut fcursor = formals;
    let mut fseen = std::collections::HashSet::new();
    while fcursor != ValueId::NIL && fseen.insert(fcursor) {
        let Some((_, cdr, tag)) = pairlist_parts(heap, fcursor) else {
            break;
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            formal_names.push((*name, *name == dots_name));
        }
        fcursor = cdr;
    }
    let nf = formal_names.len();
    let nc = cars.len();
    let mut farg = vec![FS_UNMATCHED; nf.max(1)];
    let mut argused = vec![0u8; nc];

    let tag_name = |heap: &Heap, tag: ValueId| -> Option<String> {
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        }
    };

    // patchArgument exactly: a missing actual whose frame binding is
    // still missing stays untouched; anything else — a present actual, a
    // missing actual the method replaced locally, or a formal the method
    // removed entirely — becomes a promise reading the formal's name in
    // the current method frame, unforced so the receiving invocation
    // observes the frame exactly as GNU's mkPROMISE arranges.
    macro_rules! patch_argument {
        ($cell:expr, $formal:expr, $farg_slot:expr) => {{
            let cell = $cell;
            let formal_sym = $formal;
            let mut patch = true;
            if cars[cell] == ValueId::MISSING {
                let frame_missing = matches!(
                    r_core::env::lookup_in_frame(heap, cloenv, formal_sym),
                    Some(binding) if binding.value == ValueId::MISSING
                );
                if frame_missing {
                    if let Some(slot) = $farg_slot {
                        *slot = FS_MATCHED_MISSING;
                    }
                    patch = false;
                } else if let Some(slot) = $farg_slot {
                    *slot = FS_MATCHED_LOCAL;
                }
            } else if let Some(slot) = $farg_slot {
                *slot = FS_MATCHED_PRESENT;
            }
            if patch {
                let sym_obj = heap.alloc(RObject::Symbol {
                    name: formal_sym,
                    value: ValueId::UNBOUND,
                    internal: ValueId::NIL,
                });
                cars[cell] = heap.alloc(RObject::Promise {
                    expr: sym_obj,
                    env: cloenv,
                    value: ValueId::UNBOUND,
                });
            }
        }};
    }

    // First pass: exact matches by tag across every non-dots formal.
    for i in 0..nf {
        let (formal_sym, is_dots) = formal_names[i];
        if is_dots {
            continue;
        }
        let formal_text = interner.symbol_name(formal_sym).to_string();
        for j in 0..nc {
            if tag_name(heap, tags[j]).as_deref() == Some(formal_text.as_str()) {
                let mut slot = farg[i];
                patch_argument!(j, formal_sym, Some(&mut slot));
                farg[i] = slot;
                argused[j] = 2;
                break;
            }
        }
    }

    // Second pass: partial matches based on tags — exact again once the
    // first dots formal has been seen, exactly as GNU's seendots switch.
    let mut seendots = false;
    for i in 0..nf {
        if farg[i] != FS_UNMATCHED {
            continue;
        }
        let (formal_sym, is_dots) = formal_names[i];
        if is_dots && !seendots {
            seendots = true;
        } else {
            let formal_text = interner.symbol_name(formal_sym).to_string();
            for j in 0..nc {
                if argused[j] == 0
                    && let Some(actual) = tag_name(heap, tags[j])
                    && psmatch_formal_tag(&formal_text, &actual, seendots)
                {
                    let mut slot = farg[i];
                    patch_argument!(j, formal_sym, Some(&mut slot));
                    farg[i] = slot;
                    argused[j] = 1;
                    break;
                }
            }
        }
    }

    // Third pass: positional filling — the parallel walk advancing the
    // formal cursor past already-present formals and the actual cursor
    // past used or tagged cells exactly as GNU arranges. A formal a
    // tagged-missing actual already patched through a local binding
    // blanks the positional cell rather than supplying the value twice.
    let mut fi = 0usize;
    let mut bi = 0usize;
    while fi < nf && bi < nc {
        let (formal_sym, is_dots) = formal_names[fi];
        if is_dots {
            break;
        }
        if farg[fi] == FS_MATCHED_PRESENT {
            fi += 1;
        } else if argused[bi] != 0 || tags[bi] != ValueId::NIL {
            bi += 1;
        } else {
            if farg[fi] == FS_MATCHED_LOCAL {
                cars[bi] = ValueId::MISSING;
            } else {
                patch_argument!(bi, formal_sym, None::<&mut u8>);
            }
            argused[bi] = 1;
            bi += 1;
            fi += 1;
        }
    }

    // Rebuild the pairlist in original order with original tags over the
    // patched cells.
    let mut patched = ValueId::NIL;
    for j in (0..nc).rev() {
        patched = heap.alloc(RObject::Pairlist {
            car: cars[j],
            cdr: patched,
            tag: tags[j],
        });
    }
    patched
}

/// Collect a pairlist spine as `(car, tag)` cells in order, preserving the
/// unevaluated/promise payloads exactly as GNU's argument-chain surgery does.
fn nextmethod_chain_cells(heap: &Heap, mut node: ValueId) -> Vec<(ValueId, ValueId)> {
    let mut cells = Vec::new();
    let mut seen = std::collections::HashSet::new();
    while node != ValueId::NIL && seen.insert(node) {
        let Some((car, cdr, tag)) = pairlist_parts(heap, node) else {
            break;
        };
        cells.push((car, tag));
        node = cdr;
    }
    cells
}

fn rebuild_nextmethod_chain(heap: &mut Heap, cells: &[(ValueId, ValueId)]) -> ValueId {
    let mut out = ValueId::NIL;
    for &(car, tag) in cells.iter().rev() {
        out = heap.alloc(RObject::Pairlist { car, cdr: out, tag });
    }
    out
}

fn nextmethod_tag_text(heap: &Heap, interner: &SymbolInterner, tag: ValueId) -> Option<String> {
    match heap.object(tag) {
        Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
        _ => None,
    }
}

/// GNU objects.c's matchmethargs/newintoold arrangement: named cells passed
/// to NextMethod replace the same-named forwarded actual, while unmatched
/// new cells append after the original pairlist in their own order.
fn merge_nextmethod_arguments(
    heap: &mut Heap,
    interner: &SymbolInterner,
    matched: ValueId,
    additions: Vec<(ValueId, ValueId)>,
) -> ValueId {
    if additions.is_empty() {
        return matched;
    }
    let mut merged = nextmethod_chain_cells(heap, matched);
    let mut appended = Vec::new();
    for (new_car, new_tag) in additions {
        let new_name = nextmethod_tag_text(heap, interner, new_tag);
        let replaced = new_name.as_deref().and_then(|wanted| {
            merged.iter().position(|(_, old_tag)| {
                nextmethod_tag_text(heap, interner, *old_tag).as_deref() == Some(wanted)
            })
        });
        if let Some(index) = replaced {
            merged[index].0 = new_car;
        } else {
            appended.push((new_car, new_tag));
        }
    }
    merged.extend(appended);
    rebuild_nextmethod_chain(heap, &merged)
}

/// The public NextMethod closure has exactly GNU's generic/object/...
/// formals. When the internal primitive is reached through that closure,
/// the dispatching method is the wrapper's caller rather than the wrapper
/// frame itself. Direct internal use retains the legacy method-frame shape.
fn nextmethod_method_env(heap: &Heap, interner: &SymbolInterner, caller_env: ValueId) -> ValueId {
    let Some(ctx) = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == caller_env)
    else {
        return caller_env;
    };
    let is_wrapper = match heap.object(ctx.closure) {
        Some(RObject::Closure { formals, .. }) => {
            let names: Vec<String> = nextmethod_chain_cells(heap, *formals)
                .iter()
                .filter_map(|(_, tag)| nextmethod_tag_text(heap, interner, *tag))
                .collect();
            names == ["generic", "object", "..."]
        }
        _ => false,
    };
    if is_wrapper { ctx.callenv } else { caller_env }
}

/// NextMethod() — dispatch the next class in the active generic's walk,
/// falling back to `.default` when the class walk exhausts exactly as GNU.
pub fn nextmethod_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let method_env = nextmethod_method_env(heap, interner, caller_env);
    if let Some(value) = group_next_method(heap, interner, method_env)? {
        return Ok(value);
    }
    let (generic, object, remaining) = match heap.eval.s3_dispatch.last().cloned() {
        Some(entry) => entry,
        None => {
            // GNU objects.c's context walk exactly: the innermost function
            // frame whose call is not symbol-headed — do.call's closure
            // application or get()() — answers the anonymous-function error
            // before the S3 dispatch variables are ever consulted.
            // Match GNU objects.c's context walk: no enclosing closure
            // frame answers the outside-a-function error; the enclosing
            // closure's own call — do.call's verbatim construction carrying
            // the closure object rather than a symbol in head position —
            // answers the anonymous-function error before the S3 dispatch
            // variables are ever consulted.
            // The public NextMethod wrapper closure never counts exactly as
            // GNU's sysparent walk arranges — the frame that matters is the
            // wrapper's caller.
            let is_nextmethod_wrapper = |closure: ValueId| match heap.object(closure) {
                Some(RObject::Closure { formals, .. }) => {
                    let names: Vec<String> = nextmethod_chain_cells(heap, *formals)
                        .iter()
                        .filter_map(|(_, tag)| nextmethod_tag_text(heap, interner, *tag))
                        .collect();
                    names == ["generic", "object", "..."]
                }
                _ => false,
            };
            let closure_frame = heap
                .eval
                .contexts
                .iter()
                .rev()
                .filter(|ctx| matches!(heap.object(ctx.closure), Some(RObject::Closure { .. })))
                .find(|ctx| !is_nextmethod_wrapper(ctx.closure));
            match closure_frame {
                None => {
                    return Err(EvalError::Condition(
                        "'NextMethod' called from outside a function".to_string(),
                    )
                    .into());
                }
                Some(ctx) => {
                    // Anonymous exactly as TYPEOF(CAR(cptr->call)) != SYMSXP:
                    // do.call's verbatim construction embeds the closure
                    // object in head position, and direct anonymous
                    // application carries no symbol-headed call either.
                    let symbol_headed = match heap.object(ctx.call) {
                        Some(RObject::Language { car, .. }) => {
                            matches!(heap.object(*car), Some(RObject::Symbol { .. }))
                        }
                        _ => false,
                    };
                    if !symbol_headed {
                        return Err(EvalError::Condition(
                            "'NextMethod' called from an anonymous function".to_string(),
                        )
                        .into());
                    }
                }
            }
            return Err(
                EvalError::Condition("NextMethod called outside S3 dispatch".to_string()).into(),
            );
        }
    };
    let mut candidates = remaining.clone();
    candidates.push("default".to_string());
    let s3_tbl_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let generic_call_env =
        r_core::env::lookup_in_frame(heap, method_env, interner.intern_symbol(".GenericCallEnv"))
            .map(|b| b.value)
            .filter(|&v| v != ValueId::UNBOUND);
    let generic_def_table =
        r_core::env::lookup_in_frame(heap, method_env, interner.intern_symbol(".GenericDefEnv"))
            .map(|b| b.value)
            .filter(|&v| v != ValueId::UNBOUND)
            .and_then(|def_env| r_core::env::lookup_in_frame(heap, def_env, s3_tbl_sym))
            .map(|b| b.value);
    let base_s3_table = heap
        .packages
        .base_namespace_id
        .and_then(|base_ns| r_core::env::lookup_in_frame(heap, base_ns, s3_tbl_sym))
        .map(|b| b.value);
    for (index, class) in candidates.iter().enumerate() {
        let sym = interner.intern_symbol(&format!("{generic}.{class}"));
        let found = r_core::env::lookup(heap, method_env, sym)
            .map(|(_, binding)| binding.value)
            .or_else(|| {
                generic_call_env.and_then(|env| {
                    r_core::env::lookup(heap, env, sym).map(|(_, binding)| binding.value)
                })
            })
            .or_else(|| {
                generic_def_table
                    .and_then(|tbl| r_core::env::lookup_in_frame(heap, tbl, sym).map(|b| b.value))
            })
            .or_else(|| {
                base_s3_table
                    .and_then(|tbl| r_core::env::lookup_in_frame(heap, tbl, sym).map(|b| b.value))
            });
        if let Some(found_val) = found {
            let method = force_if_promise(heap, interner, found_val)?;
            let next_remaining: Vec<String> = if index < remaining.len() {
                remaining[index + 1..].to_vec()
            } else {
                Vec::new()
            };
            heap.eval
                .s3_dispatch
                .push((generic.clone(), object, next_remaining));
            // GNU NextMethod first reconstructs patchArgsByActuals from the
            // ACTIVE method frame, then merges the literal ... cells passed
            // to the public NextMethod wrapper. Named additions replace the
            // forwarded actual of the same name; unmatched additions append.
            let method_context = heap
                .eval
                .contexts
                .iter()
                .rev()
                .find(|ctx| ctx.frame == method_env)
                .map(|ctx| (ctx.supplied, ctx.closure, ctx.callenv, ctx.call));
            let result = match method_context {
                Some((arg_node, closure, fallback_callenv, method_call)) => {
                    let formals = match heap.object(closure) {
                        Some(RObject::Closure { formals, .. }) => Some(*formals),
                        _ => None,
                    };
                    let forwarded = match formals {
                        Some(formals) => {
                            patch_args_by_actuals(heap, interner, formals, arg_node, method_env)
                        }
                        None => arg_node,
                    };
                    // The wrapper's internal call carries generic, object,
                    // then the literal `...` cell. Read that dots pairlist in
                    // the wrapper frame; direct/internal calls instead treat
                    // any post-object cells as the additions list itself.
                    let mut additions = Vec::new();
                    let mut cursor = args;
                    let mut position = 0usize;
                    let mut seen = std::collections::HashSet::new();
                    while cursor != ValueId::NIL && seen.insert(cursor) {
                        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
                            break;
                        };
                        position += 1;
                        if position >= 3 {
                            let is_dots = matches!(
                                heap.object(car),
                                Some(RObject::Symbol { name, .. })
                                    if interner.symbol_name(*name) == "..."
                            );
                            if position == 3 && is_dots {
                                additions = r_core::eval::dots_cells(heap, interner, caller_env)
                                    .unwrap_or_default();
                                break;
                            }
                            additions.push((car, tag));
                        }
                        cursor = cdr;
                    }
                    let forwarded =
                        merge_nextmethod_arguments(heap, interner, forwarded, additions);
                    let generic_callenv = r_core::env::lookup_in_frame(
                        heap,
                        method_env,
                        interner.intern_symbol(".GenericCallEnv"),
                    )
                    .map(|binding| binding.value)
                    .filter(|value| *value != ValueId::UNBOUND)
                    .or(Some(fallback_callenv));
                    s3_apply_args_named_with_call(
                        heap,
                        interner,
                        method,
                        forwarded,
                        method_env,
                        Some(sym),
                        // Preserve the active method's arguments in sys.call()
                        // and conditionCall() across NextMethod().
                        Some(method_call),
                        generic_callenv,
                    )
                }
                None => s3_apply(heap, interner, method, object, method_env),
            };
            heap.eval.s3_dispatch.pop();
            return result;
        }
    }
    if let Some(result) = nextmethod_primitive_fallback(heap, interner, &generic, method_env)? {
        return Ok(result);
    }
    Err(EvalError::Condition("no method to invoke with NextMethod".to_string()).into())
}
