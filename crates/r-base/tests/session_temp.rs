#![forbid(unsafe_code)]
#![cfg(not(target_arch = "wasm32"))]

use r_base::session::Session;
use std::path::PathBuf;

fn temp(session: &mut Session) -> PathBuf {
    PathBuf::from(session.eval_script("cat(tempdir())").unwrap_or_default())
}

#[test]
fn native_sessions_own_separate_private_temporary_directories() {
    let mut a = Session::try_new().expect("initialize session");
    let mut b = Session::try_new().expect("initialize session");
    let first = temp(&mut a);
    let second = temp(&mut b);
    assert_ne!(first, second);
    assert_eq!(
        first.parent().unwrap(),
        std::env::temp_dir().canonicalize().unwrap()
    );
    assert_eq!(first, temp(&mut a));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(first.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    a.eval_script(
        r#"
        stopifnot(identical(dirname(tempfile()),tempdir()))
        stopifnot(file.create(file.path(tempdir(), "one")),
                  unlink(tempdir(), recursive=TRUE) == 1L)
    "#,
    )
    .unwrap();
    assert!(first.join("one").exists());
    assert!(!second.join("one").exists());
    drop(a);
    assert!(!first.exists());
    assert!(second.is_dir());
    let mut hosted = Session::try_new().expect("initialize session");
    hosted.heap.io.temp_dir = Some(second.to_str().unwrap().to_owned());
    assert_eq!(temp(&mut hosted), second);
    drop(hosted);
    assert!(second.is_dir());
}

#[test]
fn restricted_native_session_cannot_fall_back_to_the_shared_temp_root() {
    let mut s = Session::try_new().expect("initialize session");
    s.heap.io.path_policy = Some(r_core::path_policy::PathPolicy::new(
        Vec::new(),
        String::new(),
    ));
    assert!(s.eval_script("tempdir()").is_err());
    assert!(s.eval_script("tempfile()").is_err());
}
