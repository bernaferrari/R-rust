#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn lapply_binds_a_fresh_index_and_preserves_subscript_syntax() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
## check that internal index in lapply is guarded against mutation
f1 <- function(x) parent.frame()$i
stopifnot(identical(unlist(lapply(1:3, f1)), 1:3))
f2 <- function(x) {
    e <- parent.frame()
    if (x == 1) { ii <<- e$i; e$i[] <- e$i}
    x
}
stopifnot(identical(unlist(lapply(1:3, f2)), 1:3))
stopifnot(identical(ii, 1L))
i <- 99L
inspect <- function(x) {
    e <- parent.frame()
    gc()
    stopifnot(identical(substitute(x), quote(X[[i]])),
              identical(sys.call(), quote(FUN(X[[i]], ...))),
              identical(e$FUN, inspect), identical(e$X, list(NULL, 2L)))
    j <- e$i
    e$i <- 42L
    list(j, x)
}
stopifnot(identical(lapply(list(NULL, 2L), inspect),
                    list(list(1L, NULL), list(2L, 2L))), identical(i, 99L))
"##,
        )
        .unwrap();
}

#[test]
fn lapply_match_call_sees_the_original_tagged_promises() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
inspect <- function(z, ...) {
    m <- match.call(expand.dots=FALSE)
    stopifnot(identical(m$z, quote(X[[i]])),
              identical(m$..., pairlist(x=2, quote(..2))))
    z
}
stopifnot(identical(lapply(X=list(1L), FUN=inspect, x=2, mean), list(1L)))
"##,
        )
        .unwrap();
}

#[test]
fn lapply_matches_before_forcing_fun_then_x() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
f <- function(z,k,unused) {gc(); z + k}
counter <- 0L
z <- lapply(k={counter <<- counter + 1L; 3L}, FUN=f, X=1:2, unused=stop("unused"))
stopifnot(identical(z, list(4L,5L)), counter == 1L)
err <- tryCatch(lapply(X=stop("ran"), X=1, FUN=identity), error=conditionMessage)
stopifnot(identical(err,'formal argument "X" matched by multiple actual arguments'))
order <- character()
tag <- function(name,x) {order <<- c(order, name); x}
r <- lapply(X=tag("X",1:2), FUN=tag("FUN",identity))
stopifnot(identical(order,c("FUN","X")), identical(r,list(1L,2L)))
"##,
        )
        .unwrap();
}
