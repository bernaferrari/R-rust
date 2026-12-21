use r_runtime::embed::PureSession;

#[test]
fn package_and_compiled_method_contracts_share_a_session() {
    let mut session = PureSession::try_new().expect("initialize session");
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

    check!("s3-methods-public-contract");
    check!("namespace-s3-startup-contract");
    check!("base-print-methods-public-contract");
    check!("compiled-dots-public-contract");
    check!("vector-print-limits-public-contract");
    check!("print-digits-public-contract");
    check!("prmatrix-public-contract");
    check!("condition-handler-stack-public-contract");
    check!("attribute-print-public-contract");
}

#[test]
fn public_methods_match_gnu_with_default_and_empty_library_paths() {
    for mut session in [
        PureSession::try_new().expect("initialize session"),
        PureSession::try_new_with_path_policy(Vec::new(), "").expect("initialize confined session"),
    ] {
        assert_eq!(
            session
                .eval_output(include_str!(
                    "../../../tests/conformance/cases/284_methods_runtime_registry.R"
                ))
                .unwrap(),
            include_str!("../../../tests/conformance/golden/284_methods_runtime_registry.out")
        );
    }
}
