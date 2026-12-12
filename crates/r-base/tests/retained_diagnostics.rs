#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn returned_messages_survive_catches_replacement_and_owner_drop() {
    let mut session = Session::new();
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
