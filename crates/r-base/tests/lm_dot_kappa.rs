#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn lm_expands_dot_and_exact_kappa_uses_qr_factor() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"data(longley)
fm1 <- lm(Employed ~ ., data=longley)
cat(paste(names(coef(fm1)), collapse='|'), '\n', sep='')
cat(isTRUE(all.equal(23845862, kappa(fm1, exact=TRUE))), '\n', sep='')
"#,
        )
        .expect("longley dot/kappa probe");
    assert_eq!(
        output,
        "(Intercept)|GNP.deflator|GNP|Unemployed|Armed.Forces|Population|Year\nTRUE\n"
    );
}
