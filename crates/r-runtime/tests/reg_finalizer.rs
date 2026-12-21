use r_runtime::embed::PureSession;

#[test]
fn reg_finalizer_registers_and_runs_closure() {
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(
            "e <- new.env()\nreg.finalizer(e, function(x) cat(\"fin\\n\"), onexit=TRUE)\nrm(e)\ninvisible(gc())\ncat(\"done\\n\")\n",
        )
        .unwrap();
    assert_eq!(output, "NULL\nfin\ndone\n");
}

#[test]
fn reg_finalizer_type_errors_match_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"e <- new.env()
cat(tryCatch(reg.finalizer(42, function(x) 1), error=conditionMessage), "\n", sep="")
cat(tryCatch(reg.finalizer(e, 42), error=conditionMessage), "\n", sep="")
cat(tryCatch(reg.finalizer(e, function(x) 1, onexit=NA), error=conditionMessage), "\n", sep="")
cat(tryCatch(reg.finalizer(e, function(x) 1, onexit=logical(0)), error=conditionMessage), "\n", sep="")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "first argument must be environment or external pointer\n\
         second argument must be a function\n\
         third argument must be 'TRUE' or 'FALSE'\n\
         third argument must be 'TRUE' or 'FALSE'\n"
    );
}

#[test]
fn reg_finalizer_onexit_coercion_accepts_scalar_numerics() {
    let mut session = PureSession::try_new().expect("initialize session");
    // GNU coerces through asLogical's first element: numeric 1 is TRUE,
    // length-2 uses the first element — both register without error and
    // print visible NULL.
    let output = session
        .eval_output(
            "e <- new.env()\n\
             reg.finalizer(e, function(x) 1, onexit=1)\n\
             reg.finalizer(e, function(x) 1, onexit=c(TRUE, FALSE))\n",
        )
        .unwrap();
    assert_eq!(output, "NULL\nNULL\n");
}

#[test]
fn exit_finalizers_run_at_session_close() {
    let dir = std::env::temp_dir().join(format!("rport-exitfin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("fin.txt");
    let target2 = dir.join("fin2.txt");
    let _ = std::fs::remove_file(&target);
    let _ = std::fs::remove_file(&target2);
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_host_process_capabilities();
    let script = format!(
        "e <- new.env()\n\
         reg.finalizer(e, function(x) writeLines('fin', '{}'), onexit=TRUE)\n\
         reg.finalizer(e, function(x) writeLines('fin2', '{}'), onexit=TRUE)\n\
         f <- new.env()\n\
         reg.finalizer(f, function(x) writeLines('noexit', '{}'), onexit=FALSE)\n",
        target.display(),
        target2.display(),
        dir.join("noexit.txt").display()
    );
    session.eval_output(&script).unwrap();
    assert!(!target.exists(), "finalizer must not run before teardown");
    session.close();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "fin\n");
    assert_eq!(std::fs::read_to_string(&target2).unwrap(), "fin2\n");
    assert!(
        !dir.join("noexit.txt").exists(),
        "onexit=FALSE must not finalize at teardown"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn close_streaming_orders_shutdown_diagnostics_and_disarms_callbacks() {
    use std::{cell::RefCell, rc::Rc};
    let mut session = PureSession::try_new().expect("initialize session");
    session
        .eval_output(
            r#"e <- new.env()
invisible(reg.finalizer(e,function(x) {invisible(gc());cat("last\n")},onexit=TRUE))
invisible(reg.finalizer(e,function(x) {cat("first\n");stop("boom")},onexit=TRUE))
"#,
        )
        .unwrap();
    let bytes = Rc::new(RefCell::new(Vec::new()));
    let sink = bytes.clone();
    session
        .close_streaming(move |stderr, chunk| {
            sink.borrow_mut()
                .extend(chunk.iter().map(|&byte| (stderr, byte)));
            Ok(())
        })
        .unwrap();
    let expected = [
        (false, "first\n"),
        (true, "Error in (function (x)  : boom\n"),
        (false, "last\n"),
    ]
    .into_iter()
    .flat_map(|(stderr, text)| text.bytes().map(move |byte| (stderr, byte)))
    .collect::<Vec<_>>();
    assert_eq!(*bytes.borrow(), expected);
    session
        .close_streaming(|_, _| panic!("callback ran twice"))
        .unwrap();
}
