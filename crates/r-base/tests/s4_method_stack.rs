#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn s4_method_stack() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
pass <- function(x) {gc(); x}
outer <- function() pass(sys.calls())
s <- outer()
stopifnot(identical(as.list(s),list(quote(outer()))))
inner <- function() {
    n <- sys.nframe()
    stopifnot(identical(length(sys.calls()),n))
}
inner()
setClass("DepthRoot",slots=c(x="integer"))
setClass("DepthLeaf",contains="DepthRoot")
invisible(setGeneric("depthProbe",function(x) standardGeneric("depthProbe")))
invisible(setMethod("depthProbe","DepthRoot",function(x) {
    n <- sys.nframe()
    calls <- pass(sys.calls())
    stopifnot(identical(length(calls),n),identical(calls[[n]],sys.call()))
    n
}))
z <- new("DepthLeaf")
d <- depthProbe(z)
stopifnot(d==2L)
"#,
        )
        .unwrap();
}
