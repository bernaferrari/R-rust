use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run_script(script: &[u8]) -> Output {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_r-host-cli"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    cli.stdin.take().unwrap().write_all(script).unwrap();
    cli.wait_with_output().unwrap()
}

#[test]
fn preserves_tabs_and_newlines_on_pipes() {
    let result = run_script(b"cat('a\tb', '\\n', sep='')\ncat('A\\n')\ncat(\n'B\\n')\ncat('tail')");
    assert!(result.status.success(), "{:?}", result.stderr);
    assert_eq!(result.stdout, b"a\tb\nA\nB\ntail");
    assert!(result.stderr.is_empty());
}

#[test]
fn preserves_output_before_a_script_error() {
    let result = run_script(b"cat('before'); stop('selected error')\ncat('after')\n");
    assert!(!result.status.success());
    assert_eq!(result.stdout, b"before");
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("selected error")
    );
}

#[test]
fn setwd_returns_the_previous_directory_invisibly() {
    let result = run_script(b"old <- getwd()\nsetwd('..')\nparent <- getwd()\nstopifnot(identical(setwd(old), parent), identical(getwd(), old))\ncat('ok')\n");
    assert!(result.status.success(), "{:?}", result.stderr);
    assert_eq!(result.stdout, b"ok");
    assert!(result.stderr.is_empty());
}

#[test]
fn uncaught_error_reports_the_call_chain_and_halt() {
    let result = run_script(b"f <- function() g(); g <- function() stop('x'); f()\n");
    assert!(!result.status.success());
    assert_eq!(
        String::from_utf8(result.stderr).unwrap(),
        "Error in g() : x\nCalls: f -> g\nExecution halted\n"
    );
}
