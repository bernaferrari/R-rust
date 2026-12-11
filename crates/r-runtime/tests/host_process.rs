use r_runtime::embed::PureSession;

fn assert_process_denied(session: &mut PureSession) {
    for source in [
        "system('echo denied')",
        "system2('echo', 'denied')",
        "pipe('echo denied', 'r')",
        "pipe('cat', 'w')",
    ] {
        let err = session.eval_output(source).unwrap_err();
        assert!(
            err.contains("host process access is disabled"),
            "{source}: {err}"
        );
    }
    assert_eq!(session.eval_output("1 + 1").unwrap(), "[1] 2\n");
}

#[test]
fn default_and_confined_sessions_deny_process_access() {
    let mut session = PureSession::new();
    assert_process_denied(&mut session);
    for source in ["setwd('.')", "source('unused.R', chdir=TRUE)"] {
        let err = session.eval_output(source).unwrap_err();
        assert!(
            err.contains("host process access is disabled"),
            "{source}: {err}"
        );
    }

    let mut confined = PureSession::new_with_path_policy(Vec::new(), "/");
    confined.enable_host_process_capabilities();
    assert_process_denied(&mut confined);
    assert!(confined.eval_output("setwd('/')").is_err());
}

#[test]
fn virtual_directories_remain_session_local_after_process_opt_in() {
    let mut session = PureSession::new();
    session.enable_host_process_capabilities();
    session.enable_browser_files();
    assert_process_denied(&mut session);
    let cwd = std::env::current_dir().unwrap();
    session
        .eval_output("prior <- getwd(); dir.create('subdir')")
        .unwrap();
    assert_eq!(session.eval_output("setwd('subdir')").unwrap(), "");
    session
        .eval_output(
            "sub <- getwd(); stopifnot(identical(setwd(prior), sub), identical(getwd(), prior))",
        )
        .unwrap();
    assert_eq!(std::env::current_dir().unwrap(), cwd);
}

#[cfg(all(unix, not(target_os = "android")))]
#[test]
fn native_opt_in_is_session_local() {
    let mut trusted = PureSession::new();
    trusted.enable_host_process_capabilities();
    assert_eq!(
        trusted
            .eval_output("system('printf ok', intern=TRUE)")
            .unwrap(),
        "[1] \"ok\"\n"
    );
    assert_process_denied(&mut PureSession::new());
}
