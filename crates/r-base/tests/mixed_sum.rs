#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn variadic_sums_and_imaginary_parts_follow_gnu() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
i <- rep(1073741824L, 2)
stopifnot(identical(sum(3.14,i),sum(i,3.14)), identical(sum(1+2i,i), sum(i,1+2i)),
          identical(sum(i,-1L),2147483647),identical(sum(NA_integer_,i),NA_integer_),
          identical(sum(i,NA_integer_),NA_real_), identical(sum(1e16,c(-1e16,1)),0),
          identical(sum(1:1000000,0.25),500000500000.25),identical(sum(1:3,4:6),21L),
          identical(sum(NULL),0L),identical(sum(NULL,numeric()),0),
          identical(sum(NA_integer_,complex(),na.rm=TRUE),0+0i),
          identical(Im(sum(NA_real_,1+2i)),2),is.na(Im(sum(NA_integer_,1+2i))),
          is.nan(sum(NaN,NA_real_)),!is.nan(sum(NA_real_,NaN)))
x <- matrix(c(NA_real_,NaN,1,2),2,dimnames=list(c("a","b"),NULL))
stopifnot(identical(Im(x),matrix(0,2,2,dimnames=dimnames(x))),
          identical(Im(c(a=NA_integer_)),c(a=0)),is.na(Im(NA_complex_)))
Im.widget <- function(z) 73
stopifnot(identical(Im(structure(NA_real_,class="widget")),73))
"#,
        )
        .unwrap();
}

#[test]
fn sprintf_distinguishes_arithmetic_na_from_nan() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- sum(NA_real_, NaN)
        stopifnot(identical(sprintf("%g", c(x,NaN,NA_real_,Inf)),c("NA","NaN","NA","Inf")),
                  identical(sprintf("%d",x),"NA"),
                  identical(sprintf("%f",x),"NA"),
                  identical(sprintf("%e",x),"NA"))
    "#,
        )
        .unwrap();
}
