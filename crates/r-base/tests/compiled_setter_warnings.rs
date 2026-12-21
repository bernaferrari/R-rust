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
