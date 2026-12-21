#![forbid(unsafe_code)]

#[test]
fn arima_css_reports_uncertainty_only_for_free_parameters() {
    r_base::session::Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(1.2,2.1,1.7,2.8,3.2,2.6,3.4,2.9,3.8,3.1)
fit <- arima(x,c(1,0,0),method="CSS")
stopifnot(identical(dimnames(fit$var.coef),rep(list(c("ar1","intercept")),2L)),fit$code==0L)
fixed <- arima(x,c(1,0,0),method="CSS",fixed=c(.2,1))
stopifnot(identical(fixed$var.coef,numeric()))
fit2 <- arima(x,c(1,0,0),method="CSS-ML")
stopifnot(identical(dimnames(fit$var.coef),dimnames(fit2$var.coef)),fit2$code==0L)
"#,
        )
        .unwrap();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn arima_css_contracts_each_squared_residual() {
    r_base::session::Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(1.2,2.1,1.7,2.8,3.2,2.6,3.4,2.9,3.8,3.1)
value <- .Call(stats:::C_ARIMA_CSS, x-0x1.570a3d70a3d6ep+1,
               c(1L,1L,0L,0L,1L,0L,0L), .001, 0, 1L, FALSE)
stopifnot(identical(sprintf("%.17g",value), "0.39792337773333358"))
"#,
        )
        .unwrap();
}
