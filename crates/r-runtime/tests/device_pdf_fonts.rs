use r_runtime::embed::PureSession;

fn pdf(code: &str) -> String {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    let res = session.eval_output(code);
    assert!(res.is_ok(), "pdf eval failed: {res:?}");
    let bytes = session.export_file("fonts.pdf");
    assert!(bytes.is_ok(), "export fonts.pdf failed: {bytes:?}");
    String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned()
}

#[test]
fn mixed_cid_and_type1_text_uses_each_selected_resource() {
    let file = pdf(r#"
pdf("fonts.pdf",family="Japan1",compress=FALSE,useKerning=FALSE)
par(mar=rep(0,4))
plot.new()
text(.5,.5,"F.1")
text(.5,.4,"A",family="Helvetica")
text(.5,.3,"A",family="Times")
text(.5,.2,"A",family="Courier")
invisible(dev.off())
"#);
    for name in [
        "KozMinPro-Regular-Acro",
        "Helvetica",
        "Times-Roman",
        "Courier",
    ] {
        let object = file
            .split_once(&format!("/{name} "))
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap();
        let id = object.parse::<usize>().unwrap();
        assert!(file.contains(&format!("\n{id} 0 obj\n<< /Type /Font ")));
        assert!(
            file.contains(&format!("/BaseFont /{name}")),
            "{name} resource missing"
        );
        assert!(
            file.contains(&format!("BT /{name} 12 Tf")),
            "{name} not selected"
        );
    }
    assert!(file.contains("/Ordering (Japan1)"));
    assert!(file.contains("/Encoding /UniJIS-UCS2-H"));
    assert!(file.contains("<0046002E0031> Tj"));
    assert!(!file.contains("DejaVuSans"));
}

#[test]
fn type1_kerning_is_local_to_the_pdf_device() {
    for (kern, expected) in [("TRUE", "[<41> 70 <56>] TJ"), ("FALSE", "[<4156>] TJ")] {
        let file = pdf(&format!(
            r#"
pdf("fonts.pdf",family="Helvetica",compress=FALSE,useKerning={kern})
plot.new()
text(.5,.5,"AV")
invisible(dev.off())
"#
        ));
        assert!(file.contains(expected), "expected {expected}");
    }
}
