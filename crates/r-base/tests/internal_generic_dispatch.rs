#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn internal_generics_dispatch_before_primitive_fallbacks_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"x <- structure(pi, class='testit')
all.testit <- function(..., na.rm=FALSE) 'ALL'
any.testit <- function(..., na.rm=FALSE) 'ANY'
range.testit <- function(..., na.rm=FALSE) 'RANGE'
cat('summary', all(x), any(x), range(x), '\n')
as.call.testit <- function(x) 'ASCALL'
as.complex.testit <- function(x, ...) 'ASCOMPLEX'
as.environment.testit <- function(x) 'ASENV'
as.integer.testit <- function(x, ...) 'ASINTEGER'
as.raw.testit <- function(x) 'ASRAW'
cat('coerce', as.call(x), as.complex(x), as.environment(x), as.integer(x), as.raw(x), '\n')
cumsum.testit <- function(x) 'CUMSUM'
cumprod.testit <- function(x) 'CUMPROD'
cummax.testit <- function(x) 'CUMMAX'
cummin.testit <- function(x) 'CUMMIN'
cat('cum', cumsum(x), cumprod(x), cummax(x), cummin(x), '\n')
dim.testit <- function(x) 'DIM'
dimnames.testit <- function(x) 'DIMNAMES'
is.array.testit <- function(x) 'ISARRAY'
is.matrix.testit <- function(x) 'ISMATRIX'
cat('attrs', dim(x), dimnames(x), is.array(x), is.matrix(x), '\n')
is.finite.testit <- function(x) 'FINITE'
is.infinite.testit <- function(x) 'INFINITE'
is.nan.testit <- function(x) 'NAN'
cat('pred', is.finite(x), is.infinite(x), is.nan(x), '\n')
seq.testit <- function(...) 'SEQINT'
cat('seq', seq.int(x, x), '\n')
"#,
        )
        .expect("internal generic dispatch");
    assert_eq!(
        output,
        "summary ALL ANY RANGE \ncoerce ASCALL ASCOMPLEX ASENV ASINTEGER ASRAW \ncum CUMSUM CUMPROD CUMMAX CUMMIN \nattrs DIM DIMNAMES ISARRAY ISMATRIX \npred FINITE INFINITE NAN \nseq SEQINT \n"
    );
}

#[test]
fn internal_replacement_generics_dispatch_before_attribute_fallbacks_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"x <- structure(pi, class='testit')
`dim<-.testit` <- function(x, value) 'DIMSET'
`dimnames<-.testit` <- function(x, value) 'DIMNAMESSET'
`levels<-.testit` <- function(x, value) 'LEVELSSET'
`names<-.testit` <- function(x, value) 'NAMESSET'
cat('set', `dim<-`(x, 1), `dimnames<-`(x, list('a')), `levels<-`(x, 'a'), `names<-`(x, 'a'), '\n')
"#,
        )
        .expect("internal replacement dispatch");
    assert_eq!(output, "set DIMSET DIMNAMESSET LEVELSSET NAMESSET \n");
}

#[test]
fn internal_generic_fallback_evaluates_first_argument_once() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"n <- 0
side <- function() { n <<- n + 1; 1.2 }
as.integer(side())
cat('evaluations', n, '\n')
"#,
        )
        .expect("single evaluation");
    assert_eq!(output, "[1] 1\nevaluations 1 \n");
}

#[test]
fn data_frame_column_errors_keep_the_selected_call() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        fred <- data.frame(happy=c(TRUE,FALSE,TRUE), sad=7:9)
        z <- try(fred[c(FALSE,FALSE,TRUE,TRUE)], silent=TRUE)
        stopifnot(inherits(z,"try-error"),
                  identical(conditionCall(attr(z,"condition")),
                            quote(`[.data.frame`(fred, c(FALSE,FALSE,TRUE,TRUE)))),
                  identical(names(fred[c(FALSE,TRUE,FALSE)]), "sad"),
                  identical(names(fred[c(2,2)]), c("sad","sad.1")),
                  identical(fred[], fred))
        for (i in list(3, "missing", NA, c(TRUE,NA), 1e12)) {
            first <- tryCatch(fred[i], error=identity)
            second <- tryCatch(fred[,i], error=identity)
            stopifnot(identical(conditionMessage(first), "undefined columns selected"),
                      identical(conditionMessage(second), "undefined columns selected"),
                      identical(conditionCall(first), quote(`[.data.frame`(fred, i))),
                      identical(conditionCall(second), quote(`[.data.frame`(fred, , i))))
        }
        `[.marked` <- function(x,i,...) {invisible(gc()); stop("marked")}
        x <- structure(1:3, class="marked")
        err <- tryCatch(x[1], error=identity)
        stopifnot(identical(conditionCall(err), quote(`[.marked`(x, 1))))
        `[.first` <- function(x,i,...) NextMethod()
        class(fred) <- c("first","data.frame")
        stopifnot(identical(names(fred[2]), "sad"))
        err <- tryCatch(fred[3], error=identity)
        stopifnot(identical(conditionCall(err), quote(`[.data.frame`(fred, 3))))
    "#,
        )
        .unwrap();
}

#[test]
fn concatenation_forwards_cached_operands_through_next_method() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
sm <- symnum(m <- matrix(1:8 %% 3 == 0, 2))
stopifnot(identical(symnum(FALSE[FALSE]), noquote(""[FALSE])),
          identical(symnum(c(m)), c(sm)),
          dim(sm) == dim(m), class(sm) == "noquote")
a <- noquote(c(a = "A", b = "B"))
stopifnot(identical(c(a, extra = "C"), noquote(c(a = "A", b = "B", extra = "C"))))
calls <- 0L
c.first <- function(...) NextMethod("c")
c.second <- function(...) structure(NextMethod(), seen = TRUE)
x <- structure(c(a = 1, b = 2), class = c("first", "second"))
value <- c(x, hi = {calls <<- calls + 1L; 3})
stopifnot(identical(value, structure(c(a = 1, b = 2, hi = 3), seen = TRUE)),
          identical(calls, 1L))
c.track <- function(...) TRUE
stopifnot(inherits(try(c(structure(1, class = "track"), stop("forced")), silent = TRUE), "try-error"))
"#,
        )
        .expect("concatenation forwards cached operands through next method");
}

#[test]
fn factor_levels_replacement_preserves_metadata() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
f <- factor(c("c","b","a","c"), ordered=TRUE)
names(f) <- letters[1:4]
attr(f, "custom") <- "kept"
original <- f
levels(f) <- c("L-A","L-B","L-C","new")
stopifnot(identical(levels(f),c("L-A","L-B","L-C","new")),
          identical(levels(original),letters[1:3]),
          identical(class(f),class(original)),
          identical(names(f),names(original)), identical(attr(f,"custom"),"kept"))
levels(f) <- list(X=c("L-A","L-C"),Y="L-B")
stopifnot(identical(as.integer(f), c(1L,2L,1L,1L)),
          identical(levels(f),c("X","Y")),is.ordered(f),identical(attr(f,"custom"),"kept"))
levels(f) <- c("NA",NA_character_)
stopifnot(identical(levels(f),"NA"), identical(as.integer(f),c(1L,NA_integer_,1L,1L)))
"#,
        )
        .expect("factor levels replacement preserves metadata");
}

#[test]
fn as_raw_evaluates_once_before_method_dispatch_and_fallback_arity() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
err <- function(x) tryCatch(x, error=conditionMessage)
two <- "2 arguments passed to 'as.raw' which requires 1"
stopifnot(identical(err(as.raw()), "0 arguments passed to 'as.raw' which requires 1"),
          identical(err(as.raw(1L, 2L)),two),
          identical(err(do.call(as.raw,list(1L,2L))),two),
          identical(err(as.raw(1L,NULL,3L)), "3 arguments passed to 'as.raw' which requires 1"),
          identical(err(as.raw(1L,)), "argument 2 is empty"),
          identical(err(as.raw(1L,stop("boom"))), "boom"),
          identical(err(as.raw(y=stop("boom"))), "boom"))
state <- 0L
step <- function(value) { state <<- state + 1L; value }
stopifnot(identical(err(as.raw(step(1L),step(2L))),two), state==2L)
obj <- structure(12L, class="demo")
as.raw.demo <- function(x,y,...) list(substitute(x),substitute(y),state)
stopifnot(identical(as.raw(obj,step(23L)),list(obj,23L,3L)),
          identical(as.raw(obj,NULL),list(obj,NULL,3L)),
          identical(as.raw(obj,quote(z)),list(obj,quote(z),3L)),
          identical(err(as.raw(obj,3L,stop("boom"))),"boom"),
          identical(as.raw(1:3),as.raw(c(1L,2L,3L))))
"#,
        )
        .unwrap();
}
