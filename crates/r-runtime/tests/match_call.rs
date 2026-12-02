use r_runtime::embed::PureSession;

#[test]
fn calls_match_formals_and_preserve_unevaluated_expressions() {
    let mut session = PureSession::new();
    let output = session
        .eval_output(include_str!("fixtures/match-call-contract.R"))
        .unwrap();
    assert_eq!(output.trim(), "[1] TRUE");
}
