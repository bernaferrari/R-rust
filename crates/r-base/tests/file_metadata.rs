#![forbid(unsafe_code)]
use r_base::session::Session;
use r_core::heap::IoState;

#[test]
fn browser_metadata_stays_in_virtual_files() {
    let host_session = IoState::default();
    let host = host_session.session_temp_path().unwrap().join("resident");
    std::fs::write(&host, b"host bytes").unwrap();
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    let path = host.to_string_lossy().replace('\\', "/");
    session.eval_script(&format!(r#"
        host <- "{path}"
        p <- tempfile()
        writeChar("abc",p,eos=NULL)
        x <- c(p,host,".",NA_character_)
        stopifnot(identical(file.size(p,host), c(3,NA_real_)),
                  identical(file.mtime(p,host),file.info(c(p,host))$mtime),
                  identical(as.numeric(file.mtime(p,host)), c(0,NA_real_)),
                  identical(Sys.readlink(x),c("",NA_character_,"",NA_character_)),
                  identical(file.access(x),setNames(c(0L,-1L,0L,-1L),x)),
                  identical(unname(file.access(x,1L)),c(-1L,-1L,0L,-1L)),
                  identical(unname(file.access(x,6L)),c(0L,-1L,0L,-1L)),
                  identical(tryCatch(file.access(x,8),error=conditionMessage),"invalid 'mode' argument"),
                  !dir.exists(""),is.na(file.size("")))
        "#)).unwrap();
}

#[cfg(unix)]
#[test]
fn host_access_respects_read_only_grants_and_dangling_links() {
    use r_core::path_policy::PathPolicy;
    let sandbox = IoState::default();
    let root = sandbox.session_temp_path().unwrap();
    let leaf = root.join("file");
    std::fs::write(&leaf, b"abc").unwrap();
    let link = root.join("dangling");
    std::os::unix::fs::symlink("missing", &link).unwrap();
    let mut session = Session::try_new().expect("initialize session");
    let path = link.to_string_lossy();
    session
        .eval_script(&format!(
            r#"stopifnot(identical(Sys.readlink("{path}"),"missing"))"#
        ))
        .unwrap();
    let mut policy = PathPolicy::new(vec![], root.to_string_lossy().into_owned());
    policy.read_only_root = Some(root.to_string_lossy().into_owned());
    session.heap.io.path_policy = Some(policy);
    session
        .eval_script(
            r#"
        stopifnot(file.access("file",4)==0L,file.access("file",2)==-1L,
                  file.access("file",1)==-1L,is.na(Sys.readlink("dangling")))
        "#,
        )
        .unwrap();
}
