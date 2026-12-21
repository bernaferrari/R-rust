use r_runtime::embed::PureSession;

// Numbers and operators from pinned devPS.c PDF_SetFill, using uncompressed
// page streams so the test covers both device selection and rendering.
#[test]
fn pdf_models_apply_to_background_and_text() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    for (model, red, blue) in [
        ("gray", "0.213 g", "0.072 g"),
        ("grey", "0.213 g", "0.072 g"),
        (
            "cmyk",
            "0.000 1.000 1.000 0.000 k",
            "1.000 1.000 0.000 0.000 k",
        ),
        ("rgb", "1 0 0 rg", "0 0 1 rg"),
    ] {
        session
            .eval_output(&format!(
                r#"
         pdf("color.pdf",colormodel="{model}",bg="red",compress=FALSE)
         plot.new()
         text(.5,.5,"color",col="blue")
         invisible(dev.off())
        "#
            ))
            .unwrap();
        let bytes = session.export_file("color.pdf").unwrap();
        let page = String::from_utf8_lossy(&bytes);
        for op in [red, blue] {
            assert!(page.lines().any(|s| s == op), "{model} is missing {op}");
        }
    }
}
