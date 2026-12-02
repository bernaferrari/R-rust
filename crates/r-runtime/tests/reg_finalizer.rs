use r_runtime::embed::PureSession;

#[test]
fn reg_finalizer_registers_and_runs_closure() {
    let mut session = PureSession::new();
    let output = session
        .eval_output(
            "e <- new.env()\nreg.finalizer(e, function(x) cat(\"fin\\n\"), onexit=TRUE)\nrm(e)\ninvisible(gc())\ncat(\"done\\n\")\n",
        )
        .unwrap();
    assert_eq!(output, "NULL\nfin\ndone\n");
}
