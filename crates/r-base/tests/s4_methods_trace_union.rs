#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn s4_trace_class_union_sealed_call_next_method_and_is_match_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"
library(methods)

## trace / untrace on ordinary closure
f <- function(x, y) c(x, y)
xy <- 0
trace(f, quote(x <- c(1, x)), exit = quote(xy <<- x), print = FALSE)
fxy <- f(2, 3)
stopifnot(identical(fxy, c(1, 2, 3)), identical(xy, c(1, 2)))
untrace(f)

## setClassUnion with sealed basic classes
cn <- "integer or NULL"
setClassUnion(cn, c("NULL", "integer"))
stopifnot(cn %in% extends(getClass("NULL")),
          cn %in% extends(getClass("integer")),
          is(1L, cn), is(NULL, cn))

## multiple superclasses and selectSuperClasses
setClass("A", slots = c(x = "numeric"))
setClass("B", slots = c(y = "character"))
setClass("C", contains = c("A", "B"))
stopifnot(identical(selectSuperClasses("C", dropVirtual = TRUE), c("A", "B")))

## sealed classes reject redefinition
setClass("SealedFoo", sealed = TRUE)
stopifnot(isSealedClass("SealedFoo"))
sealed_err <- tryCatch({ setClass("SealedFoo"); NULL }, error = conditionMessage)
stopifnot(is.character(sealed_err), grepl("sealed", sealed_err))

## callNextMethod() forwards named extra arguments on primitive `[`
setClass("SubFoo")
setClass("SubBar", contains = "SubFoo")
setMethod("[", "SubFoo", function(x, i, j, ..., flag = FALSE, drop = FALSE) flag)
setMethod("[", "SubBar", function(x, i, j, ..., flag = FALSE, drop = FALSE) callNextMethod())
BAR <- new("SubBar")
stopifnot(identical(BAR[1L], FALSE), identical(BAR[1L, , flag = TRUE], TRUE))

## setIs + as() + is() with test/coerce/replace
setClass("CoA", slots = c(x = "NULL"))
setClass("CoB", slots = c(x = "NULL"))
setIs("CoA", "CoB", test = function(.) TRUE, coerce = function(.) new("CoB"), replace = function(., value) new("CoB"))
stopifnot(is(new("CoA"), "CoB"), identical(as(new("CoA"), "CoB"), new("CoB")))

## trace() on an S4 function subclass preserves slots
setClass("myS4Fun", contains = "function", slots = c(label = "character"))
g <- new("myS4Fun", function(x) x, label = "kept")
n <- 0
suppressMessages(trace("g", quote(n <<- n + 1), print = FALSE))
g1 <- g(1)
stopifnot(identical(g@label, "kept"))
untrace("g")
stopifnot(identical(g1, 1), identical(n, 1), is(g, "myS4Fun"),
          identical(g@label, "kept"), identical(g(2), 2), identical(n, 1))

## unique(NULL) and $<- on pairlist (formals)
stopifnot(is.null(unique(NULL)))
fn <- function(a = 1) a
formals(fn)$a <- 2
stopifnot(identical(fn(), 2))

## R_get_primname via methods:::.primname
stopifnot(identical(methods:::.primname(sin), "sin"),
          identical(methods:::.primname(as.double), "as.numeric"))

cat("ok\n")
"#,
        )
        .expect("S4 methods trace/union/sealed/callNextMethod checks");
    assert_eq!(output, "[1] \"f\"\n[1] \"g\"\nok\n");
}
