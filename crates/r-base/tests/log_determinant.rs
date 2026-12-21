#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn determinant_preserves_pivot_precision_sign_and_dispatch() {
    Session::try_new().expect("initialize session").eval_script(r##"
a <- matrix(c(1.001, .003, .003, 1.002), 2)
d <- determinant(a)
expected <- log(a[1,1]) + log(a[2,2] - a[2,1]/a[1,1]*a[1,2])
stopifnot(identical(d, structure(list(modulus=structure(expected, logarithm=TRUE), sign=1L), class="det")))
for (v in c(1e200, 1e-200)) {
    d <- determinant(diag(c(-v, v)))
    stopifnot(identical(as.numeric(d$modulus), 2 * log(v)), identical(d$sign, -1L))
}
x <- matrix(c(0L, 3L, 2L, 0L), 2L)
z <- determinant(x, FALSE)
stopifnot(identical(z, structure(list(modulus=structure(6, logarithm=FALSE), sign=-1L), class="det")),
          identical(x, matrix(c(0L, 3L, 2L, 0L), 2L)))
s <- matrix(c(0, 2, 0, 3), 2)
stopifnot(identical(determinant(s)$sign, 1L), determinant(s)$modulus == -Inf,
          determinant(s, FALSE)$modulus == 0, det(matrix(numeric(),0L,0L)) == 1)
determinant.demo <- function(x, logarithm=TRUE, ...) list(sign=-1L, modulus=0)
stopifnot(identical(det(structure(1, class="demo")), -1))
stopifnot(identical(tryCatch(determinant(x, NA), error=conditionMessage),
                    "argument 'logarithm' must be logical"))
"##).unwrap();
}

#[test]
fn trailing_update_propagates_missing_values_through_zero_multipliers() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for (log in c(TRUE, FALSE)) {
    na <- determinant(matrix(c(1, NA, 0, 1), 2), log)
    nan <- determinant(matrix(c(1, NaN, 0, 1), 2), log)
    stopifnot(is.na(na$modulus), !is.nan(na$modulus), is.nan(nan$modulus),
              identical(na$sign, 1L), identical(nan$sign, 1L))
}
stopifnot(identical(det(matrix(c(0,0,NA,1),2)), 0))
"#,
        )
        .unwrap();
}
