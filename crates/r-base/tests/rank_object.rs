#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn rank_classed_raw_uses_subset_and_ops_for_sort_and_ties() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
## sort(), order(), rank() for "raw - object":
int8 <- function(x) structure(x, class = c("int8", oldClass(x)))
`[.int8` <- function(x, ...) structure(NextMethod("["), class=class(x))
set.seed(2); si <- sample.int(37)
rI <- int8(as.raw(si))
stopifnot(exprs = {
    identical(rank (rI), rank (si))
    identical(order(rI), order(si))
    identical(sort (rI), int8(as.raw(1:37)))
})
## failed in  R <= 4.0.2
x <- int8(as.raw(c(2,1,2,4)))
stopifnot(identical(rank(x), c(2.5,1,2.5,4)),
          identical(rank(x, ties.method="min"), c(2L,1L,2L,4L)),
          identical(rank(x, ties.method="max"), c(3L,1L,3L,4L)),
          identical(tryCatch(rank(unclass(x)),error=conditionMessage),
                    "raw vectors cannot be sorted"))
Ops.int8 <- function(e1, e2) {
    invisible(gc())
    if (.Generic == ">") as.integer(e1) < as.integer(e2)
    else as.integer(e1) == as.integer(e2)
}
stopifnot(identical(rank(x), c(2.5,4,2.5,1)))
Ops.int8 <- function(e1, e2) stop("comparison failed")
stopifnot(identical(tryCatch(rank(x),error=conditionMessage), "comparison failed"))
"##,
        )
        .unwrap();
}
