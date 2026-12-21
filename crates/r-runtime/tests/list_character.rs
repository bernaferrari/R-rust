use r_runtime::embed::PureSession;

#[test]
fn list_and_expression_comparisons_match_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let text = session
        .eval_output(include_str!("fixtures/list-character-contract.R"))
        .unwrap();
    assert_eq!(text, "list comparison and supsmu: PASS\n");
}

#[test]
fn expression_comparison_keeps_operands_alive_and_preserves_names() {
    PureSession::try_new()
        .expect("initialize session")
        .eval_output(
            r#"
        stopifnot(identical(expression(a=1,b=x+1) == {invisible(gc());c("1","x + 1")},
                            c(a=TRUE,b=TRUE)),
                  identical(c("1","x + 1") == expression(a=1,b=x+1), c(a=TRUE,b=TRUE)),
                  identical(expression(1,2) == NULL, logical()),
                  identical(tryCatch(expression(1,2) == 1, error=conditionMessage),
                            "'list' object cannot be coerced to type 'double'"))
    "#,
        )
        .unwrap();
}
