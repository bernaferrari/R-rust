#![forbid(unsafe_code)]
use r_base::session::Session;
use r_core::heap::IoState;
use r_core::path_policy::{PathPolicy, gate_host_path, gate_host_write_path};

#[test]
fn project_directory_is_local_to_one_session_and_preserves_grants() {
    let sandbox = IoState::default();
    let base = sandbox.session_temp_path().unwrap();
    let files = base.join("files");
    let mirror = files.join("projects/mirror");
    let cache = base.join("cache");
    std::fs::create_dir_all(&mirror).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(mirror.join("input"), b"project\n").unwrap();
    let root = files.to_string_lossy().replace('\\', "/");
    let cache = cache.to_string_lossy().replace('\\', "/");
    let policy = PathPolicy::new(vec![root.clone(), cache.clone()], &root);
    let mut first = Session::try_new().expect("initialize session");
    let mut second = Session::try_new().expect("initialize session");
    first.heap.io.path_policy = Some(policy.clone());
    second.heap.io.path_policy = Some(policy);
    let process = std::env::current_dir().unwrap();
    first
        .eval_script(&format!(
            r#"
        home <- getwd()
        project <- "{root}/projects/mirror"
        prior <- setwd(project)
        stopifnot(identical(prior, home), identical(getwd(), project),
                  identical(readLines("input"), "project"))
        writeLines("local", "output")
    "#
        ))
        .unwrap();
    assert_eq!(std::env::current_dir().unwrap(), process);
    assert_eq!(
        std::fs::read_to_string(mirror.join("output"))
            .unwrap()
            .trim(),
        "local"
    );
    second
        .eval_script(&format!(
            r#"stopifnot(identical(getwd(), "{root}"), !file.exists("output"))"#
        ))
        .unwrap();
    for denied in ["", "input", "missing", "../../..", &cache] {
        assert!(
            first.eval_script(&format!(r#"setwd("{denied}")"#)).is_err(),
            "{denied}"
        );
    }
    assert!(first.eval_script("system('echo disabled')").is_err());
    first
        .eval_script(
            r#"
        stopifnot(identical(getwd(), project), identical(setwd(".."), project))
        setwd("mirror")
        stopifnot(identical(setwd(home), project), identical(getwd(), home))
    "#,
        )
        .unwrap();
    assert_eq!(std::env::current_dir().unwrap(), process);
}

#[test]
fn relative_access_rechecks_read_only_paths_after_setwd() {
    let sandbox = IoState::default();
    let root = sandbox.session_temp_path().unwrap();
    let tree = root.join("bundled");
    std::fs::create_dir_all(&tree).unwrap();
    let mut policy = PathPolicy::new(vec![], root.to_string_lossy());
    policy.read_only_root = Some(tree.to_string_lossy().into_owned());
    policy.set_working_directory("bundled").unwrap();
    assert!(gate_host_path(Some(&policy), "../../outside").is_err());
    assert!(gate_host_write_path(Some(&policy), "../../outside").is_err());
    assert!(gate_host_path(Some(&policy), "file").is_ok());
    assert!(gate_host_write_path(Some(&policy), "file").is_err());
    assert!(gate_host_write_path(Some(&policy), "../scratch").is_ok());
}

#[cfg(unix)]
#[test]
fn replacing_selected_directory_with_symlink_never_creates_a_trusted_root() {
    let sandbox = IoState::default();
    let root = sandbox.session_temp_path().unwrap();
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let mut policy = PathPolicy::new(vec![], root.to_string_lossy());
    policy.set_working_directory("project").unwrap();
    std::fs::remove_dir(&project).unwrap();
    std::os::unix::fs::symlink(root, &project).unwrap();
    assert!(gate_host_path(Some(&policy), "file").is_err());
    assert!(gate_host_write_path(Some(&policy), "file").is_err());
    assert!(policy.set_working_directory(".").is_err());
    policy.set_working_directory("..").unwrap();
    assert!(policy.set_working_directory("project").is_err());
}
