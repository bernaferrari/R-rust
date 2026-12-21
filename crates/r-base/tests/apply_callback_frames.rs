#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn apply_callback_frames() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r##"
inspect <- function(x,k,...) {
    frame <- parent.frame()
    call <- match.call(expand.dots=FALSE)
    parent <- sys.parent()
    depth <- sys.nframe()
    stopifnot(identical(sys.call(),quote(FUN(X[[i]], ...))),
              identical(call$x,quote(X[[i]])),
              identical(call$k,3L),identical(call$...,pairlist(extra=4L)),
              identical(substitute(x),quote(X[[i]])),
              identical(substitute(k),3L),
              identical(frame,sys.frame(parent)),
              identical(frame$FUN,inspect),
              identical(frame$i,x))
    gc()
    c(parent,depth,x+k)
}
a <- lapply(X=1:2,FUN=inspect,k=3L,extra=4L)
b <- sapply(X=1:2,FUN=inspect,k=3L,extra=4L)
d <- vapply(X=1:2,FUN=inspect,FUN.VALUE=integer(3),k=3L,extra=4L)
stopifnot(identical(a,list(c(1L,2L,4L),c(1L,2L,5L))),
          identical(b,matrix(c(2L,3L,4L,2L,3L,5L),3L)),
          identical(d,matrix(c(1L,2L,4L,1L,2L,5L),3L)))
change <- function(x, ...) {
    frame <- parent.frame()
    frame$FUN <- function(x,k) x+k
    frame$X <- 10:12
    x
}
stopifnot(identical(lapply(1:3,change,k=100L),list(1L,111L,112L)),
          identical(vapply(1:3,change,0L,k=100L),c(1L,111L,112L)))
swap <- function(x) {
    frame <- parent.frame()
    frame$FUN <- abs
    x
}
stopifnot(identical(sapply(c(1L,-2L),swap),1:2))
hits <- 0L
relay <- function(...) vapply(FUN.VALUE=0L, FUN=function(x,k,unused) x+k, X=c(a=1L,b=2L),...)
stopifnot(identical(relay(k={hits <<- hits + 1L; 4L}, unused=stop("unused")),c(a=5L,b=6L)),
          identical(hits,1L))
fail <- function(x) stop("boom")
e <- tryCatch(vapply(1:2, fail, 0L),error=identity)
stopifnot(identical(conditionCall(e),quote(FUN(X[[i]], ...))),
          identical(conditionMessage(e),"boom"),
          identical(sys.nframe(),0L),
          identical(lapply(1:2,identity),list(1L,2L)))
reindex <- function(x) {
    frame <- parent.frame()
    if (x == 1L) frame$i <- 2L
    x
}
stopifnot(identical(vapply(1:3,reindex,0L),c(1L,2L,2L)),
          identical(lapply(1:3,reindex),list(1L,2L,3L)))
saved <- 0L
retain <- function(x) {
    frame <- parent.frame()
    if (x == 1L) saved <<- frame$i
    gc()
    x
}
z <- vapply(1:3,retain,0L)
stopifnot(identical(saved,3L),identical(z,1:3))
z <- lapply(1:3,retain)
stopifnot(identical(saved,1L),identical(z,list(1L,2L,3L)))
alias <- sqrt
stopifnot(identical(tryCatch(lapply(-1,sqrt),warning=conditionCall), quote(FUN(X[[i]], ...))),
          identical(tryCatch(vapply(-1,sqrt,0),warning=conditionCall), quote(FUN(X[[i]], ...))),
          identical(tryCatch(alias(-1),warning=conditionCall), quote(alias(-1))),
          identical(tryCatch(.Primitive("vapply"),error=conditionCall), quote(.Primitive("vapply"))))
"##,
        )
        .unwrap();
}
