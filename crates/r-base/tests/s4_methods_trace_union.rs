#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn s4_trace_class_union_sealed_call_next_method_and_is_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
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

#[test]
fn s4_generic_trace_s3_fun_trace_valid_object_is_generic_and_arg_err_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
library(methods)

## trace on a generic modifies formal bindings seen by the dispatched method
f <- function(x, y) c(x, y)
xy <- 0
setGeneric("f")
setMethod("f", c("character", "character"), function(x, y) paste(x, y))
invisible(trace("f", quote(x <- c("A", x)), exit = quote(xy <<- c(x, "Z")), print = FALSE))
stopifnot(identical(f(4, 5), c("A", 4, 5)), identical(xy, c("A", 4, "Z")))
stopifnot(identical(f("B", "C"), paste(c("A", "B"), "C")), identical(xy, c("A", "B", "Z")))
removeGeneric("f")

## trace() on S3-classed functions preserves class, slots, and invocation
setOldClass(c("myfun", "function"))
sf <- structure(function(x) x, class = c("myfun", "function"))
n <- 0
suppressMessages(invisible(trace("sf", quote(n <<- n + 1), print = FALSE)))
sf1 <- sf(1)
untrace("sf")
stopifnot(identical(sf1, 1), identical(n, 1), identical(class(sf), c("myfun", "function")),
          identical(sf(2), 2), identical(n, 1))

## trace(coerce) + untrace restores identical method definition including signature names
trr <- quote(list(.Generic, .Method, .defined, .target))
sig <- c("ANY", "logical")
m0 <- selectMethod(coerce, signature = sig)
a0 <- as(0, "logical")
invisible(trace(coerce, tracer = trr, signature = sig))
m1 <- selectMethod(coerce, signature = sig)
a1 <- as(0, "logical")
untrace(coerce, signature = sig)
m2 <- selectMethod(coerce, signature = sig)
stopifnot(is(m0, "MethodDefinition"), !is(m0, "MethodDefinitionWithTrace"),
          is(m1, "MethodDefinitionWithTrace"), identical(m0, m2), identical(a0, a1))

## removeClass removes sealed class via rm(..., pos = env)
setClass("RemFoo", slots = c(name = "character"), sealed = TRUE)
stopifnot(isSealedClass("RemFoo"), removeClass("RemFoo"))
setClass("RemFoo")
sealClass("RemFoo")
stopifnot(isSealedClass("RemFoo"), removeClass("RemFoo"))

## isGeneric with where= and show(`body<-`)
stopifnot(isGeneric("body<-", getNamespace("methods")))
stopifnot(any(grepl("showMethods(`body<-`)", utils::capture.output(show(`body<-`)), fixed = TRUE)))

## setGeneric preserves standardGeneric S4 class across environment<-
setGeneric("myQQ", function(x, y, ...) standardGeneric("myQQ"))
stopifnot(is(myQQ, "standardGeneric"), identical(myQQ@signature, c("x", "y")))

## slotNames on S4 character subclass ("signature") and validObject on factor
sg <- new("signature", x = "numeric")
stopifnot(all(c("package", "names") %in% slotNames(sg)))
good_f <- factor(c("a", "b"))
stopifnot(identical(slot(good_f, "levels"), c("a", "b")), isTRUE(validObject(good_f)))
bad_f <- structure(1:2, levels = 1:2, class = "factor")
bad_err <- tryCatch(validObject(bad_f), error = conditionMessage)
stopifnot(is.character(bad_err), nzchar(bad_err))

## argument evaluation errors during method selection carry GNU's wrapper
eg <- function(x) x
setGeneric("eg")
setMethod("eg", signature("NULL"), function(x) NULL)
err <- tryCatch(eg(stop("this is mentioned")), error = identity)
stopifnot(identical(err$message,
    "error in evaluating the argument 'x' in selecting a method for function 'eg': this is mentioned"))

cat("ok2\n")
"#,
        )
        .expect("S4 Milestone 3 regression checks");
    assert!(output.ends_with("ok2\n"), "unexpected output: {output:?}");
}
