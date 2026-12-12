#![forbid(unsafe_code)]
#![cfg(all(unix, not(target_os = "android")))]
use r_base::session::Session;
use r_core::heap::IoState;
use r_core::path_policy::PathPolicy;
use std::{fs, os::unix::fs::PermissionsExt};

#[test]
fn sys_which_checks_session_grants_and_execute_permission() {
    let tmp = IoState::default();
    let root = tmp.session_temp_path().unwrap();
    let file = root.join("command");
    fs::write(&file, b"").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
    let mut session = Session::new();
    let root = root.to_string_lossy();
    session
        .eval_script(&format!(
            r#"
        invisible(Sys.setenv(PATH="{root}"))
        x<-c("command","{root}/command","{root}",NA_character_)
        none<-setNames(c("","","",NA_character_),x)
        stopifnot(identical(Sys.which(x),none))
        "#
        ))
        .unwrap();
    session.enable_host_process_capabilities();
    session
        .eval_script(
            r#"
        stopifnot(identical(Sys.which(x),setNames(c(x[2],x[2],"",NA_character_),x)))
        "#,
        )
        .unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    session
        .eval_script("stopifnot(identical(Sys.which(x),none))")
        .unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
    session.heap.io.path_policy = Some(PathPolicy::new(vec![], root.into_owned()));
    session
        .eval_script("stopifnot(identical(Sys.which(x),none))")
        .unwrap();
    session.heap.io.path_policy = None;
    r_core::vfile::enable_browser_files(&mut session.heap);
    session
        .eval_script("stopifnot(identical(Sys.which(x),none))")
        .unwrap();
}

#[test]
fn host_environment_requires_an_active_grant_and_respects_unset() {
    let mut session = Session::new();
    let denied = r#"
        stopifnot(identical(Sys.getenv(c("HOME","USER","PATH","TAR"),"missing",names=FALSE),rep("missing",4)),
                  identical(path.expand("~/file"),"~/file"),
                  identical(unname(Sys.info()["user"]),"unknown"))
        "#;
    session.eval_script(denied).unwrap();
    session.enable_host_process_capabilities();
    // Compare inside Rust so no host strings are interpolated into R source.
    let home = std::env::var("HOME").unwrap_or_default();
    let path = std::env::var("PATH").unwrap_or_default();
    assert_eq!(
        session.eval_script("cat(Sys.getenv('PATH'))").unwrap(),
        path
    );
    assert_eq!(
        session.eval_script("cat(Sys.getenv('HOME'))").unwrap(),
        home
    );
    session.heap.io.path_policy = Some(PathPolicy::new(vec![], "/isolated"));
    session.eval_script(denied).unwrap();
    session.heap.io.path_policy = None;
    session
        .eval_script(
            r#"
        invisible(Sys.unsetenv("PATH"))
        stopifnot(identical(Sys.getenv("PATH","missing"),"missing"))
        "#,
        )
        .unwrap();
    r_core::vfile::enable_browser_files(&mut session.heap);
    session.eval_script(denied).unwrap();
    session
        .eval_script(
            r#"
        invisible(Sys.setenv(USER="visitor",HOME="/virtual",PATH="/local"))
        stopifnot(identical(Sys.getenv("USER"),"visitor"),
                  identical(unname(Sys.info()["user"]),"visitor"),
                  identical(path.expand("~/x"),"/virtual/x"),
                  identical(Sys.getenv("PATH"),"/local"))
        invisible(Sys.unsetenv("USER"))
        stopifnot(identical(Sys.getenv("USER","missing"),"missing"))
        "#,
        )
        .unwrap();
}
