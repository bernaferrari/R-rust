//! Regression probes for device teardown and switching across host rendering.

use r_uniffi::RSession;

fn temp_file(stem: &str) -> String {
    std::env::temp_dir()
        .join(format!(
            "rport-device-{stem}-{}-{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock")
                .as_nanos()
        ))
        .to_string_lossy()
        .into_owned()
}

fn r_string(path: &str) -> String {
    path.replace('\\', "\\\\").replace('\'', "\\'")
}

fn png_dimensions(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[1..4], b"PNG", "not a png stream");
    (
        u32::from_be_bytes([png[16], png[17], png[18], png[19]]),
        u32::from_be_bytes([png[20], png[21], png[22], png[23]]),
    )
}

#[test]
fn device_switch_mid_render_preserves_host_dimensions() {
    let session = RSession::new().expect("session");
    let file = temp_file("switch");
    let code = format!("png('{}'); plot(1:3)", r_string(&file));

    let plot = session.render(code, 320, 240).expect("render");

    assert_eq!(
        png_dimensions(&plot.png_bytes),
        (plot.width, plot.height),
        "the host-reported dimensions must describe the host PNG bytes"
    );
    assert_eq!((plot.width, plot.height), (320, 240));
    session.eval("dev.off()".to_string()).expect("dev.off");
    let file_bytes = std::fs::read(&file).expect("switched-to file device output");
    assert_eq!(png_dimensions(&file_bytes), (480, 480));
    let _ = std::fs::remove_file(file);
}

#[test]
fn file_device_survives_host_render_at_own_geometry() {
    let session = RSession::new().expect("session");
    let file = temp_file("leak");
    session
        .eval(format!("png('{}'); plot(1:3)", r_string(&file)))
        .expect("open png device");

    let plot = session
        .render("plot(4:6)".to_string(), 320, 240)
        .expect("render");

    assert_eq!(png_dimensions(&plot.png_bytes), (320, 240));
    session.eval("dev.off()".to_string()).expect("dev.off");
    let file_bytes = std::fs::read(&file).expect("file device output");
    assert_eq!(
        png_dimensions(&file_bytes),
        (480, 480),
        "host rendering must not overwrite the open file device's pending page"
    );
    let _ = std::fs::remove_file(file);
}

#[test]
fn worker_shutdown_flushes_pending_file_device() {
    let session = RSession::new().expect("session");
    let file = temp_file("close");
    session
        .eval(format!("png('{}'); plot(1:3)", r_string(&file)))
        .expect("open png device");

    session.shutdown_worker();

    let file_bytes = std::fs::read(&file).expect("shutdown flushes pending file output");
    assert_eq!(png_dimensions(&file_bytes), (480, 480));
    let _ = std::fs::remove_file(file);
}
