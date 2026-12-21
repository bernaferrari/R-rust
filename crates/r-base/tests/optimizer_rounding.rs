#![forbid(unsafe_code)]

// The pinned macOS arm64 GNU R oracle contracts floating-point products.
// Use round-tripping decimal strings so byte comparisons do not depend on
// the parser's conversion of a 17-digit source literal.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn rosenbrock_optimizer_results_match_pinned_gnu() {
    r_base::session::Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
fr <- function(p) 100 * (p[2] - p[1]^2)^2 + (1 - p[1])^2
gr <- function(p) c(-400 * p[1] * (p[2] - p[1]^2) - 2 * (1 - p[1]), 200 * (p[2] - p[1]^2))
p <- c(-1.2, 1)
check <- function(fit, expected, counts, code) {
    stopifnot(identical(sprintf("%.17g", c(fit$par, fit$value)), expected),
              identical(as.integer(fit$counts), counts), identical(fit$convergence, code))
}
check(optim(p, fr, gr, method="L-BFGS-B"),
      c("0.99999971674932298", "0.99999947177995274", "2.2677617643810783e-13"),
      c(47L, 47L), 0L)
check(optim(p, fr, method="L-BFGS-B"),
      c("0.99980003783382454", "0.99960011579791486", "3.9984867903696438e-08"),
      c(49L, 49L), 0L)
check(optim(p, fr, method="CG", control=list(type=3L)),
      c("0.94331310782209687", "0.88952837035218124", "0.0032119178900309017"),
      c(352L, 101L), 1L)
fit <- nlm(fr, p, hessian=TRUE)
stopifnot(identical(fit$code, 1L), identical(fit$iterations, 23L),
          identical(sprintf("%.17g", c(fit$minimum, fit$estimate, fit$gradient, fit$hessian)),
              c("3.9737654444861321e-12", "0.99999800663921257", "0.99999601495037826",
                "-6.5392005545988035e-07", "3.3359593976126505e-07",
                "802.23682348380407", "-400.01920265546585",
                "-400.01920265546585", "200.00000000044406")))
## Deep backtracking exercises the cubic interpolation in uncmin.
back <- nlm(fr, c(1.8, 2), stepmax=1562.0499351813307)
stopifnot(identical(sprintf("%.17g", c(back$minimum, back$estimate)),
                    c("3.9829348503405818e-12", "0.99999800427876306", "0.99999600799941668")))
"#,
        )
        .unwrap();
}
