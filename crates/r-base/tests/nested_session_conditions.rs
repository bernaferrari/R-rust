#![forbid(unsafe_code)]
use r_base::session::Session;
use r_core::primitive_ids::GETWD;

#[test]
fn nested_session_cannot_consume_the_callers_handlers() {
    let mut outer = Session::try_new().expect("initialize session");
    // Enter a second interpreter on the same thread during a real
    // primitive call, with a calling handler active in the first one.
    outer.heap.eval.primitive_dispatcher = Some(|heap, interner, id, args, env| {
        if id == GETWD {
            let depth = heap.conditions.calling_handlers.len();
            assert!(depth > 0);
            let mut inner = Session::try_new().expect("initialize session");
            let result = inner.eval_full(
                r#"
invisible(gc())
warning("inner only")
stopifnot(identical(tryCatch(stop("inner error"), error = conditionMessage), "inner error"))
"#,
            );
            assert!(result.error.is_none(), "{:?}", result.error);
            assert!(result.stderr.contains("inner only"), "{}", result.stderr);
            assert_eq!(heap.conditions.calling_handlers.len(), depth);
            heap.io
                .env_vars
                .insert("RPORT_NESTED_ENTERED".into(), Some("yes".into()));
        }
        r_base::call_primitive(heap, interner, id, args, env)
    });
    let result = outer.eval_full(
        r#"
seen <- character()
withCallingHandlers({
    invisible(getwd())
    invisible(gc())
    warning("outer only")
}, warning = function(w) {
    seen <<- c(seen, conditionMessage(w))
    invokeRestart("muffleWarning")
})
stopifnot(identical(seen, "outer only"))
"#,
    );
    assert_eq!(
        outer
            .heap
            .io
            .environment_value("RPORT_NESTED_ENTERED")
            .as_deref(),
        Some("yes")
    );
    assert!(result.error.is_none(), "{:?}", result.error);
    assert!(result.stderr.is_empty(), "{}", result.stderr);
    assert!(outer.heap.conditions.calling_handlers.is_empty());
}
