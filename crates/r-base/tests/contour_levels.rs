#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn graphics_contour_checks_levels_at_the_default_method() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
z <- matrix(1:12, 3)
capture <- function(...) tryCatch(contour(...),error=identity)
tt <- tryCatch(contour(z, levels=c(1,2,3,-Inf)),error=identity)
stopifnot(inherits(tt, "error"),
          identical(tt$message, "non-finite level values: levels[4] = -inf"),
          identical(conditionCall(tt)[[1]], quote(contour.default)),
          identical(capture(z, levels=c(NA,1))$message,
                    "non-finite level values: levels[1] = nan"),
          identical(capture(z, levels=c("1","Inf"))$message,
                    "non-finite level values: levels[2] = inf"),
          identical(capture(z, levels=numeric())$message, "no 'levels'"),
          identical(capture(z, method="unknown")$message, "invalid 'method' value"),
          identical(capture(1:2,1:4,z)$message, "dimension mismatch"))
count <- 0L
stopifnot(is.null(contour(z, levels={count <<- count+1L; c(1,2,3)})), count == 1L)
"##,
        )
        .unwrap();
}
