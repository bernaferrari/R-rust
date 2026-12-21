#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn primitive_arg_matching_and_seq_along_coercion_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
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
    let mut session = Session::try_new().expect("initialize session");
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
    Session::try_new()
        .expect("initialize session")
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

#[test]
fn duplicated_prefixes_match_in_formal_order_even_with_dots() {
    Session::try_new().expect("initialize session").eval_script(r#"
msg <- function(x) tryCatch(x, error=conditionMessage)
duplicate <- function(name) paste0('formal argument "', name, '" matched by multiple actual arguments')
stopifnot(identical(msg(rep(1:2, ti=2, tim=3)), duplicate("times")),
          identical(msg(rep(1:2, le=2, len=3)), duplicate("length.out")),
          identical(msg(rep(1:2, ti=2, tim=stop("forced"))), "forced"),
          identical(rep(1:2, times=1, tim=3), 1:2),
          identical(msg(file.copy(character(), "unused", co=TRUE, copy.m=TRUE)), duplicate("copy.mode")),
          identical(msg(file.copy(character(), "unused", copy.m=TRUE, co=TRUE)), duplicate("copy.mode")),
          identical(msg(log(2, b=10, ba=3)), duplicate("base")),
          identical(msg(round(pi, di=2, dig=1)), duplicate("digits")),
          identical(msg(signif(pi, di=2, dig=1)), duplicate("digits")))
"#).expect("duplicate prefix matching");
}

#[test]
fn eager_matching_emits_partial_warnings_once_and_preserves_argument_order() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
options(warnPartialMatchArgs=TRUE)
events <- character()
note <- function(x) { events <<- c(events, x); 2L }
v <- withCallingHandlers(rep(1:2, e=note("each"), tim=note("times")), warning=function(w) {
    events <<- c(events, conditionMessage(w))
    invokeRestart("muffleWarning")
})
stopifnot(identical(events, c("each", "times", "partial argument match of 'tim' to 'times'",
                             "partial argument match of 'e' to 'each'")),
          identical(v, c(1L, 1L, 2L, 2L, 1L, 1L, 2L, 2L)))
"#,
        )
        .expect("evaluate once in call order, then warn in formal order");
}

#[test]
fn blanks_keep_their_source_and_eager_builtins_force_in_call_order() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
msg <- function(x) tryCatch(x, error=conditionMessage)
f <- function(...) list(1, ...)
stopifnot(identical(msg(f(,2)), "argument is missing, with no default"),
          identical(msg(list(1,,2)), "argument 2 is empty"),
          identical(msg(attr(1,,TRUE)), "argument 2 is empty"),
          identical(msg(attr(1, c("x","y"))), "exactly one attribute 'which' must be given"),
          identical(msg(attr(1, 3L)), "'which' must be of mode character"),
          identical(attr(structure(1, note="value"), "no", exact=NA), "value"),
          identical(msg(attr(1, wh="class", w=stop("forced"))), "forced"),
          identical(msg(log(, 2)), 'argument "x" is missing, with no default'),
          identical(log(x=, 2), log(2)),
          identical(log(2, base=), log(2)))
events <- c()
trace <- function(x) { events <<- c(events, x); x }
stopifnot(identical(log(base=trace(2), x=trace(8)), 3),
          identical(events, c(2,8)))
"#,
        )
        .expect("blank arguments and eager evaluation");
}

#[test]
fn binary_log_preserves_nan_payloads_warns_once_and_dispatches_with_missing_base() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
events <- character()
v <- withCallingHandlers(log(c(-1, -2, NA_real_, NaN), 2), warning=function(w) {
    gc()
    events <<- c(events, conditionMessage(w))
    invokeRestart("muffleWarning")
})
stopifnot(identical(events, "NaNs produced"),
          identical(v, c(NaN,NaN,NA_real_,NaN)),
          identical(log(1000,10), 3),
          identical(log(c(2,3),2), log2(c(2,3))),
          is.nan(log(1+1i, NaN)), !is.nan(log(1+1i, NA_real_)))
Math.logtest <- function(x, base=7) c(base, missing(base))
stopifnot(identical(log(structure(4, class="logtest"), base=), c(7,1)))
"#,
        )
        .expect("logarithm recycling and dispatch");
}
