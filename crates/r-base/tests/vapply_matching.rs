#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn vapply_matches_before_forcing_and_forwards_named_dots() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
x <- list(simpleWarning("a"), simpleWarning("b"))
stopifnot(identical(vapply(x, inherits, what="warning", NA), c(TRUE, TRUE)))
counter <- 0L
f <- function(z, k, unused) { gc(); z + k }
a <- vapply(k = {counter <<- counter + 1L; 2L}, USE.NAMES = FALSE,
            FUN.V = 0L, FUN = f, X = c(a=1L, b=2L), unused = stop("unused"))
stopifnot(identical(a, 3:4), counter == 1L)
err <- tryCatch(vapply(X=stop("ran"), X=1, FUN=identity, 0), error=conditionMessage)
stopifnot(identical(err, 'formal argument "X" matched by multiple actual arguments'))
"##,
        )
        .unwrap();
}

#[test]
fn template_controls_widening_shape_and_eager_failure() {
    Session::try_new().expect("initialize session").eval_script(r#"
err <- function(expr) tryCatch(expr, error=conditionMessage)
calls <- 0L
f <- function(x) { calls <<- calls+1L; x }
stopifnot(identical(err(vapply(list(TRUE,2.5,4L), f, 0L)),
                    "values must be type 'integer',\n but FUN(X[[2]]) result is type 'double'"),
          identical(calls,2L),
          identical(err(vapply(1:2,identity,integer(2))),
                    "values must be length 2,\n but FUN(X[[1]]) result is length 1"),
          identical(err(vapply(1:2,identity,NULL)),"'FUN.VALUE' must be a vector"),
          identical(err(vapply(1:2,identity,expression())),"type 'expression' is not supported"),
          identical(err(vapply(1:2,identity,0L,USE.NAMES=NA)),"invalid 'USE.NAMES' value"))
stopifnot(identical(vapply(list(NA,TRUE,2L),identity,0L),c(NA_integer_,1L,2L)),
          identical(vapply(list(NA,TRUE,2L,3.5),identity,0),c(NA_real_,1,2,3.5)),
          identical(vapply(list(NA,TRUE,2L,3.5,2i),identity,0i),complex(real=c(NA,1,2,3.5,0),imaginary=c(0,0,0,0,2))),
          identical(vapply(1:2,as.raw,raw(1)),as.raw(1:2)),
          identical(vapply(1:2,function(i){gc(); list(1:i)},list(NULL)),list(1L,1:2)),
          identical(vapply(integer(),identity,integer(0)),matrix(integer(),0,0)))
template <- matrix(0L,2,2,dimnames=list(c("a","b"),NULL))
stopifnot(identical(vapply(c("x","y"),function(x)1:4,template),
                    array(rep(1:4,2),c(2,2,2),dimnames=list(c("a","b"),NULL,c("x","y")))),
          identical(vapply(c("x","y"),function(x)c(a=x,b=x),character(2), USE.NAMES=FALSE),
                    matrix(c("x","x","y","y"),2L)))
"#).unwrap();
}
