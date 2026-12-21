use r_runtime::embed::PureSession;

#[test]
fn imported_gnu_bytecode_literals_and_closure_bodies_are_independent() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session.import_file(
        "literals.rds",
        include_bytes!("fixtures/gnu-bytecode-string-literals.rds"),
    );
    session
        .eval_output("functions <- readRDS('literals.rds')")
        .unwrap();
    let output = session
        .eval_output(include_str!(
            "fixtures/bytecode-string-cow-public-contract.R"
        ))
        .unwrap();
    assert_eq!(output, "[1] TRUE\n");
}
