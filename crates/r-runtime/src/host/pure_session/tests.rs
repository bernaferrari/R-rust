//! PureSession behavior contracts moved verbatim from the flat module.

use super::*;

#[test]
fn bootstrap_returns_a_session_with_installed_wrappers() {
    let mut session = PureSession::try_new().unwrap();
    let result = session.eval("identical(rep_len(1:2, 3), c(1L, 2L, 1L)) && pbeta(.5, 1, 1) == .5");
    assert_eq!(result.stdout, "[1] TRUE\n");
    assert!(result.stderr.is_empty());
}

#[test]
fn arithmetic_eval_matches_script_semantics() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval("1 + 2");
    assert_eq!(result.stdout, "[1] 3\n");
    assert_eq!(result.typed, RValue::Real(Some(3.0)));
    assert_eq!(result.value, 3.0);
    assert!(result.stderr.is_empty());
}

#[test]
fn multi_expression_scripts_accumulate_output() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval("x <- 10\nx\nprint(x * 2)");
    assert_eq!(result.stdout, "[1] 10\n[1] 20\n");
    assert_eq!(result.typed, RValue::Real(Some(20.0)));
}

#[test]
fn errors_render_gnu_style_and_preserve_prior_output() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval("print(1)\nstop('boom')\nprint(2)");
    assert_eq!(result.stdout, "[1] 1\n");
    assert!(result.stderr.starts_with("Error: boom"));
    assert_eq!(result.typed, RValue::Error("boom".to_string()));
}

#[test]
fn unbound_variables_render_gnu_message() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval("no_such_object");
    assert_eq!(
        result.typed,
        RValue::Error("object 'no_such_object' not found".to_string())
    );
}

#[test]
fn warnings_separate_onto_stderr() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval("warning('careful')\n1");
    assert!(
        result.stderr.contains("careful"),
        "stderr: {}",
        result.stderr
    );
    assert_eq!(result.stdout, "[1] 1\n");
}

#[test]
fn vectors_snapshot_through_facade_types() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval("c(1L, NA, 3L)");
    assert_eq!(
        result.typed,
        RValue::IntegerVector(vec![Some(1), None, Some(3)])
    );
}

#[test]
fn pre_cancelled_token_aborts_immediately() {
    let mut session = PureSession::try_new().expect("initialize session");
    let token = crate::host::facade::HostCancellationToken::new();
    token.cancel();
    let result = session.eval_result_cancellable("1 + 1", &token);
    match result {
        Err(crate::host::facade::RSessionError::EvalError(message)) => {
            assert_eq!(message, "operation cancelled");
        }
        other => panic!("expected cancellation, got {other:?}"),
    }
}

#[test]
fn console_listener_can_cancel_before_the_next_expression_and_does_not_leak() {
    use std::sync::{Arc, Mutex};
    let mut session = PureSession::try_new().expect("initialize session");
    let token = crate::host::facade::HostCancellationToken::new();
    let flag = token.shared_flag();
    let fragments = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&fragments);
    let success = session
        .eval_streaming(
            "invisible(capture.output(cat('private'))); cat('ready'); cat('late')",
            &token,
            move |message, bytes| {
                observed.lock().unwrap().extend_from_slice(bytes);
                if !message {
                    flag.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(())
            },
        )
        .unwrap();
    assert!(!success);
    assert_eq!(session.eval("1 + 1").stdout, "[1] 2\n");
    let joined = String::from_utf8(fragments.lock().unwrap().clone()).unwrap();
    assert!(
        joined.starts_with("ready") && joined.contains("operation cancelled"),
        "{joined}"
    );
    assert!(!joined.contains("late") && !joined.contains("[1]"));
}

#[test]
fn console_listener_receives_one_complete_warning_block() {
    let mut session = PureSession::try_new().expect("initialize session");
    let token = crate::host::facade::HostCancellationToken::new();
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let capture = events.clone();
    session
        .eval_streaming(
            "{warning('first'); warning('second')}",
            &token,
            move |diagnostic, bytes| {
                capture.borrow_mut().push((diagnostic, bytes.to_vec()));
                Ok(())
            },
        )
        .unwrap();
    let events = events.borrow();
    let [(true, block)] = events.as_slice() else {
        panic!("expected a single diagnostic event: {events:?}");
    };
    let text = std::str::from_utf8(block).unwrap();
    assert!(text.starts_with("Warning messages:\n"));
    assert!(text.contains("first"));
    assert!(text.contains("second"));
}

#[test]
fn console_listener_observes_deferred_diagnostics_and_propagates_write_failure() {
    let mut session = PureSession::try_new().expect("initialize session");
    let token = crate::host::facade::HostCancellationToken::new();
    let error = session
        .eval_streaming("warning('selected')", &token, |diagnostic, bytes| {
            assert!(diagnostic);
            assert!(String::from_utf8_lossy(bytes).contains("selected"));
            Err(std::io::ErrorKind::BrokenPipe.into())
        })
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    assert_eq!(session.eval("42").stdout, "[1] 42\n");
}

#[test]
fn cancellation_mid_loop_unwinds_evaluation() {
    let mut session = PureSession::try_new().expect("initialize session");
    let token = crate::host::facade::HostCancellationToken::new();
    // The canceller thread flips the shared cell directly — the same
    // atomic the SIGINT handler drives through token.cancel().
    let cell = token.shared_flag();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        cell.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    // An unbounded loop would never finish without cancellation —
    // completion with the cancellation error is the proof.
    let result = session.eval_result_cancellable("while (TRUE) 1", &token);
    handle.join().expect("canceller thread");
    match result {
        Err(crate::host::facade::RSessionError::EvalError(message)) => {
            assert_eq!(message, "operation cancelled");
        }
        other => panic!("expected cancellation, got {other:?}"),
    }
}

#[test]
fn uncancelled_token_lets_evaluation_finish() {
    let mut session = PureSession::try_new().expect("initialize session");
    let token = crate::host::facade::HostCancellationToken::new();
    let result = session.eval_result_cancellable("40 + 2", &token);
    assert!(result.is_ok(), "evaluation completes: {result:?}");
}

#[test]
fn configured_depth_limit_catches_infinite_recursion() {
    let mut session = PureSession::try_new().expect("initialize session");
    // Exercise the expressions ceiling before the independently measured stack limit.
    session.set_resource_limits(crate::host::values::RResourceLimits {
        max_eval_depth: 25,
        max_execution_time_ms: 0,
        max_alloc_bytes: 0,
        max_arena_nodes: 0,
    });
    let result = session.eval("f <- function() f()\nf()");
    match result.typed {
        RValue::Error(message) => {
            assert_eq!(
                message,
                "evaluation nested too deeply: infinite recursion / options(expressions=)?"
            );
        }
        other => panic!("expected depth error, got {other:?}"),
    }
}

#[test]
fn shallow_recursion_stays_within_the_default_ceiling() {
    let mut session = PureSession::try_new().expect("initialize session");
    // Depth-20 self-recursion through the fibonacci shape — far inside
    // the GNU 5000 default exactly as ordinary consumer code is.
    let result =
        session.eval("fib <- function(n) if (n < 2) n else fib(n - 1) + fib(n - 2)\nfib(10)");
    assert_eq!(result.typed, RValue::Real(Some(55.0)));
}

#[test]
fn execution_deadline_aborts_unbounded_loops() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_resource_limits(crate::host::values::RResourceLimits {
        max_eval_depth: 0,
        max_execution_time_ms: 50,
        max_alloc_bytes: 0,
        max_arena_nodes: 0,
    });
    let result = session.eval("while (TRUE) 1");
    match result.typed {
        RValue::Error(message) => {
            assert!(
                message.contains("time limit"),
                "deadline error text: {message}"
            );
        }
        other => panic!("expected deadline error, got {other:?}"),
    }
    assert_eq!(session.eval("1 + 1").typed, RValue::Real(Some(2.0)));
}

#[test]
fn heap_occupancy_reports_live_nodes() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("x <- 1:100");
    assert!(session.heap_live_nodes() > 0);
}

#[test]
fn long_loop_allocation_peak_plateaus() {
    // The memory-bound proof: a while-loop allocating throwaway vectors
    // must plateau in occupancy as iteration count scales, because the
    // loop-iteration safepoint collects mid-evaluation. The protocol
    // measures the high-water marks over a 25k/50k/100k scaling series
    // in a while-loop and asserts the 100k peak stays within slack of the
    // 50k peak while mid-evaluation collections scale with the work.
    let mut peaks_live = Vec::new();
    let mut peaks_payload = Vec::new();
    let mut mid_collections = Vec::new();
    for size in [25_000u32, 50_000, 100_000] {
        let mut session = PureSession::try_new().expect("initialize session");
        // Prime bootstrap collections exactly as the occupancy tests
        // do, then measure one evaluation without bootstrap occupancy
        // drowning the signal.
        session.eval("0");
        session.session.heap.reset_peak_live_count();
        session.session.heap.reset_peak_payload_bytes();
        let mid_before = session.session.heap.mid_eval_collection_count();
        let result = session.eval(&format!(
            "{{ i <- 0; while (i < {size}) {{ i <- i + 1; x <- numeric(100) }} }}"
        ));
        assert!(
            !matches!(result.typed, RValue::Error(_)),
            "size {size} typed: {:?}",
            result.typed
        );
        peaks_live.push(session.session.heap.peak_live_count());
        peaks_payload.push(session.session.heap.peak_payload_bytes());
        mid_collections.push(session.session.heap.mid_eval_collection_count() - mid_before);
    }
    eprintln!(
        "loop occupancy series: peaks_live={peaks_live:?} peaks_payload={peaks_payload:?} mid_collections={mid_collections:?}"
    );
    // Collection must actually happen inside the loops — plateaued
    // peaks produced by the statement boundary alone would prove
    // nothing about mid-evaluation occupancy.
    assert!(
        mid_collections.iter().all(|count| *count > 0),
        "every loop size must collect mid-evaluation: {mid_collections:?}"
    );
    assert!(
        mid_collections[1] > mid_collections[0] && mid_collections[2] > mid_collections[1],
        "mid-evaluation collections scale with iterations: {mid_collections:?}"
    );
    let slack = |peak: usize| (peak * 5 / 4).max(peak + 1024);
    assert!(
        peaks_live[2] <= slack(peaks_live[1]),
        "live-node peak must plateau: 50k={} 100k={}",
        peaks_live[1],
        peaks_live[2]
    );
    assert!(
        peaks_payload[2] <= slack(peaks_payload[1]),
        "payload-byte peak must plateau: 50k={} 100k={}",
        peaks_payload[1],
        peaks_payload[2]
    );
}

// ---------- mid-evaluation collection survival proofs ----------
//
// Every test below arranges for the loop-iteration safepoint collector
// to fire while a specific evaluator-owned value is in flight. The
// loop bodies allocate numeric(2000) vectors — 16KB of payload each —
// so the byte-pressure trigger equilibrates to a collection roughly
// every 75 iterations even after the adaptive threshold grows; two to
// four collections per test exercise the rooting exactly where the
// naive design swept live state.

/// The loop shape shared by the survival tests: transparent while-loop
/// allocating throwaway vectors so byte pressure fires mid-loop.
fn gc_churn(iterations: u32) -> String {
    format!("i <- 0; while (i < {iterations}) {{ i <- i + 1; junk <- numeric(2000) }}")
}

// The on.exit survival proofs call the closure in transparent
// statement position — never under an assignment RHS, whose opaque
// primitive extent would veto the very collections under test — and
// read the value straight out of the driver's final handle.
fn assert_final_value_is_real_of_len(
    full: &crate::value::session::FullEval,
    session: &PureSession,
    len: usize,
) {
    let value = full.value.expect("final value present");
    match session.session.heap.object(value) {
        Some(crate::value::object::RObject::Real(values)) => {
            assert_eq!(values.len(), len, "result payload length");
        }
        other => panic!("expected a real vector of length {len}, got {other:?}"),
    }
}

#[test]
fn on_exit_result_survives_handler_loop_collection() {
    // The audit's counterexample exactly: the body result sits in the
    // activation's Rust local while the handler loop collects — the
    // pre-fix design swept it before the return completed.
    let mut session = PureSession::try_new().expect("initialize session");
    let full = session.session.eval_full(&format!(
        "f <- function() {{ on.exit({{ {} }}); numeric(1000) }}\nf()",
        gc_churn(1000)
    ));
    assert!(full.error.is_none(), "error: {:?}", full.error);
    assert_final_value_is_real_of_len(&full, &session, 1000);
    assert!(
        session.session.heap.mid_eval_collection_count() > 0,
        "the handler loop must have collected mid-evaluation for the test to prove anything"
    );
}

#[test]
fn on_exit_return_signal_survives_handler_loop_collection() {
    // The return() variant — the result rides the Return unwinding
    // payload rather than normal completion.
    let mut session = PureSession::try_new().expect("initialize session");
    let full = session.session.eval_full(&format!(
        "f <- function() {{ on.exit({{ {} }}); return(numeric(1000)) }}\nf()",
        gc_churn(1000)
    ));
    assert!(full.error.is_none(), "error: {:?}", full.error);
    assert_final_value_is_real_of_len(&full, &session, 1000);
    assert!(
        session.session.heap.mid_eval_collection_count() > 0,
        "the handler loop must have collected mid-evaluation for the test to prove anything"
    );
}

#[test]
fn unevaluated_tail_survives_eval_value_loop_collection() {
    // The driver hole: define_handle routes through Session::eval_value,
    // whose parsed-but-unevaluated expressions were invisible to the
    // mid-loop collector before the RAII batch frame. The first
    // expression churns; the second is the answer the tail must still
    // evaluate to.
    let mut session = PureSession::try_new().expect("initialize session");
    let handle = session
        .define_handle(&format!("{}\n40 + 2", gc_churn(800)))
        .expect("define");
    match session.read_handle(&handle) {
        Ok(RValue::Real(value)) => assert_eq!(value, Some(42.0)),
        other => panic!("tail expression must evaluate to 42 after loop collection: {other:?}"),
    }
}

#[test]
fn promise_survives_loop_collection_before_forcing() {
    // f(42) binds x as an unforced promise; the loop's mid-evaluation
    // collections cross before the body ever forces it.
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval(&format!(
        "f <- function(x) {{ {}; x }}\nf(42)",
        gc_churn(600)
    ));
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert_eq!(result.value, 42.0, "typed: {:?}", result.typed);
}

#[test]
fn for_loop_sequence_elements_survive_collection() {
    // The input is a temporary. Body-loop collections must preserve
    // its iteration values even when no environment binds the input.
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval(&format!(
        "total <- 0\nfor (x in 1:400) {{ {}; total <- total + x }}\ntotal",
        gc_churn(2)
    ));
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    // Each binding must still receive the original integer payload.
    assert_eq!(result.value, 80200.0, "typed: {:?}", result.typed);
}

#[test]
fn for_loop_integer_snapshot_survives_source_changes() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval(
        r#"
input <- c(1L, 2L, 3L)
seen <- integer(3)
i <- 0L
for (x in input) {
    i <- i + 1L
    seen[i] <- x
    input[3] <- 99L
}
stopifnot(identical(seen, c(1L, 2L, 3L)), identical(x, 3L))
sum(seen)
"#,
    );
    assert_eq!(result.value, 6.0);
}

#[test]
fn for_loop_boxes_only_visited_integers_under_a_node_budget() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("input <- integer(100000L)");
    session.set_resource_limits(crate::host::values::RResourceLimits {
        max_eval_depth: 0,
        max_execution_time_ms: 0,
        max_alloc_bytes: 0,
        max_arena_nodes: u64::try_from(session.heap_live_nodes() + 1000).unwrap(),
    });
    assert_eq!(
        session.eval_output("for (x in input) break; x").unwrap(),
        "[1] 0\n"
    );
}

#[test]
fn for_loop_list_elements_survive_collection() {
    // List elements pass through iteration unboxed exactly as GNU —
    // the temporary list dies after the explode, so its elements ride
    // only the root frame across the body's collections.
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval(&format!(
            "mk <- function() {{ v <- vector(\"list\", 60); for (j in 1:60) v[[j]] <- numeric(2000); v }}\ntotal <- 0\nfor (el in mk()) {{ {}; total <- total + length(el) }}\ntotal",
            gc_churn(2)
        ));
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert_eq!(result.value, 120000.0, "typed: {:?}", result.typed);
}

#[test]
fn return_payload_survives_loop_iteration_boundary() {
    // A return() crossing the loop boundary carries its value through
    // the safepoint itself — the iteration-end collection must not
    // sweep the payload before the control frame consumes it.
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval(
            "f <- function() {\n  i <- 0\n  while (i < 1000) {\n    i <- i + 1\n    junk <- numeric(2000)\n    if (i == 999) return(numeric(1000))\n  }\n}\nv <- f()\nlength(v)"
        );
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert_eq!(result.value, 1000.0, "typed: {:?}", result.typed);
}

#[test]
fn break_and_next_survive_loop_collections() {
    // Break/next carry no payload, but the control flow itself must
    // stay exact across iteration-boundary collections.
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval(
            "i <- 0\nb <- 0\nwhile (TRUE) {\n  i <- i + 1\n  junk <- numeric(2000)\n  if (i >= 1000) break\n  if (i %% 2 == 0) next\n  b <- b + 1\n}\nb"
        );
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert_eq!(result.value, 500.0, "typed: {:?}", result.typed);
}

#[test]
fn bounded_switch_s3_method_collects_discarded_block_values() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_resource_limits(crate::host::values::RResourceLimits {
        max_eval_depth: 0,
        max_execution_time_ms: 0,
        max_alloc_bytes: 64 * 1024 * 1024,
        max_arena_nodes: 500_000,
    });
    session.eval("f <- function(x) UseMethod('f')");
    session.eval(
        "f.default <- function(x) {
             numeric(2000000); numeric(2000000); numeric(2000000)
             numeric(2000000); numeric(2000000); x + 1
         }",
    );
    let before = session.session.heap.mid_eval_collection_count();
    let result = session.eval("switch('a', a=f(41), b=stop('wrong branch'))");
    assert_eq!(result.typed, RValue::Real(Some(42.0)));
    assert!(session.session.heap.mid_eval_collection_count() > before);
}

#[test]
fn opaque_primitive_extent_vetoes_loop_collection() {
    // The coverage contract's other half: loops under a genuinely
    // opaque primitive's dynamic extent — here sqrt's argument
    // evaluation, whose registry temporaries are uninspectable to the
    // tracer — are NOT transparent safepoints. The veto holds the
    // whole extent; a later transparent loop of the same shape collects
    // exactly as usual. tryCatch once filled this role, but its port is
    // evaluator-transparent now, so the veto characterization moves to
    // an extent that genuinely remains opaque.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let before_opaque = session.session.heap.mid_eval_collection_count();
    let opaque_result =
        session.eval("sqrt({ i <- 0; while (i < 1000) { i <- i + 1; junk <- numeric(2000) }; 4 })");
    assert!(
        !matches!(opaque_result.typed, RValue::Error(_)),
        "typed: {:?}",
        opaque_result.typed
    );
    let after_opaque = session.session.heap.mid_eval_collection_count();
    assert_eq!(
        before_opaque, after_opaque,
        "loops under sqrt's opaque extent must never collect mid-evaluation"
    );
    // The veto latches rather than drops the pressure: the transparent
    // loop still collects, proving pressure accounting survived.
    let transparent = session.eval(&gc_churn(600));
    assert!(
        !matches!(transparent.typed, RValue::Error(_)),
        "typed: {:?}",
        transparent.typed
    );
    assert!(
        session.session.heap.mid_eval_collection_count() > after_opaque,
        "transparent loops collect mid-evaluation exactly as before"
    );
}

// ---------- primitive-extent transparency proofs ----------
//
// The widened coverage contract: iteration driven inside lapply's
// dynamic extent collects at the same safepoints transparent loops use,
// because the evaluator-transparent port roots the primitive's entire
// iteration state — the preallocated result list, the input object,
// the closure, the evaluated extras — in one scoped frame. Every test
// below would produce unbounded memory growth under the pre-milestone
// veto and is structurally vacuous unless mid-evaluation collections
// actually fire, so each asserts the collection count alongside the
// occupancy or correctness claim.

/// The lapply shape shared by the transparency proofs: two elements,
/// each running a while-loop allocating throwaway vectors so byte
/// pressure fires mid-extent. The while-loop scaling dimension is what
/// the plateau series measures — the lapply input stays small so
/// nothing inherent accumulates.
fn lapply_gc_churn(iterations: u32) -> String {
    format!(
        "lapply(1:2, function(k) {{ i <- 0; while (i < {iterations}) {{ i <- i + 1; junk <- numeric(100) }}; k }})"
    )
}

#[test]
fn lapply_extent_loop_allocation_peak_plateaus() {
    // The memory-bound proof for primitive-driven iteration: loops
    // nested inside lapply's dynamic extent must plateau in occupancy
    // exactly as transparent loops do, because the transparent port
    // collects at the inner safepoints instead of vetoing for the
    // whole extent. The protocol mirrors the transparent-loop proof —
    // a 25k/50k/100k scaling series, peaks identical, mid-evaluation
    // collections scaling with the work — and it is structurally
    // vacuous unless collections fire inside the extent, so the count
    // assertions come first.
    let mut peaks_live = Vec::new();
    let mut peaks_payload = Vec::new();
    let mut mid_collections = Vec::new();
    for size in [25_000u32, 50_000, 100_000] {
        let mut session = PureSession::try_new().expect("initialize session");
        session.eval("0");
        session.session.heap.reset_peak_live_count();
        session.session.heap.reset_peak_payload_bytes();
        let mid_before = session.session.heap.mid_eval_collection_count();
        let result = session.eval(&lapply_gc_churn(size));
        assert!(
            !matches!(result.typed, RValue::Error(_)),
            "size {size} typed: {:?}",
            result.typed
        );
        peaks_live.push(session.session.heap.peak_live_count());
        peaks_payload.push(session.session.heap.peak_payload_bytes());
        mid_collections.push(session.session.heap.mid_eval_collection_count() - mid_before);
    }
    eprintln!(
        "lapply-extent occupancy series: peaks_live={peaks_live:?} peaks_payload={peaks_payload:?} mid_collections={mid_collections:?}"
    );
    assert!(
        mid_collections.iter().all(|count| *count > 0),
        "every size must collect inside lapply's extent: {mid_collections:?}"
    );
    assert!(
        mid_collections[1] > mid_collections[0] && mid_collections[2] > mid_collections[1],
        "mid-extent collections scale with iterations: {mid_collections:?}"
    );
    // The strict plateau: nothing inherent scales with the while-loop
    // iteration count here — the lapply input is two elements either
    // way — so the peaks must be identical, not merely bounded.
    assert_eq!(
        peaks_live[0], peaks_live[1],
        "live-node peak must plateau exactly: 25k={} 50k={}",
        peaks_live[0], peaks_live[1]
    );
    assert_eq!(
        peaks_live[1], peaks_live[2],
        "live-node peak must plateau exactly: 50k={} 100k={}",
        peaks_live[1], peaks_live[2]
    );
    assert_eq!(
        peaks_payload[0], peaks_payload[1],
        "payload-byte peak must plateau exactly: 25k={} 50k={}",
        peaks_payload[0], peaks_payload[1]
    );
    assert_eq!(
        peaks_payload[1], peaks_payload[2],
        "payload-byte peak must plateau exactly: 50k={} 100k={}",
        peaks_payload[1], peaks_payload[2]
    );
}

#[test]
fn lapply_element_iteration_collects_mid_extent() {
    // The element-scaling half of the proof: iteration through lapply
    // over large n — 25k/50k/100k element iterations each allocating
    // per-element garbage — must collect mid-extent rather than
    // accumulating every dead vector to the extent's end. The result
    // list itself is inherent retention, so occupancy cannot plateau
    // exactly here; what must hold is that mid-extent collections fire
    // at all, scale with the element count, and keep the result exact.
    let mut mid_collections = Vec::new();
    for size in [25_000u32, 50_000, 100_000] {
        let mut session = PureSession::try_new().expect("initialize session");
        session.eval("0");
        let mid_before = session.session.heap.mid_eval_collection_count();
        let script = format!(
            "v <- lapply(1:{size}, function(k) {{ junk <- numeric(100); k }})\npaste(length(v), v[[1]], v[[IDX]])"
        );
        let script = script.replace("IDX", &size.to_string());
        let result = session.eval(&script);
        assert!(
            !matches!(result.typed, RValue::Error(_)),
            "size {size} typed: {:?}",
            result.typed
        );
        // The endpoints and the length read back exactly after the
        // extent's collections — swept or recycled slots would surface
        // here immediately. The paste reduction sidesteps both integer
        // overflow and vector-print padding in the assertion.
        assert_eq!(
            result.stdout,
            format!("[1] \"{size} 1 {size}\"\n"),
            "size {size} stdout: {:?}",
            result.stdout
        );
        mid_collections.push(session.session.heap.mid_eval_collection_count() - mid_before);
    }
    eprintln!("lapply element-scaling collections: {mid_collections:?}");
    assert!(
        mid_collections.iter().all(|count| *count > 0),
        "element-driven iteration must collect mid-extent: {mid_collections:?}"
    );
    assert!(
        mid_collections[1] > mid_collections[0] && mid_collections[2] > mid_collections[1],
        "mid-extent collections scale with element count: {mid_collections:?}"
    );
}

#[test]
fn lapply_results_survive_mid_extent_collections() {
    // The survival proof for accumulated iteration state: results
    // already stored in the preallocated list must survive every
    // collection later iterations trigger — the exact hole the veto
    // documentation described, since swept results would read back as
    // stale handles or recycled slots. Distinctive per-element payloads
    // read back at the end make any sweep visible.
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval(
            "v <- lapply(1:300, function(k) { junk <- numeric(2000); rep(k, 5) })\nsum(unlist(lapply(v, sum)))"
        );
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    // sum over k of 5k for k in 1..300 = 5 * 300*301/2.
    assert_eq!(
        result.value,
        5.0 * 300.0 * 301.0 / 2.0,
        "typed: {:?}",
        result.typed
    );
    assert!(
        session.session.heap.mid_eval_collection_count() > 0,
        "the iteration must have collected mid-extent for the survival proof to mean anything"
    );
}

#[test]
fn lapply_input_and_closure_survive_mid_extent_collections() {
    // The input vector and closure object are temporaries of the
    // lapply extent itself: a computed input no environment references
    // and a closure literal exist only in the primitive's state until
    // the port's root frame. Iterating a large computed input with
    // per-element garbage exercises exactly that rooting — a swept
    // input or closure ends the iteration in error.
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval(
            "v <- lapply(seq_len(200) * 1.5, function(k) { junk <- numeric(2000); k * 2 })\nsum(unlist(v))"
        );
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    // sum of 3k for k in 1..200 = 3 * 200*201/2.
    assert_eq!(
        result.value,
        3.0 * 200.0 * 201.0 / 2.0,
        "typed: {:?}",
        result.typed
    );
    assert!(
        session.session.heap.mid_eval_collection_count() > 0,
        "the iteration must have collected mid-extent for the survival proof to mean anything"
    );
}

#[test]
fn assignment_rhs_loop_collects_mid_evaluation() {
    // The assignment half of the idiomatic chain: `x <- while(...)`
    // evaluates the loop inside the assignment form, which is now
    // transparent for simple-symbol targets — the loop's safepoints
    // collect exactly as they do in statement position. Before the
    // port, the assignment's opaque extent vetoed every one of these
    // collections.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let mid_before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!("x <- {{ {} }}\n0", gc_churn(1000)));
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert!(
        session.session.heap.mid_eval_collection_count() > mid_before,
        "loops on an assignment RHS must collect mid-evaluation now"
    );
}

#[test]
fn assignment_wrapped_lapply_collects_end_to_end() {
    // The idiomatic chain end to end: `v <- lapply(...)` must stay
    // transparent through both forms — the assignment port covering
    // the outer extent, the lapply port the inner. Either veto alone
    // would hold every collection off for the whole iteration.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let mid_before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!("v <- {}\nv[[2]]", lapply_gc_churn(1000)));
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert_eq!(result.value, 2.0, "typed: {:?}", result.typed);
    assert!(
        session.session.heap.mid_eval_collection_count() > mid_before,
        "the assignment-wrapped lapply chain must collect mid-evaluation"
    );
}

#[test]
fn superassignment_rhs_loop_collects_mid_evaluation() {
    // `<<-` shares the simple-symbol port: the enclosing frame write
    // must not reintroduce the veto either.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let mid_before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!("x <<- {{ {} }}\n0", gc_churn(1000)));
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert!(
        session.session.heap.mid_eval_collection_count() > mid_before,
        "loops on a superassignment RHS must collect mid-evaluation now"
    );
}

#[test]
fn lapply_extent_root_stack_empties_at_statement_boundary() {
    // The boundary invariant extends to the transparent primitive
    // forms: the lapply extent frame and the assignment frame close as
    // evaluation unwinds, error paths included.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("v <- lapply(1:100, function(k) { junk <- numeric(100); k })");
    assert_eq!(
        session.session.heap.eval.eval_roots.frame_depth(),
        0,
        "lapply and assignment frames must close by the statement boundary"
    );
    session.eval("lapply(1:3, function(k) if (k == 2) stop(\"boom\") else k)");
    assert_eq!(
        session.session.heap.eval.eval_roots.frame_depth(),
        0,
        "error unwinding inside lapply must close every frame"
    );
}

#[test]
fn lapply_error_mid_iteration_propagates_exactly() {
    // Control-flow exactness across the transparent iteration: an
    // error in element k unwinds the whole extent with the partial
    // result list unreachable — semantically invisible, but the error
    // itself must surface byte-identically.
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval(
            "tryCatch(lapply(1:5, function(k) if (k == 3) stop(\"midway\") else k), error = function(e) conditionMessage(e))"
        );
    assert_eq!(
        result.stdout, "[1] \"midway\"\n",
        "stdout: {:?}",
        result.stdout
    );
}

/// The tryCatch transparency shape: the allocation-heavy while-loop is
/// INSIDE the guarded body, never in an outer transparent statement —
/// an opaque tryCatch extent vetoes every collection this series counts.
fn trycatch_gc_churn(iterations: u32) -> String {
    format!(
        "tryCatch({{ i <- 0; while (i < {iterations}) {{ i <- i + 1; junk <- numeric(100) }}; 2 }}, error = function(e) 3)"
    )
}

/// The eval transparency shape: the loop itself is the eval'd
/// expression. A while-loop merely CALLING eval once per iteration
/// would be structurally vacuous here — its iteration boundary sits
/// outside eval's extent and collects whether eval is transparent or
/// not — so the scaling dimension lives inside quote's payload.
fn eval_gc_churn(iterations: u32) -> String {
    format!(
        "eval(quote({{ i <- 0; while (i < {iterations}) {{ i <- i + 1; junk <- numeric(100) }}; 2 }}))"
    )
}

/// The strict 25k/50k/100k plateau protocol shared by the body-
/// transparency proofs: exact peaks, monotonically scaling mid-
/// evaluation collections, and a fresh session per size so bootstrap
/// occupancy cannot smear the series.
fn assert_extent_peak_plateaus(label: &str, shape: impl Fn(u32) -> String) {
    let mut peaks_live = Vec::new();
    let mut peaks_payload = Vec::new();
    let mut mid_collections = Vec::new();
    for size in [25_000u32, 50_000, 100_000] {
        let mut session = PureSession::try_new().expect("initialize session");
        session.eval("0");
        session.session.heap.reset_peak_live_count();
        session.session.heap.reset_peak_payload_bytes();
        let mid_before = session.session.heap.mid_eval_collection_count();
        let result = session.eval(&shape(size));
        assert!(
            !matches!(result.typed, RValue::Error(_)),
            "{label} size {size} typed: {:?}",
            result.typed
        );
        peaks_live.push(session.session.heap.peak_live_count());
        peaks_payload.push(session.session.heap.peak_payload_bytes());
        mid_collections.push(session.session.heap.mid_eval_collection_count() - mid_before);
    }
    eprintln!(
        "{label} occupancy series: peaks_live={peaks_live:?} peaks_payload={peaks_payload:?} mid_collections={mid_collections:?}"
    );
    assert!(
        mid_collections.iter().all(|count| *count > 0),
        "{label}: every size must collect inside the transparent extent: {mid_collections:?}"
    );
    assert!(
        mid_collections[1] > mid_collections[0] && mid_collections[2] > mid_collections[1],
        "{label}: mid-extent collections scale with iterations: {mid_collections:?}"
    );
    assert_eq!(
        peaks_live[0], peaks_live[1],
        "{label}: live-node peak must plateau exactly: 25k={} 50k={}",
        peaks_live[0], peaks_live[1]
    );
    assert_eq!(
        peaks_live[1], peaks_live[2],
        "{label}: live-node peak must plateau exactly: 50k={} 100k={}",
        peaks_live[1], peaks_live[2]
    );
    assert_eq!(
        peaks_payload[0], peaks_payload[1],
        "{label}: payload-byte peak must plateau exactly: 25k={} 50k={}",
        peaks_payload[0], peaks_payload[1]
    );
    assert_eq!(
        peaks_payload[1], peaks_payload[2],
        "{label}: payload-byte peak must plateau exactly: 50k={} 100k={}",
        peaks_payload[1], peaks_payload[2]
    );
}

#[test]
fn trycatch_body_loop_allocation_peak_plateaus() {
    assert_extent_peak_plateaus("trycatch-body", trycatch_gc_churn);
}

#[test]
fn eval_expression_loop_allocation_peak_plateaus() {
    assert_extent_peak_plateaus("eval-expression", eval_gc_churn);
}

// Keep the original embedding fixtures intact. Count mid-evaluation
// collections separately from bootstrap and end-of-script maintenance.
fn check_gc_torture(label: &str, exercise: impl FnOnce(&mut PureSession)) -> usize {
    let started = web_time::Instant::now();
    let mut session = PureSession::try_new().expect("initialize session");
    let before = session.inner().heap.mid_eval_collection_count();
    exercise(&mut session);
    let heap = &session.inner().heap;
    let collections = heap.mid_eval_collection_count() - before;
    eprintln!(
        "{label} elapsed={:?} mid_eval_collections={collections}",
        started.elapsed()
    );
    assert!(collections > 0, "{label} never collected mid-evaluation");
    assert_eq!(heap.arena.gctorture_gap, 0, "{label} left torture enabled");
    collections
}

#[test]
fn continuation_metadata_survives_gc_torture() {
    check_gc_torture("S4 continuation", |session| {
        let output = session
            .eval_output(
                "local({ setClass('A'); setClass('B',contains='A'); setClass('C',contains='B'); setGeneric('f',function(x)standardGeneric('f')); setMethod('f','A',function(x)'A'); setMethod('f','B',function(x)paste('B',callNextMethod())); setMethod('f','C',function(x)paste('C',callNextMethod())); gctorture(TRUE); on.exit(gctorture(FALSE)); f(new('C')) })",
            )
            .expect("dispatch under GC torture");
        assert_eq!(output.trim(), "[1] \"C B A\"");
    });
}

#[test]
#[cfg(feature = "renderplot-device")]
fn record_serialization_survives_gc_torture() {
    check_gc_torture("graphics recording", |session| {
        let png = session
            .render_with_dimensions(
                "gctorture(TRUE); plot(1:3, c(1,4,9), col='blue'); saved <- serialize(recordPlot(), NULL); gctorture(FALSE); plot.new(); replayPlot(unserialize(saved))",
                320,
                240,
            )
            .expect("record serialization under GC torture");
        assert!(png.len() > 256);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    });
}

// The original scripts can also collect before the critical expression.
// Change only the inner loop length and require one extra round per added
// iteration while the continuation or the recording is live.
fn check_torture_window(label: &str, source: &str, run: impl Fn(&mut PureSession, &str)) {
    let count = |n| check_gc_torture(label, |session| run(session, &source.replace("N_ITER", n)));
    let short = count("1L");
    let long = count("5L");
    assert!(
        long >= short + 4,
        "{label}: expected four extra collections, got {short} -> {long}"
    );
}

#[test]
fn continuation_window_collects_under_gc_torture() {
    check_torture_window(
        "live S4 continuation",
        r#"
local({
    setClass("A")
    setClass("B", contains="A")
    setClass("C", contains="B")
    setGeneric("f", function(x) standardGeneric("f"))
    setMethod("f", "A", function(x) "A")
    setMethod("f", "B", function(x) paste("B", callNextMethod()))
    setMethod("f", "C", function(x) {
        gctorture(TRUE)
        for (i in seq_len(N_ITER)) tmp <- raw(64L)
        gctorture(FALSE)
        paste("C", callNextMethod())
    })
    f(new("C"))
})
"#,
        |session, code| {
            let output = session
                .eval_output(code)
                .expect("dispatch after in-method collections");
            assert_eq!(output.trim(), "[1] \"C B A\"");
        },
    );
}

#[test]
#[cfg(feature = "renderplot-device")]
fn recording_window_collects_under_gc_torture() {
    check_torture_window(
        "live recording",
        r#"
dev.control(displaylist="enable")
plot(1:3, c(1,4,9), col="blue")
saved <- serialize(local({
    snapshot <- recordPlot()
    gctorture(TRUE)
    for (i in seq_len(N_ITER)) tmp <- raw(64L)
    gctorture(FALSE)
    snapshot
}), NULL)
plot.new()
stopifnot(!identical(recordPlot(),unserialize(saved)))
replayPlot(unserialize(saved))
stopifnot(identical(recordPlot(),unserialize(saved)))
"#,
        |session, code| {
            let png = session
                .render_with_dimensions(code, 320, 240)
                .expect("serialize after in-promise collections");
            assert!(png.len() > 256);
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        },
    );
}

#[test]
fn with_calling_handlers_body_loop_collects_mid_evaluation() {
    // Registration itself is not the proof — the allocation-heavy loop
    // is the first operand's own evaluation, inside the dynamic extent
    // the opaque implementation used to veto wholesale.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let mid_before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!(
        "withCallingHandlers({{ {}; 2 }}, warning = function(w) 3)",
        gc_churn(1000)
    ));
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert_eq!(result.value, 2.0, "typed: {:?}", result.typed);
    assert!(
        session.session.heap.mid_eval_collection_count() > mid_before,
        "withCallingHandlers body loops must collect mid-evaluation"
    );
}

#[test]
fn with_restarts_body_loop_collects_mid_evaluation() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let mid_before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!(
        "withRestarts({{ {}; 2 }}, escape = function(x) x)",
        gc_churn(1000)
    ));
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert_eq!(result.value, 2.0, "typed: {:?}", result.typed);
    assert!(
        session.session.heap.mid_eval_collection_count() > mid_before,
        "withRestarts body loops must collect mid-evaluation"
    );
}

#[test]
fn trycatch_error_handler_body_collects_and_preserves_condition() {
    // The handler application is user evaluation inside tryCatch's
    // extent too: the condition object must survive the handler body's
    // own collections and still produce byte-identical output afterwards.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let mid_before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!(
        "tryCatch(stop(\"boom\"), error = function(e) {{ {}; conditionMessage(e) }})",
        gc_churn(600)
    ));
    assert_eq!(
        result.stdout, "[1] \"boom\"\n",
        "stdout: {:?}",
        result.stdout
    );
    assert!(
        session.session.heap.mid_eval_collection_count() > mid_before,
        "tryCatch handler-body loops must collect mid-evaluation"
    );
}

#[test]
fn trycatch_condition_survives_handler_expression_collection() {
    // GNU forces the handler expressions in list(...) before evaluating
    // the guarded expression. Their loops must still be able to collect.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let mid_before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!(
        "tryCatch(stop(\"boom\"), error = {{ {}; function(e) conditionMessage(e) }})",
        gc_churn(600)
    ));
    assert_eq!(
        result.stdout, "[1] \"boom\"\n",
        "stdout: {:?}",
        result.stdout
    );
    assert!(
        session.session.heap.mid_eval_collection_count() > mid_before,
        "handler-expression loops must collect mid-evaluation for this survival proof"
    );
}

#[test]
fn list_retains_earlier_values_during_argument_collection() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!(
        r#"f <- function(...) list(first = list(42L, "a"), ...)
x <- f(second = {{ {}; 7L }})
stopifnot(identical(x, list(first = list(42L, "a"), second = 7L)))
x$second"#,
        gc_churn(600)
    ));
    assert_eq!(result.stdout, "[1] 7\n");
    assert!(session.session.heap.mid_eval_collection_count() > before);
}

#[test]
fn trycatch_preserves_condition_during_handler_body_collection() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!(
        r#"tryCatch(stop("boom"), error = function(e) {{ {}; conditionMessage(e) }})"#,
        gc_churn(600)
    ));
    assert_eq!(result.stdout, "[1] \"boom\"\n");
    assert!(session.session.heap.mid_eval_collection_count() > before);
}

#[test]
fn restart_handler_body_collects_and_preserves_invocation_payload() {
    // The restart frame pops before its handler applies. The invocation
    // argument and popped handler therefore ride only the transparent
    // form's scoped frame across collections inside the handler body.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let mid_before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!(
        "withRestarts(invokeRestart(\"escape\", 30), escape = function(x) {{ {}; x + 1 }})",
        gc_churn(600)
    ));
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert_eq!(result.value, 31.0, "typed: {:?}", result.typed);
    assert!(
        session.session.heap.mid_eval_collection_count() > mid_before,
        "restart handler-body loops must collect mid-evaluation"
    );
}

#[test]
fn eval_data_mask_survives_evaluated_loop_collections() {
    // A list envir materializes a fresh data-mask frame that no user
    // environment references. It must stay rooted while the eval'd
    // loop collects, then still supply the binding afterwards.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("0");
    let mid_before = session.session.heap.mid_eval_collection_count();
    let result = session.eval(&format!(
        "eval(quote({{ {}; x + incr }}), list(x = 30, incr = 12))",
        gc_churn(600)
    ));
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert_eq!(result.value, 42.0, "typed: {:?}", result.typed);
    assert!(
        session.session.heap.mid_eval_collection_count() > mid_before,
        "eval'd loops in a data mask must collect mid-evaluation"
    );
}

#[test]
fn condition_eval_root_stack_empties_at_statement_boundary() {
    // Every transparent condition/eval extent frame is scoped: normal,
    // handled-error, restart-invocation, and unhandled-error paths all
    // close LIFO before the statement boundary.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("tryCatch(stop(\"boom\"), error = function(e) 1)");
    session.eval("withRestarts(invokeRestart(\"escape\", 1), escape = function(x) x)");
    session.eval("withCallingHandlers(1, warning = function(w) w)");
    session.eval("eval(quote(1))");
    session.eval("substitute(x + y, list(x = 1))");
    session.eval("stop(\"unhandled\")");
    assert_eq!(
        session.session.heap.eval.eval_roots.frame_depth(),
        0,
        "condition/eval transparent frames must close by the statement boundary"
    );
}

#[test]
fn eval_root_stack_empties_at_statement_boundary() {
    // The boundary invariant: every evaluator root frame closes as its
    // evaluation unwinds, so the stack is empty at rest. A leaked frame
    // would retain garbage forever — and signal a LIFO violation in
    // the making.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("{ i <- 0; while (i < 100) { i <- i + 1; x <- numeric(100) } }");
    assert_eq!(
        session.session.heap.eval.eval_roots.frame_depth(),
        0,
        "evaluator root frames must all close by the statement boundary"
    );
    session.eval("f <- function(x) { on.exit(1 + 1); x + 1 }\nf(41)");
    assert_eq!(
        session.session.heap.eval.eval_roots.frame_depth(),
        0,
        "closure and on.exit frames must all close by the statement boundary"
    );
    // Error unwinding closes frames exactly as normal unwinding does.
    session.eval("stop(\"boom\")");
    assert_eq!(session.session.heap.eval.eval_roots.frame_depth(), 0);
}

#[test]
fn control_form_semantic_parity() {
    // Invisibility and error behavior of the intercepted forms — the
    // byte-exact GNU contract the dispatch bypass must preserve.
    let mut session = PureSession::try_new().expect("initialize session");
    // Loop results are invisible: nothing prints for the while itself.
    let result = session.eval("while (FALSE) 1");
    assert_eq!(result.stdout.trim(), "", "stdout: {:?}", result.stdout);
    // Brace blocks propagate the last expression's visibility exactly.
    let result = session.eval("{ 1 }");
    assert!(
        result.stdout.contains("[1] 1"),
        "stdout: {:?}",
        result.stdout
    );
    let result = session.eval("{ invisible(1) }\nx <- 1");
    assert_eq!(result.stdout.trim(), "", "stdout: {:?}", result.stdout);
    // if error cases: length-zero, NA, over-length all error exactly.
    let result = session.eval("if (logical(0)) 1");
    assert!(
        matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    let result = session.eval("if (NA) 1");
    assert!(
        matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    let result = session.eval("if (c(TRUE, TRUE)) 1");
    assert!(
        matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    // if without else returns invisible NULL on false, matching GNU.
    let result = session.eval("if (FALSE) 1");
    assert_eq!(result.stdout.trim(), "", "stdout: {:?}", result.stdout);
    // withVisible reads the loop invisibility flag directly.
    let result = session.eval("withVisible(while (FALSE) 1)$visible");
    assert_eq!(
        result.stdout.trim(),
        "[1] FALSE",
        "stdout: {:?}",
        result.stdout
    );
    // Empty sequences iterate zero times and return invisible NULL.
    let result = session.eval("for (x in integer(0)) cat(\"never\")\ncat(\"done\")");
    assert_eq!(result.stdout.trim(), "done", "stdout: {:?}", result.stdout);
}

#[test]
fn retained_values_survive_across_evaluations() {
    let mut session = PureSession::try_new().expect("initialize session");
    let handle = session.define_retained("c(1, 2, 3)").expect("define");
    // Later evaluations must not disturb the retained value — the
    // root keeps it live exactly as the FFI surface needs.
    session.eval("rm(list=ls())");
    match session.retained_snapshot(handle).expect("snapshot") {
        RValue::RealVector(values) => {
            assert_eq!(values, vec![Some(1.0), Some(2.0), Some(3.0)]);
        }
        other => panic!("expected real vector, got {other:?}"),
    }
}

#[test]
fn retained_handles_reject_foreign_live_and_dropped_sessions() {
    let mut owner = PureSession::try_new().expect("initialize session");
    let mut other = PureSession::try_new().expect("initialize session");
    let foreign = owner.define_retained("11L").unwrap();
    let local = other.define_retained("22L").unwrap();
    assert_ne!(foreign, local);
    assert!(!other.validate_retained(foreign));
    assert!(other.retained_snapshot(foreign).is_err());
    assert!(other.set_retained(foreign, "foreign_write <- 1").is_err());
    assert_eq!(
        other.eval("exists('foreign_write')").typed,
        RValue::Logical(Some(false))
    );
    other.remove_retained(foreign);
    assert_eq!(
        owner.retained_snapshot(foreign).unwrap(),
        RValue::Integer(Some(11))
    );
    drop(owner);
    other.eval("gc()");
    assert_eq!(
        other.retained_snapshot(local).unwrap(),
        RValue::Integer(Some(22))
    );
    other.remove_retained(local);
    let replacement = other.define_retained("33L").unwrap();
    for stale in [foreign, local] {
        assert!(!other.validate_retained(stale));
        other.remove_retained(stale);
    }
    assert_eq!(
        other.retained_snapshot(replacement).unwrap(),
        RValue::Integer(Some(33))
    );
}

#[test]
fn numeric_handles_cannot_release_a_typed_root_in_another_session() {
    let mut owner = PureSession::try_new().expect("initialize session");
    let mut other = PureSession::try_new().expect("initialize session");
    let number = owner.define_retained("1L").unwrap();
    let typed = other.define_handle("2L").unwrap();
    assert!(other.retained_snapshot(number).is_err());
    assert!(other.set_retained(number, "3L").is_err());
    other.remove_retained(number);
    assert_eq!(other.read_handle(&typed).unwrap(), RValue::Integer(Some(2)));
}

#[test]
fn released_handles_go_stale() {
    let mut session = PureSession::try_new().expect("initialize session");
    let handle = session.define_retained("42").expect("define");
    assert!(session.validate_retained(handle));
    session.remove_retained(handle);
    assert!(!session.validate_retained(handle));
    assert!(session.retained_snapshot(handle).is_err());
    // Double release is a harmless no-op exactly as generation
    // discipline pins.
    session.remove_retained(handle);
}

#[test]
fn set_retained_replaces_the_value() {
    let mut session = PureSession::try_new().expect("initialize session");
    let roots = |s: &PureSession| s.session.heap.arena.retained_roots.live_count();
    let before = roots(&session);
    let handle = session.define_retained("1").unwrap();
    session.set_retained(handle, "gc(); 42L").unwrap();
    assert_eq!(
        session.retained_snapshot(handle).unwrap(),
        RValue::Integer(Some(42))
    );
    assert!(
        session
            .set_retained(handle, "gc(); stop('failed')")
            .is_err()
    );
    assert_eq!(
        session.retained_snapshot(handle).unwrap(),
        RValue::Integer(Some(42))
    );
    assert_eq!(roots(&session), before + 1);
    session.remove_retained(handle);
    assert!(!session.validate_retained(handle));
    assert_eq!(roots(&session), before);
    assert!(session.set_retained(handle, "x <- 1").is_err());
}

#[test]
fn result_budget_checks_metadata_shared_values_and_handles_before_export() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_result_limit(Some(1024));
    for source in [
        "strrep('a',2048)",
        "structure(1,names=strrep('b',2048))",
        "structure(1,label=strrep('c',2048))",
        "local({x<-strrep('a',600);list(x,x)})",
    ] {
        let result = session.eval(source);
        assert!(
            matches!(result.typed,RValue::Error(ref text) if text.contains("export budget")),
            "{source}"
        );
    }
    assert_eq!(session.eval("x <- 1:1000").typed, RValue::Null);
    assert_eq!(session.eval("length(x)").typed, RValue::Integer(Some(1000)));
    let token = session.define_retained("x").unwrap();
    let handle = session.define_handle("x").unwrap();
    assert!(session.retained_snapshot(token).is_err());
    assert!(session.read_handle(&handle).is_err());
    session.set_result_limit(None);
    assert!(session.retained_snapshot(token).is_ok());
    session.remove_retained(token);
    session.remove_handle(&handle).unwrap();
}

#[test]
fn result_budget_covers_diagnostics_and_raw_stdout() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_result_limit(Some(256));
    let result = session.eval("cat(strrep('x',512)); message(strrep('y',512))");
    assert_eq!(result.stdout_bytes.len(), 256);
    assert!(result.stderr.starts_with(&"y".repeat(256)));
    assert!(
        result
            .stderr
            .ends_with("[result output truncated by runtime limit]")
    );
}

fn register_synthetic_package(session: &mut PureSession) {
    // A minimal package exactly as the loader will produce one: a
    // namespace environment whose frame carries the package's
    // bindings, registered by name in the heap's loaded-namespaces
    // registry.
    use crate::value::env;
    use crate::value::object::RObject;
    let heap = &mut session.session.heap;
    let interner = &mut session.session.interner;
    let base = crate::value::id::ValueId::EMPTY_ENV;
    let ns = env::new_environment(heap, base);
    let forty_two = heap.alloc(RObject::Real(vec![42.0]));
    let sym = interner.intern_symbol("pkg_answer");
    env::define(heap, ns, sym, forty_two).expect("define");
    heap.packages
        .package_registry
        .insert("synthetic".to_string(), ns);
}

#[test]
fn library_attaches_namespace_into_the_search_path() {
    let mut session = PureSession::try_new().expect("initialize session");
    register_synthetic_package(&mut session);
    let namespace = session.session.heap.packages.package_registry["synthetic"];
    let namespace_parent = crate::value::env::enclosure_of(&session.session.heap, namespace);
    session.eval("library(synthetic)");
    // Attachment is a separate package:* environment: loading does not
    // splice or reparent the namespace itself, matching GNU's
    // loadNamespace/attachNamespace separation.
    assert_eq!(
        crate::value::env::enclosure_of(&session.session.heap, namespace),
        namespace_parent,
        "library must not mutate the namespace lexical parent"
    );
    let global = session.session.heap.packages.global_env_id.expect("global");
    let first_attached = match session.session.heap.object(global) {
        Some(crate::value::object::RObject::Environment { enclos, .. }) => *enclos,
        _ => crate::value::id::ValueId::EMPTY_ENV,
    };
    assert_ne!(
        first_attached, namespace,
        "the search path receives an exports copy"
    );
    // The binding resolves through the search path — no qualification
    // needed exactly as GNU's attached-package visibility pins.
    let result = session.eval("pkg_answer");
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert!(result.stdout.contains("42"), "stdout: {:?}", result.stdout);
}

#[test]
fn namespace_access_resolves_without_attach() {
    let mut session = PureSession::try_new().expect("initialize session");
    register_synthetic_package(&mut session);
    // :: reaches into the namespace directly — no library() needed,
    // exactly as GNU's namespace access precedes attachment.
    let result = session.eval("synthetic::pkg_answer");
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "typed: {:?}",
        result.typed
    );
    assert!(result.stdout.contains("42"), "stdout: {:?}", result.stdout);
}

#[test]
fn require_answers_boolean() {
    let mut session = PureSession::try_new().expect("initialize session");
    register_synthetic_package(&mut session);
    // GNU: require returns its logical INVISIBLY — nothing auto-prints
    // at the top level, but the value binds exactly as any other.
    let yes = session.eval("x <- require(synthetic)");
    assert!(!yes.stdout.contains("TRUE"), "stdout: {:?}", yes.stdout);
    let bound = session.eval("x");
    assert!(bound.stdout.contains("TRUE"), "stdout: {:?}", bound.stdout);
    let no = session.eval("y <- require(nonexistent)");
    assert!(!no.stdout.contains("FALSE"), "stdout: {:?}", no.stdout);
    let bound = session.eval("y");
    assert!(bound.stdout.contains("FALSE"), "stdout: {:?}", bound.stdout);
}

#[test]
fn missing_package_errors_with_gnu_message() {
    let mut session = PureSession::try_new().expect("initialize session");
    let err = session
        .eval_output("library(nonexistent)")
        .expect_err("expected an error");
    assert!(
        err.contains("there is no package called ‘nonexistent’"),
        "err: {err}"
    );
}

#[test]
fn missing_namespace_member_errors() {
    let mut session = PureSession::try_new().expect("initialize session");
    register_synthetic_package(&mut session);
    let err = session
        .eval_output("synthetic::absent_name")
        .expect_err("expected an error");
    assert!(err.contains("not an exported object"), "err: {err}");
}

#[test]
fn memory_cap_unwinds_runaway_allocation() {
    let mut session = PureSession::try_new().expect("initialize session");
    // A cap far below what the loop allocates — each iteration's
    // vector payload accumulates until the poll trips exactly as the
    // facade's arena cap unwinds the old world.
    session.set_memory_cap_bytes(Some(4096));
    let err = session
        .eval_output("x <- numeric(0); for (i in 1:1000) x <- c(x, rep(1.0, 100))")
        .expect_err("cap must trip");
    assert!(err.contains("memory limit exceeded"), "err: {err}");
}

#[test]
fn generous_memory_cap_lets_evaluation_finish() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_memory_cap_bytes(Some(64 * 1024 * 1024));
    let result = session.eval_output("sum(1:100)");
    assert!(result.is_ok(), "err: {:?}", result.err());
    session.set_memory_cap_bytes(None);
}

#[test]
fn rendering_scene_and_file_devices_account_for_retained_bytes() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session.set_memory_cap_bytes(Some(64 * 1024 * 1024));
    let before = session.payload_bytes();
    session
        .eval_output(
            r#"
            pdf("multi.pdf", width = 6, height = 6)
            plot(1:200, (1:200)^2)
            plot(1:200, sin(1:200))
            "#,
        )
        .expect("multi-page pdf recording");
    let while_open = session.payload_bytes();
    let scene_bytes = session.session.heap.graphics.scene_bytes();
    assert!(scene_bytes > 0, "open file device scenes must be charged");
    assert!(
        while_open > before,
        "payload_bytes must include retained file device scenes: before={before} while_open={while_open}"
    );
    session.eval_output("dev.off()").expect("close multi.pdf");
    assert!(
        r_core::vfile::file_exists(&session.session.heap, "multi.pdf"),
        "closed multi.pdf must be written to virtual store"
    );
    assert!(
        session.session.heap.graphics.scene_bytes() < scene_bytes,
        "closing file device must release its scene_bytes"
    );
}

#[test]
fn render_plot_scene_rejects_snapshot_when_memory_cap_is_too_tight() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_memory_cap_bytes(Some(64 * 1024 * 1024));
    let baseline = session.eval_output("1 + 1");
    assert!(baseline.is_ok());
    let scene = session
        .record_scene("plot(1:500, 1:500)", 400, 400)
        .expect("generous cap scene succeeds");
    let scene_bytes = scene.retained_bytes();
    assert!(scene_bytes > 0);

    // Leave enough room to draw the plot once, but not enough to coexist with
    // the cloned snapshot returned by record_scene.
    let before = session.payload_bytes();
    session.set_memory_cap_bytes(Some(before + scene_bytes + scene_bytes / 4));
    let err = session
        .record_scene("plot(1:500, 1:500)", 400, 400)
        .expect_err("tight cap must reject snapshot coexistence or drawing");
    assert!(
        err.contains("memory limit"),
        "expected memory limit error, got: {err}"
    );
    // Same session recovers once the cap is raised.
    session.set_memory_cap_bytes(Some(64 * 1024 * 1024));
    session
        .eval_output("1 + 2")
        .expect("session must recover after cap is raised");
}

#[test]
fn output_cap_truncates_runaway_emission() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_output_limit(Some(256));
    // Each iteration emits well past 256 bytes combined — the buffer
    // stops growing exactly as the facade's output limit contracts.
    let result = session.eval("for (i in 1:100) cat('xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\\n')");
    // The capture contract exactly: content truncates at the limit
    // and the truncation marker appends after — the wasm suite pins
    // precisely 256 content bytes plus the marker.
    let marker = "\n[captured console output truncated by runtime limit]";
    assert!(
        result.stdout.len() <= 256 + marker.len(),
        "len: {}",
        result.stdout.len()
    );
    assert!(!result.stdout.is_empty());
}

#[test]
fn result_budget_rejects_oversized_exports() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_result_limit(Some(512));
    let result = session.eval("1:1000");
    match result.typed {
        RValue::Error(message) => {
            assert!(message.contains("export budget"), "message: {message}");
        }
        other => panic!("expected budget error, got {other:?}"),
    }
}

#[test]
fn result_budget_admits_fitting_exports() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_result_limit(Some(1024 * 1024));
    let result = session.eval("1:10");
    assert!(
        matches!(result.typed, RValue::IntegerVector(_)),
        "typed: {:?}",
        result.typed
    );
}

#[test]
fn arena_stats_report_live_occupancy() {
    let mut session = PureSession::try_new().expect("initialize session");
    // GC timing is workload-dependent — the R-level bootstrap's parse
    // trees collect during the first evaluation whenever they cross
    // the threshold — so the baseline measures after a priming
    // evaluation exactly as the growth measurement does.
    session.eval("0");
    let before = session.arena_stats();
    assert!(before.active_nodes > 0, "bootstrap allocates");
    session.eval("x <- rep(1, 1000)");
    let after = session.arena_stats();
    assert!(
        after.retained_bytes > before.retained_bytes,
        "allocation grows occupancy: {before:?} -> {after:?}"
    );
}

#[test]
fn host_and_r_share_session_paths_and_interaction_mode() {
    let mut session = PureSession::try_new().expect("initialize session");
    let dir = session.runtime_info().temp_dir;
    assert_eq!(
        session.eval("tempdir()").typed,
        RValue::StringVector(vec![Some(dir.clone())])
    );
    assert_eq!(
        session.eval("Sys.getenv('R_SESSION_TMPDIR')").typed,
        RValue::StringVector(vec![Some(dir)])
    );
    session.enable_browser_files();
    assert_eq!(session.runtime_info().temp_dir, "/tmp");
    assert_eq!(
        session.eval("Sys.getenv('R_SESSION_TMPDIR')").typed,
        RValue::StringVector(vec![Some("/tmp".to_owned())])
    );
    assert_eq!(
        session.eval("interactive()").typed,
        RValue::Logical(Some(false))
    );
    session.set_interactive(true);
    assert_eq!(
        session.eval("interactive()").typed,
        RValue::Logical(Some(true))
    );
    assert!(session.eval_output("system('false')").is_err());
    assert_eq!(
        session
            .eval("any(capabilities(c('http/ftp','sockets','libcurl','fifo','ICU')))")
            .typed,
        RValue::Logical(Some(false))
    );
}

#[test]
fn runtime_info_reports_active_session() {
    let session = PureSession::try_new().expect("initialize session");
    let info = session.runtime_info();
    assert!(info.is_active);
    // The R-visible library paths exactly as .libPaths() reads them —
    // the default session carries the runtime-path-derived scan root.
    assert_eq!(info.library_paths, session.library_paths());
    assert!(!info.temp_dir.is_empty());
}

#[test]
fn node_cap_limits_allocation() {
    let mut session = PureSession::try_new().expect("initialize session");
    // The baseline measures after a priming evaluation exactly as the
    // occupancy test pins: the bootstrap's parse artifacts collect at
    // the first capped boundary, so an unprimed baseline overstates
    // true occupancy by thousands of collectible nodes — a ceiling set
    // just past it would never trip.
    session.eval("0");
    let baseline = session.arena_stats().active_nodes as usize;
    // The ceiling just past bootstraps occupancy admits small
    // evaluation; tight loops allocating fresh objects exceed it since
    // collection never runs mid-expression — uncollected garbage is
    // live until the boundary exactly as the admission poll counts it.
    session.set_node_cap(Some(baseline + 50));
    session.eval("1 + 1");
    let result = session.eval("for (i in 1:1000) x <- list(i, i, i)");
    assert!(
        matches!(result.typed, RValue::Error { .. }),
        "typed: {:?}",
        result.typed
    );
}

#[test]
fn resource_limits_read_back_configuration() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_memory_cap_bytes(Some(64 * 1024 * 1024));
    session.set_node_cap(Some(500_000));
    let limits = session.resource_limits();
    assert_eq!(limits.max_alloc_bytes, Some(64 * 1024 * 1024));
    assert_eq!(limits.max_arena_nodes, Some(500_000));
}

#[test]
fn graphics_mfrow_progression_matches_oracle() {
    let mut session = PureSession::try_new().expect("initialize session");
    // The device geometry the oracle pins: 640x480 raster at 72dpi.
    session.session.heap.graphics.set_device_size(640.0, 480.0);
    let script = r#"
emit <- function(tag) {
  cat(tag, "|", paste(par("mfg"), collapse=","), "|",
      paste(sprintf("%.3f", par("fig")), collapse=","), "\n", sep="")
}

emit("fresh")
par(mfrow=c(2,3)); emit("mfrow-initial")
for (i in 1:7) { plot.new(); emit(paste0("mfrow-", i)) }
par(mfcol=c(2,3)); emit("mfcol-initial")
for (i in 1:7) { plot.new(); emit(paste0("mfcol-", i)) }
par(mfrow=c(2,3)); par(mfg=c(1,2)); emit("explicit-mfg")
plot.new(); emit("explicit-new-1")
plot.new(); emit("explicit-new-2")
par(new=FALSE); plot.new(); emit("after-new-false")
"#;
    let result = session.eval(script);
    let expected = "fresh|1,1,1,1|0.000,1.000,0.000,1.000\nmfrow-initial|2,3,2,3|0.667,1.000,0.000,0.500\nmfrow-1|1,1,2,3|0.000,0.333,0.500,1.000\nmfrow-2|1,2,2,3|0.333,0.667,0.500,1.000\nmfrow-3|1,3,2,3|0.667,1.000,0.500,1.000\nmfrow-4|2,1,2,3|0.000,0.333,0.000,0.500\nmfrow-5|2,2,2,3|0.333,0.667,0.000,0.500\nmfrow-6|2,3,2,3|0.667,1.000,0.000,0.500\nmfrow-7|1,1,2,3|0.000,0.333,0.500,1.000\nmfcol-initial|2,3,2,3|0.667,1.000,0.000,0.500\nmfcol-1|1,1,2,3|0.000,0.333,0.500,1.000\nmfcol-2|2,1,2,3|0.000,0.333,0.000,0.500\nmfcol-3|1,2,2,3|0.333,0.667,0.500,1.000\nmfcol-4|2,2,2,3|0.333,0.667,0.000,0.500\nmfcol-5|1,3,2,3|0.667,1.000,0.500,1.000\nmfcol-6|2,3,2,3|0.667,1.000,0.000,0.500\nmfcol-7|1,1,2,3|0.000,0.333,0.500,1.000\nexplicit-mfg|1,2,2,3|0.333,0.667,0.500,1.000\nexplicit-new-1|1,2,2,3|0.333,0.667,0.500,1.000\nexplicit-new-2|1,2,2,3|0.333,0.667,0.500,1.000\nafter-new-false|1,3,2,3|0.667,1.000,0.500,1.000\n";
    assert_eq!(result.stdout, expected, "mfg progression");
}

#[test]
fn graphics_fresh_device_mfg_matches_oracle() {
    // GNU's fresh-device reset: the pending mfg governs new/page
    // reporting, but the first plot.new restarts at cell 1 — then
    // ordinary stepping takes over in row and column order.
    let row_script = r#"
emit <- function(tag) cat(tag, "|", paste(par("mfg"), collapse=","), "|",
                       par("new"), "|", par("page"), "\n", sep="")
par(mfrow=c(2,3)); par(mfg=c(2,2)); emit("row-mfg")
par(new=FALSE); emit("row-false")
plot.new(); emit("row-first")
par(new=FALSE); plot.new(); emit("row-next")
tryCatch(par(mfg=c(0,2)), error=function(e)
  cat("invalid|", conditionMessage(e), "\n", sep=""))
par(new=FALSE); plot.new(); emit("row-after-invalid")
"#;
    let col_script = r#"
emit <- function(tag) cat(tag, "|", paste(par("mfg"), collapse=","), "|",
                       par("new"), "|", par("page"), "\n", sep="")
par(mfcol=c(2,3)); par(mfg=c(2,2)); emit("col-mfg")
par(new=FALSE); emit("col-false")
plot.new(); emit("col-first")
par(new=FALSE); plot.new(); emit("col-next")
plot.new(); emit("col-implicit")
"#;
    let row_expected = "row-mfg|2,2,2,3|TRUE|TRUE\nrow-false|2,2,2,3|TRUE|TRUE\nrow-first|1,1,2,3|TRUE|FALSE\nrow-next|1,2,2,3|FALSE|FALSE\ninvalid|invalid value specified for graphical parameter \"mfg\"\nrow-after-invalid|1,3,2,3|FALSE|FALSE\n";
    let col_expected = "col-mfg|2,2,2,3|TRUE|TRUE\ncol-false|2,2,2,3|TRUE|TRUE\ncol-first|1,1,2,3|TRUE|FALSE\ncol-next|2,1,2,3|FALSE|FALSE\ncol-implicit|1,2,2,3|FALSE|FALSE\n";
    let mut row_session = PureSession::try_new().expect("initialize session");
    assert_eq!(row_session.eval(row_script).stdout, row_expected, "row");
    let mut col_session = PureSession::try_new().expect("initialize session");
    assert_eq!(col_session.eval(col_script).stdout, col_expected, "col");
}

#[test]
fn graphics_mfrow_coercion_matches_oracle() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"
emit <- function(tag) {
  cat(tag, "|", paste(par("mfg"), collapse=","), "|",
      paste(par("mfrow"), collapse=","), "|",
      paste(par("mfcol"), collapse=","), "|", par("cex"), "|", par("mex"),
      "\n", sep="")
}

bad <- list(c(NA_real_,2), c(Inf,2), c(-.2,2), c(0,2), c(2147483648,2))
par(mfrow=c(2.9,3.1)); emit("fractional-row")
for (x in bad) suppressWarnings(tryCatch(par(mfrow=x), error=function(e)
  cat("mfrow-error|", conditionMessage(e), "\n", sep="")))
emit("row-after-errors")
par(mfcol=c(2.9,3.1)); emit("fractional-col")
for (x in bad) suppressWarnings(tryCatch(par(mfcol=x), error=function(e)
  cat("mfcol-error|", conditionMessage(e), "\n", sep="")))
emit("col-after-errors")
"#;
    let expected = "fractional-row|2,3,2,3|2,3|2,3|0.66|1\nmfrow-error|invalid value specified for graphical parameter \"mfrow\"\nmfrow-error|invalid value specified for graphical parameter \"mfrow\"\nmfrow-error|invalid value specified for graphical parameter \"mfrow\"\nmfrow-error|invalid value specified for graphical parameter \"mfrow\"\nmfrow-error|invalid value specified for graphical parameter \"mfrow\"\nrow-after-errors|2,3,2,3|2,3|2,3|0.66|1\nfractional-col|2,3,2,3|2,3|2,3|0.66|1\nmfcol-error|invalid value specified for graphical parameter \"mfcol\"\nmfcol-error|invalid value specified for graphical parameter \"mfcol\"\nmfcol-error|invalid value specified for graphical parameter \"mfcol\"\nmfcol-error|invalid value specified for graphical parameter \"mfcol\"\nmfcol-error|invalid value specified for graphical parameter \"mfcol\"\ncol-after-errors|2,3,2,3|2,3|2,3|0.66|1\n";
    assert_eq!(session.eval(script).stdout, expected, "coercion");
}

#[test]
fn graphics_physical_coupling_matches_oracle() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.session.heap.graphics.set_device_size(640.0, 480.0);
    let script = r#"
emit <- function(tag) {
  cat(tag, "|", paste(sprintf("%.5f", par("din")), collapse=","), "|",
      paste(sprintf("%.5f", par("fin")), collapse=","), "|",
      paste(sprintf("%.5f", par("fig")), collapse=","), "|",
      paste(sprintf("%.5f", par("mai")), collapse=","), "|",
      paste(sprintf("%.5f", par("omi")), collapse=","), "|",
      paste(sprintf("%.5f", par("pin")), collapse=","), "|",
      paste(sprintf("%.5f", par("plt")), collapse=","), "\n", sep="")
}
emit("fresh")
par(mai=c(1,2,3,4)); emit("mai")
par(omi=c(.1,.2,.3,.4)); emit("omi")
par(fig=c(.1,.8,.2,.9)); emit("fig")
par(plt=c(.2,.7,.1,.8)); emit("plt")
plot.new(); emit("first plot")
par(mai=c(.5,.6,.7,.8)); emit("postplot mai")
par(omi=c(.25,.3,.35,.4)); emit("postplot omi")
plot.new(); emit("second plot")
par(mfrow=c(2,2)); plot.new(); emit("mfrow1")
par(mai=c(.4,.5,.6,.7)); emit("mfrow postplot mai")
plot.new(); emit("mfrow2")
"#;
    let expected = "fresh|8.88889,6.66667|8.88889,6.66667|0.00000,1.00000,0.00000,1.00000|1.02000,0.82000,0.82000,0.42000|0.00000,0.00000,0.00000,0.00000|7.64889,4.82667|0.09225,0.95275,0.15300,0.87700\nmai|8.88889,6.66667|8.88889,6.66667|0.00000,1.00000,0.00000,1.00000|1.00000,2.00000,3.00000,4.00000|0.00000,0.00000,0.00000,0.00000|2.88889,2.66667|0.22500,0.55000,0.15000,0.55000\nomi|8.88889,6.66667|8.28889,6.26667|0.00000,1.00000,0.00000,1.00000|1.00000,2.00000,3.00000,4.00000|0.10000,0.20000,0.30000,0.40000|2.28889,2.26667|0.24129,0.51743,0.15957,0.52128\nfig|8.88889,6.66667|5.80222,4.38667|0.10000,0.80000,0.20000,0.90000|1.00000,2.00000,3.00000,4.00000|0.10000,0.20000,0.30000,0.40000|-0.19778,0.38667|0.34470,0.31061,0.22796,0.31611\nplt|8.88889,6.66667|5.80222,4.38667|0.10000,0.80000,0.20000,0.90000|1.00000,2.00000,3.00000,4.00000|0.10000,0.20000,0.30000,0.40000|2.90111,3.07067|0.20000,0.70000,0.10000,0.80000\nfirst plot|8.88889,6.66667|5.80222,4.38667|0.10000,0.80000,0.20000,0.90000|1.00000,2.00000,3.00000,4.00000|0.10000,0.20000,0.30000,0.40000|2.90111,3.07067|0.20000,0.70000,0.10000,0.80000\npostplot mai|8.88889,6.66667|5.80222,4.38667|0.10000,0.80000,0.20000,0.90000|0.50000,0.60000,0.70000,0.80000|0.10000,0.20000,0.30000,0.40000|4.40222,3.18667|0.10341,0.86212,0.11398,0.84043\npostplot omi|8.88889,6.66667|5.73222,4.24667|0.10000,0.80000,0.20000,0.90000|0.50000,0.60000,0.70000,0.80000|0.25000,0.30000,0.35000,0.40000|4.33222,3.04667|0.10467,0.86044,0.11774,0.83516\nsecond plot|8.88889,6.66667|5.73222,4.24667|0.10000,0.80000,0.20000,0.90000|0.50000,0.60000,0.70000,0.80000|0.25000,0.30000,0.35000,0.40000|4.33222,3.04667|0.10467,0.86044,0.11774,0.83516\nmfrow1|8.88889,6.66667|4.09444,3.03333|0.00000,0.50000,0.50000,1.00000|0.50000,0.60000,0.70000,0.80000|0.25000,0.30000,0.35000,0.40000|2.69444,1.83333|0.14654,0.80461,0.16484,0.76923\nmfrow postplot mai|8.88889,6.66667|4.09444,3.03333|0.00000,0.50000,0.50000,1.00000|0.40000,0.50000,0.60000,0.70000|0.25000,0.30000,0.35000,0.40000|2.89444,2.03333|0.12212,0.82904,0.13187,0.80220\nmfrow2|8.88889,6.66667|4.09444,3.03333|0.50000,1.00000,0.50000,1.00000|0.40000,0.50000,0.60000,0.70000|0.25000,0.30000,0.35000,0.40000|2.89444,2.03333|0.12212,0.82904,0.13187,0.80220\n";
    assert_eq!(session.eval(script).stdout, expected, "physical coupling");
}

#[test]
fn graphics_near_i32_max_values_are_safe() {
    // GNU's overflow-hardened behavior exactly as the oracle pins:
    // huge-but-valid grids step without overflow, and out-of-range
    // mfrow rejects atomically with the exact error text.
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"
par(mfrow=c(46340,46340)); par(mfg=c(46340,46340))
cat("large|", paste(par("mfg"), collapse=","), "\n", sep="")
par(mfrow=c(1,2147483647))
cat("page|", par("page"), "|mfg|", paste(par("mfg"), collapse=","), "\n", sep="")
par(mfg=c(1,2147483647))
cat("max-mfg|", paste(par("mfg"), collapse=","), "|page|", par("page"), "\n", sep="")
"#;
    let expected = "large|46340,46340,46340,46340\npage|TRUE|mfg|1,2147483647,1,2147483647\nmax-mfg|1,2147483647,1,2147483647|page|TRUE\n";
    assert_eq!(session.eval(script).stdout, expected, "large values");

    let mut session = PureSession::try_new().expect("initialize session");
    let wrap_script = r#"
par(mfrow=c(46340,46340)); par(mar=rep(0,4))
cat("start|", paste(par("mfg"), collapse=","), "\n", sep="")
plot.new(); cat("plot1|", paste(par("mfg"), collapse=","), "\n", sep="")
plot.new(); cat("plot2|", paste(par("mfg"), collapse=","), "\n", sep="")
tryCatch(par(mfrow=c(50000,50000)), error=function(e)
  cat("overflow-error|", conditionMessage(e), "\n", sep=""))
cat("after|", paste(par("mfg"), collapse=","), "|",
    paste(par("mfrow"), collapse=","), "\n", sep="")
"#;
    let wrap_expected = "start|46340,46340,46340,46340\nplot1|1,1,46340,46340\nplot2|1,2,46340,46340\noverflow-error|invalid value specified for graphical parameter \"mfrow\"\nafter|1,2,46340,46340|46340,46340\n";
    assert_eq!(
        session.eval(wrap_script).stdout,
        wrap_expected,
        "wrap safety"
    );
}

#[test]
fn graphics_scene_clear_follows_gnu_page_semantics() {
    use r_graphics_engine::{Color, DrawOperation};
    let mut session = PureSession::try_new().expect("initialize session");
    let clear_count = |session: &PureSession| session.session.heap.graphics.page_count() as usize;
    // First plot.new on a fresh device clears exactly once, white.
    session.eval("plot.new()");
    let ops = session.session.heap.graphics.scene().operations();
    assert_eq!(
        ops.len(),
        2,
        "fresh scene holds the clear and the frame clip"
    );
    assert_eq!(ops[0], DrawOperation::Clear(Color::WHITE));
    assert!(
        matches!(ops[1], DrawOperation::Clip(Some(_))),
        "GClip installs the plot region on every new frame"
    );
    assert_eq!(clear_count(&session), 1);
    // Setting mfrow resets the grid — the next plot begins a fresh
    // page exactly as GNU (grid geometry cannot change mid-page).
    session.eval("par(mfrow=c(2,2)); plot.new()");
    assert_eq!(clear_count(&session), 2, "fresh grid starts a new page");
    // Mid-grid advancing does not clear again — cell 2 of 4.
    session.eval("plot.new()");
    assert_eq!(clear_count(&session), 2, "mid-grid step keeps the page");
    // The reuse path — par(new=TRUE) — never clears or advances.
    session.eval("par(new=TRUE); plot.new()");
    assert_eq!(clear_count(&session), 2, "new=TRUE reuses the frame");
    // Cells 3 and 4 fill quietly; the wrap to cell 1 clears again.
    session.eval("par(new=FALSE); plot.new(); plot.new()");
    assert_eq!(clear_count(&session), 2, "filling cells keeps the page");
    session.eval("plot.new()");
    assert_eq!(
        clear_count(&session),
        3,
        "wrapping to cell 1 begins a new page"
    );
}

#[test]
fn graphics_lines_emit_scene_paths() {
    use r_graphics_engine::{DrawOperation, PathCommand};
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); lines(c(0,1), c(0,1))");
    let ops = session.session.heap.graphics.scene().operations();
    let paths: Vec<_> = ops
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(paths.len(), 1, "one polyline emitted");
    let commands = &paths[0].commands;
    assert_eq!(commands.len(), 2, "two endpoints");
    assert!(matches!(commands[0], PathCommand::MoveTo(_, _)));
    assert!(matches!(commands[1], PathCommand::LineTo(_, _)));
    // The diagonal runs bottom-left to top-right in user space —
    // y flips into the y-down raster exactly once.
    if let (PathCommand::MoveTo(x0, y0), PathCommand::LineTo(x1, y1)) =
        (commands[0].clone(), commands[1].clone())
    {
        assert!(x0 < x1, "user x increases left to right");
        assert!(y0 > y1, "user y increases bottom to top — raster flips");
    }
    // NA breaks the line exactly as GNU's segment splitting.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); lines(c(0,.5,NA,1), c(0,.5,NA,1))");
    let ops = session.session.heap.graphics.scene().operations();
    let moves = ops
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .flat_map(|path| path.commands.iter())
        .filter(|cmd| matches!(cmd, PathCommand::MoveTo(_, _)))
        .count();
    assert_eq!(moves, 2, "the NA split yields two subpaths");
}

#[test]
fn graphics_user_conversion_hits_plot_corners_exactly() {
    use r_graphics_engine::{DrawOperation, PathCommand};
    let mut session = PureSession::try_new().expect("initialize session");
    session.session.heap.graphics.set_device_size(640.0, 480.0);
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); lines(c(0,1), c(0,1))");
    let g = &session.session.heap.graphics;
    let plot = g.layout.regions().plot;
    let ops = g.scene().operations();
    let path = ops
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .next()
        .expect("one path");
    // GNU's xaxs="r" default extends usr by 4% per side, so (0,1) becomes
    // (-0.04, 1.04): user x=0 lands at fraction 1/27 across the plot
    // width and user x=1 at 26/27 exactly as GNU positions them.
    let width = plot[2] - plot[0];
    let height = plot[3] - plot[1];
    match (path.commands[0].clone(), path.commands[1].clone()) {
        (PathCommand::MoveTo(x0, y0), PathCommand::LineTo(x1, y1)) => {
            assert!(
                (f64::from(x0) - (plot[0] + width / 27.0)).abs() < 1e-3,
                "x0 at 1/27: {x0} vs {}",
                plot[0] + width / 27.0
            );
            assert!(
                (f64::from(y0) - (plot[3] - height / 27.0)).abs() < 1e-3,
                "y0 at 1/27"
            );
            assert!(
                (f64::from(x1) - (plot[0] + width * 26.0 / 27.0)).abs() < 1e-3,
                "x1 at 26/27"
            );
            assert!(
                (f64::from(y1) - (plot[3] - height * 26.0 / 27.0)).abs() < 1e-3,
                "y1 at 26/27"
            );
        }
        other => panic!("unexpected commands: {other:?}"),
    }
}

#[test]
fn graphics_rect_emit_fills_and_recycles() {
    use r_graphics_engine::{DrawOperation, PathCommand};
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); rect(0.1, 0.1, 0.5, 0.9)");
    let ops = session.session.heap.graphics.scene().operations();
    let quads: Vec<_> = ops
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(quads.len(), 1, "one rect emitted");
    assert!(matches!(quads[0].commands.last(), Some(PathCommand::Close)));
    // Recycling: scalar left/bottom against vector right/top yields
    // the vector length exactly as GNU's lockstep recycling.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); rect(0, 0, c(.3,.6,.9), 1)");
    let count = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter(|op| matches!(op, DrawOperation::Path(_)))
        .count();
    assert_eq!(count, 3, "recycled to three quads");
}

#[test]
fn graphics_rect_honors_named_color_arguments() {
    use r_graphics_engine::{Color, DrawOperation};
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); rect(0.1, 0.1, 0.5, 0.5, col=\"red\", border=\"blue\")");
    let ops = session.session.heap.graphics.scene().operations();
    let path = ops
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .next()
        .expect("one rect");
    assert_eq!(path.fill, Color::RED, "named col fills");
    assert_eq!(path.stroke.color, Color::BLUE, "named border strokes");
    // Palette indices resolve 1-based exactly as col2rgb.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); rect(0.1, 0.1, 0.5, 0.5, col=2)");
    let path = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .next()
        .expect("one rect");
    // The R 4.x default palette exactly as the oracle pins it —
    // index 2 is #DF536B, not the pre-4.0 pure red.
    assert_eq!(
        path.fill,
        Color {
            r: 0xDF,
            g: 0x53,
            b: 0x6B,
            a: 255
        },
        "palette index 2 is the R 4.x #DF536B"
    );
}

#[test]
fn graphics_points_emit_symbols() {
    use r_graphics_engine::{DrawOperation, PathCommand};
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); points(c(.2,.8), c(.5,.5))");
    let count = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter(|op| matches!(op, DrawOperation::Path(_)))
        .count();
    assert_eq!(count, 2, "two point symbols");
    // filled circle: pch 16 fills exactly as GNU's solid bullet.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); points(0.5, 0.5, pch=16, col=\"red\")");
    let path = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .next()
        .expect("one symbol");
    assert_eq!(path.fill.a, 255, "filled symbol carries opaque color");
    assert_eq!(path.fill.r, 255, "red channel");
    // plus: pch 3 strokes two lines through the center
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); points(0.5, 0.5, pch=3)");
    let path = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .next()
        .expect("one symbol");
    let moves = path
        .commands
        .iter()
        .filter(|c| matches!(c, PathCommand::MoveTo(_, _)))
        .count();
    assert_eq!(moves, 2, "plus is two strokes");
}

#[test]
fn scene_snapshot_roundtrips_through_the_engine_codec() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_device_size(640.0, 480.0);
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); lines(c(0,1), c(0,1))");
    let bytes = session.scene_snapshot();
    assert!(!bytes.is_empty(), "snapshot encodes");
    let scene = r_graphics_engine::Scene::decode(&bytes).expect("decodes");
    assert_eq!(scene.dimensions(), (640, 480), "device geometry carried");
    assert!(scene.operations().len() >= 2, "clear plus the polyline");
    assert_eq!(session.page_count(), 1, "one page begun");
}

#[test]
fn graphics_text_emit_labels() {
    use r_graphics_engine::{DrawOperation, TextAnchor};
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); text(0.5, 0.5, \"hello\")");
    let ops = session.session.heap.graphics.scene().operations();
    let texts: Vec<_> = ops
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Text { text, params, .. } => Some((text, params)),
            _ => None,
        })
        .collect();
    assert_eq!(texts.len(), 1, "one label");
    assert_eq!(texts[0].0, "hello");
    assert_eq!(
        texts[0].1.text_anchor,
        TextAnchor::Adjust(0.5),
        "adj 0.5 carries the continuous adjustment"
    );
    assert!(
        (texts[0].1.font_size - 12.0).abs() < 1e-3,
        "12pt base at cex 1"
    );
    // labels recycle against coordinates exactly as GNU.
    let mut session = PureSession::try_new().expect("initialize session");
    session
        .eval("plot.new(); plot.window(c(0,1), c(0,1)); text(c(.2,.8), c(.5,.5), c(\"a\",\"b\"))");
    let count = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter(|op| matches!(op, DrawOperation::Text { .. }))
        .count();
    assert_eq!(count, 2, "two labels at two positions");
}

#[test]
fn pretty_matches_gnu_tick_sequences() {
    let mut session = PureSession::try_new().expect("initialize session");
    let out = session.eval(
        r#"
cat(paste(pretty(1:100), collapse=","), "\n", sep="")
cat(paste(pretty(c(0,1)), collapse=","), "\n", sep="")
cat(paste(pretty(1:10), collapse=","), "\n", sep="")
cat(paste(pretty(c(-3,3), n=4), collapse=","), "\n", sep="")
cat(length(pretty(numeric(0))), "\n", sep="")
"#,
    );
    assert_eq!(
        out.stdout, "0,20,40,60,80,100\n0,0.2,0.4,0.6,0.8,1\n0,2,4,6,8,10\n-4,-2,0,2,4\n0\n",
        "GNU canonical tick sequences"
    );
}

#[test]
fn pretty_date_and_difftime_units_match_the_gnu_oracle() {
    let mut session = PureSession::try_new().expect("initialize session");
    let out = session.eval(
        r#"
x <- as.Date("2008-04-22 09:45") + 0:5
px <- pretty(x, n = 5)
cat(paste(format(px),collapse=","),'|',attr(px,'format'),'|',paste(attr(px,'labels'),collapse=','),'
',sep='')
st <- as.POSIXct('2008-04-22 09:45:00', tz='UTC'); en <- as.POSIXct('2008-04-22 09:55:00', tz='UTC')
sq <- seq(st, en, by='2 mins', length.out=NULL)
cat(length(sq),'|',format(sq[1]),'|',format(sq[length(sq)]),'
',sep='')
d <- diff(c(st,en))
cat(attr(d,'units'),'|',as.numeric(d),'|',as.numeric(d,units='secs'),'|',as.numeric(d,units='hours'),'
',sep='')
"#,
    );
    assert_eq!(
        out.stdout,
        "2008-04-22,2008-04-23,2008-04-24,2008-04-25,2008-04-26,2008-04-27|%b %d|Apr 22,Apr 23,Apr 24,Apr 25,Apr 26,Apr 27
6|2008-04-22 09:45:00|2008-04-22 09:55:00
mins|10|600|0.1666667
",
        "GNU pretty.Date, positional seq length hole, and difftime units oracle"
    );
}

#[test]
fn cut_datetime_and_calendar_sequences_match_the_gnu_oracle() {
    let mut session = PureSession::try_new().expect("initialize session");
    let out = session.eval(
        r#"
x <- seq(as.POSIXct("2000-01-01"), by = "days", length = 20)
c1 <- cut(x, breaks = 3); c2 <- cut(as.POSIXlt(x), breaks = 3); c3 <- cut(as.Date(x), breaks = 3)
cat('driver|',nlevels(c1),'|',nlevels(c2),'|',nlevels(c3),'|',identical(c1,c2),'|',paste(levels(c1),collapse=','),'|',paste(levels(c3),collapse=','),'\n',sep='')
w <- seq(as.POSIXct('2000-01-01 00:37:20',tz='UTC'), by='days', length.out=20)
showfac <- function(tag,z) cat(tag,'|',paste(as.integer(z),collapse=','),'|',paste(levels(z),collapse=','),'\n',sep='')
showfac('ct-week-mon',cut(w,'weeks'))
showfac('ct-week-sun',cut(w,'weeks',start.on.monday=FALSE))
showfac('date-week-mon',cut(as.Date(w),'weeks'))
showfac('date-week-sun',cut(as.Date(w),'weeks',start.on.monday=FALSE))
y <- seq(as.POSIXct('1999-11-15 03:04:05',tz='UTC'), by='20 days', length.out=30)
showfac('ct-3months',cut(y,'3 months'))
showfac('ct-quarters',cut(y,'quarters'))
showfac('ct-2years',cut(y,'2 years'))
showfac('date-3months',cut(as.Date(y),'3 months'))
showfac('ct-vector',cut(w,as.POSIXct(c('2000-01-01','2000-01-10','2000-01-21'),tz='UTC')))
showfac('ct-bound-right-inc',cut(as.POSIXct(c('2000-01-01','2000-01-02','2000-01-03'),tz='UTC'),as.POSIXct(c('2000-01-01','2000-01-02','2000-01-03'),tz='UTC'),right=TRUE,include.lowest=TRUE))
lt <- as.POSIXlt(seq(as.POSIXct('2000-01-01',tz='UTC'),by='days',length.out=4))
lt$hour <- c(5L,6L)
cat('lt-recycle|',paste(format(as.POSIXct(lt),tz='UTC'),collapse=','),'\n',sep='')
z <- as.POSIXlt(as.POSIXct('2000-01-01',tz='UTC')); z$mday <- -4L
cat('lt-normalize|',format(as.POSIXct(z),tz='UTC'),'\n',sep='')
st <- as.POSIXct('2000-01-31 10:20:30',tz='UTC')
sq <- seq(st,by='months',length.out=4)
cat('seq-month|',paste(format(sq,tz='UTC'),collapse=','),'\n',sep='')
pp <- pretty(as.Date(c('2008-01-15','2012-05-15')))
cat('pretty-years|',paste(format(pp),collapse=','),'|',attr(pp,'format'),'|',paste(attr(pp,'labels'),collapse=','),'\n',sep='')
pp <- pretty(as.POSIXct(c('2008-01-01 09:45:00','2010-04-22 11:55:00'),tz='UTC'))
cat('pretty-posix|',paste(format(pp,tz='UTC'),collapse=','),'|',attr(pp,'format'),'|',paste(attr(pp,'labels'),collapse=','),'\n',sep='')
ny <- seq(as.POSIXct('2020-03-06 12:30:00',tz='America/New_York'),by='12 hours',length.out=16)
showfac('ny-DSTdays',cut(ny,'DSTdays'))
showfac('ny-days',cut(ny,'days'))
"#,
    );
    assert_eq!(
        out.stdout,
        r#"driver|3|3|3|TRUE|2000-01-01,2000-01-08,2000-01-14|2000-01-01,2000-01-08,2000-01-14
ct-week-mon|1,1,2,2,2,2,2,2,2,3,3,3,3,3,3,3,4,4,4,4|1999-12-27,2000-01-03,2000-01-10,2000-01-17
ct-week-sun|1,2,2,2,2,2,2,2,3,3,3,3,3,3,3,4,4,4,4,4|1999-12-26,2000-01-02,2000-01-09,2000-01-16
date-week-mon|1,1,2,2,2,2,2,2,2,3,3,3,3,3,3,3,4,4,4,4|1999-12-27,2000-01-03,2000-01-10,2000-01-17
date-week-sun|1,2,2,2,2,2,2,2,3,3,3,3,3,3,3,4,4,4,4,4|1999-12-26,2000-01-02,2000-01-09,2000-01-16
ct-3months|1,1,1,1,2,2,2,2,2,3,3,3,3,4,4,4,4,4,5,5,5,5,5,6,6,6,6,7,7,7|1999-11-01,2000-02-01,2000-05-01,2000-08-01,2000-11-01,2001-02-01,2001-05-01
ct-quarters|1,1,1,2,2,2,2,3,3,3,3,3,4,4,4,4,4,5,5,5,5,6,6,6,6,6,7,7,7,7|1999-10-01,2000-01-01,2000-04-01,2000-07-01,2000-10-01,2001-01-01,2001-04-01
ct-2years|1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,2,2,2,2,2,2,2,2,2|1999-01-01,2001-01-01
date-3months|1,1,1,1,2,2,2,2,2,3,3,3,3,4,4,4,4,4,5,5,5,5,5,6,6,6,6,7,7,7|1999-11-01,2000-02-01,2000-05-01,2000-08-01,2000-11-01,2001-02-01,2001-05-01
ct-vector|1,1,1,1,1,1,1,1,1,2,2,2,2,2,2,2,2,2,2,2|2000-01-01,2000-01-10
ct-bound-right-inc|1,1,2|2000-01-01,2000-01-02
lt-recycle|2000-01-01 05:00:00,2000-01-02 06:00:00,2000-01-03 05:00:00,2000-01-04 06:00:00
lt-normalize|1999-12-27
seq-month|2000-01-31 10:20:30,2000-03-02 10:20:30,2000-03-31 10:20:30,2000-05-01 10:20:30
pretty-years|2008-01-01,2009-01-01,2010-01-01,2011-01-01,2012-01-01,2013-01-01|%Y|2008,2009,2010,2011,2012,2013
pretty-posix|2008-01-01,2008-07-01,2009-01-01,2009-07-01,2010-01-01,2010-07-01|%Y-%m|2008-01,2008-07,2009-01,2009-07,2010-01,2010-07
ny-DSTdays|1,2,2,3,3,4,4,5,5,6,6,7,7,8,8,9|2020-03-06,2020-03-07,2020-03-08,2020-03-09,2020-03-10,2020-03-11,2020-03-12,2020-03-13,2020-03-14
ny-days|1,2,2,3,3,4,4,5,5,6,6,7,7,8,8,9|2020-03-06,2020-03-07,2020-03-08,2020-03-09 01:00:00,2020-03-10 01:00:00,2020-03-11 01:00:00,2020-03-12 01:00:00,2020-03-13 01:00:00,2020-03-14 01:00:00
"#,
        "GNU cut.POSIXt/cut.Date, POSIXlt normalization, seqDtime missing-end, and DST oracle"
    );
}

#[test]
fn grconvert_matches_the_margin_oracle() {
    // GNU's exact capture: 160x120 raster, one-line margins, exact
    // axis styles — user corners hit the margin edges in device
    // units exactly as the pinned output.
    let mut session = PureSession::try_new().expect("initialize session");
    session.session.heap.graphics.set_device_size(160.0, 120.0);
    let out = session.eval(
        r#"
par(mar=rep(1,4), xaxs="i", yaxs="i")
plot.new(); plot.window(c(0,1), c(0,1))
cat(grconvertX(0:1, "user", "device"), grconvertY(0:1, "user", "device"), "\n")
"#,
    );
    assert_eq!(out.stdout, "14.4 145.6 14.4 105.6 \n", "margin oracle");
}

#[test]
fn graphics_axis_emit_line_ticks_and_labels() {
    use r_graphics_engine::{DrawOperation, PathCommand};
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); axis(1)");
    let ops = session.session.heap.graphics.scene().operations();
    let paths: Vec<_> = ops
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .collect();
    // Axis and tick strokes have independently configurable color and width.
    let moves: Vec<_> = paths
        .iter()
        .map(|path| {
            path.commands
                .iter()
                .filter(|c| matches!(c, PathCommand::MoveTo(_, _)))
                .count()
        })
        .collect();
    assert_eq!(moves, [1, 6], "one baseline and six ticks");
    let labels = ops
        .iter()
        .filter(|op| matches!(op, DrawOperation::Text { .. }))
        .count();
    assert_eq!(labels, 6, "six tick labels");
    // Explicit at= positions win exactly as GAxis.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); axis(2, at=c(0.25, 0.75))");
    let labels: Vec<String> = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(labels, vec!["0.25", "0.75"], "explicit ticks labeled");
}

#[test]
fn graphics_margin_text_is_visible_and_restores_data_clip() {
    use r_graphics_engine::DrawOperation;
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot(1:3, main='LOESS μ'); mtext('note', side=3); lines(1:3)");
    let graphics = &session.session.heap.graphics;
    let regions = graphics.layout.regions();
    let mut clip = None;
    let mut labels = Vec::new();
    for op in graphics.scene().operations() {
        match op {
            DrawOperation::Clip(rect) => clip = *rect,
            DrawOperation::Text { text, .. } => {
                assert_eq!(clip, Some(regions.figure.map(|v| v as f32)), "{text}");
                labels.push(text.as_str());
            }
            _ => {}
        }
    }
    assert!(labels.contains(&"LOESS μ") && labels.contains(&"note"));
    assert_eq!(clip, Some(regions.plot.map(|v| v as f32)));
}

#[test]
fn graphics_plot_composes_the_full_frame() {
    use r_graphics_engine::DrawOperation;
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot(c(1,2,3), c(2,4,3))");
    let ops = session.session.heap.graphics.scene().operations();
    // The composition emits: the clear, point symbols, two axis
    // paths with their labels, and the box frame.
    let paths = ops
        .iter()
        .filter(|op| matches!(op, DrawOperation::Path(_)))
        .count();
    let texts = ops
        .iter()
        .filter(|op| matches!(op, DrawOperation::Text { .. }))
        .count();
    assert!(paths >= 6, "points + axes + box emit paths: {paths}");
    assert!(texts >= 8, "axis labels emit text: {texts}");
    // plot(x) alone plots against the index exactly as xy.coords.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot(c(5,3,4))");
    let count = session.session.heap.graphics.scene().operations().len();
    assert!(count > 5, "single-vector plot composes");
    // usr after plot reflects the data range with extension.
    let out = session.eval("paste(round(par(\"usr\"), 2), collapse=\",\")");
    assert!(!out.stdout.is_empty(), "usr reads back");
}

#[test]
fn graphics_segments_abline_polygon_emit_paths() {
    use r_graphics_engine::{DrawOperation, PathCommand};
    // segments recycle endpoints and split nothing without NA.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval(
        "plot.new(); plot.window(c(0,1), c(0,1)); segments(0.1, 0.1, c(0.9, 0.8), c(0.9, 0.2))",
    );
    let paths = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter(|op| matches!(op, DrawOperation::Path(_)))
        .count();
    assert_eq!(paths, 2, "recycled endpoints emit two segments");
    // abline h/v span the window exactly.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); abline(h=0.5, v=0.5)");
    let spans: Vec<&r_graphics_engine::Path> = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(spans.len(), 2, "h and v each emit one line");
    // polygon closes its path.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval(
            "plot.new(); plot.window(c(0,1), c(0,1)); polygon(c(0.2, 0.8, 0.5), c(0.2, 0.2, 0.8), col='red')",
        );
    let closed = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .any(|path| {
            path.commands
                .iter()
                .any(|c| matches!(c, PathCommand::Close))
        });
    assert!(closed, "polygon closes its path");
}

#[test]
fn graphics_lwd_lty_cascade_into_strokes() {
    use r_graphics_engine::DrawOperation;
    // par(lwd) scales stroke width exactly.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); par(lwd=3); lines(c(0,1), c(0,1))");
    let width = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path.stroke.width),
            _ => None,
        })
        .next_back()
        .unwrap();
    assert_eq!(width, 3.0, "lwd scales the stroke width");
    // par(lty='dashed') produces the 4,4 dash in width units.
    let mut session = PureSession::try_new().expect("initialize session");
    session
        .eval("plot.new(); plot.window(c(0,1), c(0,1)); par(lty='dashed'); lines(c(0,1), c(0,1))");
    let dashed = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => path.stroke.dash_pattern.clone(),
            _ => None,
        })
        .next_back()
        .expect("dashed stroke carries a dash pattern");
    assert_eq!(dashed.intervals, vec![4.0, 4.0], "GNU dashed intervals");
    // solid is the default — no dash pattern.
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("plot.new(); plot.window(c(0,1), c(0,1)); lines(c(0,1), c(0,1))");
    let solid = session
        .session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path.stroke.dash_pattern.is_none()),
            _ => None,
        })
        .all(|none| none);
    assert!(solid, "default strokes carry no dash pattern");
}

#[test]
fn data_loads_datasets_into_the_calling_environment() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval("data(iris)");
    // GNU returns the loaded names invisibly — nothing prints, the
    // binding lands in the calling frame exactly as data() promises.
    assert_eq!(result.stdout, "", "stdout: {:?}", result.stdout);
    let shape = session.eval("dim(iris)");
    assert!(
        matches!(&shape.typed, RValue::IntegerVector(v) if v == &vec![Some(150), Some(5)]),
        "dim: {:?}",
        shape.typed
    );
    // Bare-symbol and character forms name datasets alike exactly as
    // GNU's list capture. Missing datasets warn and return the name invisibly.
    session.eval("data(\"AirPassengers\")");
    let ts = session.eval("length(AirPassengers)");
    assert!(
        matches!(
            &ts.typed,
            RValue::Integer(Some(144)) | RValue::Real(Some(144.0))
        ),
        "length: {:?}",
        ts.typed
    );
    session
        .eval_output("options(useFancyQuotes=FALSE)")
        .unwrap();
    let missing = session.eval("data(no_such_dataset)");
    assert_eq!(
        missing.typed,
        RValue::StringVector(vec![Some("no_such_dataset".into())])
    );
    assert_eq!(missing.stdout_bytes, b"");
    assert!(
        missing
            .stderr
            .contains("data set 'no_such_dataset' not found"),
        "{:?}",
        missing.stderr
    );
    assert_eq!(
        session
            .eval_output("exists('no_such_dataset', inherits=FALSE)")
            .unwrap(),
        "[1] FALSE\n"
    );
}

#[test]
fn save_load_closure_roundtrips_environment_identity() {
    let mut session = PureSession::try_new().expect("initialize session");
    for step in [
        "fun <- function(x, y = 2L) x + y",
        "f <- tempfile()",
        "save(fun, file = f)",
        "rm(fun)",
        "load(f, envir = .GlobalEnv)",
    ] {
        session.eval(step);
    }
    // The closure environment crosses as the T_GLOBALENV pseudo-
    // reference exactly as GNU — the call resolves base primitives
    // through the session chain, the whole point of the mapping.
    let result = session.eval("fun(3L)");
    assert!(
        matches!(
            result.typed,
            RValue::Integer(Some(5)) | RValue::Real(Some(5.0))
        ),
        "typed: {:?}",
        result.typed
    );
    let fun_sym = session.session.interner.intern_symbol("fun");
    let genv = session.session.global_env;
    let binding = crate::value::env::lookup_in_frame(&session.session.heap, genv, fun_sym)
        .expect("fun binding");
    match session.session.heap.object(binding.value) {
        Some(crate::value::object::RObject::Closure { env, .. }) => {
            assert_eq!(*env, genv, "closure env must be the session globalenv");
        }
        other => panic!("fun is not a closure: {other:?}"),
    }
}

#[test]
fn file_path_with_an_empty_component_returns_character_zero() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"stopifnot(identical(file.path(character(0), "x"), character()),
                            identical(file.path("x", NULL), character()))"#;
    assert_eq!(session.eval_output(script).unwrap(), "");
}

#[test]
fn browser_files_roundtrip() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.import_file("/data/x.bin", &[1, 2, 3]);
    session.import_file("/data/y.bin", &[4, 5]);
    assert_eq!(
        session.export_file("/data/x.bin").expect("export"),
        vec![1, 2, 3]
    );
    assert_eq!(session.list_files(), vec!["/data/x.bin", "/data/y.bin"]);
    assert!(session.remove_file("/data/x.bin"));
    assert!(!session.remove_file("/data/x.bin"));
    assert_eq!(session.list_files(), vec!["/data/y.bin"]);
}

/// The host file-management contract enumerates only the embedder's own
/// files — never the runtime's provisioned R_HOME/baked-library resources
/// — while R-level directory listing still reconstructs the union exactly
/// as reads hit those paths through the session filesystem. Enabling the
/// browser filesystem re-keys the store, so this exercises provenance
/// across the normalization exactly as the wasm host consumes it.
#[test]
fn browser_enabled_list_files_excludes_runtime_resources_but_r_sees_them() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session.import_file("data/x.bin", &[1, 2, 3]);
    assert_eq!(
        session.list_files(),
        vec!["data/x.bin"],
        "host listing must not leak the runtime's provisioned resources"
    );
    // The R-level union: reads hit /rport/R/doc/COPYING through the session
    // filesystem, so list.files reconstructs the entry exactly as round-24
    // pinned — browser mode on or off.
    let union = session
        .eval_output("cat(paste(list.files(R.home('doc')), collapse=','), '\\n')")
        .expect("R-level list.files over R.home");
    assert_eq!(union, "COPYING \n");
    // Session writes are the embedder's files and appear in the host listing.
    session
        .eval_output("writeBin(as.raw(c(4, 5)), 'out.bin')")
        .expect("session write");
    assert_eq!(session.list_files(), vec!["data/x.bin", "out.bin"]);
    assert_eq!(session.export_file("out.bin").expect("export"), vec![4, 5]);
}

#[test]
#[cfg(feature = "renderplot-device")]
fn eval_interactive_renders_drawing_and_skips_arithmetic() {
    let mut session = PureSession::try_new().expect("initialize session");
    // Arithmetic produces output without pixels exactly as the
    // facade's no-drawing contract.
    let plain = session
        .eval_interactive("1 + 1", 200, 150)
        .expect("interactive");
    assert!(
        plain.output.contains('2'),
        "output missing: {}",
        plain.output
    );
    assert!(plain.png.is_none(), "arithmetic should not render");
    // A plot produces a real PNG — magic bytes and nonzero content.
    let drawn = session
        .eval_interactive("plot(c(1,2,3), c(1,4,9))", 200, 150)
        .expect("interactive plot");
    let png = drawn.png.expect("drawing should render");
    assert_eq!(&png[1..4], b"PNG", "not a png stream");
    assert!(png.len() > 400, "suspiciously small render: {}", png.len());
}

#[test]
#[cfg(feature = "renderplot-device")]
fn interactive_layers_use_xy_coords_across_commands() {
    let mut split = PureSession::try_new().expect("initialize session");
    let mut combined = PureSession::try_new().expect("initialize session");
    let first = split
        .eval_interactive("plot(1:2)", 240, 180)
        .unwrap()
        .png
        .unwrap();
    assert!(
        split
            .eval_interactive("2 + 2", 240, 180)
            .unwrap()
            .png
            .is_none()
    );
    let lines = split
        .eval_interactive("lines(2:1, col='red')", 240, 180)
        .unwrap()
        .png
        .unwrap();
    let explicit = combined
        .eval_interactive("plot(1:2); lines(1:2, 2:1, col='red')", 240, 180)
        .unwrap()
        .png
        .unwrap();
    assert!(first != lines, "the one-argument line must draw");
    assert!(
        lines == explicit,
        "split commands must retain the original plot"
    );

    let points = split
        .eval_interactive("points(list(x=2:1, y=1:2), col='blue', pch=3)", 240, 180)
        .unwrap()
        .png
        .unwrap();
    let explicit = combined
        .eval_interactive("points(2:1, 1:2, col='blue', pch=3)", 240, 180)
        .unwrap()
        .png
        .unwrap();
    assert!(points != lines && points == explicit);
    let empty_pch = split
        .eval_interactive("points(c(1.25,1.75), pch=integer(0))", 240, 180)
        .unwrap()
        .png
        .unwrap();
    let default_pch = combined
        .eval_interactive("points(c(1.25,1.75))", 240, 180)
        .unwrap()
        .png
        .unwrap();
    assert!(empty_pch == default_pch && empty_pch != points);

    for expr in [
        "lines(1:2, numeric(0))",
        "points(1:2, 1)",
        "plot(1:2, numeric(0))",
    ] {
        let error = split
            .eval_interactive(expr, 240, 180)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("'x' and 'y' lengths differ"),
            "{expr}: {error}"
        );
    }
}

#[test]
fn record_scene_captures_owned_operations_and_rejects_blank_evals() {
    let mut session = PureSession::try_new().expect("initialize session");
    let scene = session
        .record_scene("plot(c(1,2,3), c(1,4,9))", 200, 150)
        .expect("plot records a scene");
    assert!(
        !scene.operations().is_empty(),
        "a scatterplot must record drawing operations"
    );
    assert_eq!(scene.dimensions(), (200, 150));
    // Arithmetic draws nothing — the embedder learns that as an error
    // rather than receiving an empty scene it cannot distinguish.
    let err = session
        .record_scene("1 + 1", 200, 150)
        .expect_err("plot-less evaluation must not record");
    assert!(err.contains("drew no plot"), "{err}");
}

#[test]
#[cfg(feature = "renderplot-device")]
fn render_with_dimensions_yields_png_only_for_drawing() {
    let mut session = PureSession::try_new().expect("initialize session");
    let png = session
        .render_with_dimensions("plot(c(1,2,3), c(1,4,9))", 200, 150)
        .expect("drawing renders");
    assert_eq!(&png[1..4], b"PNG", "not a png stream");
    // A plot-less render still finishes — the facade's device
    // contract hands back the blank canvas because blank is what
    // the evaluation drew.
    let blank = session
        .render_with_dimensions("1 + 1", 200, 150)
        .expect("blank render still finishes");
    assert_eq!(&blank[1..4], b"PNG", "blank canvas is still a png stream");
    // Evaluation errors propagate rather than rendering.
    assert!(
        session
            .render_with_dimensions("stop('boom')", 200, 150)
            .is_err(),
        "evaluation errors must propagate"
    );
}

#[test]
#[cfg(feature = "renderplot-device")]
fn host_capture_records_raster_plots_and_replays_after_serialization() {
    let mut source = PureSession::try_new().expect("initialize session");
    source.enable_browser_files();
    source
        .render_with_dimensions(
            r#"par(mar=c(0, 0, 0, 0), xaxs="i", yaxs="i")
               plot.new()
               plot.window(c(0, 1), c(0, 1))
               dev.control(displaylist="enable")
               rasterImage(matrix(c("red", "blue"), 2, 1), 0, 0, 1, 1)
               saveRDS(recordPlot(), "recorded.rds")"#,
            96,
            96,
        )
        .expect("capture device records through the public R API");
    let recording = source.export_file("recorded.rds").expect("recording bytes");
    assert_eq!(
        source.eval_output("unname(dev.cur())").unwrap().trim(),
        "[1] 1"
    );

    let mut target = PureSession::try_new().expect("initialize session");
    target.enable_browser_files();
    target.import_file("recorded.rds", &recording);
    let replay = target
        .render_with_dimensions("replayPlot(readRDS('recorded.rds'))", 120, 120)
        .expect("fresh session replays the raster");
    assert_eq!(png_dimensions(&replay), (120, 120));
}

#[cfg(feature = "renderplot-device")]
fn png_dimensions(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[1..4], b"PNG", "not a png stream");
    (
        u32::from_be_bytes([png[16], png[17], png[18], png[19]]),
        u32::from_be_bytes([png[20], png[21], png[22], png[23]]),
    )
}

#[test]
#[cfg(feature = "renderplot-device")]
fn file_device_survives_host_render_at_own_geometry() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session
        .eval_output("png('leak.png'); plot(1:3)")
        .expect("open png device and draw");

    let host = session
        .render_with_dimensions("plot(4:6)", 320, 240)
        .expect("host render");
    assert_eq!(png_dimensions(&host), (320, 240));
    session.eval_output("dev.off()").expect("close file device");

    let file = session.export_file("leak.png").expect("file device output");
    assert_eq!(
        png_dimensions(&file),
        (480, 480),
        "host rendering must not rewrite the open file device's geometry"
    );
}

#[test]
#[cfg(feature = "renderplot-device")]
fn device_switch_mid_render_keeps_host_geometry() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();

    let host = session
        .render_with_dimensions("png('switch.png'); plot(1:3)", 320, 240)
        .expect("host render");
    assert_eq!(png_dimensions(&host), (320, 240));
    session
        .eval_output("dev.off()")
        .expect("close switched-to device");

    let file = session
        .export_file("switch.png")
        .expect("file device output");
    assert_eq!(png_dimensions(&file), (480, 480));
}

#[test]
#[cfg(feature = "renderplot-device")]
fn superseded_file_device_flushes_at_original_geometry() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session
        .eval_output("png('old.png'); plot(1:3)")
        .expect("open original png device and draw");

    session
        .render_with_dimensions("png('new.png'); plot(4:6)", 320, 240)
        .expect("host render that switches devices");

    let old = session
        .export_file("old.png")
        .expect("superseded device flushes during reconciliation");
    assert_eq!(png_dimensions(&old), (480, 480));
    assert!(
        session.export_file("new.png").is_err(),
        "the newer device is still open and must not flush early"
    );
    session
        .eval_output("dev.off()")
        .expect("close newer device");
    let new = session.export_file("new.png").expect("newer device output");
    assert_eq!(png_dimensions(&new), (480, 480));
}

#[test]
fn file_device_survives_record_scene_at_own_geometry() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session
        .eval_output("svg('record-leak.svg'); plot(1:3)")
        .expect("open svg device and draw");

    let scene = session
        .record_scene("plot(4:6)", 320, 240)
        .expect("host scene");
    assert_eq!(scene.dimensions(), (320, 240));
    session.eval_output("dev.off()").expect("close file device");

    let svg = String::from_utf8(
        session
            .export_file("record-leak.svg")
            .expect("file device output"),
    )
    .expect("svg is utf-8");
    assert!(
        svg.contains("width=\"504\" height=\"504\""),
        "file device geometry must survive scene recording: {svg}"
    );
}

#[test]
fn dev_off_inside_record_scene_returns_to_host_surface() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();

    let scene = session
        .record_scene(
            "svg('roundtrip.svg'); plot(1:3); dev.off(); plot(4:6)",
            320,
            240,
        )
        .expect("post-close plot returns to the host surface");

    assert_eq!(scene.dimensions(), (320, 240));
    assert!(
        scene.operations().len() > 1,
        "the post-close plot must be recorded on the host scene"
    );
    assert!(
        session.export_file("roundtrip.svg").is_ok(),
        "dev.off must still flush the switched-to file device"
    );
}

#[test]
fn close_flushes_pending_svg_device_output() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session
        .eval_output("svg('close.svg'); plot(1:3)")
        .expect("open svg device and draw");

    session.close();

    let svg = String::from_utf8(
        session
            .export_file("close.svg")
            .expect("session close flushes pending svg output"),
    )
    .expect("svg is utf-8");
    assert!(svg.contains("<svg"), "{svg}");
    assert!(svg.contains("</svg>"), "{svg}");
}

#[test]
fn close_flushes_pending_pdf_device_output() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session
        .eval_output("pdf('close.pdf'); plot(1:3)")
        .expect("open pdf device and draw");

    session.close();

    let pdf = session
        .export_file("close.pdf")
        .expect("session close flushes pending pdf output");
    assert!(pdf.starts_with(b"%PDF-"), "not a pdf stream: {pdf:?}");
}

#[test]
fn memory_budget_rejects_oversize_allocation_and_recovers() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_resource_limits(crate::host::values::RResourceLimits {
        max_eval_depth: 1000,
        max_execution_time_ms: 15000,
        max_alloc_bytes: 64 * 1024 * 1024,
        max_arena_nodes: 500_000,
    });
    // 800MB of doubles blows the 64MiB cap — the wasm resource
    // contract's exact probe.
    let err = session
        .eval_output("numeric(100000000)")
        .expect_err("oversize allocation must fail");
    assert!(
        err.contains("memory") || err.contains("alloc") || err.contains("budget"),
        "{err}"
    );
    // Recovery is the contract's other half — the unwound allocation
    // must not poison later evaluation.
    assert_eq!(
        session.eval_output("1 + 1").expect("session recovers"),
        "[1] 2\n"
    );
}

#[test]
fn browser_files_intercept_r_file_operations() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.import_file("data/x.csv", b"1,2\n3,4\n");
    session.enable_browser_files();
    // R code reads the virtual bytes through the connection channel —
    // no host file exists at this path on any host.
    let out = session
        .eval_output("readLines('data/x.csv')")
        .unwrap_or_else(|e| e);
    assert!(out.contains("1,2"), "virtual read failed: {out}");
    // Enabled mode never falls through to the host: a file that
    // exists on the host but not virtually is invisible exactly as
    // the browser contract requires. The probe file lives in the
    // test harness's own temp scratch.
    let probe = std::env::temp_dir().join("rport-fallthrough-probe.txt");
    std::fs::write(&probe, b"host-secret\n").expect("probe write");
    let probe_text = probe.to_string_lossy().replace('\'', "");
    let missing = session
        .eval_output(&format!("readLines('{probe_text}')"))
        .unwrap_or_else(|e| e);
    let _ = std::fs::remove_file(&probe);
    assert!(
        !missing.contains("host-secret"),
        "fallthrough leak — host file content visible: {missing}"
    );
}

#[test]
fn browser_files_connection_reads_stay_virtual() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.import_file("data/lines.txt", b"alpha\nbeta\n");
    session.enable_browser_files();
    // The connection-mediated path — file() plus readLines(con) —
    // is what read.fwf, read.csv and source() ride on; it must
    // consult the virtual store exactly as the direct path does.
    let out = session
        .eval_output(
            "con <- file('data/lines.txt', 'r'); lines <- readLines(con); close(con); print(lines)",
        )
        .unwrap_or_else(|e| e);
    assert!(
        out.contains("alpha"),
        "virtual connection read failed: {out}"
    );
    assert!(out.contains("beta"), "second line missing: {out}");
    // A missing virtual key errors exactly as a missing host file
    // would — no silent empty reads in enabled mode.
    let missing = session
        .eval_output("file('data/absent.txt', 'r')")
        .unwrap_or_else(|e| e);
    assert!(
        missing.contains("cannot open") || missing.to_lowercase().contains("error"),
        "missing virtual file should error: {missing}"
    );
}

#[test]
fn browser_files_writes_never_escape_enabled() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    // writeLines through a connection lands in the virtual store —
    // exportable host-side immediately, exactly as the browser needs.
    session
        .eval_output("con <- file('out.txt', 'w'); writeLines('hello', con); close(con)")
        .expect("writeLines through virtual connection");
    let exported = session.export_file("out.txt");
    assert_eq!(
        exported
            .as_deref()
            .ok()
            .map(|b| String::from_utf8_lossy(b).to_string()),
        Some("hello\n".to_string())
    );
}

#[test]
fn handle_lifecycle_matches_facade_contract() {
    let mut session = PureSession::try_new().expect("initialize session");
    // Snapshots compare against direct evaluation of the same
    // expression — representation details stay out of the contract.
    let reference = |session: &mut PureSession, expr: &str| session.eval(expr).typed;
    // define + read: the snapshot reflects the evaluated value.
    let handle = session.define_handle("c(1, 2, 3)").expect("define");
    let expected = reference(&mut session, "c(1, 2, 3)");
    assert_eq!(
        format!("{:?}", session.read_handle(&handle).expect("read")),
        format!("{expected:?}")
    );
    // set replaces the slot; the handle survives the write.
    session.set_handle(&handle, "42").expect("set");
    let expected = reference(&mut session, "42");
    assert_eq!(
        format!(
            "{:?}",
            session.read_handle(&handle).expect("read after set")
        ),
        format!("{expected:?}")
    );
    // update binds the current value to `.` in the private frame.
    session.update_handle(&handle, ". + 8").expect("update");
    let expected = reference(&mut session, "50");
    assert_eq!(
        format!(
            "{:?}",
            session.read_handle(&handle).expect("read after update")
        ),
        format!("{expected:?}")
    );
    // failed writes keep the previous value exactly as the facade.
    assert!(session.set_handle(&handle, "stop('boom')").is_err());
    assert_eq!(
        format!(
            "{:?}",
            session.read_handle(&handle).expect("read after error")
        ),
        format!("{expected:?}")
    );
    // removal invalidates every later access.
    session.remove_handle(&handle).expect("remove");
    assert!(session.read_handle(&handle).is_err());
    assert!(session.set_handle(&handle, "1").is_err());
    assert!(session.remove_handle(&handle).is_err());
}

#[test]
fn handle_rejects_foreign_session() {
    let mut first = PureSession::try_new().expect("initialize session");
    let mut second = PureSession::try_new().expect("initialize session");
    let handle = first.define_handle("1").expect("define");
    assert!(second.read_handle(&handle).is_err());
    assert!(second.remove_handle(&handle).is_err());
}

#[test]
fn retained_values_survive_allocation_pressure() {
    let mut session = PureSession::try_new().expect("initialize session");
    let handle = session.define_handle("'preserved'").expect("define");
    // Ordinary evaluation allocates and collects freely; the root
    // keeps the retained value live exactly as the facade's private
    // roots do.
    let _ = session.eval("for (i in 1:50) x <- paste0('pad', i)");
    let expected = session.eval("'preserved'").typed;
    assert_eq!(
        format!(
            "{:?}",
            session.read_handle(&handle).expect("read after pressure")
        ),
        format!("{expected:?}")
    );
}

#[test]
fn baked_package_inventory_reports_base_set() {
    let session = PureSession::try_new().expect("initialize session");
    // The inventory is the filesystem scan exactly as GNU's
    // installed.packages — baked runtime packages are not
    // filesystem-installed, so a scratch-pathed session scans empty…
    let installed = session.installed_packages();
    assert!(installed.is_empty(), "scan should be empty: {installed:?}");
    // …while package_info falls back to the baked metadata because
    // the runtime genuinely carries those packages.
    let stats = session.package_info("stats").expect("stats info");
    assert_eq!(stats.version, "4.7.0");
    assert_eq!(stats.title, "The R Stats Package");
    assert!(session.package_info("nonexistent").is_none());
}

#[test]
fn runtime_paths_configure_and_compute() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.configure_runtime_paths(crate::host::facade::RuntimePaths::new(
        "/data/app",
        "/data/cache",
        None::<String>,
    ));
    assert_eq!(session.user_library_dir(), "/data/app/R/library");
    assert_eq!(session.temp_dir(), "/data/cache/Rtmp");
    assert_eq!(
        session.library_paths(),
        vec!["/data/app/R/library".to_string()]
    );
}

#[test]
fn filesystem_package_loads_and_evaluates() {
    // The tiny-package shape exactly as the embedding contract pins:
    // a DESCRIPTION plus one R source, loaded through library() and
    // called from the global environment.
    let root = std::env::temp_dir().join(format!(
        "rport-pure-pkg-{}-{}",
        std::process::id(),
        web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let library = root.join("bundled");
    let r_dir = library.join("tiny").join("R");
    std::fs::create_dir_all(&r_dir).expect("package dirs");
    std::fs::write(
        library.join("tiny").join("DESCRIPTION"),
        "Package: tiny\nVersion: 0.0.1\nTitle: Tiny\n",
    )
    .expect("description");
    std::fs::write(r_dir.join("tiny.R"), "tiny_value <- function() 42L\n").expect("source");

    std::fs::create_dir_all(library.join("tiny/data")).unwrap();
    std::fs::write(library.join("tiny/data/tiny_data.R"), "tiny_data <- 55L\n").unwrap();
    let mut session = PureSession::try_new().expect("initialize session");
    session.configure_android_runtime(&crate::host::facade::AndroidRuntimePaths::new(
        root.join("files").to_string_lossy().into_owned(),
        root.join("cache").to_string_lossy().into_owned(),
        Some(library.to_string_lossy().into_owned()),
    ));
    assert!(session.package_available("tiny"), "scan should find tiny");
    assert!(
        session
            .package_path("tiny")
            .expect("path")
            .ends_with("tiny")
    );
    session.load_package("tiny").expect("library should load");
    assert_eq!(session.eval_output("tiny_value()").unwrap(), "[1] 42\n");
    let listing = session
        .eval_output(
            "class(data(package='tiny'))
         unname(data(package='tiny')$results[,'Item'])
         data('tiny_data',package='tiny')
         tiny_data",
        )
        .unwrap();
    assert_eq!(listing, "[1] \"packageIQR\"\n[1] \"tiny_data\"\n[1] 55\n");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn parallel_sessions_keep_package_data_dispatch_and_output_isolated() {
    fn exercise(value: i32) {
        let mut session = PureSession::try_new().expect("initialize session");
        session.enable_browser_files();
        session.import_file(
            "lib/tiny/DESCRIPTION",
            b"Package: tiny\nVersion: 0.0.1\nTitle: Tiny\n",
        );
        session.import_file(
            "lib/tiny/NAMESPACE",
            b"export(tiny_generic)\nS3method(tiny_generic,tinything)\n",
        );
        let code = format!(
            "tiny_generic <- function(x) UseMethod('tiny_generic')\n\
             tiny_generic.tinything <- function(x) {value}L\n"
        );
        session.import_file("lib/tiny/R/tiny.R", code.as_bytes());
        let data = format!("tiny_data <- {value}L\nextra <- tiny_data + 1L\n");
        session.import_file("lib/tiny/data/tiny_data.R", data.as_bytes());
        session.eval_output(".libPaths('lib')").unwrap();
        session.load_package("tiny").unwrap();
        let scalar = format!("[1] {value}\n");
        let dispatched = session
            .eval_output("tiny_generic(structure(1,class='tinything'))")
            .unwrap();
        assert_eq!(dispatched, scalar);
        let output = session
            .eval_output(
                "class(data(package='tiny'))
             unname(data(package='tiny')$results[,'Item'])
             e <- new.env()
             data('tiny_data',package='tiny',envir=e)
             e$tiny_data
             e$extra
             exists('tiny_data',inherits=FALSE)",
            )
            .unwrap();
        assert_eq!(
            output,
            format!(
                "[1] \"packageIQR\"\n[1] \"tiny_data\"\n{scalar}[1] {}\n[1] FALSE\n",
                value + 1
            )
        );
        let missing = session
            .eval_output(
                "suppressWarnings(data('iris','../R/tiny',package='tiny',envir=e))
             sort(ls(e))",
            )
            .unwrap();
        assert_eq!(missing, "[1] \"extra\"     \"tiny_data\"\n");
        assert_eq!(session.eval_output("e$tiny_data").unwrap(), scalar);
    }
    let workers: Vec<_> = (100..104)
        .map(|value| std::thread::spawn(move || exercise(value)))
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
}

#[test]
fn null_evaluates_to_null() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval("NULL");
    assert_eq!(result.typed, RValue::Null);
}
fn assert_gc_dispatch(code: &str, collects: bool) {
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_resource_limits(crate::host::values::RResourceLimits {
        max_eval_depth: 0,
        max_execution_time_ms: 0,
        max_alloc_bytes: 64 * 1024 * 1024,
        max_arena_nodes: 500_000,
    });
    session.eval("0");
    let heap = &session.session.heap;
    let before = heap.mid_eval_collection_count();
    let depth = heap.eval.eval_roots.frame_depth();
    let result = session.eval(code);
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "{:?}",
        result.typed
    );
    let heap = &session.session.heap;
    assert_eq!(heap.mid_eval_collection_count() > before, collects);
    assert_eq!(heap.eval.eval_roots.frame_depth(), depth);
    assert!(!heap.opaque_primitive_active());
    assert!(heap.eval.s3_dispatch.is_empty());
    assert!(heap.eval.contexts.is_empty());
    assert!(heap.conditions.calling_handlers.is_empty());
    assert!(heap.conditions.restart_stack.is_empty());
}

#[test]
fn bounded_gc_nested_s3_promises() {
    assert_gc_dispatch(
        r#"inner <- function(x, ...) UseMethod("inner")
inner.k <- function(x, extra) {
    invisible(gc()); for (.poll in 1L) NULL
    stopifnot(.Generic == "inner", .Method == "inner.k")
    returned <- extra
    invisible(gc()); for (.poll in 1L) NULL
    list(as.numeric(x), returned)
}
outer <- function(x, ...) UseMethod("outer")
outer.k <- function(x, ...) {
    held <- list("alive", 1:3)
    nested <- switch("take", ignored=stop("bad branch"), take=inner(x, ...))
    invisible(gc()); for (.poll in 1L) NULL
    stopifnot(.Generic == "outer", .Method == "outer.k")
    list(held, nested)
}
answer <- switch(2L, stop("bad branch"), outer(structure(13,class="k"), extra=41+1))
stopifnot(identical(answer, list(list("alive",1:3),list(13,42))))"#,
        true,
    );
}

#[test]
fn bounded_gc_return_through_cleanup() {
    assert_gc_dispatch(
        r#"f <- function(x) { on.exit({ invisible(gc()); for (.poll in 1L) NULL; cleanup <<- c(cleanup, "generic") }); UseMethod("f"); stop("after") }
f.default <- function(x) {
    on.exit({ invisible(gc()); for (.poll in 1L) NULL; cleanup <<- c(cleanup, "method") })
    switch("go", go={
        invisible(gc()); for (.poll in 1L) NULL
        return(list(42, paste0("value",x)))
    })
    stop("after switch")
}
cleanup <- character()
answer <- f(9L)
stopifnot(identical(answer, list(42, "value9")), identical(cleanup, c("method","generic")))"#,
        true,
    );
}

#[test]
fn bounded_gc_caught_error_and_finally() {
    assert_gc_dispatch(
        r#"bad <- function(x) UseMethod("bad")
bad.default <- function(x) {
    on.exit({ invisible(gc()); for (.poll in 1L) NULL; cleanup <<- 41 })
    switch("stop", stop={ invisible(gc()); for (.poll in 1L) NULL; stop("expected error") })
}
cleanup <- 0
answer <- tryCatch(bad(1), error=function(e) { invisible(gc()); for (.poll in 1L) NULL; list(conditionMessage(e), cleanup) },
                   finally={ invisible(gc()); for (.poll in 1L) NULL; cleanup <- 42 })
stopifnot(identical(answer, list("expected error",41)), cleanup==42)"#,
        true,
    );
}

#[test]
fn bounded_gc_restart_across_cleanup() {
    assert_gc_dispatch(
        r#"f <- function(x) UseMethod("f")
f.default <- function(x) {
    on.exit({ invisible(gc()); for (.poll in 1L) NULL; cleanup <<- TRUE })
    switch("go", go={ invisible(gc()); for (.poll in 1L) NULL; invokeRestart("send", list(x, "ok")) })
}
cleanup <- FALSE
answer <- withRestarts(f(42),send=function(v) { invisible(gc()); for (.poll in 1L) NULL; v })
stopifnot(cleanup, identical(answer,list(42,"ok")))"#,
        true,
    );
}

#[test]
fn bounded_gc_selection_and_fallthrough() {
    assert_gc_dispatch(
        r#"choose <- function(x, ...) switch(x, one=, two={ invisible(gc()); for (.poll in 1L) NULL; list(..1, ..2) }, stop("default"))
answer <- choose("one", 40+2, list("held"))
stopifnot(identical(answer, list(42,list("held"))))"#,
        true,
    );
}

#[test]
fn bounded_gc_active_call_and_dots() {
    assert_gc_dispatch(
        r#"f <- function(x, ...) UseMethod("f")
f.k <- function(x, ...) {
    call <- match.call()
    invisible(gc()); for (.poll in 1L) NULL
    after <- match.call(); stopifnot(identical(call,after))
    list(as.character(call[[1L]]),..1, ..1)
}
count <- 0L
answer <- f(structure(1,class="k"), {count <<- count + 1L; 42})
stopifnot(identical(answer,list("f.k",42,42)), count==1L)"#,
        true,
    );
}

#[test]
fn bounded_gc_promise_forcing_reentrance() {
    assert_gc_dispatch(
        r#"g <- function(x) UseMethod("g")
g.default <- function(x) { invisible(gc()); for (.poll in 1L) NULL; 42 }
f <- function(x) {
    value <- x
    invisible(gc()); for (.poll in 1L) NULL
    list(value, x)
}
answer <- f(switch("yes", yes=g(1)))
stopifnot(identical(answer,list(42,42)))"#,
        true,
    );
}

#[test]
fn bounded_gc_opaque_parent() {
    assert_gc_dispatch(
        r#"f <- function(x) UseMethod("f")
f.default <- function(x) { invisible(gc()); for (.poll in 1L) NULL; x }
answer <- sqrt(switch("yes", yes=f(49)))
stopifnot(answer==7)"#,
        false,
    );
}

#[test]
fn bounded_gc_selector_veto() {
    assert_gc_dispatch(
        r#"answer <- switch({ invisible(gc()); for (.poll in 1L) NULL; "first" },first=42,second=stop("bad branch"))
stopifnot(answer==42)"#,
        false,
    );
}

#[test]
fn bounded_gc_implicit_receiver_can_collect_before_method_selection() {
    // The active generic owns the supplied promise list while the
    // implicit receiver is forced. Collection must preserve forwarding.
    assert_gc_dispatch(
        r#"f <- function(x, ...) UseMethod("f")
f.k <- function(x, extra) list(.Method, as.numeric(x), extra)
answer <- f({ invisible(gc()); for (.poll in 1L) NULL; structure(42, class="k") }, extra=7L)
stopifnot(identical(answer, list("f.k", 42, 7L)))"#,
        true,
    );
}

#[test]
fn bounded_gc_explicit_method_setup_veto() {
    // Explicit arguments are still evaluated inside argument matching,
    // before the receiver and lookup state have independent roots.
    assert_gc_dispatch(
        r#"f <- function(x) UseMethod("f", x)
f.default <- function(x) x
answer <- f({ invisible(gc()); for (.poll in 1L) NULL; 42 })
stopifnot(answer==42)"#,
        false,
    );
}

#[test]
fn bounded_gc_uncaught_dispatch_error_restores_state() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.eval("f <- function(x) UseMethod('f')");
    session.eval("f.default <- function(x) { gc(); for (i in 1L) NULL; stop('expected') }");
    let before = session.session.heap.mid_eval_collection_count();
    let result = session.eval("switch('yes', yes=f(1))");
    assert_eq!(result.typed, RValue::Error("expected".to_string()));
    let heap = &session.session.heap;
    assert!(heap.mid_eval_collection_count() > before);
    assert!(!heap.opaque_primitive_active());
    assert!(heap.eval.s3_dispatch.is_empty());
    assert!(heap.eval.contexts.is_empty());
    assert_eq!(heap.eval.eval_roots.frame_depth(), 0);
    assert_eq!(session.eval("switch('yes', yes=42)").value, 42.0);
}

#[test]
#[cfg(feature = "renderplot-device")]
fn interactive_capture_closes_and_reopens_on_drawing() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    let closed = session
        .eval_interactive(
            r#"stopifnot(dev.cur() == 2L, identical(dev.cur(), dev.list()),
                    identical(names(dev.cur()), .Device), identical(.Devices[[2L]], .Device))
           invisible(dev.off())
           stopifnot(dev.cur() == 1L, is.null(dev.list()))
           graphics.off()
           graphics.off()
           stopifnot(dev.cur() == 1L)"#,
            320,
            240,
        )
        .expect("closing the last capture leaves the null device selected");
    assert!(closed.png.is_none());
    session
        .eval_output("stopifnot(dev.cur() == 1L, is.null(dev.list()))")
        .unwrap();
    let scene = session
        .record_scene(
            r#"graphics.off()
           plot(1:3)
           stopifnot(dev.cur() == 2L)
           invisible(recordPlot())
           svg("other.svg")
           plot(4:6)
           graphics.off()
           stopifnot(dev.cur() == 1L, is.null(dev.list()))"#,
            320,
            240,
        )
        .expect("drawing resumes capture and closing all devices retains the host scene");
    assert_eq!(scene.dimensions(), (320, 240));
    assert!(session.export_file("other.svg").is_ok());

    session
        .eval_output("svg('suspended.svg'); plot(1:3)")
        .unwrap();
    session
        .eval_interactive("graphics.off(); stopifnot(dev.cur() == 1L)", 320, 240)
        .unwrap();
    session
        .eval_output("stopifnot(names(dev.cur()) == 'svg'); dev.off()")
        .unwrap();
    assert!(session.export_file("suspended.svg").is_ok());
}
