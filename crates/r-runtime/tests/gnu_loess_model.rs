use r_runtime::embed::PureSession;

#[test]
fn gnu_loess_model_keeps_row_names_and_interpolation_surface() {
    let mut session = PureSession::new();
    session.enable_browser_files();
    session.import_file("gnu.rds", include_bytes!("fixtures/gnu-loess-surface.rds"));
    let result = session.eval_output(
        "s <- readRDS('gnu.rds'); print(identical(names(s$model$y), as.character(1:30))); print(max(abs(predict(s$model, s$q) - s$expected)) < 1e-9)",
    ).unwrap();
    assert_eq!(result, "[1] TRUE\n[1] TRUE\n");
}
