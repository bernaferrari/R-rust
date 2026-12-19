//! S3 generic entry points for primitive graphics functions (`plot`, `lines`, `points`, `boxplot`).

use super::super::*;
use super::s3_lookup::{apply_primitive_method, class_vector, lookup_method_function_in_chain};

/// Registered-method table for the graphics generics whose
/// rport entry points are primitive rather than the GNU R-level generic
/// closures. plot's known generic home is base; lines and points belong to
/// graphics exactly as .knownS3Generics arranges.
fn primitive_graphics_method_table(
    heap: &Heap,
    interner: &mut SymbolInterner,
    generic: &str,
) -> Option<ValueId> {
    if generic == "plot" {
        return heap.packages.base_env_id.and_then(|base| {
            r_core::env::lookup_in_frame(heap, base, interner.intern_symbol(".__S3MethodsTable__."))
                .map(|binding| binding.value)
        });
    }
    if matches!(generic, "lines" | "points" | "boxplot") {
        return heap
            .packages
            .namespace_runtime
            .get("graphics")
            .and_then(|runtime| runtime.s3methods_env);
    }
    None
}

/// Resolve one registered method in the generic-home table, forcing the
/// delayed namespace binding only after the user-visible search chain has
/// been exhausted exactly as GNU's S3 method lookup arranges.
fn registered_graphics_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    sym: r_core::intern::SymId,
) -> Result<Option<ValueId>, RSignal> {
    let Some(table) = primitive_graphics_method_table(heap, interner, generic) else {
        return Ok(None);
    };
    let Some(binding) = r_core::env::lookup_in_frame(heap, table, sym) else {
        return Ok(None);
    };
    let method = force_if_promise(heap, interner, binding.value)?;
    if matches!(
        heap.object(method),
        Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
    ) {
        Ok(Some(method))
    } else {
        Ok(None)
    }
}

/// Shared DispatchOrEval probe for the primitive graphics generics. Every
/// supplied expression rides as one promise; the first promise is forced
/// once for the class probe; a specific method receives the same promise list;
/// the primitive fallback receives it unchanged. Default methods are
/// deliberately not resolved here: rport's primitive is the default
/// implementation, while the packaged plot.default/lines.default closures
/// still rely on native entry points outside the portable runtime.
fn graphics_s3_probe(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(Option<ValueId>, ValueId), RSignal> {
    let mut items: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let cell = if car == ValueId::MISSING
            || matches!(heap.object(car), Some(RObject::Promise { .. }))
        {
            car
        } else {
            r_core::eval::new_promise(heap, car, caller_env)
        };
        items.push((cell, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let mut promised_args = ValueId::NIL;
    for (cell, tag) in items.iter().rev() {
        promised_args = heap.alloc(RObject::Pairlist {
            car: *cell,
            cdr: promised_args,
            tag: *tag,
        });
    }
    if let Some((first_cell, _)) = items.first()
        && *first_cell != ValueId::MISSING
    {
        let object = force_if_promise(heap, interner, *first_cell)?;
        let classes = class_vector(heap, interner, object);
        for (index, class) in classes.iter().enumerate() {
            if class == "default" {
                continue;
            }
            let sym = interner.intern_symbol(&format!("{generic}.{class}"));
            let mut method = lookup_method_function_in_chain(heap, interner, caller_env, sym)?;
            if method.is_none() {
                method = registered_graphics_method(heap, interner, generic, sym)?;
            }
            if let Some(method) = method {
                let remaining: Vec<String> = if index < classes.len() {
                    classes[index + 1..].to_vec()
                } else {
                    Vec::new()
                };
                heap.eval
                    .s3_dispatch
                    .push((generic.to_string(), object, remaining));
                let result =
                    apply_primitive_method(heap, interner, method, promised_args, caller_env, sym);
                heap.eval.s3_dispatch.pop();
                return result.map(|value| (Some(value), promised_args));
            }
        }
    }
    Ok((None, promised_args))
}

fn graphics_generic_or_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    args: ValueId,
    caller_env: ValueId,
    primitive: fn(&mut Heap, &mut SymbolInterner, ValueId, ValueId) -> EvalResult,
) -> EvalResult {
    let (dispatched, promised_args) = graphics_s3_probe(heap, interner, generic, args, caller_env)?;
    if let Some(result) = dispatched {
        return Ok(result);
    }
    // The fallback may return statistics visibly when plot = FALSE.
    primitive(heap, interner, promised_args, caller_env)
}

/// plot.default draws natively, but plot.xy validates the type after
/// panel.first. Keep the warning and error visible to R condition handlers.
fn plot_xy_type(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: Option<ValueId>,
    caller_env: ValueId,
) -> Result<String, RSignal> {
    let Some(value) = value.filter(|v| *v != ValueId::NIL) else {
        return Ok("p".into());
    };
    let text = coercion::coerce_character(heap, interner, value)?;
    let kind = match heap.object(text) {
        Some(RObject::String(v)) if v.len() == 1 => interner.string_text(v[0]).to_owned(),
        _ => String::new(),
    };
    let first = kind.chars().next().filter(|_| kind != "\0NA");
    let valid = first.is_some_and(|c| "lobcsShpn".contains(c));
    if valid && kind.len() == 1 {
        return Ok(kind);
    }

    // Reconstruct the call from the formals of plot.default. Its arguments
    // are symbols, so reporting a condition never re-evaluates user input.
    let mut symbol = |heap: &mut Heap, name: &str| {
        heap.alloc(RObject::Symbol {
            name: interner.intern_symbol(name),
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    };
    let mut args = ValueId::NIL;
    for name in ["...", "type", "xy"] {
        let car = symbol(heap, name);
        args = heap.alloc(RObject::Pairlist {
            car,
            cdr: args,
            tag: ValueId::NIL,
        });
    }
    let car = symbol(heap, "plot.xy");
    let call = heap.alloc(RObject::Language {
        car,
        cdr: args,
        tag: ValueId::NIL,
    });
    let roots = heap.eval.eval_roots.frame();
    roots.protect(call);
    if first.is_some() && kind.chars().nth(1).is_some() {
        signal_warning_with_call(
            heap,
            interner,
            &format!("plot type '{kind}' will be truncated to first character"),
            caller_env,
            call,
        )?;
    }
    if valid {
        return Ok(kind.chars().take(1).collect());
    }
    let frame =
        r_core::eval::TraceFrame::named(interner.intern_symbol("plot.default"), ValueId::NIL);
    r_core::eval::set_error_call_with_frames(heap, interner, call, &[frame]);
    let message = match first {
        None => "invalid plot type".to_string(),
        Some(c) => format!("invalid plot type '{c}'"),
    };
    Err(EvalError::Condition(message).into())
}
/// Drain queued warnings from `plot.window(...)` or `axis(...)` sub-calls
/// inside `plot_primitive` with GNU's nested call attribution.
fn flush_plot_warnings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    site: r_graphics::PlotCallSite,
) -> Result<(), RSignal> {
    let drained = heap.math.warnings.drain();
    if drained.is_empty() {
        return Ok(());
    }
    let sym = |heap: &mut Heap, interner: &mut SymbolInterner, name: &str| {
        heap.alloc(RObject::Symbol {
            name: interner.intern_symbol(name),
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    };
    let call = match site {
        r_graphics::PlotCallSite::PlotWindow => {
            let dots = sym(heap, interner, "...");
            let args = heap.alloc(RObject::Pairlist {
                car: dots,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let head = sym(heap, interner, "plot.window");
            heap.alloc(RObject::Language {
                car: head,
                cdr: args,
                tag: ValueId::NIL,
            })
        }
        r_graphics::PlotCallSite::Axis => {
            let dots = sym(heap, interner, "...");
            let mut args = heap.alloc(RObject::Pairlist {
                car: dots,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            for name in ["labels", "at", "side"] {
                let val = sym(heap, interner, name);
                let tag = sym(heap, interner, name);
                args = heap.alloc(RObject::Pairlist {
                    car: val,
                    cdr: args,
                    tag,
                });
            }
            let head = sym(heap, interner, "axis");
            heap.alloc(RObject::Language {
                car: head,
                cdr: args,
                tag: ValueId::NIL,
            })
        }
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(call);
    for msg in drained {
        signal_warning_with_call(heap, interner, msg.trim_end_matches('\n'), caller_env, call)?;
    }
    Ok(())
}

/// plot(x, ...) as GNU arranges it — a generic: classed objects route to
/// plot.<class> through the method-lookup chain exactly as UseMethod does,
/// and only the default fallthrough reaches the drawing primitive. The
/// method's own visibility governs the result exactly as GNU's dispatch.
pub fn plot_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    graphics_generic_or_primitive(
        heap,
        interner,
        "plot",
        args,
        caller_env,
        |heap, interner, args, caller_env| {
            plot_primitive(
                heap,
                interner,
                args,
                caller_env,
                plot_xy_type,
                flush_plot_warnings,
            )
        },
    )
}

/// lines(x, ...) is a graphics S3 generic in GNU even though the portable
/// default drawing path is primitive here.
pub fn lines_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    graphics_generic_or_primitive(heap, interner, "lines", args, caller_env, lines_primitive)
}

/// points(x, ...) follows GNU's graphics S3 generic dispatch, delegating
/// the unclassed default to graphics::points.default (plot.xy + xy.coords)
/// when available so pch/lty/col validation and error calls match GNU.
pub fn points_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (dispatched, promised_args) =
        graphics_s3_probe(heap, interner, "points", args, caller_env)?;
    if let Some(result) = dispatched {
        return Ok(result);
    }
    let sym = interner.intern_symbol("points.default");
    let mut method = lookup_method_function_in_chain(heap, interner, caller_env, sym)?;
    if method.is_none() {
        method = registered_graphics_method(heap, interner, "points", sym)?;
    }
    if let Some(method) = method {
        return apply_primitive_method(heap, interner, method, promised_args, caller_env, sym);
    }
    points_primitive(heap, interner, promised_args, caller_env)
}

/// boxplot(x, ...) is GNU's graphics S3 generic exactly as plot arranges —
/// classed input routes to boxplot.<class> through the method chain and
/// the registered namespace table, with unclassed vectors falling through to
/// the primitive exactly as boxplot.default arranges.
pub fn boxplot_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    graphics_generic_or_primitive(
        heap,
        interner,
        "boxplot",
        args,
        caller_env,
        boxplot_primitive,
    )
}
