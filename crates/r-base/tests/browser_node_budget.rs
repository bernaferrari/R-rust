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
