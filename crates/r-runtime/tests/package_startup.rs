use r_runtime::embed::PureSession;

#[test]
fn attachments_namespace_names_and_s3_registration_match_startup() {
    let mut session = PureSession::try_new().expect("initialize session");
    assert_eq!(
        session
            .eval_output(include_str!("fixtures/namespace-s3-startup-contract.R"))
            .unwrap(),
        include_str!("fixtures/namespace-s3-startup-contract.out")
    );
}
