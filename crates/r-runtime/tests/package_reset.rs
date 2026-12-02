use r_runtime::embed::PureSession;

#[test]
fn package_and_compiled_method_contracts_share_a_session() {
    let mut session = PureSession::new();
    session.enable_browser_files();
    macro_rules! check {
        ($name:literal) => {
            assert_eq!(
                session
                    .eval_output(include_str!(concat!("fixtures/", $name, ".R")))
                    .unwrap(),
                include_str!(concat!("fixtures/", $name, ".out")),
                "{}",
                $name
            );
        };
    }

    check!("namespace-s3-startup-contract");
    check!("base-print-methods-public-contract");
    check!("compiled-dots-public-contract");
    check!("vector-print-limits-public-contract");
    check!("print-digits-public-contract");
    check!("prmatrix-public-contract");
    check!("condition-handler-stack-public-contract");
    check!("attribute-print-public-contract");
}
