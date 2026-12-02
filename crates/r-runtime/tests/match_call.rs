use r_runtime::embed::PureSession;

#[test]
fn calls_match_formals_and_preserve_unevaluated_expressions() {
    let mut session = PureSession::new();
    let output = session
        .eval_output(include_str!("fixtures/match-call-contract.R"))
        .unwrap();
    assert_eq!(output.trim(), "[1] TRUE");
}

#[test]
fn missing_follows_forwarded_promises_and_dots_without_forcing() {
    let mut session = PureSession::new();
    let output = session
        .eval_output(include_str!("fixtures/missing-forwarding/controls.R"))
        .unwrap();
    assert_eq!(
        output,
        include_str!("fixtures/missing-forwarding/controls.out")
    );
}
