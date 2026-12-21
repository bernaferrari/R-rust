#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn parse_condition_payloads() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
caught <- function(text, keep=FALSE)
    tryCatch(parse(text=text, keep.source=keep), error=identity)
check <- function(e, subclass, value, col, line=1L, file="<input>") {
    stopifnot(identical(class(e), c(subclass, "parseError", "error", "condition")),
              identical(names(e), c("message","call","value","filename","lineno","colno")),
              identical(e$value, value), identical(e$filename, file),
              identical(e$lineno, line), identical(e$colno, col))
}
e <- caught("function(a, a) a")
check(e, "repeatedFormal", "a", 13L)
stopifnot(is.null(conditionCall(e)),
          identical(conditionMessage(e), "repeated formal argument 'a' (<input>:1:13)"))
check(caught("function(..., ...) 1"), "repeatedFormal", "...", 15L)
check(caught("function(a,\ta) NULL"), "repeatedFormal", "a", 17L)
stopifnot(inherits(caught("function(a,a=) NULL"), "simpleError"))
check(caught("1 |> if(TRUE) 2"), "unsupportedInPipe", "if", 6L)
check(caught("1 |> function(x) x"), "unsupportedInPipe", "function", 6L)
check(caught("1 |> NULL[1]"), "unsupportedInPipe", "[", 6L)
check(caught("1 |> _[[_]][1]"), "tooManyPlaceholders", NULL, 6L)
stopifnot(identical(parse(text="1 |> f(NULL)",keep.source=FALSE), expression(f(1,NULL))),
          identical(parse(text="1 |> f(x=NULL)",keep.source=FALSE), expression(f(1,x=NULL))),
          identical(eval(parse(text="list(x=1:2) |> _$x[2]")), 2L))
e <- caught('#line 45 "new.R"\nfunction(a,a)1', TRUE)
check(e, "repeatedFormal", "a", 12L, 45L, "new.R")
stopifnot(identical(conditionMessage(e), "repeated formal argument 'a' (new.R:45:12)"))
check(caught('#line 45 "new.R"\nfunction(a,a)1'), "repeatedFormal", "a", 12L, 45L)
e <- tryCatch(parse(text="'\\q'",srcfile=srcfilecopy("mark.R","'\\q'")), error=identity)
stopifnot(identical(e$filename, "mark.R"))
Sys.unsetenv("_R_USE_PIPEBIND_")
check(caught("x => y"), "pipebindDisabled", NULL, 3L)
Sys.setenv("_R_USE_PIPEBIND_"="true")
e <- caught("1 |> 2 => 3")
check(e, "notASymbol", NULL, 6L)
stopifnot(identical(conditionCall(e), 2))
check(caught("x => y"), "invalidPipeBind", NULL, 0L)
"##,
        )
        .unwrap();
}
