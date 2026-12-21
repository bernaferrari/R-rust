use r_runtime::embed::PureSession;

/// The registered dpq routines exactly as GNU's generated math wrappers:
/// vectorized over the first argument's length, silent mod recycling,
/// scalar tail/log flags, noncentrality variants riding the same path.
#[test]
fn dpq_lattice_matches_gnu_exactly() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"cat(plnorm(1), "\n")
cat(qbeta(0.5, 2, 3), "\n")
cat(dbinom(0:3, 3, 0.5), "\n")
cat(phyper(1, 5, 7, 3), "\n")
cat(qtukey(0.95, 3, 10), "\n")
cat(pnorm(1:4, mean=1:2), "\n")
cat(pchisq(5, 2, ncp=1), "\n")
cat(dnorm(1, log=TRUE), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "0.5 \n\
         0.3857276 \n\
         0.125 0.375 0.375 0.125 \n\
         0.6363636 \n\
         3.876777 \n\
         0.5 0.5 0.9772499 0.9772499 \n\
         0.81071 \n\
         -1.418939 \n"
    );
}
