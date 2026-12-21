//! `.External` dispatch for symbolic differentiation (`deriv`, `deriv3`, `D`).

use super::super::*;

/// The stats .External entries receive evaluated values. Keep every
/// operand rooted through later promise forcing, warnings, and construction.
/// In particular a compact Hessian flag must not be expanded into a vector.
pub(in crate::primitives) fn derivative_external(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(caller_env);
    let mut values = [ValueId::NIL; 5];
    for (&expr, slot) in args.iter().zip(&mut values) {
        let value = eval(heap, interner, expr, caller_env)?;
        *slot = roots.protect(force_if_promise(heap, interner, value)?);
    }
    let [mut expr, names, function_arg, tag, hessian] = values;
    if args.len() == 5 {
        let request = r_stats::deriv::DerivativeRequest {
            expr,
            names,
            function_arg,
            tag,
            hessian,
            global_env: heap.packages.global_env_id.unwrap_or(caller_env),
        };
        return r_stats::deriv::deriv_primitive(heap, interner, request).map_err(RSignal::from);
    }
    if let Some(RObject::Expression(items)) = heap.object(expr) {
        expr = *items.first().ok_or(EvalError::TypeError(
            "attempt access index 0/0 in VECTOR_ELT",
        ))?;
    }
    // NULL is an immediate handle with no arena slot. GNU accepts it
    // as language and the derivative table returns NA_real_.
    if expr != ValueId::NIL
        && !matches!(
            heap.object(expr),
            Some(
                RObject::Language { .. }
                    | RObject::Symbol { .. }
                    | RObject::Nil
                    | RObject::Logical(_)
                    | RObject::Real(_)
                    | RObject::Integer(_)
                    | RObject::Complex(_)
                    | RObject::Altrep(_)
            )
        )
    {
        return Err(EvalError::Condition(format!(
            "expression must not be type '{}'",
            types::type_name(heap, expr)
        ))
        .into());
    }
    let Some(RObject::String(text)) = heap.object(names) else {
        return Err(EvalError::TypeError("variable must be a character string").into());
    };
    let Some(&name) = text.first() else {
        return Err(EvalError::TypeError("variable must be a character string").into());
    };
    if text.len() > 1 {
        conditions::signal_warning(
            heap,
            interner,
            "only the first element is used as variable name",
            caller_env,
        )?;
    }
    let var = interner.string_text(name).to_owned();
    if var.is_empty() {
        return Err(EvalError::TypeError("attempt to use zero-length variable name").into());
    }
    r_stats::deriv::d_primitive(heap, interner, expr, &var).map_err(RSignal::from)
}

#[cfg(test)]
mod derivative_tests {
    use crate::session::Session;

    #[test]
    fn derivative_methods_build_reusable_graphs_and_recover_from_errors() {
        let mut session = Session::try_new().expect("initialize session");
        session.eval_script(r#"
f <- deriv3(~ x * y + x ^ 2, c("x","y"), c("y","x"))
z <- f(3,2)
stopifnot(identical(names(formals(f)), c("y","x")), identical(as.vector(attr(z, "gradient")),c(7,2)),
          identical(as.vector(attr(z,"hessian")), c(2,1,1,0)))
g <- deriv3(quote(x*y+x^2), c("x","y"), function(x=2,y=3) NULL)
stopifnot(identical(g(),z))
h <- deriv(quote(x^2), "x", hessian=0:1000000000)
stopifnot(identical(D(NULL, "x"), NA_real_), identical(D(expression(NULL), "x"), NA_real_))
stopifnot(identical(D(quote(0^x), "x"), 0))
stopifnot(identical(D(as.call(list(as.name("^"), quote(x), c(2, 3))), "x"),
                    as.call(list(as.name("*"), c(2, 3), quote(x)))))
msg <- function(x) tryCatch(x, error=function(e) conditionMessage(e))
stopifnot(identical(msg(D(quote(x),character())), "variable must be a character string"))
stopifnot(identical(msg(deriv(quote(x), "")), "attempt to use zero-length variable name"))
stopifnot(identical(msg(deriv(quote(x[1]), "x")), "Function '`[`' is not in the derivatives table"))
stopifnot(identical(D(quote(x^2), "x"), quote(2*x)))
deriv.marker <- function(expr, ...) "custom"
stopifnot(identical(deriv(structure(1,class="marker"), "x"), "custom"))
x <- 2
a <- deriv(substitute(a^2, list(a=quote(x))), { invisible(gc()); "x" },
           tag={ invisible(gc()); ".t" }, hessian={ invisible(gc()); TRUE })
invisible(gc())
stopifnot(identical(as.vector(attr(eval(a),"hessian")), 2))

"#).expect("GNU derivative method and graph construction contract");
    }
}
