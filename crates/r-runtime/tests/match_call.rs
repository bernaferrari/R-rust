use r_runtime::embed::PureSession;

#[test]
fn unary_closure_preserves_promises_and_the_supplied_argument_context() {
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(include_str!("fixtures/unary-closure-call.R"))
        .unwrap();
    assert_eq!(output, "ok\n");
}

#[test]
fn calls_match_formals_and_preserve_unevaluated_expressions() {
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(include_str!("fixtures/match-call-contract.R"))
        .unwrap();
    assert_eq!(output.trim(), "[1] TRUE");
}

#[test]
fn missing_follows_forwarded_promises_and_dots_without_forcing() {
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(include_str!("fixtures/missing-forwarding/controls.R"))
        .unwrap();
    assert_eq!(
        output,
        include_str!("fixtures/missing-forwarding/controls.out")
    );
}

#[test]
fn callback_frames_keep_captured_arguments_and_lazy_forwarding() {
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(include_str!("fixtures/shared-apply-arguments.R"))
        .unwrap();
    assert_eq!(output, "ok\n");
}
