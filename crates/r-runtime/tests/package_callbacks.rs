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

#[test]
fn sampling_validates_inputs_before_drawing_and_matches_gnu_rng_state() {
    let mut session = PureSession::new();
    assert_eq!(
        session
            .eval_output(include_str!("fixtures/sample-condition-contract.R"))
            .unwrap(),
        include_str!("fixtures/sample-condition-contract.out")
    );
    session
        .eval_output(
            r#"
        set.seed(17)
        stopifnot(identical(sample.int(20L, 2L), c(18L, 8L)))
        set.seed(17)
        stopifnot(identical(sample.int(1e12, 3L, useHash=TRUE),
                            c(764368353249, 950939650543, 714829529238)))
    "#,
        )
        .unwrap();
}
