#![forbid(unsafe_code)]
#![cfg(not(target_arch = "wasm32"))]
use r_base::session::Session;
use r_core::heap::IoState;
use r_core::path_policy::PathPolicy;
use std::fs;

#[derive(Default)]
struct Sandbox(IoState);

impl Sandbox {
    fn path(&self) -> &std::path::Path {
        let path = self.0.session_temp_path();
        assert!(path.is_ok(), "session temp path failed: {path:?}");
        path.unwrap_or_else(|_| std::path::Path::new(""))
    }

    fn session(&self) -> Result<Session, r_base::session::BootstrapError> {
        let mut session = Session::try_new()?;
        let root = self.path().to_string_lossy().into_owned();
        session.heap.io.temp_dir = Some(root.clone());
        session.heap.io.path_policy = Some(PathPolicy::new(vec![root.clone()], root));
        Ok(session)
    }
}
#[test]
fn gnu_unlink_regression_in_private_directories() {
    let probe = r#"
within_tmp <- function() {
    root <- tempfile("unlink-probe-")
    stopifnot(dir.create(root))
    on.exit(unlink(root,recursive=TRUE,expand=FALSE))
    p <- function(x) file.path(root,x)
    paths <- p(c("ftest1","ftest2","ftestmore","ftest&more"))
    stopifnot(all(file.create(paths)),unlink(p("ftest?"))==0,
              identical(file.exists(paths),c(FALSE,FALSE,TRUE,TRUE)),
              unlink(p("ftest*"),recursive=TRUE)==0,
              all(!file.exists(paths)),unlink(p("no-such-file"))==0)
    dirs <- p(c("dir1","dir2","dirs","moredirs"))
    for (d in dirs) stopifnot(dir.create(d))
    stopifnot(all(file.create(file.path(dirs,"somefile"))),
              unlink(p("dir?"))==1,all(file.exists(dirs)),
              unlink(p("dir[12]/some*"))==0,
              identical(file.exists(file.path(dirs,"somefile")),c(FALSE,FALSE,TRUE,TRUE)),
              unlink(p("dir?"),recursive=TRUE)==0,
              identical(file.exists(dirs),c(FALSE,FALSE,FALSE,TRUE)),
              unlink(p("*dir*"),recursive=TRUE)==0,all(!file.exists(dirs)))
    stopifnot(dir.create(p(" test")), unlink(p(" test"),recursive=TRUE)==0,!file.exists(p(" test")))
    paths <- p(c("one","two",".hidden"))
    stopifnot(all(file.create(paths)),unlink(p("*"),expand=FALSE)==0,all(file.exists(paths)),
              unlink(p("*"))==0, identical(file.exists(paths),c(FALSE,FALSE,TRUE)),
              unlink(p(".*hidden"))==0, all(!file.exists(paths)))
}
within_tmp()

"#;
    let sandbox = Sandbox::default();
    sandbox
        .session()
        .expect("initialize session")
        .eval_script(probe)
        .unwrap();
    assert_eq!(fs::read_dir(sandbox.path()).unwrap().count(), 0);
    let mut browser = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut browser.heap);
    browser.eval_script(probe).unwrap();
}

#[test]
fn wildcards_cannot_remove_protected_entries() {
    let sandbox = Sandbox::default();
    let mut session = sandbox.session().expect("initialize session");
    let protected = sandbox.path().join("protected");
    fs::create_dir(&protected).unwrap();
    let sentinel = protected.join("keep");
    fs::write(&sentinel, b"keep").unwrap();
    session.heap.io.path_policy.as_mut().unwrap().read_only_root =
        Some(protected.to_str().unwrap().to_owned());
    session.eval_script(r#"
        stopifnot(unlink(file.path(tempdir(),"protected","*"))==1,unlink(file.path(tempdir(),"p*"),recursive=TRUE)==1,
                  unlink(tempdir(),recursive=TRUE)==1)
    "#).unwrap();
    assert!(sentinel.exists());
}

#[cfg(unix)]
#[test]
fn never_follow_directory_links() {
    use std::os::unix::fs::symlink;
    let sandbox = Sandbox::default();
    let target = sandbox.path().join("target");
    let work = sandbox.path().join("work");
    fs::create_dir(&target).unwrap();
    fs::create_dir(&work).unwrap();
    let sentinel = target.join("keep");
    fs::write(&sentinel, b"keep").unwrap();
    let link = work.join("link");
    symlink(&target, &link).unwrap();
    let mut session = sandbox.session().expect("initialize session");
    let work_root = work.to_str().unwrap().to_owned();
    session.heap.io.path_policy = Some(PathPolicy::new(vec![work_root.clone()], work_root));
    session
        .eval_script(
            r#"
        link <- file.path(tempdir(),"work","link")
        stopifnot(unlink(file.path(link,"*"))==1,unlink(link,recursive=TRUE)==1,
                  unlink(file.path(tempdir(),"work","..","target","keep"))==1)
    "#,
        )
        .unwrap();
    assert!(link.is_symlink() && sentinel.exists());
    session.heap.io.path_policy = None;
    session
        .eval_script(
            r#"
        link <- file.path(tempdir(),"work","link")
        stopifnot(unlink(file.path(link,"*"))==1,unlink(link,recursive=TRUE)==0)
    "#,
        )
        .unwrap();
    assert!(!link.is_symlink() && sentinel.exists());
    symlink(&target, &link).unwrap();
    session
        .eval_script(r#"stopifnot(unlink(file.path(tempdir(),"work"),recursive=TRUE)==0)"#)
        .unwrap();
    assert!(!work.exists() && sentinel.exists());
}

#[cfg(unix)]
#[test]
fn recursive_listing_skips_cycles_and_preserves_independent_aliases() {
    use std::os::unix::fs::symlink;
    let sandbox = Sandbox::default();
    let target = sandbox.path().join("real");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("book"), b"").unwrap();
    symlink(&target, sandbox.path().join("alias")).unwrap();
    symlink(sandbox.path(), target.join("cycle")).unwrap();
    let mut session = sandbox.session().expect("initialize session");
    session.heap.io.path_policy = None;
    session.eval_script(r#"
        stopifnot(identical(list.files(tempdir(),recursive=TRUE),c("alias/book","real/book")),
                  identical(list.dirs(tempdir(),full.names=FALSE),c("","alias","alias/cycle","real","real/cycle")))
    "#).unwrap();
    let mut restricted = sandbox.session().expect("initialize session");
    restricted.eval_script(r#"
        stopifnot(identical(list.files(tempdir(),recursive=TRUE),c("alias","real/book","real/cycle")),
                  identical(list.dirs(tempdir(),full.names=FALSE),c("","real")),
                  !length(list.files(file.path(tempdir(),"alias"),recursive=TRUE)),
                  !length(list.dirs(file.path(tempdir(),"alias"))))
    "#).unwrap();
}

#[test]
fn recursive_listing_rejects_excessive_depth_instead_of_returning_partial_results() {
    let sandbox = Sandbox::default();
    let mut path = sandbox.path().to_owned();
    for _ in 0..65 {
        path.push("d");
        fs::create_dir(&path).unwrap();
    }
    let mut session = sandbox.session().expect("initialize session");
    for code in [
        "list.dirs(tempdir())",
        "list.files(tempdir(),recursive=TRUE)",
    ] {
        let err = session.eval_script(code).unwrap_err();
        assert!(
            err.to_string()
                .contains("directory traversal depth exceeded")
        );
    }
    session
        .eval_script(r#"stopifnot(identical(list.files(tempdir()),"d"))"#)
        .unwrap();
}

#[test]
fn unlink_validates_all_controls_before_deleting_any_path() {
    let sandbox = Sandbox::default();
    let mut native = sandbox.session().expect("initialize session");
    let mut browser = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut browser.heap);
    for session in [&mut native, &mut browser] {
        session.eval_script(r#"
folder <- file.path(tempdir(),"private")
keep <- file.path(folder,"keep")
stopifnot(dir.create(folder),file.create(keep))
bad <- function(expr) tryCatch(expr,error=conditionMessage)
for(flag in list(NA, NA_integer_, NA_character_, NaN, NULL, logical(0), "t", "TrUe", "1", list(TRUE), c(NA, TRUE))) {
    stopifnot(identical(bad(unlink(folder, recursive=flag)), "invalid 'recursive' argument"),
              identical(bad(unlink(keep, force=flag)), "invalid 'force' argument"),
              identical(bad(unlink(file.path(folder,"*"), expand=flag)), "invalid 'expand' argument"),
              file.exists(keep))
}
stopifnot(unlink(character(),recursive=NA)==0,unlink(NA_character_)==1,
          unlink(folder,recursive=c(FALSE,TRUE))==1,
          unlink(folder,recursive="false")==1,
          unlink(file.path(folder,"*"),expand="F")==0,
          file.exists(keep),
          unlink(folder,recursive=c("True","False"),force=as.raw(0),expand=0L)==0,
          !file.exists(folder))
"#).unwrap();
    }
}
