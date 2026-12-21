//! GC interaction contracts for allocation-heavy loops.
//!
//! The pure world's mark-and-sweep collector runs at top-level expression
//! boundaries (when pressured or explicitly requested), never mid-evaluation
//! — the evaluator's Rust-local temporaries are invisible to the marker, so
//! a `gctorture`-style collect-at-every-allocation mode does not exist in
//! this architecture (the `gctorture` primitive stores its flag exactly as
//! GNU but drives no additional collections). The living contracts are:
//!
//! 1. an allocation-heavy loop computes correct results at all;
//! 2. accumulator state survives repeated collections when they do run;
//! 3. garbage produced by a loop is reclaimed at collection boundaries —
//!    memory is bounded by live data, not by iteration count.

use r_runtime::host::RValue;
use r_runtime::host::pure_session::PureSession;

/// The exact workload of the original arena-world test: a long-running
/// accumulation loop whose per-iteration scalars are pure garbage.
#[test]
fn for_loop_sum_survives_per_iteration_gc() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval("s <- 0; for (i in 1:5000) s <- s + i; s");
    assert_eq!(result.typed, RValue::Real(Some(12_502_500.0)));
}

/// State threaded through the global environment must survive collections
/// interleaved with the computation. Each chunk is a separate top-level
/// expression; the explicit `gc()` forces the boundary collection with the
/// accumulator live — the pure world's realizable form of GC pressure
/// mid-computation.
#[test]
fn accumulator_survives_interleaved_boundary_collections() {
    let mut session = PureSession::try_new().expect("initialize session");
    let mut script = String::from("s <- 0\n");
    for chunk in 0..50 {
        let lo = chunk * 100 + 1;
        let hi = (chunk + 1) * 100;
        script.push_str(&format!("for (i in {lo}:{hi}) s <- s + i\ngc()\n"));
    }
    script.push('s');
    let result = session.eval(&script);
    assert_eq!(
        result.typed,
        RValue::Real(Some(12_502_500.0)),
        "stderr: {:?}",
        result.stderr
    );
}

/// Boundedness: the loop's per-iteration garbage must be reclaimed once a
/// collection runs — occupancy returns to the baseline rather than growing
/// with the iteration count. Measured against the live-node count after a
/// priming evaluation exactly as the pure session's occupancy tests pin.
#[test]
fn loop_garbage_is_reclaimed_at_collection_boundaries() {
    let mut session = PureSession::try_new().expect("initialize session");
    // Priming evaluation: the bootstrap's parse artifacts collect during
    // the first evaluation, so the baseline measures after it.
    session.eval("0");
    let baseline = session.heap_live_nodes();
    let result = session.eval("s <- 0; for (i in 1:5000) s <- s + i; s");
    assert_eq!(result.typed, RValue::Real(Some(12_502_500.0)));
    session.eval("gc()");
    let after = session.heap_live_nodes();
    // The loop allocates thousands of short-lived scalars; once collected,
    // the persistent cost is the accumulator binding alone — a handful of
    // nodes, nothing proportional to the 5000 iterations.
    assert!(
        after <= baseline + 1000,
        "loop garbage not reclaimed: baseline {baseline}, after collection {after}"
    );
}
