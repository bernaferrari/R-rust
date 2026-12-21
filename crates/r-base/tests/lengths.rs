#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn lengths_observes_class_methods_and_retries_when_elements_are_long() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
x <- structure(list(1:2,letters[1:3]),class="bag")
calls <- integer()
length.bag <- function(x) {calls <<- c(calls,0L); 3L}
`[[.bag` <- function(x,i,...) {invisible(gc()); calls <<- c(calls,i); seq_len(i)}
stopifnot(identical(lengths(x),1:3),identical(calls,c(0,1,2,3)))
lengths.bag <- function(x,use.names=TRUE) if (use.names) 101L else 102L
stopifnot(identical(lengths(use.names=FALSE,x=x),102L),
          identical(tryCatch(lengths(x,NA),error=conditionMessage),"invalid 'use.names' value"))
env <- new.env(); env$a <- 1; env$b <- 2
stopifnot(identical(lengths(list(env,emptyenv(),quote(x+y),pairlist(x=1,y=2),NULL)),c(2L,0L,3L,2L,0L)),
          identical(lengths(expression(1,1:4,x+y)),c(1L,3L,3L)))
for (bad in list(env,quote(x+y),pairlist(a=1L))) {
    stopifnot(identical(tryCatch(lengths(bad),error=conditionMessage),"'x' must be a list or atomic vector"))
}
v <- strptime(c("31121991","31121992"),"%d%m%Y",tz="UTC")
stopifnot(inherits(try(lengths(v),silent=TRUE),"try-error"),
          identical(lengths(v,FALSE),c(1L,1L)))
hits <- 0L
length.long <- function(x) {hits <<- hits + 1L; 2^31}
y <- list(x=structure(1,class="long"),y=character())
stopifnot(identical(lengths(y),c(x=2^31,y=0)),hits==2L)
m <- matrix(list(1:3,1:2,NULL,4),2L,dimnames=list(c("a","b"),c("x","y")))
stopifnot(identical(lengths(m,FALSE),matrix(c(3L,2L,0L,1L),2L)),
          identical(dimnames(lengths(m)),dimnames(m)))
"#,
        )
        .expect("lengths method dispatch, fallback and wide retry");
}
