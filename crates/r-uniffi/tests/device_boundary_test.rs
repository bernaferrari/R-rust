//! Regression probes for device teardown and switching across host rendering.

use r_uniffi::RSession;

struct AppDirectory(std::path::PathBuf);

impl AppDirectory {
    fn new(session: &RSession, stem: &str) -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "rport-device-{stem}-{}-{stamp}",
            std::process::id()
        ));
        assert!(
            std::fs::create_dir(&root).is_ok(),
            "create dir {}",
            root.display()
        );
        let dir = Self(root);
        let configured = session.configure_android_paths(
            dir.0.join("files").to_string_lossy().into_owned(),
            dir.0.join("cache").to_string_lossy().into_owned(),
            None,
        );
        assert!(configured.is_ok(), "configure app storage: {configured:?}");
        dir
    }

    fn png(&self) -> std::path::PathBuf {
        self.0.join("files/plot.png")
    }
}

impl Drop for AppDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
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
    let dir = AppDirectory::new(&session, "switch");
    let code = "png('plot.png'); plot(1:3)".to_string();

    let plot = session.render(code, 320, 240).expect("render");

    assert_eq!(
        png_dimensions(&plot.png_bytes),
        (plot.width, plot.height),
        "the host-reported dimensions must describe the host PNG bytes"
    );
    assert_eq!((plot.width, plot.height), (320, 240));
    session.eval("dev.off()".to_string()).expect("dev.off");
    let file_bytes = std::fs::read(dir.png()).expect("switched-to file device output");
    assert_eq!(png_dimensions(&file_bytes), (480, 480));
}

#[test]
fn file_device_survives_host_render_at_own_geometry() {
    let session = RSession::new().expect("session");
    let dir = AppDirectory::new(&session, "leak");
    session
        .eval("png('plot.png'); plot(1:3)".to_string())
        .expect("open png device");

    let plot = session
        .render("plot(4:6)".to_string(), 320, 240)
        .expect("render");

    assert_eq!(png_dimensions(&plot.png_bytes), (320, 240));
    session.eval("dev.off()".to_string()).expect("dev.off");
    let file_bytes = std::fs::read(dir.png()).expect("file device output");
    assert_eq!(
        png_dimensions(&file_bytes),
        (480, 480),
        "host rendering must not overwrite the open file device's pending page"
    );
}

#[test]
fn worker_shutdown_flushes_pending_file_device() {
    let session = RSession::new().expect("session");
    let dir = AppDirectory::new(&session, "close");
    session
        .eval("png('plot.png'); plot(1:3)".to_string())
        .expect("open png device");

    session.shutdown_worker();

    let file_bytes = std::fs::read(dir.png()).expect("shutdown flushes pending file output");
    assert_eq!(png_dimensions(&file_bytes), (480, 480));
}
