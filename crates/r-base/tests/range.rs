#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn range_preserves_date_class() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            "z <- range(as.Date(c(\"2007-11-06\", NA)), na.rm = TRUE)\ncat(class(z), \"\\n\")\nz\n",
        )
        .expect("Date range probe");
    assert_eq!(output, "Date \n[1] \"2007-11-06\" \"2007-11-06\"\n");
}

#[test]
fn empty_range_reports_both_reductions_and_respects_handlers() {
    let output = Session::try_new().expect("initialize session").eval_script(r#"
check <- function(expr, numeric = TRUE, text = FALSE) {
    seen <- list()
    result <- withCallingHandlers(expr, warning = function(w) {
        invisible(gc())
        seen[[length(seen)+1L]] <<- conditionCall(w)
        invokeRestart("muffleWarning")
    })
    calls <- if (numeric) list(quote(min(x)), quote(max(x))) else
                         list(quote(min(x, na.rm=na.rm)),quote(max(x, na.rm=na.rm)))
    stopifnot(identical(seen,calls), identical(result, if (text) rep(NA_character_,2L) else c(Inf,-Inf)))
}
check(range(),FALSE)
check(range(NULL),FALSE)
check(range(logical()),FALSE)
check(range(NA,na.rm=TRUE),FALSE)
check(range(integer(0)))
check(range(NA_integer_, finite=TRUE))
check(range(Inf, -Inf, NaN, finite=TRUE))
check(range(NA_character_,na.rm=TRUE),FALSE,TRUE)
check(range(character()),FALSE,TRUE)
check(range(NaN,na.rm=TRUE))
stopifnot(identical(range(NaN,1), c(NaN,NaN)), identical(range(NaN,NA_real_),c(NA_real_,NA_real_)))
interrupted <- tryCatch(withCallingHandlers(range(integer()), warning=function(w) stop("escape")), error=conditionMessage)
stopifnot(identical(interrupted,"escape"), identical(range(1:2), 1:2))
cat("ok\n")
"#).unwrap();
    assert_eq!(output, "ok\n");
}
