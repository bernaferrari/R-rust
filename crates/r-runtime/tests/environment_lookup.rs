use r_runtime::embed::PureSession;

#[test]
fn lookup_filters_each_frame_and_forces_promises_once() {
    let mut session = PureSession::try_new().expect("initialize session");
    assert!(
        session
            .eval_output(include_str!("fixtures/get-lazy-mode-public-contract.R"))
            .unwrap()
            .ends_with("[1] TRUE\n")
    );
}
