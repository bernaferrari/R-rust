#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn complex_nonfinite_products_follow_scalar_arithmetic() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
vals <- c(0,1,NaN,Inf)
for (ar in vals) for (ai in vals) for (br in vals) for (bi in vals) {
    a <- ar + 1i*ai
    b <- br + 1i*bi
    stopifnot(identical(a*b, as.complex(a %*% b)),
              identical(a*b, as.complex(crossprod(a,b))),
              identical(a*b, as.complex(tcrossprod(a,b))))
}
stopifnot(identical(getOption("matprod"), "default"),
          identical(tryCatch(options(matprod="invalid"),error=conditionMessage),
                    "invalid value for 'matprod'"))
"#,
        )
        .unwrap();
}

#[test]
fn matrix_product_checks_output_budget_and_keeps_inputs_usable() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("x <- rep(1+2i, 2000L); invisible(gc())")
        .unwrap();
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 1024 * 1024);
    let error = session.eval_script("tcrossprod(x)").unwrap_err();
    assert!(
        error.to_string().contains("memory limit exceeded"),
        "{error}"
    );
    assert!(!session.heap.limits.memory_cap_tripped);
    session
        .eval_script("stopifnot(identical(as.complex(crossprod(x)), -6000+8000i))")
        .unwrap();
}
