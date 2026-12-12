//! Host smoke test for the same session interface used by Android.
use r_uniffi::{OperationStatus, RSession, RValueKind};
use std::{
    error::Error,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("expected output directory")?,
    );
    fs::create_dir_all(&out)?;
    let out = out.canonicalize()?;
    let library = out.join("bundled-library");
    write_demo_package(&library.join("androiddemo"))?;
    let mut log = String::from("RPort Android showcase\n");
    let a = RSession::new()?;
    let b = RSession::new()?;
    for (session, label) in [(&a, "A"), (&b, "B")] {
        let root = out.join(label);
        let files = root.join("files");
        let cache = root.join("cache");
        fs::create_dir_all(&files)?;
        fs::create_dir_all(&cache)?;
        session.configure_android_paths(
            files.to_str().ok_or("invalid files path")?.into(),
            cache.to_str().ok_or("invalid cache path")?.into(),
            Some(library.to_str().ok_or("invalid library path")?.into()),
        )?;
    }
    a.load_package("androiddemo".into())?;
    let dispatch = a.eval_result("demo_label(demo_object())".into())?.value;
    assert_eq!(dispatch.kind, RValueKind::StringVector);
    writeln!(
        log,
        "Pure-R package and S3 dispatch\nvalue: string vector {:?}",
        dispatch.string_values
    )?;
    let typed = a.eval_result("demo_value(41)".into())?.value;
    assert_eq!(typed.kind, RValueKind::Real);
    writeln!(
        log,
        "Typed result\nvalue: real scalar {:?}",
        typed.real_scalar
    )?;
    for (name, source) in [
        (
            "line-plot.png",
            r#"plot(1:4, c(1,4,9,16), type="l", col="blue", lwd=2, main="Android growth", xlab="x", ylab="x^2")"#,
        ),
        (
            "point-plot.png",
            r#"plot(1:4, c(3,1,4,2), type="p", col="green", pch=16, cex=1.3, main="Android points", xlab="sample", ylab="value")"#,
        ),
    ] {
        let plot = a.render(source.into(), 720, 480)?;
        fs::write(out.join(name), plot.png_bytes)?;
    }
    writeln!(log, "Parallel session isolation")?;
    a.eval("tab_value <- 'A'; only_a <- TRUE".into())?;
    b.eval("tab_value <- 'B'; only_b <- TRUE".into())?;
    for (session, label, other) in [(&a, "A", "only_b"), (&b, "B", "only_a")] {
        let tab = session.eval("tab_value".into())?;
        let visible = session.eval(format!("exists('{other}')"))?;
        writeln!(
            log,
            "Session {label}: tab_value={}, other_tab_value visible={}",
            tab.trim(),
            visible.trim()
        )?;
    }
    let id = a.eval_async("repeat { 1 + 1 }".into())?;
    let start = Instant::now();
    let mut requested = false;
    loop {
        if start.elapsed() > Duration::from_secs(15) {
            a.cancel();
            return Err("cancellation timed out".into());
        }
        match a.operation_status(id) {
            OperationStatus::Running if !requested => {
                a.cancel_operation(id)?;
                requested = true;
            }
            OperationStatus::Queued | OperationStatus::Running | OperationStatus::Cancelling => (),
            OperationStatus::Cancelled if requested => break,
            state => return Err(format!("unexpected operation state: {state:?}").into()),
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(a.eval("tab_value".into())?.trim(), "[1] \"A\"");
    writeln!(log, "Cancellation\noperation cancelled")?;
    fs::write(out.join("showcase-transcript.txt"), log)?;
    Ok(())
}
fn write_demo_package(package_dir: &Path) -> Result<(), Box<dyn Error + Send + Sync>> {
    let r_dir = package_dir.join("R");
    std::fs::create_dir_all(&r_dir)?;
    std::fs::write(
        package_dir.join("DESCRIPTION"),
        "\
Package: androiddemo
Version: 0.1.0
Title: RPort Android Demo Package
Description: Pure-R package bundled with the Android showcase.
License: MIT
Encoding: UTF-8
NeedsCompilation: no
",
    )?;
    std::fs::write(
        package_dir.join("NAMESPACE"),
        "\
export(demo_value, demo_object, demo_label)
S3method(demo_label,androiddemo)
",
    )?;
    std::fs::write(
        r_dir.join("demo.R"),
        r#"
demo_value <- function(x = 41) x + 1
demo_object <- function(name = "android") { x <- 1L; class(x) <- "androiddemo"; x }
demo_label <- function(x) UseMethod("demo_label", x)
demo_label.androiddemo <- function(x) "S3 dispatch: androiddemo"
"#,
    )?;
    Ok(())
}
