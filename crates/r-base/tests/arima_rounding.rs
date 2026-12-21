#![forbid(unsafe_code)]

// Coefficients, likelihood and innovation variance from pinned GNU R.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn arima_free_fit_rounding_matches_gnu() {
    r_base::session::Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(1.2, 2.1, 1.7, 2.8, 3.2, 2.6, 3.4, 2.9, 3.8, 3.1)
fit <- arima(x[1:6], c(1,0,1), method="ML")
stopifnot(identical(sprintf("%.17g", c(fit$coef,fit$loglik,fit$sigma2)),
              c("0.38908375015670321","0.021363653894105685","2.1978100112922947",
                "-5.799921877252288","0.39267865863090007")))
fit <- arima(x, c(1,0,1), method="ML", SSinit="Rossignol2011")
stopifnot(identical(sprintf("%.17g", c(fit$coef,fit$loglik,fit$sigma2)),
              c("0.79833864714103497","-0.30734519545427064","2.5462679225022269",
                "-9.9374464202848145","0.40436548687527579")))
"#,
        )
        .unwrap();
}
