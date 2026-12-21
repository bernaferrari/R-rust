use r_runtime::embed::PureSession;

#[test]
fn shutdown_and_dev_off_write_identical_numbered_pages_including_banked_devices() {
    for implicit in [true, false] {
        let mut session = PureSession::try_new().expect("initialize session");
        session.enable_browser_files();
        session
            .eval_output(
                r#"
            svg("scene-%03d.svg")
            plot.new(); title("first")
            plot.new(); title("second")
            pdf("doc-%d.pdf",onefile=FALSE)
            plot.new(); title("third")
            plot.new(); title("fourth")
        "#,
            )
            .unwrap();
        if !implicit {
            session
                .eval_output("invisible(dev.off()); invisible(dev.off())")
                .unwrap();
        }
        session.close();
        for (path, label) in [("scene-001.svg", "first"), ("scene-002.svg", "second")] {
            let bytes = session.export_file(path).unwrap();
            assert!(String::from_utf8(bytes).unwrap().contains(label), "{path}");
        }
        for path in ["doc-1.pdf", "doc-2.pdf"] {
            assert!(session.export_file(path).unwrap().starts_with(b"%PDF-"));
        }
        assert!(session.export_file("scene-%03d.svg").is_err());
        assert!(session.export_file("doc-%d.pdf").is_err());
    }
}

#[test]
fn pdf_opens_its_first_destination_before_installing_the_device() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session
        .eval_output(
            r#"
pdf(NULL)
stopifnot(!file.exists("Rplots.pdf"))
before <- dev.cur()
msg <- tryCatch(pdf("missing/file.pdf"),error=conditionMessage)
stopifnot(identical(msg, "cannot open file 'missing/file.pdf'"),identical(before,dev.cur()))
invisible(dev.off())
dir.create("in%d")
setwd("in%d")
writeLines("old", "p-01.pdf")
pdf("p-%02d.pdf",onefile=FALSE)
stopifnot(file.exists("p-01.pdf"),!file.exists("p-%02d.pdf"),
          file.size("p-01.pdf")==0,
          length(list.files(".",all.files=TRUE,recursive=TRUE))==1L)
setwd("..")
invisible(dev.off())
stopifnot(!file.exists("p-01.pdf"))
"#,
        )
        .unwrap();
    assert!(
        session
            .export_file("in%d/p-01.pdf")
            .unwrap()
            .starts_with(b"%PDF-")
    );
}
