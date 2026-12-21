#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn nested_parse_signals_only_consumed_literals_in_its_handler_scope() {
    Session::try_new().expect("initialize session").eval_script(r#"
seen <- character()
capture <- function(expr) withCallingHandlers(expr, warning=function(w) {
    stopifnot(identical(conditionCall(w)[[1L]], quote(parse)))
    seen <<- c(seen,conditionMessage(w))
    invisible(gc())
    invokeRestart("muffleWarning")
})
ans <- capture(parse(text="0x110p-5L\n1.0L\n1.2L",n=2L,keep.source=TRUE))
stopifnot(identical(ans[[1L]],8.5), identical(ans[[2L]],1L),
          identical(seen,c("non-integer value 0x110p-5L qualified with L; using numeric value",
                           "integer literal 1.0L contains unnecessary decimal point")))
invisible(capture(suppressWarnings(parse(text="1e-3L"))))
stopifnot(length(seen)==2L)
options(warn=2)
msg <- tryCatch(parse(text="1e-3L"),error=conditionMessage)
options(warn=0)
stopifnot(identical(msg,"(converted from warning) non-integer value 1e-3L qualified with L; using numeric value"))
"#).unwrap();
}

#[test]
fn nested_parse_preserves_the_outer_schedule() {
    let result = Session::try_new()
        .expect("initialize session")
        .eval_full("invisible(suppressWarnings(parse(text='1e-3L')))\n0x110p-5L\n");
    assert!(result.error.is_none());
    assert_eq!(
        result.stderr,
        "Warning message:\nnon-integer value 0x110p-5L qualified with L; using numeric value \n"
    );
}
