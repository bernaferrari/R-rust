use r_runtime::embed::PureSession;

#[test]
fn matrix_and_variadic_callbacks_preserve_identity_and_named_arguments() {
    let mut session = PureSession::new();
    session.eval_output(r#"
       x <- matrix(1:4,2)
       stopifnot(identical(apply(x,2L,rank,na.last="keep"),matrix(c(1,2,1,2),2)))
       stopifnot(identical(cor(x,method="spearman"),matrix(c(1,1-.Machine$double.eps,1-.Machine$double.eps,1),2,2)))
    "#).unwrap();
    assert_eq!(
        session
            .eval_output(include_str!("fixtures/mapply-public-contract.R"))
            .unwrap(),
        include_str!("fixtures/mapply-public-contract.out")
    );
}

#[test]
fn palette_updates_are_atomic_and_numeric_colours_use_the_current_palette() {
    let mut session = PureSession::new();
    session.enable_browser_files();
    let output = session
        .eval_output(include_str!("fixtures/palette-public-contract.R"))
        .unwrap();
    assert_eq!(output, include_str!("fixtures/palette-public-contract.out"));
}

#[test]
fn unlist_coerces_to_the_result_type_and_preserves_requested_names() {
    let mut session = PureSession::new();
    let output = session
        .eval_output(include_str!("fixtures/unlist-coercion.R"))
        .unwrap();
    assert_eq!(output, "ok\n");
}
