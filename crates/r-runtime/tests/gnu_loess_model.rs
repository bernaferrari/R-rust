use r_runtime::embed::PureSession;

#[test]
fn gnu_loess_model_keeps_row_names_and_interpolation_surface() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session.import_file("gnu.rds", include_bytes!("fixtures/gnu-loess-surface.rds"));
    let result = session.eval_output(
        "s <- readRDS('gnu.rds'); print(identical(names(s$model$y), as.character(1:30))); print(max(abs(predict(s$model, s$q) - s$expected)) < 1e-9)",
    ).unwrap();
    assert_eq!(result, "[1] TRUE\n[1] TRUE\n");
    for change in [
        "parameter[1] <- 5L",
        "a <- integer(0)",
        "vval <- numeric(0)",
    ] {
        let code = format!(
            "bad <- s$model; bad$kd${change}; tryCatch(predict(bad, s$q), error=conditionMessage)"
        );
        assert_eq!(
            session.eval_output(&code).unwrap(),
            "[1] \"invalid or corrupted loess object\"\n"
        );
        assert_eq!(
            session
                .eval_output("max(abs(predict(s$model, s$q) - s$expected)) < 1e-9")
                .unwrap(),
            "[1] TRUE\n"
        );
    }
}
