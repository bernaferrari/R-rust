#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn returned_messages_survive_catches_replacement_and_owner_drop() {
    let mut session = Session::try_new().expect("initialize session");
    let first = session.eval_full("stop('first', call.=FALSE)");
    assert_eq!(first.error.as_deref(), Some("first"));
    assert_eq!(session.uncaught_error_text(), Some("Error: first\n"));
    assert_eq!(
        session.uncaught_error_text().unwrap().as_ptr(),
        session.heap.error_message_bytes().as_ptr()
    );
    session
        .eval_script(
            r#"
        message <- tryCatch(stop("later",call.=FALSE), error=function(e) {
            gc()
            conditionMessage(e)
        })
        stopifnot(identical(message,"later"))
    "#,
        )
        .unwrap();
    assert_eq!(session.uncaught_error_text(), Some("Error: first\n"));
    let second = session.eval_full("stop('second', call.=FALSE)");
    assert_eq!(session.uncaught_error_text(), Some("Error: second\n"));
    let parse = session.eval_full("x <-");
    assert_eq!(session.uncaught_error_text(), Some(parse.stderr.as_str()));
    session
        .eval_script("stopifnot(identical(1L+1L,2L))")
        .unwrap();
    drop(session);
    assert_eq!(first.error.as_deref(), Some("first"));
    assert_eq!(second.error.as_deref(), Some("second"));
    assert_eq!(first.stderr, "Error: first\n");
    assert!(parse.error.is_some());
}

#[test]
fn expression_heads_keep_calls_but_use_anonymous_closure_frames() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        bad <- strrep("本",10000L)
        options(warning.length=100L)
        outer <- function() inner()
        inner <- function() utils::charClass(65L,bad)
        fs <- list(bad=function() stop("bad"))
        member <- function() fs$bad()
        qualified <- function() base::stop("bad")
        alias <- stop
        renamed <- function() alias("bad")
        plain <- function() stop("bad")
        primitive <- function() base::sqrt("bad")
    "#,
        )
        .unwrap();
    let out = session.eval_full("outer()");
    assert!(
        out.stderr
            .starts_with("Error in utils::charClass(65L, bad) : ")
    );
    assert!(
        out.stderr
            .ends_with("Calls: outer -> inner -> <Anonymous>\n"),
        "{}",
        out.stderr
    );
    for (expr, expected) in [
        ("member()", "Calls: member -> <Anonymous>\n"),
        ("qualified()", "Calls: qualified -> <Anonymous>\n"),
        ("renamed()", "Calls: renamed -> alias\n"),
        ("plain()", "Error in plain() : bad\n"),
        ("primitive()", "Calls: primitive\n"),
    ] {
        let out = session.eval_full(expr);
        assert!(out.stderr.ends_with(expected), "{}", out.stderr);
    }
}

#[test]
fn primitive_errors_keep_calls_without_synthetic_closure_frames() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        math <- function() sqrt("bad")
        summed <- function() sum("bad")
        added <- function() 1L + "bad"
        alias <- sqrt
        aliased <- function() alias("bad")
        extracted <- function() list(f=sqrt)$f("bad")
        shadowed <- function() {
            sqrt <- function(x) stop("bad")
            sqrt(1)
        }
        wrapped <- function() stats::qnorm("bad")
    "#,
        )
        .unwrap();
    for (expr, expected) in [
        ("math()", "math"),
        ("summed()", "summed"),
        ("added()", "added"),
        ("aliased()", "aliased"),
        ("extracted()", "extracted"),
        ("shadowed()", "shadowed -> sqrt"),
        ("wrapped()", "wrapped -> <Anonymous>"),
    ] {
        let out = session.eval_full(expr);
        assert!(out.stderr.starts_with("Error in "), "{}", out.stderr);
        assert!(
            out.stderr.ends_with(&format!("Calls: {expected}\n")),
            "{}",
            out.stderr
        );
    }
}

#[test]
fn error_and_warning_call_options_can_be_restored_together() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
old <- options(showErrorCalls = FALSE, showWarnCalls = TRUE)
stopifnot(identical(old, list(showErrorCalls = TRUE, showWarnCalls = FALSE)))
options(old)
stopifnot(isTRUE(getOption("showErrorCalls")), identical(getOption("showWarnCalls"), FALSE))
"#,
        )
        .unwrap();
}
