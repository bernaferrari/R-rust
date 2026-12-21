use r_runtime::embed::PureSession;

#[test]
fn postscript_gray_and_grey_use_distinct_pinned_operators() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    for (model, first, second) in [
        ("gray", "0.2130 setgray", "0.0720 setgray"),
        ("grey", "1 0 0 rgb", "0 0 1 rgb"),
        ("unknown", "1 0 0 rgb", "0 0 1 rgb"),
    ] {
        session
            .eval_output(&format!(
                r#"
            postscript("color.ps",colormodel="{model}",bg="red")
            plot.new()
            par(bg="blue")
            plot.new()
            invisible(dev.off())
        "#
            ))
            .unwrap();
        let bytes = session.export_file("color.ps").unwrap();
        let page = String::from_utf8_lossy(&bytes);
        let fills = page
            .lines()
            .filter_map(|line| line.strip_prefix("/bg { ")?.strip_suffix(" } def"))
            .collect::<Vec<_>>();
        assert_eq!(fills, [first, second]);
    }
}
