#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn parallel_extrema_preserve_missing_payloads_and_reject_unordered_inputs() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for (f in list(pmin, pmax)) {
    x <- c(1, NaN, NA, NaN, NA, NaN, NA)
    y <- c(NaN, NA, NaN, NaN, NA, 2, 2)
    stopifnot(
        identical(f(x, y), c(NaN, NA, NaN, NaN, NA, NaN, NA)),
        identical(f(x, y, na.rm=TRUE), c(1, NA, NaN, NaN, NA, 2, 2)),
        identical(f(y, x, na.rm=TRUE), c(1, NaN, NA, NaN, NA, 2, 2)),
        identical(f(NA_integer_, NaN, na.rm=TRUE), NaN),
        identical(1/f(-1/Inf, 0), -Inf),
        identical(tryCatch(f(1, 1i), error=conditionMessage), "invalid input type"),
        identical(tryCatch(f(as.raw(1)), error=conditionMessage), "invalid input type"),
        identical(f(numeric(), 1, 1i), numeric())
    )
}
"#,
        )
        .unwrap();
}
