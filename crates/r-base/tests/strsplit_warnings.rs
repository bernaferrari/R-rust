#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn strsplit_reports_its_own_call_inside_handlers_and_try() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
x <- rawToChar(as.raw(c(97,255)))
Encoding(x) <- "UTF-8"
check <- function(expr,expected,count) {
    n <- 0L
    withCallingHandlers(invisible(expr),warning=function(w) {
        invisible(gc())
        stopifnot(identical(conditionCall(w),expected))
        n <<- n + 1L
        invokeRestart("muffleWarning")
    })
    stopifnot(identical(n,count))
}
check(strsplit(x,"z"), quote(strsplit(x,"z")), 2L)
check(strsplit(x,"z",fixed=TRUE,perl=TRUE),
      quote(strsplit(x,"z",fixed=TRUE,perl=TRUE)), 2L)
check(try(toupper(x),silent=TRUE),
      quote(strsplit(conditionMessage(e),"\n")), 2L)
stopifnot(identical(body(strsplit),
          quote(.Internal(strsplit(x, as.character(split), fixed, perl, useBytes)))))
as.character.testDelimiter <- function(x,...) "z"
stopifnot(identical(strsplit("azb",structure(1,class="testDelimiter"))[[1L]],c("a","b")))
"#,
        )
        .unwrap();
}
