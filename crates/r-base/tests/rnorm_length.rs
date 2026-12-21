#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn rnorm_handles_vector_lengths_without_advancing_the_wrong_number_of_draws() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
set.seed(42)
x <- sort(runif(20))
y <- (2*x^(1/3) + rnorm(x)/16)^3
fit <- lm(I(y ^ (1/3)) ~ I(x ^ (1/3)))
stopifnot(length(y) == 20L, class(r <- residuals(fit)) == "numeric",
          names(r) == as.character(seq_along(r)))
for (n in list(x, c(NA, TRUE), c("a", "b"), 1:7, list(1, 2), numeric())) {
    set.seed(246)
    draw <- rnorm(n, mean = 1:2, sd = c(1, 0, 3))
    seed <- .Random.seed
    set.seed(246)
    stopifnot(identical(draw, rnorm(length(n), mean = 1:2, sd = c(1, 0, 3))),
              identical(seed, .Random.seed))
}
set.seed(123)
seed <- .Random.seed
for (n in list(-1, Inf, NA_real_, NA_integer_, NULL)) {
    stopifnot(identical(tryCatch(rnorm(n), error = conditionMessage), "invalid arguments"))
}
stopifnot(identical(seed, .Random.seed), length(rnorm(2.9)) == 2L)
"##,
        )
        .unwrap();
}
