use r_runtime::embed::PureSession;

#[test]
fn matrix_and_variadic_callbacks_preserve_identity_and_named_arguments() {
    let mut session = PureSession::try_new().expect("initialize session");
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
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    let output = session
        .eval_output(include_str!("fixtures/palette-public-contract.R"))
        .unwrap();
    assert_eq!(output, include_str!("fixtures/palette-public-contract.out"));
}

#[test]
fn unlist_coerces_to_the_result_type_and_preserves_requested_names() {
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(include_str!("fixtures/unlist-coercion.R"))
        .unwrap();
    assert_eq!(output, "ok\n");
}

#[test]
fn sampling_validates_inputs_before_drawing_and_matches_gnu_rng_state() {
    let mut session = PureSession::try_new().expect("initialize session");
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

#[test]
fn registered_tools_and_methods_adapters_match_gnu_contracts() {
    for (source, expected) in [
        (
            include_str!("fixtures/tools-portable-package-contract.R"),
            include_str!("fixtures/tools-portable-package-contract.out"),
        ),
        (
            include_str!("fixtures/s4-cache-new-contract.R"),
            include_str!("fixtures/s4-cache-new-contract.out"),
        ),
    ] {
        let mut session = PureSession::try_new().expect("initialize session");
        assert_eq!(session.eval_output(source).unwrap(), expected);
    }
}

#[test]
fn correlation_and_arima_keep_matrix_names() {
    for (source, expected) in [
        (
            include_str!("fixtures/correlation-public-contract.R"),
            include_str!("fixtures/correlation-public-contract.out"),
        ),
        (
            include_str!("fixtures/arima0-public-contract.R"),
            include_str!("fixtures/arima0-public-contract.out"),
        ),
    ] {
        let mut session = PureSession::try_new().expect("initialize session");
        assert_eq!(session.eval_output(source).unwrap(), expected);
    }
}

#[test]
fn subsetting_argument_names_survive_model_call_deparse() {
    let mut session = PureSession::try_new().expect("initialize session");
    session
        .eval_output(
            r#"
        stopifnot(identical(deparse(quote(xm[, 1, drop = FALSE])), "xm[, 1, drop = FALSE]"))
        stopifnot(identical(deparse(quote(xm[[1, exact = FALSE]])), "xm[[1, exact = FALSE]]"))
    "#,
        )
        .unwrap();
}

#[test]
fn split_preserves_factor_level_and_input_order_when_bucketing() {
    let mut session = PureSession::try_new().expect("initialize session");
    session
        .eval_output(
            r#"
        y <- c(one=11L, two=12L, three=13L, four=14L, five=15L, six=16L)
        f <- factor(c("a", NA, "b"), levels=c("b", "empty", "a"))
        stopifnot(identical(split(y, f), list(b=y[c(3L,6L)], empty=y[integer()], a=y[c(1L,4L)])))
        stopifnot(identical(split(y, f, drop=TRUE), list(b=y[c(3L,6L)], a=y[c(1L,4L)])))
        stopifnot(identical(as.integer(factor(c(20L, -2L, NA_integer_, 2L, -2L))),
                            c(3L,1L,NA_integer_,2L,1L)))
        stopifnot(identical(split(1:6, c(20L, 2L)), list(`2`=c(2L,4L,6L), `20`=c(1L,3L,5L))))
    "#,
        )
        .unwrap();
}
