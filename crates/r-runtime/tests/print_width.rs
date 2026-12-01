use r_runtime::embed::PureSession;

#[test]
fn quoted_vectors_match_gnu() {
    let mut session = PureSession::new();
    let text = session
        .eval_output(include_str!("fixtures/quote-options-contract.R"))
        .unwrap();
    assert_eq!(text, include_str!("fixtures/quote-options-contract.out"));
}

#[test]
fn unicode_vector_and_array_columns_match_gnu() {
    let mut session = PureSession::new();
    let text = session
        .eval_output(include_str!("fixtures/unicode-print-width-contract.R"))
        .unwrap();
    assert_eq!(
        text,
        include_str!("fixtures/unicode-print-width-contract.out")
    );
}
