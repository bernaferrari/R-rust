#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn primitive_arg_matching_and_seq_along_coercion_match_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"
check_err <- function(expr, pattern) {
    res <- try(expr, silent = TRUE)
    stopifnot(inherits(res, "try-error"))
    msg <- conditionMessage(attr(res, "condition"))
    stopifnot(grepl(pattern, msg))
}

check_err(abs(zZ = NULL), "supplied argument name 'zZ' does not match 'x'")
check_err(isS4(zZ = NULL), "supplied argument name 'zZ' does not match 'x'")
check_err(seq_along(zZ = NULL), "supplied argument name 'zZ' does not match 'along.with'")
check_err(baseenv(zZ = NULL), "1 argument passed to 'baseenv' which requires 0")
check_err(log(zZ = NULL, base = NULL), "unused argument \\(zZ = NULL\\)")
check_err(attr(zZ = NULL, which = NULL, exact = NULL), "unused argument \\(zZ = NULL\\)")
check_err(on.exit(zZ = NULL, add = NULL, after = NULL), "unused argument \\(zZ = NULL\\)")
check_err(browser(zZ = NULL, condition = NULL, expr = NULL, skipCalls = NULL), "unused argument \\(zZ = NULL\\)")
check_err(Exec(zZ = NULL, envir = NULL), "unused argument \\(zZ = NULL\\)")
check_err(UseMethod(zZ = NULL, object = NULL), "unused argument \\(zZ = NULL\\)")

stopifnot(identical(cumsum(NULL), numeric(0)))
stopifnot(identical(cumvar(NULL), numeric(0)))
stopifnot(is.null(`environment<-`(NULL, NULL)))

x <- structure(pi, class = "badlen")
length.badlen <- function(x) "OK"
warned <- NULL
withCallingHandlers(
    try(seq_along(x), silent = TRUE),
    warning = function(w) {
        warned <<- conditionMessage(w)
        invokeRestart("muffleWarning")
    }
)
stopifnot(identical(warned, "NAs introduced by coercion"))
cat("OK\n")
"#,
        )
        .expect("primitive arg matching probe");
    assert_eq!(output, "OK\n");
}
