#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn setter_warnings_follow_the_call_site_even_when_forced_later() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::eval::jit::set_level(&mut session.heap, 3);
    let result = session.eval_full(
        r#"
p <- function(e) tryCatch(e, warning=function(w) { print(conditionCall(w)); 0L })
x <- matrix(1:4, 2)
for (i in 1) {
    p(`[<-`(x, Inf, 2, value=3L))
    p(`[<-`(x, Inf, 2, 3L))
    p(`[<-`(x, 1:3, value=1:2))
    p(as.integer(Inf))
    p(eval(quote(`[<-`(x, Inf, 2, value=3L))))
}
delay <- function(e) function() e
for (i in 1) later <- delay(`[<-`(x, Inf, 2, value=3L))
invisible(p(later()))
g <- function() `[<-`(x, Inf, 2, value=3L)
for(i in 1) p(g())
invisible(p(`[<-`(x, Inf, 2, value=3L)))
"#,
    );
    assert!(result.error.is_none(), "{:?}", result.error);
    assert_eq!(
        result.output,
        r#"x[Inf, 2] <- 3L
`[<-`(x, Inf, 2, 3L)
x[1:3] <- 1:2
doTryCatch(return(expr), name, parentenv, handler)
eval(quote(`[<-`(x, Inf, 2, value = 3L)))
x[Inf, 2] <- 3L
g()
doTryCatch(return(expr), name, parentenv, handler)
"#
    );
}

#[test]
fn interpreted_loops_keep_the_handler_call() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::eval::jit::set_level(&mut session.heap, 0);
    let result = session.eval_full(
        r#"
x <- matrix(1:4, 2)
p <- function(e) tryCatch(e, warning=function(w) print(conditionCall(w)))
for (i in 1) p(`[<-`(x, Inf, 2, value=3L))
"#,
    );
    assert!(result.error.is_none(), "{:?}", result.error);
    assert_eq!(
        result.output,
        "doTryCatch(return(expr), name, parentenv, handler)\n"
    );
}

#[test]
fn compiled_setters_distinguish_the_call_from_its_interpreted_operands() {
    const CONTEXT: &str = "doTryCatch(return(expr), name, parentenv, handler)";
    const GENERATED: &str = r#"do.call("[<-", list(x, 1:3, value = 1:2))"#;
    const SOURCE: &str = r#"
x <- matrix(1:4, 2)
p <- function(e) tryCatch(e, warning=function(w) { print(conditionCall(w)); 0L })
z <- `[<-`
f <- function() on.exit(`[<-`(x, 1:3, value=1:2))
for (i in 1) {
    p(z(x, Inf, 2, value=3L))
    p(base::`[<-`(x, Inf, 2, value=3L))
    p((`[<-`)(x, 1:3, value=1:2))
    p(f())
    p(do.call("[<-", list(x, 1:3, value=1:2)))
    p(do.call("[<-", list(x, 1:3, value=1:2)))
    p(.Internal(do.call("[<-", list(x, 1:3, value=1:2), globalenv())))
    p(`[<-`(x, 1, value=`[<-`(x, 1:3, value=1:2)))
    p(z(`[<-`(x, 1:3, value=1:2), 1, value=1L))
    p(`[[<-`(x, 1, value=`[<-`(x, 1:3, value=1:2)))
    p(x[1] <- `[<-`(x, 1:3, value=1:2))
    p(as.integer(Inf))
}
for (i in p(`[<-`(x, 1:3, value=1:2))) break
while (p(`[<-`(x, 1:3, value=1:2))) break
"#;
    for level in [0, 3] {
        let mut session = Session::try_new().expect("initialize session");
        r_core::eval::jit::set_level(&mut session.heap, level);
        let result = session.eval_full(SOURCE);
        assert!(result.error.is_none(), "{:?}", result.error);
        let compiled = |call| if level == 3 { call } else { CONTEXT };
        let expected = [
            compiled("z(x, Inf, 2, value = 3L)"),
            compiled("base::`[<-`(x, Inf, 2, value = 3L)"),
            compiled("(`[<-`)(x, 1:3, value = 1:2)"),
            "f()",
            // Reuse do.call after its wrapper becomes eligible for JIT.
            GENERATED,
            GENERATED,
            CONTEXT,
            CONTEXT,
            CONTEXT,
            CONTEXT,
            compiled("x[1:3] <- 1:2"),
            CONTEXT,
            compiled("x[1:3] <- 1:2"),
            compiled("x[1:3] <- 1:2"),
        ];
        assert_eq!(
            result.output,
            expected.join("\n") + "\n",
            "JIT level {level}"
        );
    }
}

#[test]
fn interpreted_assignment_indices_use_the_nearest_warning_context() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::eval::jit::set_level(&mut session.heap, 0);
    let result = session.eval_full(
        r#"
x <- matrix(1:4, 2)
p <- function(e) tryCatch(e, warning=function(w) { print(conditionCall(w)); 0L })
f <- function() `[<-`(x, 1:3, value=1:2)
for (i in 1) {
    p(x[`[<-`(x, 1:3, value=1:2)] <- 1)
    p(x[as.integer(Inf)] <- 2)
    p(x[f()] <- 2)
    p(x[tryCatch(as.integer(Inf), error=function(e) NULL)] <- 2)
    p(x[withRestarts(as.integer(Inf), foo=function() NULL)] <- 2)
    p(as.integer(Inf))
}
"#,
    );
    assert!(result.error.is_none(), "{:?}", result.error);
    assert_eq!(
        result.output,
        r#"x[`[<-`(x, 1:3, value = 1:2)] <- 1
x[as.integer(Inf)] <- 2
f()
doTryCatch(return(expr), name, parentenv, handler)
doWithOneRestart(return(expr), restart)
doTryCatch(return(expr), name, parentenv, handler)
"#
    );
}

#[test]
fn loops_in_compiled_closures_keep_the_closures_origin() {
    for level in [1, 2] {
        let mut session = Session::try_new().expect("initialize session");
        r_core::eval::jit::set_level(&mut session.heap, level);
        let result = session.eval_full(
            r#"
x <- matrix(1:4, 2)
p <- function(e) tryCatch(e, warning=function(w) { print(conditionCall(w)); 0L })
f <- function() {
    for(i in 1) p(`[<-`(x, 1:3, value=1:2))
    while (p(`[<-`(x, 1:3, value=1:2))) break
    repeat {p(`[<-`(x, 1:3, value=1:2)); break}
}
f()
f()
"#,
        );
        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(
            result.output,
            "x[1:3] <- 1:2\n".repeat(6),
            "JIT level {level}"
        );
    }
}
