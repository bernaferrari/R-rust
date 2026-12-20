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

#[test]
fn restart_arguments_keep_their_tags_across_cleanup_and_forwarding() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"
        f <- function(a, b) c(a, b)
        g <- function(...) {
            on.exit({ gc(); cat("exit\n") })
            invokeRestart("fix", ...)
        }
        x <- withRestarts(g(b=list(1,2), a=list(3,4)), fix=f)
        stopifnot(identical(x, list(3,4,1,2)))
        y <- withRestarts(invokeRestart("first", b=3, a=7),
            first=function(a,b) invokeRestart("second", b=a, a=b), second=f)
        stopifnot(identical(y, c(3,7)))
        z <- withRestarts(tryInvokeRestart("fix", b=4,8), fix=f)
        stopifnot(identical(z,c(8,4)))
        msg <- tryCatch(withRestarts(invokeRestart("fix", b=1, b=2), fix=f),
                        error=conditionMessage)
        stopifnot(identical(msg, 'formal argument "b" matched by multiple actual arguments'))
        stopifnot(identical(withRestarts(invokeRestart("fix", a=quote(abc)),
                                         fix=function(a) a), quote(abc)))
    "#,
        )
        .expect("named restart arguments");
    assert_eq!(output, "exit\n");
}

#[test]
fn partial_matches_are_resolved_in_formal_order_before_forcing() {
    Session::new()
        .eval_script(
            r#"
msg <- function(x) tryCatch(x, error=conditionMessage)
stopifnot(identical(msg(pnorm(0, low=FALSE, lo=TRUE)),
                    'formal argument "lower.tail" matched by multiple actual arguments'),
          identical(msg(dnorm(0, me=1, mea=stop("forced"))),
                    'formal argument "mean" matched by multiple actual arguments'))
options(warnPartialMatchArgs=TRUE)
log <- character()
invisible(withCallingHandlers(dnorm(0, s=2, me=1), warning=function(w) {
    log <<- c(log, conditionMessage(w))
    invokeRestart("muffleWarning")
}))
stopifnot(identical(log, c("partial argument match of 'me' to 'mean'",
                          "partial argument match of 's' to 'sd'")))
"#,
        )
        .expect("duplicate partial matches and warning order");
}
