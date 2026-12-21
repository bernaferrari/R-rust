use r_runtime::embed::PureSession;

#[test]
fn check_foreground_and_background_for_vector_devices() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session.eval_output(r##"
check <- function(dev,file) {
    dev(file=file)
    stopifnot(identical(par("bg"),"transparent"), identical(par("fg"),"black"),identical(par("col"),"black"))
    invisible(dev.off())
    dev(file=file,bg="red",fg="blue")
    stopifnot(identical(par("bg"),"red"),identical(par("fg"),"blue"),identical(par("col"),"blue"),identical(par("col.main"),"black"))
    plot.new()
    par(bg="blue")
    plot.new()
    invisible(dev.off())
    dev(file=file,bg="white",fg="transparent")
    stopifnot(identical(par("fg"),"transparent"))
    invisible(dev.off())
    err <- tryCatch({dev(file=file,bg="bogus"); invisible(dev.off()); ""},error=conditionMessage)
    stopifnot(identical(err,"invalid color name 'bogus'"))
}
check(pdf,NULL)
tmp<-tempfile()
check(postscript,tmp)
postscript(tmp,colormodel="unknown")
invisible(dev.off())
unlink(tmp)
"##).unwrap();
}

#[test]
fn retained_pages_keep_their_own_color() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session
        .eval_output(
            r#"
        pdf("bg.pdf",bg="red",compress=FALSE,colormodel="rgb")
        plot.new(); par(bg="blue"); plot.new(); invisible(dev.off())
        postscript("bg.ps",bg="red",colormodel="unknown")
        plot.new(); par(bg="blue"); plot.new(); invisible(dev.off())
    "#,
        )
        .unwrap();
    for (path, red, blue) in [
        ("bg.pdf", "1 0 0 rg", "0 0 1 rg"),
        ("bg.ps", "/bg { 1 0 0 rgb } def", "/bg { 0 0 1 rgb } def"),
    ] {
        let bytes = session.export_file(path).unwrap();
        let rendered = String::from_utf8_lossy(&bytes);
        let first = rendered
            .find(red)
            .unwrap_or_else(|| panic!("missing red page in {path}"));
        let second = rendered
            .find(blue)
            .unwrap_or_else(|| panic!("missing blue page in {path}"));
        assert!(first < second);
    }
}
