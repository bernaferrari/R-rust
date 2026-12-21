use r_runtime::embed::PureSession;

fn pdf(code: &str) -> Result<String, String> {
    let mut session = PureSession::try_new().map_err(|err| err.to_string())?;
    session.enable_browser_files();
    session.eval_output(code)?;
    let bytes = session.export_file("fonts.pdf")?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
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
"#)
    .expect("run graphics probe");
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
        ))
        .expect("run graphics probe");
        assert!(file.contains(expected), "expected {expected}");
    }
}
