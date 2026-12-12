#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn date_printing_and_local_s4_dispatch_fit_the_browser_arena() {
    let mut session = Session::new();
    session.heap.limits.node_cap = Some(500_000);
    session.heap.limits.memory_cap_bytes = Some(64 * 1024 * 1024);
    for (source, expected) in [
        (
            include_str!("../../r-runtime/tests/fixtures/vector-print-limits-public-contract.R"),
            include_str!("../../r-runtime/tests/fixtures/vector-print-limits-public-contract.out"),
        ),
        (
            include_str!("../../r-runtime/tests/fixtures/s4-next-method-public-contract.R"),
            include_str!("../../r-runtime/tests/fixtures/s4-next-method-public-contract.out"),
        ),
    ] {
        session.heap.reset_peak_live_count();
        assert_eq!(session.eval_script(source).unwrap(), expected);
        assert!(session.heap.peak_live_count() <= 500_000);
    }
    assert_eq!(session.eval_script("1+1").unwrap(), "[1] 2\n");
}

#[test]
fn collector_statistics_use_session_caps_and_pause_timing() {
    let mut session = Session::new();
    assert_eq!(session.eval_script("ncol(gc())").unwrap(), "[1] 6\n");
    session.heap.limits.node_cap = Some(500_000);
    session.heap.limits.memory_cap_bytes = Some(64 * 1024 * 1024);
    let output = session
        .eval_script(
            r#"
        print(gc.time())
        g <- gc(reset=TRUE)
        stopifnot(ncol(g) == 7L, g[2,5] == 64, g[1,1] != g[2,1],
                  g[1,1] == g[1,6], g[2,1] == g[2,6],
                  g[2,2] == ceiling(10 * g[2,1] * 8 / 1048576) / 10)
        before <- gc.time(FALSE)
        invisible(gc())
        stopifnot(identical(before,gc.time(FALSE)), before[3] >= 0,
                  all(is.na(before[c(1,2,4,5)])))
    "#,
        )
        .unwrap();
    assert_eq!(output, "[1] 0 0 0 0 0\n");
    assert!(session.heap.arena.gc_timed_collections > 0);
    assert!(!session.heap.arena.gc_timing);
}

#[test]
fn inspection_is_shallow_and_tracing_reports_unsupported() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"
        x <- 1:3
        info <- withVisible(.Internal(inspect(x)))
        stopifnot(!info$visible, identical(info$value, x))
        for (f in list(tracemem, retracemem, untracemem)) {
            msg <- tryCatch(f(x), error=conditionMessage)
            stopifnot(identical(msg, "memory tracing is not supported by this runtime"))
        }
    "#,
        )
        .unwrap();
    assert_eq!(output, "rport <integer> (len=3)\n");
}
