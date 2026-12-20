//! Function curves and multi-series matrix plots — `curve` and `matplot`.

use crate::drawing::lines_primitive;
use crate::par::{dots_value, graphics_call_args, plot_new_primitive, plot_window_primitive};
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{
    copy_with_attrib, eval_matched_args_dots, logical_scalar, pairlist_parts, reals_of_value,
};

/// curve(expr, from, to, n, add, type, xname) — GNU's data path:
/// the raw expression evaluates once over the sequence vector in a
/// data environment binding xname exactly as eval(expr, envir=list).
/// Returns the invisible x/y list.
pub fn curve_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The raw first element is the unevaluated expression exactly as
    // substitute(expr) captures it. Bytecode callers wrap non-special
    // primitive arguments in an unforced promise (possibly holding a
    // compiled chunk whose constant pool slot 0 is the source AST), so
    // unwrap both before inspecting the expression.
    let raw_expr = match heap.object(args) {
        Some(RObject::Pairlist { car, .. }) => *car,
        _ => ValueId::NIL,
    };
    let raw_expr = match heap.object(raw_expr) {
        Some(RObject::Promise { expr, value, .. }) if *value == ValueId::UNBOUND => {
            match heap.object(*expr) {
                Some(RObject::Bytecode(chunk)) => chunk.constants.first().copied().unwrap_or(*expr),
                _ => *expr,
            }
        }
        _ => raw_expr,
    };
    // The expression itself must never evaluate in the caller
    // environment — match the remaining arguments against GNU's curve
    // formals after expr, with graphical parameters tolerated in dots.
    let tail_args = match heap.object(args) {
        Some(RObject::Pairlist { cdr, .. }) => *cdr,
        _ => ValueId::NIL,
    };
    let (curve_slots, curve_dots) = eval_matched_args_dots(
        heap,
        interner,
        tail_args,
        caller_env,
        &[
            "from", "to", "n", "add", "type", "xname", "xlab", "ylab", "log", "xlim",
        ],
    )?;
    let from_v = curve_slots[0];
    let to_v = curve_slots[1];
    let n_v = curve_slots[2];
    let add_v = curve_slots[3];
    let xname_v = curve_slots[5];
    // GNU's addF <- identical(add, FALSE) inverted: NA is *not* FALSE,
    // so add = NA enters adding mode exactly as TRUE does — the
    // regression curve(cos, add = NA) encodes since R 2.14.0.
    let adding = match add_v {
        None => false,
        Some(v) => match heap.object(v) {
            Some(RObject::Logical(vals)) => !(vals.len() == 1 && vals[0] == 0),
            _ => true,
        },
    };
    // Adding mode reads missing from/to off the existing plot's usr
    // exactly as GNU; a fresh curve defaults 0 and 1.
    let usr_now = match heap.graphics.query("usr") {
        Some(r_core::graphics::layout::ParValue::Real(vals)) if vals.len() >= 2 => {
            Some((vals[0], vals[1]))
        }
        _ => None,
    };
    let from = from_v
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(if adding {
            usr_now.map(|u| u.0).unwrap_or(0.0)
        } else {
            0.0
        });
    let to = to_v
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(if adding {
            usr_now.map(|u| u.1).unwrap_or(1.0)
        } else {
            1.0
        });
    let n = n_v
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(101.0) as usize;
    let xname = match xname_v.and_then(|v| heap.object(v).cloned()) {
        Some(RObject::String(vals)) => interner.string_text(vals[0]).to_string(),
        _ => "x".to_string(),
    };
    // seq.int(from, to, length.out = n) exactly as GNU.
    let xs: Vec<f64> = if n <= 1 {
        vec![from]
    } else {
        // GNU seq.int arithmetic exactly: multiply before divide —
        // the fp ordering is observable in the endpoint ulps.
        (0..n)
            .map(|i| from + (to - from) * i as f64 / (n - 1) as f64)
            .collect()
    };
    // GNU's name-to-call rewriting exactly: a bare function name
    // becomes the call `fn(x)` over the xname symbol — curve(sin)
    // plots sin over the grid rather than evaluating to the function
    // object itself.
    let raw_expr = match heap.object(raw_expr) {
        Some(RObject::Symbol { .. }) => {
            let xsym = heap.alloc(RObject::Symbol {
                name: interner.intern_symbol(&xname),
                value: ValueId::NIL,
                internal: ValueId::NIL,
            });
            let arg_node = heap.alloc(RObject::Pairlist {
                car: xsym,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            heap.alloc(RObject::Language {
                car: raw_expr,
                cdr: arg_node,
                tag: ValueId::NIL,
            })
        }
        _ => raw_expr,
    };
    // Data environment binding xname to the whole vector — vectorized
    // evaluation exactly as GNU's eval(expr, envir = ll).
    let data_env = r_core::env::new_environment(heap, caller_env);
    let x_obj = heap.alloc(RObject::Real(xs.clone()));
    let sym = interner.intern_symbol(&xname);
    let _ = r_core::env::define(heap, data_env, sym, x_obj);
    let y_value = eval(heap, interner, raw_expr, data_env)?;
    let y_value = force_if_promise(heap, interner, y_value)?;
    let ys = reals_of_value(heap, y_value).map_err(RSignal::from)?;
    if ys.len() != xs.len() {
        return Err(
            EvalError::TypeError("'expr' did not evaluate to an object of length 'n'").into(),
        );
    }
    // Rendering: adding mode draws lines over the existing window
    // exactly as GNU — plot.new and plot.window never run, so usr
    // and the axis state survive untouched.
    if !adding {
        let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
            heap.alloc(RObject::Pairlist {
                car: v,
                cdr: rest,
                tag: ValueId::NIL,
            })
        };
        let ymin = ys
            .iter()
            .copied()
            .filter(|y| y.is_finite())
            .fold(f64::INFINITY, f64::min);
        let ymax = ys
            .iter()
            .copied()
            .filter(|y| y.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
        let xlim_obj = heap.alloc(RObject::Real(vec![from, to]));
        let ylim_obj = heap.alloc(RObject::Real(vec![ymin, ymax]));
        let win_args = {
            let second = cell(ylim_obj, ValueId::NIL, heap);
            cell(xlim_obj, second, heap)
        };
        plot_window_primitive(heap, interner, win_args, caller_env)?;
    }
    // lines(x, y) through the primitive — type l exactly as default.
    // The line-specific graphical parameters in dots are genuine lines()
    // arguments; the remaining dots (ann, panel.first, and friends) are
    // tolerated until curve's full plot() composition exists.
    {
        let xs_obj = heap.alloc(RObject::Real(xs.clone()));
        let ys_obj = heap.alloc(RObject::Real(ys.clone()));
        let mut named: Vec<(&str, ValueId)> = Vec::new();
        for name in ["col", "lty", "lwd"] {
            if let Some(value) = dots_value(&curve_dots, name) {
                named.push((name, value));
            }
        }
        let line_args = graphics_call_args(heap, interner, &[xs_obj, ys_obj], &named);
        let _ = lines_primitive(heap, interner, line_args, caller_env);
    }
    // Invisible list(x = x, y = y) exactly as GNU.
    let x_out = heap.alloc(RObject::Real(xs));
    let y_out = heap.alloc(RObject::Real(ys));
    let list = heap.alloc(RObject::List(vec![x_out, y_out]));
    let names_vec: Vec<r_core::intern::InternedStr> = ["x", "y"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let names_obj = heap.alloc(RObject::String(names_vec));
    let with_names = copy_with_attrib(heap, interner, list, "names", names_obj)?;
    heap.eval.visible = false;
    Ok(with_names)
}

/// matplot(x, y, type, col) — GNU's single-argument form: the matrix
/// columns become series against seq_len(nrow), colors cycling 1:6
/// exactly as the default.
pub fn matplot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // matlines/matpoints forward missing `x` or `y` promises into matplot(),
    // so walk the raw argument list tolerating missing arguments and honoring
    // `add = TRUE`.
    let mut x_arg: Option<ValueId> = None;
    let mut y_arg: Option<ValueId> = None;
    let mut add = false;
    let mut positional: Vec<Option<ValueId>> = Vec::new();
    let mut cursor = args;
    let is_missing_arg_expr = |heap: &Heap, mut expr: ValueId, mut env: ValueId| -> bool {
        for _ in 0..32 {
            if expr == ValueId::MISSING {
                return true;
            }
            match heap.object(expr) {
                Some(RObject::Symbol { name, .. }) => {
                    let Some((_, binding)) = r_core::env::lookup(heap, env, *name) else {
                        return false;
                    };
                    if binding.value == ValueId::MISSING && binding.omitted {
                        return true;
                    }
                    if let Some(RObject::Promise {
                        expr: pexpr,
                        env: penv,
                        value,
                    }) = heap.object(binding.value)
                    {
                        if *value == ValueId::MISSING {
                            return true;
                        }
                        if *value == ValueId::UNBOUND {
                            expr = *pexpr;
                            env = *penv;
                            continue;
                        }
                    }
                    return false;
                }
                Some(RObject::Promise {
                    expr: pexpr,
                    env: penv,
                    value,
                }) => {
                    if *value == ValueId::MISSING {
                        return true;
                    }
                    if *value == ValueId::UNBOUND {
                        expr = *pexpr;
                        env = *penv;
                        continue;
                    }
                    return false;
                }
                _ => return false,
            }
        }
        false
    };
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = if is_missing_arg_expr(heap, car, caller_env) {
            None
        } else {
            match eval(heap, interner, car, caller_env) {
                Ok(v) => match force_if_promise(heap, interner, v) {
                    Ok(val) if val != ValueId::MISSING => Some(val),
                    Ok(_) => None,
                    Err(RSignal::Error(err))
                        if matches!(
                            err.as_ref(),
                            EvalError::MissingArgument(_) | EvalError::GetMissingArgument(_)
                        ) =>
                    {
                        None
                    }
                    Err(err) => return Err(err),
                },
                Err(RSignal::Error(err))
                    if matches!(
                        err.as_ref(),
                        EvalError::MissingArgument(_) | EvalError::GetMissingArgument(_)
                    ) =>
                {
                    None
                }
                Err(err) => return Err(err),
            }
        };
        match tag_name.as_deref() {
            Some("x") => x_arg = evaluated,
            Some("y") => y_arg = evaluated,
            Some("add") => {
                if let Some(v) = evaluated {
                    add = logical_scalar(heap, v);
                }
            }
            None => positional.push(evaluated),
            _ => {}
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if x_arg.is_none() && !positional.is_empty() {
        x_arg = positional.remove(0);
    }
    if y_arg.is_none() && !positional.is_empty() {
        y_arg = positional.remove(0);
    }
    let (explicit_x, input) = match (x_arg, y_arg) {
        (Some(x), Some(y)) => (Some(x), y),
        (Some(x), None) => (None, x),
        (None, Some(y)) => (None, y),
        (None, None) => {
            return Err(EvalError::Condition(
                "must specify at least one of 'x' and 'y'".to_string(),
            )
            .into());
        }
    };
    // Columns spread from the dim attribute exactly as GNU's matrix
    // handling; a bare vector is one column.
    let (vals, nrow, ncol) = if let Some(dim_id) = get_attrib(heap, interner, input, "dim") {
        if let Some(RObject::Integer(dims)) = heap.object(dim_id).cloned() {
            if dims.len() == 2 {
                let v = reals_of_value(heap, input).map_err(RSignal::from)?;
                (v, dims[0] as usize, dims[1] as usize)
            } else {
                let v = reals_of_value(heap, input).map_err(RSignal::from)?;
                let n = v.len();
                (v, n, 1)
            }
        } else {
            let v = reals_of_value(heap, input).map_err(RSignal::from)?;
            let n = v.len();
            (v, n, 1)
        }
    } else {
        let v = reals_of_value(heap, input).map_err(RSignal::from)?;
        let n = v.len();
        (v, n, 1)
    };
    let xs: Vec<f64> = if let Some(xv) = explicit_x {
        let xvals = reals_of_value(heap, xv).map_err(RSignal::from)?;
        if xvals.len() >= nrow {
            xvals[..nrow].to_vec()
        } else {
            (1..=nrow).map(|i| i as f64).collect()
        }
    } else {
        (1..=nrow).map(|i| i as f64).collect()
    };
    let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
        heap.alloc(RObject::Pairlist {
            car: v,
            cdr: rest,
            tag: ValueId::NIL,
        })
    };
    if !add {
        // Frame over the full ranges exactly as matplot's internal plot.
        let xmin = xs
            .iter()
            .copied()
            .filter(|x| x.is_finite())
            .fold(f64::INFINITY, f64::min);
        let xmax = xs
            .iter()
            .copied()
            .filter(|x| x.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        let ymin = vals
            .iter()
            .copied()
            .filter(|y| y.is_finite())
            .fold(f64::INFINITY, f64::min);
        let ymax = vals
            .iter()
            .copied()
            .filter(|y| y.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
        let xlim_obj = heap.alloc(RObject::Real(vec![xmin, xmax]));
        let ylim_obj = heap.alloc(RObject::Real(vec![ymin, ymax]));
        let win_args = {
            let second = cell(ylim_obj, ValueId::NIL, heap);
            cell(xlim_obj, second, heap)
        };
        plot_window_primitive(heap, interner, win_args, caller_env)?;
    }
    // Each column a series, colors cycling through the palette
    // positions 1:6 exactly as GNU's default col.
    for c in 0..ncol {
        let mut col_vals: Vec<f64> = Vec::new();
        for r in 0..nrow {
            col_vals.push(vals.get(c * nrow + r).copied().unwrap_or(f64::NAN));
        }
        let xs_obj = heap.alloc(RObject::Real(xs.clone()));
        let ys_obj = heap.alloc(RObject::Real(col_vals));
        let col_index = heap.alloc(RObject::Real(vec![(c % 6 + 1) as f64]));
        let line_args = {
            let col_cell = cell(col_index, ValueId::NIL, heap);
            let y_cell = cell(ys_obj, col_cell, heap);
            cell(xs_obj, y_cell, heap)
        };
        let _ = lines_primitive(heap, interner, line_args, caller_env);
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}
