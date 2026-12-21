#![forbid(unsafe_code)]
#![cfg(all(unix, not(target_os = "android"), not(target_arch = "wasm32")))]
use nix::unistd::{Gid, Group, Uid, User};
use r_base::session::Session;
use r_core::{heap::IoState, path_policy::PathPolicy};
use std::os::unix::fs::MetadataExt;

#[test]
fn owner_names_follow_the_current_session_grant() {
    let sandbox = IoState::default();
    let root = sandbox.session_temp_path().unwrap();
    let leaf = root.join("file");
    std::fs::write(&leaf, b"abc").unwrap();
    let metadata = leaf.metadata().unwrap();
    let user = User::from_uid(Uid::from_raw(metadata.uid()))
        .ok()
        .flatten()
        .map_or_else(String::new, |u| u.name);
    let group = Group::from_gid(Gid::from_raw(metadata.gid()))
        .ok()
        .flatten()
        .map_or_else(String::new, |g| g.name);
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(&format!(
            r#"
p <- {:?}
blank <- function(path) {{
    x <- file.info(path)
    stopifnot(identical(x$uname,""),identical(x$grname,""))
}}
blank(p)
"#,
            leaf.to_string_lossy()
        ))
        .unwrap();
    session.enable_host_process_capabilities();
    session
        .eval_script(&format!(
            r#"
x <- file.info(c(p,p,paste0(p,".missing")))
stopifnot(identical(x$uname,c({user:?},{user:?},NA_character_)),
          identical(x$grname,c({group:?},{group:?},NA_character_)),
          is.null(file.info(p,extra_cols=FALSE)$uname))
"#
        ))
        .unwrap();
    session.heap.io.path_policy =
        Some(PathPolicy::new(vec![], root.to_string_lossy().into_owned()));
    session.eval_script(r#"blank("file")"#).unwrap();
    session.heap.io.path_policy = None;
    r_core::vfile::enable_browser_files(&mut session.heap);
    r_core::vfile::import_browser_file(&mut session.heap, "file", b"abc".to_vec()).unwrap();
    session.eval_script(r#"blank("/file")"#).unwrap();
}
