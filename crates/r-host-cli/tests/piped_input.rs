use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run_script(script: &[u8]) -> Output {
    let spawned = Command::new(env!("CARGO_BIN_EXE_r-host-cli"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    assert!(spawned.is_ok(), "spawn failed: {spawned:?}");
    let Ok(mut cli) = spawned else {
        std::process::abort();
    };
    let stdin = cli.stdin.take();
    assert!(stdin.is_some(), "missing stdin pipe");
    if let Some(mut stdin) = stdin {
        assert!(stdin.write_all(script).is_ok(), "write stdin failed");
    }
    let output = cli.wait_with_output();
    assert!(output.is_ok(), "wait failed: {output:?}");
    output.unwrap_or_else(|_| std::process::abort())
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

#[test]
fn merged_streams_keep_warnings_and_messages_in_expression_order() {
    use std::io::Read;
    let (mut reader, writer) = std::io::pipe().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_r-host-cli"))
        .stdin(Stdio::piped())
        .stdout(writer.try_clone().unwrap())
        .stderr(writer)
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(
        b"f <- function() warning('sample'); f(); print(1)\n{cat('A'); message('B'); cat('C')}\n"
    ).unwrap();
    let mut output = Vec::new();
    reader.read_to_end(&mut output).unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(output, b"Warning message:\nIn f() : sample\n[1] 1\nAB\nC");
}

#[test]
fn separate_streams_preserve_the_diagnostic_channel() {
    let result = run_script(b"cat('out'); message('err'); warning('sample'); print(1)\n");
    assert!(result.status.success());
    assert_eq!(result.stdout, b"out[1] 1\n");
    assert_eq!(result.stderr, b"err\nWarning message:\nsample \n");
}

#[test]
fn message_controls_and_condition_objects_keep_exact_line_endings() {
    let result = run_script(
        br#"
message('A', domain=NA, appendLF=FALSE)
message('B')
message(NA_character_,NULL,1:2)
message(simpleMessage('bare'))
message('end')
withCallingHandlers(message('text', appendLF=FALSE), message=function(m) {
    print(conditionMessage(m))
    invokeRestart('muffleMessage')
})
methods:::.message('hello', ' world')
"#,
    );
    assert!(result.status.success());
    assert_eq!(result.stdout, b"[1] \"text\"\n");
    assert_eq!(result.stderr, b"AB\nNA12\nbareend\nhello world\n");
}

#[test]
fn evaluation_and_restart_diagnostics_match_rscript() {
    // The conformance runner combines streams and omits the process
    // epilogue. Here both pipes and the exit status remain observable.
    for (code, status, stdout, stderr) in [
        (
            "bad <- function(x) stop(\"boom\")\ndo.call(\"bad\", list(1), quote = FALSE)\n",
            1,
            "",
            "Error in bad(1) : boom\nCalls: do.call -> bad\nExecution halted\n",
        ),
        (
            "f <- function() stop(\"boom\")\neval(quote(f()))\n",
            1,
            "",
            "Error in f() : boom\nCalls: eval -> eval -> f\nExecution halted\n",
        ),
        (
            "conditionMessage(1)\n",
            1,
            "",
            "Error in UseMethod(\"conditionMessage\") : \n  no applicable method for 'conditionMessage' applied to an object of class \"c('double', 'numeric')\"\nCalls: conditionMessage\nExecution halted\n",
        ),
        (
            "f <- function(x) UseMethod(\"f\")\nf.foo <- function(x) stop(\"boom\")\nf(structure(1, class = \"foo\"))\n",
            1,
            "",
            "Error in f.foo(structure(1, class = \"foo\")) : boom\nCalls: f -> f.foo\nExecution halted\n",
        ),
        (
            "warning(\"flag\")\nwithRestarts(warning(\"restart\"), retry = function() NULL)\n",
            0,
            "",
            "Warning message:\nflag \nWarning message:\nIn doWithOneRestart(return(expr), restart) : restart\n",
        ),
        (
            "cat(\"before\\n\")\ntryCatch(invokeRestart(\"abort\"), error = function(e) cat(\"caught\\n\"))\ncat(\"after\\n\")\n",
            1,
            "before\n",
            "Execution halted\n",
        ),
    ] {
        let output = run_script(code.as_bytes());
        assert_eq!(output.status.code(), Some(status), "{code}");
        assert_eq!(output.stdout, stdout.as_bytes(), "{code}");
        assert_eq!(output.stderr, stderr.as_bytes(), "{code}");
    }
}

#[test]
fn expressions_and_trailing_arguments_are_distinct() {
    let result = Command::new(env!("CARGO_BIN_EXE_r-host-cli"))
        .args([
            "--vanilla",
            "-e",
            "x <- 41",
            "-e",
            "print(x+1); print(interactive()); cat(commandArgs(TRUE),sep='|')",
            "--args",
            "one two",
            "';stop('bad')",
            "-e",
        ])
        .output()
        .unwrap();
    assert!(result.status.success(), "{:?}", result.stderr);
    assert_eq!(
        result.stdout,
        b"[1] 42\n[1] FALSE\none two|';stop('bad')|-e"
    );
}

#[test]
fn file_and_version_options_do_not_read_the_prompt() {
    let exe = env!("CARGO_BIN_EXE_r-host-cli");
    let version = Command::new(exe).arg("--version").output().unwrap();
    assert!(version.status.success());
    assert!(version.stdout.starts_with(b"rport "));
    let path = std::env::temp_dir().join(format!("rport-cli-{}.R", std::process::id()));
    let mut file = std::fs::File::create_new(&path).unwrap();
    writeln!(file, "cat(commandArgs(TRUE), sep=':')").unwrap();
    drop(file);
    let result = Command::new(exe)
        .arg("-f")
        .arg(&path)
        .args(["a", "b"])
        .output();
    std::fs::remove_file(path).unwrap();
    let result = result.unwrap();
    assert!(result.status.success(), "{:?}", result.stderr);
    assert_eq!(result.stdout, b"a:b");
    assert!(
        !Command::new(exe)
            .arg("-e")
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn shutdown_finalizers_have_separate_channels_and_preserve_exit_status() {
    let script = r#"e <- new.env()
invisible(reg.finalizer(e, function(x) {invisible(gc());cat("later\n")}, onexit=TRUE))
invisible(reg.finalizer(e, function(x) stop("boom"), onexit=TRUE))
"#;
    let ok = run_script(script.as_bytes());
    assert!(ok.status.success());
    assert_eq!(ok.stdout, b"later\n");
    assert_eq!(ok.stderr, b"Error in (function (x)  : boom\n");
    let failed = run_script(format!("{script}stop('fatal')\n").as_bytes());
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(failed.stdout, b"later\n");
    assert_eq!(
        failed.stderr,
        b"Error: fatal\nExecution halted\nError in (function (x)  : boom\n"
    );
}
