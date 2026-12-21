use r_runtime::embed::PureSession;

fn assert_process_denied(session: &mut PureSession) {
    for source in [
        "system('echo denied')",
        "system2('echo', 'denied')",
        "pipe('echo denied', 'r')",
        "pipe('cat', 'w')",
    ] {
        let out = session.eval_output(source);
        assert!(out.is_err(), "{source} should fail");
        let err = out.err().unwrap_or_default();
        assert!(
            err.contains("host process access is disabled"),
            "{source}: {err}"
        );
    }
    assert_eq!(session.eval_output("1 + 1").as_deref(), Ok("[1] 2\n"));
}

#[test]
fn default_and_confined_sessions_deny_process_access() {
    let mut session = PureSession::try_new().expect("initialize session");
    assert_process_denied(&mut session);
    for source in ["setwd('.')", "source('unused.R', chdir=TRUE)"] {
        let err = session.eval_output(source).unwrap_err();
        assert!(
            err.contains("host process access is disabled"),
            "{source}: {err}"
        );
    }

    let mut confined = PureSession::try_new_with_path_policy(Vec::new(), "/")
        .expect("initialize confined session");
    confined.enable_host_process_capabilities();
    assert_process_denied(&mut confined);
    assert!(confined.eval_output("setwd('/')").is_err());
}

#[test]
fn virtual_directories_remain_session_local_after_process_opt_in() {
    let mut session = PureSession::try_new().expect("initialize session");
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
    let mut trusted = PureSession::try_new().expect("initialize session");
    trusted.enable_host_process_capabilities();
    assert_eq!(
        trusted
            .eval_output("system('printf ok', intern=TRUE)")
            .unwrap(),
        "[1] \"ok\"\n"
    );
    assert_process_denied(&mut PureSession::try_new().expect("initialize session"));
}

#[cfg(all(unix, not(target_os = "android")))]
#[test]
fn trusted_process_streams_and_nonzero_status_are_distinct() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_host_process_capabilities();
    let result = session.eval("system('echo diagnostic >&2'); cat('ok')");
    assert_eq!(result.stdout_bytes, b"ok");
    assert_eq!(result.emission_output, "diagnostic\nok");
    let output = session
        .eval_output(
            r#"x <- suppressWarnings(system("printf 'a\\n\\nb\\n'; exit 7", intern=TRUE))
           stopifnot(identical(attr(x,"status"),7L))
           dput(as.character(x))"#,
        )
        .unwrap();
    assert_eq!(output, "c(\"a\", \"\", \"b\")\n");
    assert_eq!(
        session.eval_output("system2('true',wait=FALSE)").unwrap(),
        ""
    );
    assert!(
        session
            .eval_output("system2('rport_no_such_command',stdout=TRUE,stderr=FALSE)")
            .is_err()
    );
    assert_eq!(
        session
            .eval_output("system2('printf','ok',stdout=TRUE)")
            .unwrap(),
        "[1] \"ok\"\n"
    );
}

#[cfg(all(unix, not(target_os = "android")))]
#[test]
fn trusted_process_timeout_keeps_partial_output_and_session() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_host_process_capabilities();
    let result = session.eval("dput(system('printf hi; sleep 10', timeout=1, intern=TRUE))");
    assert_eq!(result.stdout, "structure(\"hi\", status = 124L)\n");
    assert!(
        result.stderr.contains("timed out after 1s"),
        "{:?}",
        result.stderr
    );
    assert_eq!(session.eval_output("1+1").unwrap(), "[1] 2\n");
}
