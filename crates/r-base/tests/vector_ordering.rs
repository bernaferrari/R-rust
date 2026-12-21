#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn unique_keeps_excluded_values_and_distinguishes_missing_keys() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(NA, NaN, NaN, NA, 1)
stopifnot(identical(unique(x, incomparables=NA), c(NA, NaN, NA, 1)),
          identical(unique(x, incomparables=NaN), c(NA, NaN, NaN, 1)),
          identical(unique(c(1,2,1,3,1), 1), c(1,2,1,3,1)),
          identical(unique(c("a","b","b","a"), incomparables="b"), c("a","b","b")),
          identical(unique(c(1,2,1,3,2), fromLast=TRUE), c(1,3,2)),
          identical(unique(c(-0,0,NaN,0/0,NA_real_)), c(0,NaN,NA_real_)),
          identical(duplicated(x), c(FALSE,FALSE,TRUE,TRUE,FALSE)),
          identical(anyDuplicated(x,fromLast=TRUE), 2L))
"#,
        )
        .unwrap();
}

#[test]
fn numeric_order_is_stable_across_radix_passes_and_missing_buckets() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- rep(c(NA_real_, 0, -Inf, NaN, -0, Inf, -1, 1), 200)
i <- seq(1L, length(x), by=8L)
missing <- as.vector(rbind(i, i+3L))
zeros <- as.vector(rbind(i+1L, i+4L))
asc <- c(i+2L, i+6L, zeros, i+7L, i+5L)
desc <- c(i+5L, i+7L, zeros, i+6L, i+2L)
stopifnot(identical(order(x), c(asc, missing)),
          identical(order(x, na.last=FALSE, decreasing=TRUE), c(missing, desc)),
          identical(order(x, na.last=NA), asc),
          identical(sort(x, decreasing=TRUE), x[desc]),
          identical(order(c(NA_integer_,1L,-2L,1L),na.last=NA), c(3L,2L,4L)))
"#,
        )
        .unwrap();
}
