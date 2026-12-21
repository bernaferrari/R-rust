#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn virtual_copy_and_rename_follow_the_same_vector_contract() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    let output = session
        .eval_script(include_str!(
            "../../../tests/conformance/cases/227_file_ops_access_copy_rename_remove.R"
        ))
        .unwrap();
    assert_eq!(
        output,
        include_str!(
            "../../../tests/conformance/golden/227_file_ops_access_copy_rename_remove.out"
        )
    );
}

#[test]
fn confined_sessions_expand_only_session_homes() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    session
        .eval_script(
            r#"
        Sys.setenv(HOME="/virtual/home")
        stopifnot(identical(path.expand(c("~","~/dir","~root/user")),
                            c("/virtual/home","/virtual/home/dir","~root/user")),
                  identical(dirname("~/x"),"/virtual/home"),
                  identical(basename("~"),"home"))
    "#,
        )
        .unwrap();
}

#[cfg(unix)]
#[test]
fn copies_preserve_requested_permissions_and_timestamps() {
    use r_core::heap::IoState;
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        time::{Duration, SystemTime},
    };
    let scope = IoState::default();
    let root = scope.session_temp_path().unwrap();
    let src = root.join("src");
    let dst = root.join("dst");
    fs::create_dir(&src).unwrap();
    fs::create_dir(&dst).unwrap();
    let file = src.join("file");
    fs::write(&file, b"copied bytes").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let timestamp = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    for entry in [&file, &src] {
        fs::File::open(entry)
            .unwrap()
            .set_modified(timestamp)
            .unwrap();
    }
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.path_policy = Some(r_core::path_policy::PathPolicy::new(
        vec![],
        root.to_string_lossy().into_owned(),
    ));
    session
        .eval_script(
            r#"
        stopifnot(file.copy("src/file","plain",copy.date=TRUE),
                  file.copy("src","dst",recursive=TRUE,copy.date=TRUE),
                  file.copy("src/file","fresh",copy.mode=FALSE,copy.date=FALSE),
                  !file.copy("src","src/.",recursive=TRUE))
    "#,
        )
        .unwrap();
    for name in ["plain", "dst/src/file"] {
        let path = root.join(name);
        let meta = fs::metadata(&path).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert_eq!(meta.modified().unwrap(), timestamp);
        assert_eq!(fs::read(path).unwrap(), b"copied bytes");
    }
    assert_eq!(
        fs::metadata(dst.join("src")).unwrap().modified().unwrap(),
        timestamp
    );
    assert_ne!(
        fs::metadata(root.join("fresh"))
            .unwrap()
            .modified()
            .unwrap(),
        timestamp
    );
}
