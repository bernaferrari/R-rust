use r_base::session::Session;

#[test]
fn nested_handler_warning_uses_its_own_call_after_collection() {
    let mut session = Session::new();
    session.eval_script(r#"
        options(warn=2)
        original <- tryCatch(warning(simpleWarning("boom", call=quote(origin(1)))), error=identity)
        blank <- tryCatch(warning(simpleWarning("boom", call=NULL)), error=identity)
        stopifnot(identical(conditionCall(original), quote(origin(1))), is.null(conditionCall(blank)))
        options(warn=0)
        g <- function() warning("nested")
        seen <- character()
        invisible(withCallingHandlers(withCallingHandlers(sqrt(-1), warning=function(w) {
            seen <<- c(seen, deparse(conditionCall(w)))
            invisible(gc())
            g()
            invokeRestart("muffleWarning")
        }), warning=function(w) {
            seen <<- c(seen, deparse(conditionCall(w)))
            invokeRestart("muffleWarning")
        }))
        stopifnot(identical(seen, c("sqrt(-1)", "g()")))
        invisible(tryCatch(withCallingHandlers(sqrt(-1), warning=function(w) stop("exit")), error=identity))
        withCallingHandlers(g(), warning=function(w) {
            stopifnot(identical(conditionCall(w), quote(g())))
            invokeRestart("muffleWarning")
        })
    "#).unwrap();
}

#[test]
fn numeric_literal_warning_has_only_the_renderer_separator() {
    let result = Session::new().eval_full("0x110p-5L\n1e-3L\nwarning('preserved ',call.=FALSE)\n");
    assert!(result.error.is_none());
    assert_eq!(
        result.stderr,
        concat!(
            "Warning message:\nnon-integer value 0x110p-5L qualified with L; using numeric value \n",
            "Warning message:\nnon-integer value 1e-3L qualified with L; using numeric value \n",
            "Warning message:\npreserved  \n",
        )
    );
}
