use super::*;

fn replacement_writeback(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj_expr: ValueId,
    replaced: ValueId,
    caller_env: ValueId,
    outer: bool,
) -> Result<(), RSignal> {
    match heap.object(obj_expr) {
        Some(RObject::Symbol { name, .. }) => {
            let name = *name;
            let dest = if outer {
                let parent = r_core::env::enclosure_of(heap, caller_env).unwrap_or(caller_env);
                r_core::env::lookup(heap, parent, name)
                    .map(|(env, _)| env)
                    .ok_or_else(|| {
                        EvalError::UnboundVariable(interner.symbol_name(name).to_owned())
                    })?
            } else {
                caller_env
            };
            r_core::env::define(heap, dest, name, replaced)
                .map_err(|_| EvalError::TypeError("cannot replace binding"))?;
        }
        _ => {
            // The inner setter receives the outer setter's value as data, even
            // when that value is a call or symbol.
            let value = heap.alloc(RObject::Promise {
                expr: replaced,
                env: caller_env,
                value: replaced,
            });
            assign_replacement(heap, interner, obj_expr, value, caller_env, outer)?;
        }
    }
    Ok(())
}

// In x[i] <<- value, only x is looked up in the enclosing environment.
// Index expressions (including indices in nested replacement calls) use the caller.
fn enclosing_object(heap: &mut Heap, expr: ValueId, parent: ValueId) -> ValueId {
    match heap.object(expr).cloned() {
        Some(RObject::Language { car, cdr, tag }) => {
            if let Some((base, rest, label)) = pairlist_parts(heap, cdr) {
                let base = enclosing_object(heap, base, parent);
                let cdr = heap.alloc(RObject::Pairlist {
                    car: base,
                    cdr: rest,
                    tag: label,
                });
                heap.alloc(RObject::Language { car, cdr, tag })
            } else {
                expr
            }
        }
        _ => heap.alloc(RObject::Promise {
            expr,
            env: parent,
            value: ValueId::UNBOUND,
        }),
    }
}

/// The replacement-assignment desugar: `x[i] <- v` where the target is a
/// `[` call. The slice requires the subscripted object be a plain symbol —
/// nested replacement chains are deep GNU territory beyond the migration
/// scaffolding.
pub fn assign_replacement(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    rhs: ValueId,
    caller_env: ValueId,
    outer: bool,
) -> EvalResult {
    let (head, args) = match heap.object(target) {
        Some(RObject::Language { car, cdr, .. }) => (*car, *cdr),
        _ => return Err(EvalError::TypeError("unsupported assignment target").into()),
    };
    let head_name = match heap.object(head) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        _ => return Err(EvalError::TypeError("unsupported assignment target").into()),
    };
    let mut call_args = raw_args(heap, args);
    if call_args.is_empty() {
        return Err(EvalError::UnsupportedForm("replacement arity").into());
    }
    // GNU's nested replacement decomposition exactly: the object slot is
    // a plain symbol in the shallow case, itself a call in nested forms
    // like names(x)[i] <- v — the writeback recursing through the inner
    // replacement rather than rejecting the shape.
    let obj_expr = call_args[0];
    let sym = match heap.object(obj_expr) {
        Some(RObject::Symbol { name, .. }) => Some(*name),
        Some(RObject::Language { .. }) => None,
        _ => return Err(EvalError::TypeError("replacement object must be a symbol").into()),
    };
    if outer {
        let parent = r_core::env::enclosure_of(heap, caller_env).unwrap_or(caller_env);
        call_args[0] = enclosing_object(heap, obj_expr, parent);
    }
    if head_name == "$" {
        if call_args.len() != 2 {
            return Err(EvalError::UnsupportedForm("dollar replacement arity").into());
        }
        // `$` replacement is not an ordinary eager call: the field designator
        // is literal. In particular the `...` token in mf$... <- value names
        // the literal field rather than splicing the calling frame's dots.
        // GNU's applydefine therefore hands `$<-` a character designator;
        // doing that here also keeps the synthetic primitive call away from
        // dots re-evaluation.
        let name_operand = match heap.object(call_args[1]) {
            Some(RObject::Symbol { name, .. }) => {
                let text = interner.symbol_name(*name).to_string();
                let interned = interner.intern_string(&text);
                heap.alloc(RObject::String(vec![interned]))
            }
            Some(RObject::String(_)) => call_args[1],
            _ => call_args[1],
        };
        let value = eval(heap, interner, rhs, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let forced = heap.alloc(RObject::Promise {
            expr: rhs,
            env: caller_env,
            value,
        });
        let value_node = heap.alloc(RObject::Pairlist {
            car: forced,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let name_node = heap.alloc(RObject::Pairlist {
            car: name_operand,
            cdr: value_node,
            tag: ValueId::NIL,
        });
        let object_node = heap.alloc(RObject::Pairlist {
            car: call_args[0],
            cdr: name_node,
            tag: ValueId::NIL,
        });
        let replaced = dollar_assign_primitive(heap, interner, object_node, caller_env)?;
        replacement_writeback(heap, interner, obj_expr, replaced, caller_env, outer)?;
        return Ok(value);
    }
    if head_name == "[" || head_name == "[[" {
        // GNU's internal genericity exactly — the replacement desugar
        // dispatches the class method before any specialized arrangement
        // applies, the writeback answering the method's result exactly as
        // applydefine arranges.
        if sym.is_some() {
            let prefix = if head_name == "[[" { "[[<-." } else { "[<-." };
            let mut dispatch_raw: Vec<ValueId> = call_args.clone();
            dispatch_raw.push(rhs);
            if let Some(dispatched) =
                replace_s3_dispatch(heap, interner, &dispatch_raw, caller_env, prefix)?
            {
                replacement_writeback(heap, interner, obj_expr, dispatched, caller_env, outer)?;
                return Ok(dispatched);
            }
        }
    }
    if head_name == "[" {
        // GNU's matrix subassignment exactly: x[i, j] <- v resolves each
        // dimension's index independently — missing selects the whole
        // margin — enumerates target positions in column-major order,
        // and recycles the replacement across them.
        if call_args.len() >= 3 {
            let chained_value = eval(heap, interner, rhs, caller_env)?;
            let chained_value = force_if_promise(heap, interner, chained_value)?;
            let object = eval(heap, interner, call_args[0], caller_env)?;
            let object = force_if_promise(heap, interner, object)?;
            let dims: Option<Vec<usize>> =
                get_attrib(heap, interner, object, "dim").and_then(|id| match heap.object(id) {
                    Some(RObject::Integer(d)) if !d.is_empty() => {
                        Some(d.iter().map(|v| (*v).max(0) as usize).collect())
                    }
                    _ => None,
                });
            if let Some(dims) = dims
                && call_args.len() == dims.len() + 1
            {
                // GNU's array subassignment generalizes the matrix case:
                // blank margins select their whole extent, character
                // subscripts resolve through that margin's dimnames, and the
                // Cartesian index set enumerates with the first margin
                // fastest exactly as column-major storage arranges.
                let dimnames_id = get_attrib(heap, interner, object, "dimnames");
                let dimname_texts: Vec<Vec<String>> = match dimnames_id {
                    Some(id) if id != ValueId::NIL => {
                        if let Some(RObject::List(margins)) = heap.object(id) {
                            margins
                                .iter()
                                .map(|m| match heap.object(*m) {
                                    Some(RObject::String(vals)) => vals
                                        .iter()
                                        .map(|v| interner.string_text(*v).to_string())
                                        .collect(),
                                    _ => Vec::new(),
                                })
                                .collect()
                        } else {
                            Vec::new()
                        }
                    }
                    _ => Vec::new(),
                };
                let resolve_margin = |heap: &mut Heap,
                                      interner: &mut SymbolInterner,
                                      raw: ValueId,
                                      extent: usize,
                                      margin: usize|
                 -> Result<Vec<usize>, RSignal> {
                    let missing = raw == ValueId::MISSING
                        || matches!(heap.object(raw), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty());
                    if missing {
                        return Ok((0..extent).collect());
                    }
                    let evaluated = eval(heap, interner, raw, caller_env)?;
                    let index = force_if_promise(heap, interner, evaluated)?;
                    match heap.object(index) {
                        Some(RObject::Logical(flags)) => {
                            let flags = flags.clone();
                            Ok((0..extent)
                                .filter(|&i| {
                                    let f = flags[i % flags.len().max(1)];
                                    f != 0 && f != r_core::object::NA_INTEGER
                                })
                                .collect())
                        }
                        Some(RObject::Integer(_)) | Some(RObject::Real(_)) => {
                            let ints: Vec<i32> = match heap.object(index) {
                                Some(RObject::Integer(v)) => v.clone(),
                                Some(RObject::Real(v)) => v
                                    .iter()
                                    .map(|x| {
                                        if x.is_nan() {
                                            r_core::object::NA_INTEGER
                                        } else {
                                            *x as i32
                                        }
                                    })
                                    .collect(),
                                _ => Vec::new(),
                            };
                            if ints
                                .iter()
                                .any(|v| *v < 0 && *v != r_core::object::NA_INTEGER)
                            {
                                let excluded: Vec<usize> = ints
                                    .iter()
                                    .filter(|v| **v < 0 && **v != r_core::object::NA_INTEGER)
                                    .map(|v| (-*v - 1) as usize)
                                    .collect();
                                Ok((0..extent).filter(|i| !excluded.contains(i)).collect())
                            } else {
                                Ok(ints
                                    .iter()
                                    .filter(|v| **v > 0 && **v != r_core::object::NA_INTEGER)
                                    .map(|v| (*v - 1) as usize)
                                    .filter(|&i| i < extent)
                                    .collect())
                            }
                        }
                        Some(RObject::String(vals)) => {
                            let names = dimname_texts.get(margin).cloned().unwrap_or_default();
                            let targets: Vec<String> = vals
                                .iter()
                                .map(|v| interner.string_text(*v).to_string())
                                .collect();
                            let mut positions = Vec::new();
                            for t in &targets {
                                if let Some(pos) = names.iter().position(|n| n == t) {
                                    positions.push(pos);
                                }
                            }
                            Ok(positions)
                        }
                        _ => Err(EvalError::TypeError("unsupported array subscript").into()),
                    }
                };
                let mut margins = Vec::with_capacity(dims.len());
                for margin in 0..dims.len() {
                    margins.push(resolve_margin(
                        heap,
                        interner,
                        call_args[margin + 1],
                        dims[margin],
                        margin,
                    )?);
                }
                let value = chained_value;
                let combinations: usize = margins.iter().map(Vec::len).product();
                let mut flat: Vec<i32> = Vec::with_capacity(combinations);
                for combination in 0..combinations {
                    let mut remainder = combination;
                    let mut position = 0usize;
                    let mut stride = 1usize;
                    for margin in 0..dims.len() {
                        let width = margins[margin].len().max(1);
                        let choice = remainder % width;
                        remainder /= width;
                        position += margins[margin][choice] * stride;
                        stride *= dims[margin];
                    }
                    flat.push((position + 1) as i32);
                }
                let index_obj = heap.alloc(RObject::Integer(flat));
                let replaced = subset_replace(heap, interner, object, index_obj, value)
                    .map_err(RSignal::from)?;
                // Dimensions and dimnames ride replacement untouched exactly
                // as GNU's structural metadata discipline arranges.
                if let Some(dim_id) = get_attrib(heap, interner, object, "dim") {
                    let replaced = copy_with_attrib(heap, interner, replaced, "dim", dim_id)
                        .map_err(RSignal::from)?;
                    if let Some(dn) = get_attrib(heap, interner, object, "dimnames") {
                        let replaced2 = copy_with_attrib(heap, interner, replaced, "dimnames", dn)
                            .map_err(RSignal::from)?;
                        replacement_writeback(
                            heap, interner, obj_expr, replaced2, caller_env, outer,
                        )?;
                        return Ok(value);
                    }
                    replacement_writeback(heap, interner, obj_expr, replaced, caller_env, outer)?;
                    return Ok(value);
                }
            }
        }
        if call_args.len() != 2 {
            return Err(EvalError::UnsupportedForm("replacement arity").into());
        }
        // The object is the symbol's current binding, exactly GNU.
        let value = eval(heap, interner, rhs, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let object = eval(heap, interner, call_args[0], caller_env)?;
        let object = force_if_promise(heap, interner, object)?;
        let index = eval(heap, interner, call_args[1], caller_env)?;
        let index = force_if_promise(heap, interner, index)?;
        let replaced =
            subset_replace(heap, interner, object, index, value).map_err(RSignal::from)?;
        replacement_writeback(heap, interner, obj_expr, replaced, caller_env, outer)?;
        // Replacement assignments evaluate to the assigned value in GNU — the
        // right-hand value, not the whole modified object.
        return Ok(value);
    }
    // Generic replacement functions: `F(x, ...) <- v` desugars to
    // `x <- `F<-`(x, ..., v)` — exactly GNU's rewrite. The synthetic call
    // evaluates through ordinary dispatch, so primitive AND user-defined
    // replacement functions resolve uniformly. The rhs pre-evaluates once
    // and injects as a self-evaluating constant.
    let replacement_name = format!("{head_name}<-");
    if primitive_id_for_name(&replacement_name).is_some()
        || r_core::env::lookup(heap, caller_env, interner.intern_symbol(&replacement_name))
            .is_some()
    {
        let value = eval(heap, interner, rhs, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        // GNU's constant lattice exactly as applydefine arranges — the
        // pre-evaluated value riding a pre-forced promise so the synthetic
        // call's argument forcing answers the cached value rather than
        // re-evaluating it as an expression: symbols and language objects
        // surviving the round trip exactly as GNU's injection arranges.
        let protected = heap.alloc(RObject::Promise {
            expr: value,
            env: caller_env,
            value,
        });
        // GNU injects the replacement payload as the formal named `value`,
        // not as an untagged final positional. This distinction matters for
        // replacement functions whose value formal follows optional
        // arguments — substring<- being the canonical lattice.
        let value_tag_sym = interner.intern_symbol("value");
        let value_tag = heap.alloc(RObject::Symbol {
            name: value_tag_sym,
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        // Build the argument chain: object expression, any extra target
        // arguments, the pre-evaluated value last.
        let mut chain = heap.alloc(RObject::Pairlist {
            car: protected,
            cdr: ValueId::NIL,
            tag: value_tag,
        });
        for extra in call_args[1..].iter().rev() {
            chain = heap.alloc(RObject::Pairlist {
                car: *extra,
                cdr: chain,
                tag: ValueId::NIL,
            });
        }
        chain = heap.alloc(RObject::Pairlist {
            car: call_args[0],
            cdr: chain,
            tag: ValueId::NIL,
        });
        let head_sym = interner.intern_symbol(&replacement_name);
        let head_obj = heap.alloc(RObject::Symbol {
            name: head_sym,
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        let synthetic = heap.alloc(RObject::Language {
            car: head_obj,
            cdr: chain,
            tag: ValueId::NIL,
        });
        let replaced = eval(heap, interner, synthetic, caller_env)?;
        let replaced = force_if_promise(heap, interner, replaced)?;
        replacement_writeback(heap, interner, obj_expr, replaced, caller_env, outer)?;
        return Ok(value);
    }
    if head_name == "[[" {
        // GNU's element replacement exactly: x[[i]] <- v swaps the whole
        // element without coercion — the index resolving to a single
        // position, lists splicing the value in place.
        if call_args.len() != 2 {
            return Err(EvalError::UnsupportedForm("replacement arity").into());
        }
        let object = eval(heap, interner, call_args[0], caller_env)?;
        let object = force_if_promise(heap, interner, object)?;
        let index = eval(heap, interner, call_args[1], caller_env)?;
        let index = force_if_promise(heap, interner, index)?;
        let value = eval(heap, interner, rhs, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        if let Some(RObject::List(items)) = heap.object(object) {
            let mut items = items.clone();
            let pos = match heap.object(index) {
                Some(RObject::Real(v)) => v.first().copied().unwrap_or(f64::NAN) as i64,
                Some(RObject::Integer(v)) => v.first().copied().unwrap_or(0) as i64,
                _ => 0,
            };
            let idx = (pos - 1).max(0) as usize;
            if idx < items.len() {
                items[idx] = value;
            }
            let rebuilt = heap.alloc(RObject::List(items));
            // The attributes survive exactly as GNU — element replacement
            // is structural on the container, not the metadata.
            let mut rebuilt = rebuilt;
            for attr_name in ["names", "class", "row.names", "dim", "dimnames"] {
                if let Some(av) = get_attrib(heap, interner, object, attr_name) {
                    rebuilt = copy_with_attrib(heap, interner, rebuilt, attr_name, av)
                        .map_err(RSignal::from)?;
                }
            }
            replacement_writeback(heap, interner, obj_expr, rebuilt, caller_env, outer)?;
            return Ok(value);
        }
        return Err(EvalError::TypeError("[[<- requires a list, vector or environment").into());
    }
    if head_name == "$" {
        if call_args.len() != 2 {
            return Err(EvalError::UnsupportedForm("dollar replacement arity").into());
        }
        // Build the synthetic `$<-(object, name, value)` argument chain —
        // object and name pass unevaluated exactly as the parser emits them,
        // the rhs evaluating exactly once and riding as a pre-forced
        // promise exactly as GNU's single-evaluation discipline arranges.
        let value = eval(heap, interner, rhs, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let forced = heap.alloc(RObject::Promise {
            expr: rhs,
            env: caller_env,
            value,
        });
        let value_node = heap.alloc(RObject::Pairlist {
            car: forced,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let name_node = heap.alloc(RObject::Pairlist {
            car: call_args[1],
            cdr: value_node,
            tag: ValueId::NIL,
        });
        let object_node = heap.alloc(RObject::Pairlist {
            car: call_args[0],
            cdr: name_node,
            tag: ValueId::NIL,
        });
        let replaced = dollar_assign_primitive(heap, interner, object_node, caller_env)?;
        replacement_writeback(heap, interner, obj_expr, replaced, caller_env, outer)?;
        // Replacement assignments evaluate to the right-hand value in GNU.
        return Ok(value);
    }
    // GNU's generic replacement desugar exactly: any call-shaped target
    // `foo(x, ...) <- v` rewrites as `x <- `foo<-`(x, ..., v)` — the
    // replacement function resolving by the suffixed name, original
    // arguments passing unevaluated with the rhs appended last.
    {
        let replacement_name = format!("{}<-", head_name);
        let replacement_sym = interner.intern_symbol(&replacement_name);
        let sym_obj = heap.alloc(RObject::Symbol {
            name: replacement_sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        });
        // Rebuild the argument chain: original args in order, rhs last.
        let mut chain = heap.alloc(RObject::Pairlist {
            car: rhs,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        for arg in call_args.iter().skip(1).rev() {
            chain = heap.alloc(RObject::Pairlist {
                car: *arg,
                cdr: chain,
                tag: ValueId::NIL,
            });
        }
        chain = heap.alloc(RObject::Pairlist {
            car: call_args[0],
            cdr: chain,
            tag: ValueId::NIL,
        });
        let call = heap.alloc(RObject::Language {
            car: sym_obj,
            cdr: chain,
            tag: ValueId::NIL,
        });
        let replaced = eval(heap, interner, call, caller_env)?;
        let replaced = force_if_promise(heap, interner, replaced)?;
        replacement_writeback(heap, interner, obj_expr, replaced, caller_env, outer)?;
        let value = eval(heap, interner, rhs, caller_env)?;
        force_if_promise(heap, interner, value)
    }
}

/// `[<-` as a primitive: positional arguments object, index, value.
/// GNU's replacement-time internal genericity exactly — a classed object
/// whose `[<-.class`/`[[<-.class` method resolves through the caller lattice
/// answers the method's arrangement, the default replacement applying only
/// while no method resolves exactly as do_subassign's dispatch arranges.
pub fn replace_s3_dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    raw: &[ValueId],
    caller_env: ValueId,
    prefix: &str,
) -> Result<Option<ValueId>, RSignal> {
    let first = eval(heap, interner, raw[0], caller_env)?;
    let source = force_if_promise(heap, interner, first)?;
    let class_attr = match get_attrib(heap, interner, source, "class") {
        Some(v) => v,
        None => return Ok(None),
    };
    let classes = string_vec(heap, interner, class_attr);
    for (index, cls) in classes.iter().enumerate() {
        let name = format!("{prefix}{cls}");
        let sym = interner.intern_symbol(&name);
        if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, sym) {
            let method = binding.value;
            if matches!(heap.object(method), Some(RObject::Closure { .. })) {
                // GNU's replacement-time internal genericity exactly — the
                // method runs with the same dispatch state UseMethod would
                // have pushed, NextMethod walking the remaining class
                // suffixes exactly as the subset lattice arranges.
                let generic = prefix.strip_suffix('.').unwrap_or(prefix).to_string();
                let remaining = classes[index + 1..].to_vec();
                heap.eval.s3_dispatch.push((generic, source, remaining));
                let mut operands: Vec<ValueId> = vec![source];
                for expr in &raw[1..] {
                    let v = eval(heap, interner, *expr, caller_env)?;
                    operands.push(force_if_promise(heap, interner, v)?);
                }
                let value_tag = heap.alloc(RObject::Symbol {
                    name: interner.intern_symbol("value"),
                    value: ValueId::UNBOUND,
                    internal: ValueId::UNBOUND,
                });
                let mut node = ValueId::NIL;
                for (position, operand) in operands.iter().enumerate().rev() {
                    // GNU's replacement lattice exactly — the value argument
                    // carries its tag through the dispatch exactly as
                    // do_subassign arranges the method call.
                    let tag = if position + 1 == operands.len() {
                        value_tag
                    } else {
                        ValueId::NIL
                    };
                    node = heap.alloc(RObject::Pairlist {
                        car: *operand,
                        cdr: node,
                        tag,
                    });
                }
                let head = heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                });
                let call = heap.alloc(RObject::Language {
                    car: head,
                    cdr: node,
                    tag: ValueId::NIL,
                });
                let result = eval(heap, interner, call, caller_env);
                heap.eval.s3_dispatch.pop();
                return Ok(Some(force_if_promise(heap, interner, result?)?));
            }
        }
    }
    Ok(None)
}

pub fn subset_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal genericity exactly — the replacement dispatches its
    // `[<-.class` method before the default arrangement applies.
    let raw = raw_args(heap, args);
    if raw.len() >= 3
        && let Some(dispatched) = replace_s3_dispatch(heap, interner, &raw, caller_env, "[<-.")?
    {
        return Ok(dispatched);
    }
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let result = subset_replace(heap, interner, operands[0], operands[1], operands[2])
        .map_err(RSignal::from)?;
    // GNU's class preservation exactly — the object's class and levels
    // ride the replacement result unchanged, the factor lattice surviving
    // element assignment exactly as do_subassign arranges.
    let mut out = result;
    for aname in ["levels", "class"] {
        if get_attrib(heap, interner, out, aname).is_none()
            && let Some(avalue) = get_attrib(heap, interner, operands[0], aname)
        {
            out = copy_with_attrib(heap, interner, out, aname, avalue).unwrap_or(out);
        }
    }
    Ok(out)
}

/// `[[<-(x, index, value)` — GNU's single-element replacement: lists replace,
/// extend or delete by numeric or character index exactly as do_subassign2;
/// atomic vectors replace one element with coercion, extending by at most
/// one position; environments define through reference semantics exactly
/// as `$<-` does. NULL values delete list elements rather than storing
/// the null constant.
pub fn subset2_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal genericity exactly — the single replacement dispatches
    // its `[[<-.class` method before the default arrangement applies.
    let raw = raw_args(heap, args);
    if raw.len() >= 3
        && let Some(dispatched) = replace_s3_dispatch(heap, interner, &raw, caller_env, "[[<-.")?
    {
        return Ok(dispatched);
    }
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let object = force_if_promise(heap, interner, operands[0])?;
    let index = force_if_promise(heap, interner, operands[1])?;
    let value = force_if_promise(heap, interner, operands[2])?;

    // Resolve the index: numeric scalar or single character exactly as GNU's
    // first-slot selection — recursive indexing (length > 1) is the
    // deep-bracket form documented as future work.
    enum Slot {
        Num(i64),
        Name(String),
    }
    let slot = match heap.object(index) {
        Some(RObject::Real(values)) if !values.is_empty() => {
            if values[0].is_nan() {
                return Err(EvalError::TypeError("invalid subscript type").into());
            }
            Slot::Num(values[0] as i64)
        }
        Some(RObject::Integer(values)) if !values.is_empty() => {
            if values[0] == r_core::object::NA_INTEGER {
                return Err(EvalError::TypeError("invalid subscript type").into());
            }
            Slot::Num(values[0] as i64)
        }
        Some(RObject::String(values)) if !values.is_empty() => {
            Slot::Name(interner.string_text(values[0]).to_string())
        }
        _ => return Err(EvalError::TypeError("unsupported [[<- index").into()),
    };

    // Environments define by name through reference semantics — GNU's
    // environment [[<- exactly as its $<-.
    if let Some(RObject::Environment { .. }) = heap.object(object) {
        let name = match slot {
            Slot::Name(n) => n,
            Slot::Num(_) => {
                return Err(EvalError::TypeError("environment [[<- requires a name").into());
            }
        };
        let sym = interner.intern_symbol(&name);
        r_core::env::define(heap, object, sym, value)
            .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("env define")))?;
        return Ok(object);
    }

    let is_null_value = value == ValueId::NIL;
    let value = if !is_null_value && let Some((nrow, _)) = data_frame_shape(heap, interner, object)
    {
        prepare_df_column(heap, interner, value, nrow)?
    } else {
        value
    };

    if let Some(RObject::List(items)) = heap.object(object) {
        let items = items.clone();
        let mut names: Vec<String> =
            match get_attrib(heap, interner, object, "names").and_then(|id| match heap.object(id) {
                Some(RObject::String(entries)) => Some(
                    entries
                        .iter()
                        .map(|e| interner.string_text(*e).to_string())
                        .collect(),
                ),
                _ => None,
            }) {
                Some(n) => n,
                None => vec![String::new(); items.len()],
            };
        if names.len() < items.len() {
            names.resize(items.len(), String::new());
        }
        let mut new_items = items;
        match slot {
            Slot::Num(n) => {
                if n < 1 {
                    return Err(EvalError::TypeError("negative [[<- index").into());
                }
                let pos = (n - 1) as usize;
                if pos < new_items.len() {
                    if is_null_value {
                        new_items.remove(pos);
                        names.remove(pos);
                    } else {
                        new_items[pos] = value;
                    }
                } else if pos == new_items.len() {
                    if !is_null_value {
                        new_items.push(value);
                        names.push(String::new());
                    }
                } else {
                    // GNU's growth lattice exactly — positions beyond
                    // one-past-the-end padding with NULL exactly as the
                    // arrangement arranges.
                    if !is_null_value {
                        while new_items.len() < pos {
                            new_items.push(ValueId::NIL);
                            names.push(String::new());
                        }
                        new_items.push(value);
                        names.push(String::new());
                    }
                }
            }
            Slot::Name(name) => match names.iter().position(|n| n == &name && !n.is_empty()) {
                Some(pos) => {
                    if is_null_value {
                        new_items.remove(pos);
                        names.remove(pos);
                    } else {
                        new_items[pos] = value;
                    }
                }
                None => {
                    if !is_null_value {
                        new_items.push(value);
                        names.push(name);
                    }
                }
            },
        }
        let result = heap.alloc(RObject::List(new_items));
        // GNU's attribute preservation exactly — the whole chain rides
        // the replacement untouched, names rebuilt from the element
        // lattice exactly as the arrangement arranges.
        let has_names = names.iter().any(|n| !n.is_empty());
        let names_vec = if has_names {
            let interned: Vec<r_core::intern::InternedStr> =
                names.iter().map(|n| interner.intern_string(n)).collect();
            Some(heap.alloc(RObject::String(interned)))
        } else {
            None
        };
        let mut out = result;
        let source_chain = heap
            .get(object)
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL);
        let mut chain_entries: Vec<(String, ValueId)> = Vec::new();
        let mut cursor = source_chain;
        for _ in 0..10_000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => {
                    if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                        chain_entries.push((interner.symbol_name(*name).to_string(), *car));
                    }
                    cursor = *cdr;
                }
                _ => break,
            }
        }
        let mut saw_names = false;
        for (attr_name, av) in chain_entries {
            if attr_name == "names" {
                saw_names = true;
                if let Some(nv) = names_vec {
                    out = copy_with_attrib(heap, interner, out, "names", nv)
                        .map_err(RSignal::from)?;
                }
            } else {
                out =
                    copy_with_attrib(heap, interner, out, &attr_name, av).map_err(RSignal::from)?;
            }
        }
        if !saw_names && let Some(nv) = names_vec {
            out = copy_with_attrib(heap, interner, out, "names", nv).map_err(RSignal::from)?;
        }
        return Ok(out);
    }

    // NULL object: element replacement materializes the minimal list GNU
    // grows from nothing — numeric positions padding with NULL and character
    // positions carrying their name. Assigning NULL deletes nothing and
    // therefore leaves NULL itself exactly as do_subassign2 arranges.
    if object == ValueId::NIL {
        if is_null_value {
            return Ok(ValueId::NIL);
        }
        match slot {
            Slot::Name(name) => {
                let result = heap.alloc(RObject::List(vec![value]));
                let interned = vec![interner.intern_string(&name)];
                let names_vec = heap.alloc(RObject::String(interned));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            Slot::Num(n) => {
                if n < 1 {
                    return Err(EvalError::TypeError("negative [[<- index").into());
                }
                let len = n as usize;
                let mut items = vec![ValueId::NIL; len];
                items[len - 1] = value;
                return Ok(heap.alloc(RObject::List(items)));
            }
        }
    }

    // GNU's language lattice exactly — calls decomposing into head and
    // argument elements exactly as the pairlist arrangement arranges, NULL
    // deletion rebuilding the call without the element exactly as the
    // list arrangement arranges, the object's attributes carrying across.
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(object).cloned() {
        let mut elements: Vec<ValueId> = vec![car];
        let mut tags: Vec<ValueId> = Vec::new();
        let mut cursor = cdr;
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist {
                    car,
                    cdr: next,
                    tag,
                }) => {
                    elements.push(*car);
                    tags.push(*tag);
                    cursor = *next;
                }
                _ => break,
            }
        }
        let is_null_value = value == ValueId::NIL;
        if let Slot::Num(n) = slot {
            let pos = if n < 0 {
                return Err(EvalError::TypeError("negative [[<- index").into());
            } else {
                (n - 1) as usize
            };
            if pos < elements.len() {
                if is_null_value {
                    elements.remove(pos);
                    if pos > 0 && pos - 1 < tags.len() {
                        tags.remove(pos - 1);
                    }
                } else {
                    elements[pos] = value;
                }
            } else if !is_null_value {
                while elements.len() < pos {
                    elements.push(ValueId::NIL);
                    tags.push(ValueId::NIL);
                }
                elements.push(value);
                tags.push(ValueId::NIL);
            }
            let head = elements[0];
            let mut chain = ValueId::NIL;
            // The pairlist tags are the call's argument names, not a names
            // attribute. Rebuilding without them silently turns weights=
            // into positional data= in model.frame construction, so they
            // ride element replacement exactly as GNU's LANGSXP cells do.
            for (index, item) in elements[1..].iter().enumerate().rev() {
                let tag = tags.get(index).copied().unwrap_or(ValueId::NIL);
                chain = heap.alloc(RObject::Pairlist {
                    car: *item,
                    cdr: chain,
                    tag,
                });
            }
            let result = heap.alloc(RObject::Language {
                car: head,
                cdr: chain,
                tag: ValueId::NIL,
            });
            // The attribute chain copies across exactly as GNU's
            // replacement arranges — the terms lattice riding it.
            let original_chain = heap.get(object).map(|s| s.attrib).unwrap_or(ValueId::NIL);
            if let Some(slot_ref) = heap.get_mut(result) {
                slot_ref.attrib = original_chain;
            }
            return Ok(result);
        }
    }

    // Atomic vectors: single-element replacement with coercion — reuse the
    // [<- core, which already implements GNU's rank promotion and recycling
    // for exactly one position.
    let length = vector_length(heap, object);
    if length.is_some() {
        return subset_replace_core(heap, interner, object, index, value).map_err(RSignal::from);
    }

    Err(EvalError::TypeError("[[<- requires a list, vector or environment").into())
}

/// GNU's single-bracket list coercion atomizes a zero-argument call when
/// it becomes one replacement element: the inserted value is the call head
/// rather than the one-node language object. This applies across list,
/// pairlist and expression targets; double-bracket replacement deliberately
/// preserves the zero-argument call itself.
fn single_bracket_replacement_element(heap: &Heap, value: ValueId) -> ValueId {
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(value)
        && *cdr == ValueId::NIL
    {
        return *car;
    }
    value
}

/// The replacement core: copy the object with positions replaced by the
/// recycled value. Positive out-of-range indices extend the vector with NA
/// padding exactly as GNU. Negative indices replace everything but the
/// excluded positions. Logical indices select replacement positions. The
/// slice requires the value's type match the object's — type promotion in
/// replacement is documented as future work.
/// `subset_replace` — the shared replacement core plus GNU's class
/// preservation exactly: the object's class and levels ride the result
/// unchanged, the factor lattice surviving element assignment exactly as
/// do_subassign arranges.
pub fn subset_replace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index: ValueId,
    value: ValueId,
) -> Result<ValueId, EvalError> {
    let result = subset_replace_core(heap, interner, object, index, value)?;
    let mut out = result;
    // GNU's structural preservation exactly — the object's shape and
    // labels ride the replacement result unchanged: dim and dimnames
    // for the array lattice, names for the vector lattice, levels and
    // class for the factor lattice, exactly as do_subassign arranges.
    for aname in ["dim", "dimnames", "levels", "class", "names"] {
        if get_attrib(heap, interner, out, aname).is_none()
            && let Some(avalue) = get_attrib(heap, interner, object, aname)
        {
            out = copy_with_attrib(heap, interner, out, aname, avalue).unwrap_or(out);
        }
    }
    // VectorAssign mutates a duplicate of the object, so custom attributes
    // survive replacement untouched. copyMostAttrib excludes only the
    // shape/name triplet handled above; user attributes such as note are
    // not part of the factor/class fast list and must ride across too.
    let source_chain = heap
        .get(object)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut cursor = source_chain;
    for _ in 0..10_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let step = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
            _ => None,
        };
        let Some((car, next, tag)) = step else {
            break;
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let attr_name = interner.symbol_name(*name).to_string();
            if !matches!(attr_name.as_str(), "names" | "dim" | "dimnames")
                && get_attrib(heap, interner, out, &attr_name).is_none()
            {
                out = copy_with_attrib(heap, interner, out, &attr_name, car).unwrap_or(out);
            }
        }
        cursor = next;
    }
    Ok(out)
}

fn subset_replace_core(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index: ValueId,
    value: ValueId,
) -> Result<ValueId, EvalError> {
    // Coordinate-matrix replacement resolves through the shared matrix
    // index discipline exactly as GNU — the positions then flowing
    // through the ordinary typed machinery.
    if let Some(coords) =
        coordinate_positions(heap, interner, object, index).map_err(|e| match e {
            RSignal::Error(x) => x,
            _ => EvalError::TypeError("coordinate resolution"),
        })?
    {
        let rewritten: Vec<i32> = coords
            .iter()
            .map(|p| {
                if *p == usize::MAX {
                    r_core::object::NA_INTEGER
                } else {
                    *p as i32 + 1
                }
            })
            .collect();
        let rewritten_id = heap.alloc(RObject::Integer(rewritten));
        return subset_replace_core(heap, interner, object, rewritten_id, value);
    }
    // GNU's character replacement exactly: indices resolve against the
    // names attribute progressively — each unmatched name extends the
    // vector once, duplicates within the same call resolving into the
    // slot the first occurrence created. The rewritten integer index
    // then flows through the ordinary machinery, the grown names
    // attaching to the result.
    if let Some(RObject::String(values)) = heap.object(index) {
        let index_texts: Vec<String> = values
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect();
        let mut names: Vec<String> = match get_attrib(heap, interner, object, "names") {
            Some(id) => match heap.object(id) {
                Some(RObject::String(entries)) => entries
                    .iter()
                    .map(|e| interner.string_text(*e).to_string())
                    .collect(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        let base_length = vector_length(heap, object).unwrap_or(0);
        if names.len() < base_length {
            names.resize(base_length, String::new());
        }
        let mut positions: Vec<i32> = Vec::new();
        let mut cur_len = base_length;
        let mut grew = false;
        for text in &index_texts {
            // Replacement names are not extraction subscripts: NA and the
            // empty string are both valid new-name payloads in GNU. Empty
            // existing names still never match (so empty appends another
            // empty name), while NA names do match existing NA names.
            match names.iter().position(|n| n == text && !n.is_empty()) {
                Some(pos) => positions.push(pos as i32 + 1),
                None => {
                    positions.push(cur_len as i32 + 1);
                    if names.len() <= cur_len {
                        names.resize(cur_len + 1, String::new());
                    }
                    names[cur_len] = text.clone();
                    cur_len += 1;
                    grew = true;
                }
            }
        }
        let rewritten = heap.alloc(RObject::Integer(positions));
        let result = subset_replace(heap, interner, object, rewritten, value)?;
        if grew {
            let interned: Vec<r_core::intern::InternedStr> =
                names.iter().map(|n| interner.intern_string(n)).collect();
            let names_vec = heap.alloc(RObject::String(interned));
            return copy_with_attrib(heap, interner, result, "names", names_vec)
                .map_err(|_e| EvalError::TypeError("names attach"));
        }
        return Ok(result);
    }
    // Resolve positions exactly as subsetting does, but out-of-range
    // positive indices extend rather than pad-NA-read.
    // GNU's NULL lattice exactly — assignment into NULL creating a fresh
    // vector of the replacement's type exactly as subscript.c arranges.
    let object =
        if matches!(heap.object(object), Some(RObject::Nil) | None) || object == ValueId::NIL {
            match heap.object(value) {
                Some(RObject::String(_)) => heap.alloc(RObject::String(Vec::new())),
                Some(RObject::Integer(_)) => heap.alloc(RObject::Integer(Vec::new())),
                Some(RObject::Logical(_)) => heap.alloc(RObject::Logical(Vec::new())),
                Some(RObject::Real(_)) => heap.alloc(RObject::Real(Vec::new())),
                Some(RObject::Complex(_)) => heap.alloc(RObject::Complex(Vec::new())),
                Some(RObject::Raw(_)) => heap.alloc(RObject::Raw(Vec::new())),
                Some(RObject::List(_)) => heap.alloc(RObject::List(Vec::new())),
                _ => object,
            }
        } else {
            object
        };
    let length =
        vector_length(heap, object).ok_or(EvalError::TypeError("replacement requires a vector"))?;
    enum Positions {
        Replace(Vec<usize>, usize),
    }
    let positions = match heap.object(index) {
        Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
            let values = values.clone();
            let is_logical = matches!(heap.object(index), Some(RObject::Logical(_)));
            if is_logical {
                let mut out = Vec::new();
                for i in 0..length.max(values.len()) {
                    let flag = values[i % values.len().max(1)];
                    if flag != 0 && flag != r_core::object::NA_INTEGER {
                        out.push(i);
                    }
                }
                Positions::Replace(out, values.len())
            } else if values
                .iter()
                .any(|v| *v < 0 && *v != r_core::object::NA_INTEGER)
            {
                let excluded: Vec<usize> = values
                    .iter()
                    .filter(|v| **v < 0 && **v != r_core::object::NA_INTEGER)
                    .map(|v| (-*v - 1) as usize)
                    .collect();
                Positions::Replace((0..length).filter(|i| !excluded.contains(i)).collect(), 0)
            } else {
                Positions::Replace(
                    values
                        .iter()
                        .filter(|v| **v > 0)
                        .map(|v| (*v - 1) as usize)
                        .collect(),
                    0,
                )
            }
        }
        Some(RObject::Real(values)) => {
            let truncs: Vec<i32> = values
                .iter()
                .map(|v| {
                    if v.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        *v as i32
                    }
                })
                .collect();
            let truncated = heap.alloc(RObject::Integer(truncs));
            return subset_replace(heap, interner, object, truncated, value);
        }
        // GNU's NULL index exactly — subscript.c's null subscript selects
        // nothing, the replacement a no-op returning the target unchanged.
        Some(RObject::Nil) | None => Positions::Replace(Vec::new(), 0),
        _ => return Err(EvalError::TypeError("unsupported replacement index")),
    };
    let Positions::Replace(positions, minimum_length) = positions;
    if positions.is_empty() {
        return Ok(object);
    }

    // GNU coercion discipline: target and replacement normalize to their
    /// common numeric rank before replacement — logical < integer < real.
    /// The vector widens when the replacement ranks higher; the replacement
    /// coerces when the target ranks higher. Strings are outside the slice.
    fn rank(heap: &Heap, value: ValueId) -> Option<u32> {
        match heap.object(value) {
            Some(RObject::Logical(_)) => Some(0),
            Some(RObject::Integer(_)) => Some(1),
            Some(RObject::Real(_)) => Some(2),
            Some(RObject::Complex(_)) => Some(3),
            Some(RObject::String(_)) => Some(4),
            _ => None,
        }
    }
    fn coerce(heap: &mut Heap, interner: &mut SymbolInterner, value: ValueId, to: u32) -> ValueId {
        let na_int = r_core::object::NA_INTEGER;
        let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
        match (heap.object(value), to) {
            (Some(RObject::Logical(v)), 1) => {
                let out: Vec<i32> = v.clone();
                heap.alloc(RObject::Integer(out))
            }
            (Some(RObject::Logical(v)), 2) => {
                let out: Vec<f64> = v
                    .iter()
                    .map(|x| if *x == na_int { na_real } else { *x as f64 })
                    .collect();
                heap.alloc(RObject::Real(out))
            }
            (Some(RObject::Integer(v)), 2) => {
                let out: Vec<f64> = v
                    .iter()
                    .map(|x| if *x == na_int { na_real } else { *x as f64 })
                    .collect();
                heap.alloc(RObject::Real(out))
            }
            (Some(RObject::Logical(v)), 3) | (Some(RObject::Integer(v)), 3) => {
                let out: Vec<r_core::object::RComplex> = v
                    .iter()
                    .map(|x| {
                        if *x == na_int {
                            r_core::object::RComplex {
                                r: na_real,
                                i: na_real,
                            }
                        } else {
                            r_core::object::RComplex {
                                r: *x as f64,
                                i: 0.0,
                            }
                        }
                    })
                    .collect();
                heap.alloc(RObject::Complex(out))
            }
            (Some(RObject::Real(v)), 3) => {
                let out: Vec<r_core::object::RComplex> = v
                    .iter()
                    .map(|x| {
                        if x.is_nan() {
                            r_core::object::RComplex {
                                r: na_real,
                                i: na_real,
                            }
                        } else {
                            r_core::object::RComplex { r: *x, i: 0.0 }
                        }
                    })
                    .collect();
                heap.alloc(RObject::Complex(out))
            }
            // Character widening exactly as GNU: logicals use their
            // TRUE/FALSE spellings rather than the integer codes, while NA
            // of either input type reads the NA string sentinel.
            (Some(RObject::Logical(v)), 4) => {
                let out: Vec<r_core::intern::InternedStr> = v
                    .iter()
                    .map(|x| {
                        if *x == na_int {
                            interner.intern_string("\0NA")
                        } else {
                            interner.intern_string(if *x != 0 { "TRUE" } else { "FALSE" })
                        }
                    })
                    .collect();
                heap.alloc(RObject::String(out))
            }
            (Some(RObject::Integer(v)), 4) => {
                let out: Vec<r_core::intern::InternedStr> = v
                    .iter()
                    .map(|x| {
                        if *x == na_int {
                            interner.intern_string("\0NA")
                        } else {
                            interner.intern_string(&x.to_string())
                        }
                    })
                    .collect();
                heap.alloc(RObject::String(out))
            }
            (Some(RObject::Real(v)), 4) => {
                let out: Vec<r_core::intern::InternedStr> = v
                    .iter()
                    .map(|x| {
                        if x.is_nan() {
                            interner.intern_string("\0NA")
                        } else {
                            interner.intern_string(&r_core::print::format_real(*x))
                        }
                    })
                    .collect();
                heap.alloc(RObject::String(out))
            }
            (Some(RObject::Complex(v)), 4) => {
                let out: Vec<r_core::intern::InternedStr> = v
                    .iter()
                    .map(|x| {
                        if x.r.is_nan() {
                            interner.intern_string("\0NA")
                        } else {
                            interner.intern_string(&format!(
                                "{}{}{}i",
                                r_core::print::format_real(x.r),
                                if x.i >= 0.0 { "+" } else { "" },
                                r_core::print::format_real(x.i)
                            ))
                        }
                    })
                    .collect();
                heap.alloc(RObject::String(out))
            }
            _ => value,
        }
    }
    let (target_rank, replacement_rank) = match (rank(heap, object), rank(heap, value)) {
        (Some(a), Some(b)) => (a, b),
        _ => (0, 0),
    };
    let (object, value) = if target_rank > 0 || replacement_rank > 0 {
        let common = target_rank.max(replacement_rank);
        (
            coerce(heap, interner, object, common),
            coerce(heap, interner, value, common),
        )
    } else {
        (object, value)
    };

    // GNU's attribute fidelity exactly: replacement preserves the
    // object's names through the reconstruction the typed path performs.
    let source_name_entries: Option<Vec<r_core::intern::InternedStr>> =
        match get_attrib(heap, interner, object, "names") {
            Some(id) => match heap.object(id) {
                Some(RObject::String(entries)) => Some(entries.clone()),
                _ => None,
            },
            None => None,
        };
    // Matrix shape attributes carry through replacement exactly as GNU —
    // dim and dimnames riding alongside names.
    let source_dim = get_attrib(heap, interner, object, "dim");
    let source_dimnames = get_attrib(heap, interner, object, "dimnames");
    macro_rules! replace_typed {
        ($variant:ident, $na:expr) => {
            match (heap.object(object), heap.object(value)) {
                (Some(RObject::$variant(target)), Some(RObject::$variant(replacements))) => {
                    if replacements.is_empty() {
                        return Err(EvalError::TypeError("replacement has length zero").into());
                    }
                    let mut out = target.clone();
                    let replacements = replacements.clone();
                    let required = positions
                        .iter()
                        .max()
                        .map(|m| m + 1)
                        .unwrap_or(0)
                        .max(minimum_length);
                    while out.len() < required {
                        out.push($na);
                    }
                    for (n, pos) in positions.iter().enumerate() {
                        out[*pos] = replacements[n % replacements.len()];
                    }
                    let mut result = heap.alloc(RObject::$variant(out));
                    if let Some(dim) = source_dim {
                        result = copy_with_attrib(heap, interner, result, "dim", dim)
                            .map_err(|_e| EvalError::TypeError("dim attach"))?;
                    }
                    if let Some(dimnames) = source_dimnames {
                        result = copy_with_attrib(heap, interner, result, "dimnames", dimnames)
                            .map_err(|_e| EvalError::TypeError("dimnames attach"))?;
                    }
                    if let Some(entries) = &source_name_entries {
                        // The names extend alongside the vector exactly
                        // as GNU — growth padding empty entries.
                        let mut name_texts: Vec<r_core::intern::InternedStr> = entries.clone();
                        while name_texts.len() < required {
                            name_texts.push(interner.intern_string(""));
                        }
                        let names_vec = heap.alloc(RObject::String(name_texts));
                        return copy_with_attrib(heap, interner, result, "names", names_vec)
                            .map_err(|_e| EvalError::TypeError("names attach"));
                    }
                    return Ok(result);
                }
                _ => {}
            }
        };
    }
    replace_typed!(Logical, r_core::object::NA_INTEGER);
    replace_typed!(Integer, r_core::object::NA_INTEGER);
    replace_typed!(Real, f64::from_bits(r_core::object::NA_REAL_BITS));
    replace_typed!(Raw, 0u8);
    replace_typed!(
        Complex,
        r_core::object::RComplex {
            r: f64::from_bits(r_core::object::NA_REAL_BITS),
            i: f64::from_bits(r_core::object::NA_REAL_BITS)
        }
    );
    // String replacement: the NA sentinel interned per position exactly
    // as the object model represents NA_character_.
    if let (Some(RObject::String(target)), Some(RObject::String(replacements))) =
        (heap.object(object), heap.object(value))
    {
        if replacements.is_empty() {
            return Err(EvalError::TypeError("replacement has length zero"));
        }
        let mut out = target.clone();
        let replacements = replacements.clone();
        let required = positions
            .iter()
            .max()
            .map(|m| m + 1)
            .unwrap_or(0)
            .max(minimum_length);
        while out.len() < required {
            out.push(interner.intern_string("\0NA"));
        }
        for (n, pos) in positions.iter().enumerate() {
            out[*pos] = replacements[n % replacements.len()];
        }
        let result = heap.alloc(RObject::String(out));
        if let Some(entries) = &source_name_entries {
            let mut name_texts: Vec<r_core::intern::InternedStr> = entries.clone();
            while name_texts.len() < required {
                name_texts.push(interner.intern_string(""));
            }
            let names_vec = heap.alloc(RObject::String(name_texts));
            return copy_with_attrib(heap, interner, result, "names", names_vec)
                .map_err(|_e| EvalError::TypeError("names attach"));
        }
        return Ok(result);
    }
    // Language replacement exactly as GNU's pairlist writing arranges —
    // the object decomposes, the replacement flows through the list
    // machinery, and the result rebuilds into the call shape.
    if matches!(heap.object(object), Some(RObject::Language { .. })) {
        let elements = language_elements(heap, object);
        let list_form = heap.alloc(RObject::List(elements));
        let integer_positions: Vec<i32> = positions.iter().map(|p| *p as i32 + 1).collect();
        let rewritten = heap.alloc(RObject::Integer(integer_positions));
        let replaced = subset_replace(heap, interner, list_form, rewritten, value)?;
        if let Some(RObject::List(items)) = heap.object(replaced).cloned() {
            return Ok(language_rebuild(heap, &items));
        }
        return Ok(replaced);
    }
    // List replacement exactly as GNU: positions replace or extend
    // elements, NULL padding the gaps, the value coercing through
    // as.list semantics — atomic vectors distributing their elements,
    // length-one values recycling across the positions.
    if let Some(RObject::List(target)) = heap.object(object).cloned() {
        // GNU's deletion lattice exactly — a NULL replacement removes the
        // positions outright, the names vector shrinking alongside.
        if value == ValueId::NIL {
            let mut out: Vec<ValueId> = Vec::new();
            for (i, item) in target.iter().enumerate() {
                if !positions.contains(&i) {
                    out.push(*item);
                }
            }
            let result = heap.alloc(RObject::List(out));
            if let Some(entries) = &source_name_entries {
                let kept: Vec<r_core::intern::InternedStr> = entries
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !positions.contains(i))
                    .map(|(_, e)| *e)
                    .collect();
                let names_vec = heap.alloc(RObject::String(kept));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(|_e| EvalError::TypeError("names attach"));
            }
            return Ok(result);
        }
        let elements: Vec<ValueId> = match heap.object(value) {
            Some(RObject::List(items)) => items.clone(),
            _ => {
                let vlen = vector_length(heap, value).unwrap_or(0);
                if vlen == 0 {
                    Vec::new()
                } else if vlen == 1 {
                    vec![single_bracket_replacement_element(heap, value)]
                } else {
                    let mut parts = Vec::with_capacity(vlen);
                    for i in 0..vlen {
                        parts.push(
                            extract_elements(heap, interner, value, &[i])
                                .map_err(|_e| EvalError::TypeError("element extract"))?,
                        );
                    }
                    parts
                }
            }
        };
        if !elements.is_empty() {
            let mut out = target.clone();
            let required = positions
                .iter()
                .max()
                .map(|m| m + 1)
                .unwrap_or(0)
                .max(minimum_length);
            while out.len() < required {
                out.push(ValueId::NIL);
            }
            for (n, pos) in positions.iter().enumerate() {
                out[*pos] = elements[n % elements.len()];
            }
            let result = heap.alloc(RObject::List(out));
            if let Some(entries) = &source_name_entries {
                let mut name_texts: Vec<r_core::intern::InternedStr> = entries.clone();
                while name_texts.len() < required {
                    name_texts.push(interner.intern_string(""));
                }
                let names_vec = heap.alloc(RObject::String(name_texts));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(|_e| EvalError::TypeError("names attach"));
            }
            return Ok(result);
        }
    }
    // Atomic vectors cannot store a NULL element. Once a genuine position
    // was selected, GNU reports the zero-length replacement rather than
    // the type-promotion fallback.
    if value == ValueId::NIL && !positions.is_empty() {
        return Err(EvalError::TypeError("replacement has length zero"));
    }
    // Integer object with real value: GNU widens the whole vector to real.
    Err(EvalError::TypeError("replacement type mismatch"))
}
