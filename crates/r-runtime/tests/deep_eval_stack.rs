//! Deep-evaluation stack survival contracts.
//!
//! Embedders evaluate on spawned threads far smaller than the native main
//! thread — wasm workers, mobile executors, uniffi dispatch threads. The
//! evaluator recurses natively per R level, so deep-but-legal input must
//! either fit the thread or unwind with GNU's exact errors; crashing the
//! host thread is never a legal outcome. These contracts pin:
//!
//! 1. recursion far beyond any capacity unwinds with one of GNU's two
//!    exact depth errors — "evaluation nested too deeply: infinite
//!    recursion / options(expressions=)?" at the expressions ceiling,
//!    "node stack overflow" at the measured-stack ceiling — on every
//!    embedder-realistic thread size, never a crash;
//! 2. recursion within the configured budgets succeeds with the correct
//!    value — capacity is real, not merely non-fatal;
//! 3. both errors are ordinary catchable conditions exactly as GNU, and
//!    the session evaluates further expressions afterwards;
//! 4. the embedder-configured byte budget scales capacity in both
//!    directions.
//!
//! Every dangerous evaluation runs in a subprocess (the test binary
//! re-executed with the scenario in an environment variable) because a
//! regressed implementation aborts the whole process — the parent then
//! reports the scenario that crashed instead of losing the suite.
//!
//! Thread sizes follow the build profile: debug frames weigh several
//! times release frames, and even shallow evaluation needs roughly
//! 600 KiB of debug stack for the session pipeline itself, so the debug
//! floor is 1 MiB while release reaches the 512 KiB embedder floor.

use r_runtime::host::pure_session::PureSession;
use std::process::Command;

/// The scenarios exercising the evaluator's distinct recursion shapes.
/// Every one stays parse-flat (the parser handles operator chains
/// iteratively) so the depth measured is evaluation depth alone.
fn scenario_source(scenario: &str, depth: usize) -> String {
    match scenario {
        // Recursive closure descent — the methods-cacheMetaData shape.
        "closure" => format!("h <- function(n) if (n == 0) 0 else h(n - 1); h({depth})"),
        // Left-nested arithmetic — eager primitive operand recursion.
        "flatarith" => {
            let mut s = String::from("1");
            for _ in 0..depth {
                s.push_str("+1");
            }
            s
        }
        // Lazy promise forcing chains — each formal forces the next.
        "promise" => format!(
            "f <- function(x) x; g <- function(n) if (n == 0) 0 else f(g(n - 1)); g({depth})"
        ),
        // Recursive lapply — primitive-driven iteration re-entering closures.
        "lapply" => {
            format!("f <- function(n) {{ if (n == 0) 0 else lapply(n - 1, f)[[1]] }}; f({depth})")
        }
        // The internal-machinery chains — sort/order over NA-bearing input
        // routed through the GNU-internal R-level implementation. No deep
        // recursion at all: the segments themselves hold the widest
        // simultaneous frame weight in the corpus (100-150 KiB per link
        // in debug), so the scenario prices the reserve rather than the
        // recursion depth — the conformance-corpus crash shape.
        "machinery" => {
            // A single invocation nests dozens of eval levels inside the
            // internal implementation — the consumption is irreducible
            // frame weight, so the depth parameter is irrelevant by design.
            "sort(c('b', NA, 'a'), na.last = TRUE); order(c(2, NA, 1), na.last = TRUE)".to_string()
        }
        other => {
            assert!(
                matches!(
                    other,
                    "closure"
                        | "flatarith"
                        | "nestedarith"
                        | "braces"
                        | "lapply"
                        | "promise"
                        | "trycatch"
                        | "machinery"
                ),
                "unknown scenario {other}"
            );
            String::new()
        }
    }
}

/// The thread sizes the contract covers in this profile. Debug evaluation
/// needs about 600 KiB before any recursion — session pipeline frames are
/// unoptimized — so the debug floor is 1 MiB; release covers the 512 KiB
/// embedder floor the mission statement pins.
fn contract_thread_sizes() -> Vec<usize> {
    if cfg!(debug_assertions) {
        vec![1 << 20, 2 << 20]
    } else {
        vec![512 << 10, 1 << 20, 2 << 20]
    }
}

fn child_spec() -> Option<(usize, String, usize, usize)> {
    let spec = std::env::var("RPORT_DEPTH_CHILD").ok()?;
    let mut parts = spec.splitn(4, ':');
    let stack = parts.next()?.parse().ok()?;
    let scenario = parts.next()?.to_string();
    let depth = parts.next()?.parse().ok()?;
    // The byte budget the child configures: zero selects the portable
    // default, anything else is the embedder-style calibration under
    // test. Crash-matrix children calibrate in debug — shallow debug
    // evaluation costs hundreds of KiB regardless of recursion, so no
    // fixed default can fit every thread shape in this profile, exactly
    // as GNU embedders tune R_CStackLimit for their threads. Success-path
    // children run the default outright: that capacity is the contract.
    let budget = parts.next()?.parse().ok()?;
    Some((stack, scenario, depth, budget))
}

/// Child entry: evaluate the scenario on one thread of exactly the
/// requested size and print the outcome on one marker line.
fn run_child(stack: usize, scenario: &str, depth: usize, budget: usize) -> Result<(), String> {
    let source = scenario_source(scenario, depth);
    let handle = std::thread::Builder::new()
        .stack_size(stack)
        .spawn(move || {
            let mut session = PureSession::try_new().map_err(|e| e.to_string())?;
            if budget != 0 {
                session.set_eval_stack_budget(Some(budget));
            }
            let result = session.eval_output(&source);
            match result {
                Ok(output) => println!("CHILD-OK:{}", output.trim()),
                Err(message) => println!("CHILD-ERR:{message}"),
            }
            Ok(())
        })
        .map_err(|err| format!("spawn child thread: {err}"))?;
    handle
        .join()
        .map_err(|_| "child thread panicked".to_string())?
}

/// A result marker is valid only if the child also exited successfully.
fn run_scenario_subprocess(
    test_name: &str,
    stack: usize,
    scenario: &str,
    depth: usize,
) -> Result<String, String> {
    run_scenario_subprocess_budget(test_name, stack, scenario, depth, 0)
}

fn run_scenario_subprocess_budget(
    test_name: &str,
    stack: usize,
    scenario: &str,
    depth: usize,
    budget: usize,
) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("test binary path: {e}"))?;
    let output = Command::new(exe)
        .args([test_name, "--exact", "--nocapture", "--test-threads=1"])
        .env(
            "RPORT_DEPTH_CHILD",
            format!("{stack}:{scenario}:{depth}:{budget}"),
        )
        .output()
        .map_err(|e| format!("spawn probe child: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "child failed: {} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    // The marker rides mid-line behind libtest's `test name ... ` prefix,
    // so extraction searches the line contents rather than its start.
    let marker = stdout.lines().find_map(|line| {
        line.find("CHILD-ERR:")
            .map(|pos| &line[pos..])
            .or_else(|| line.find("CHILD-OK:").map(|pos| &line[pos..]))
    });
    marker
        .map(str::to_owned)
        .ok_or_else(|| format!("child produced no result marker: {stdout}"))
}

#[test]
fn child_failure_after_marker_is_reported() -> Result<(), &'static str> {
    if child_spec().is_some() {
        println!("CHILD-OK:42");
        return Err("failure during teardown");
    }
    let err = run_scenario_subprocess("child_failure_after_marker_is_reported", 0, "probe", 0)
        .expect_err("a marker must not hide a failed subprocess");
    assert!(err.contains("failure during teardown"), "{err}");
    Ok(())
}

#[test]
fn deep_recursion_never_crashes_embedder_threads() {
    if let Some((stack, scenario, depth, budget)) = child_spec() {
        run_child(stack, &scenario, depth, budget).expect("run child");
        return;
    }
    // Depth far beyond every capacity: the expressions ceiling or the
    // measured-stack ceiling must unwind evaluation long before the
    // thread's guard page. Both GNU texts are exact and either may fire
    // first — the expressions counter cannot see shape-dependent frame
    // costs, exactly as GNU's own two independent ceilings arrange.
    for stack in contract_thread_sizes() {
        for scenario in ["closure", "flatarith", "promise", "lapply", "machinery"] {
            // Every child runs the portable default outright: the guard
            // intersects the configured ceiling with the thread's
            // measured remainder, so out-of-the-box safety no longer
            // depends on the profile's constant matching the thread —
            // the exact property the conformance corpus's 2 MiB-crash
            // proved absent before the measurement existed.
            let budget = 0;
            let outcome = run_scenario_subprocess_budget(
                "deep_recursion_never_crashes_embedder_threads",
                stack,
                scenario,
                2000,
                budget,
            );
            let line = outcome.unwrap_or_else(|e| panic!("{scenario} on {stack}-byte thread: {e}"));
            if scenario == "machinery" && line.starts_with("CHILD-OK:") {
                // The machinery scenario's consumption is fixed frame
                // weight, not recursion: where the thread genuinely fits
                // it, success IS the correct outcome exactly as GNU — the
                // contract only forbids the crash.
                continue;
            }
            assert!(
                line.starts_with("CHILD-ERR:"),
                "{scenario} on {stack}-byte thread: depth-2000 must error, got {line}"
            );
            let message = &line["CHILD-ERR:".len()..];
            // eval_output renders errors as Rscript does — the text must
            // carry one of GNU's two exact depth messages.
            assert!(
                message.contains(
                    "evaluation nested too deeply: infinite recursion / options(expressions=)?"
                ) || message.contains("node stack overflow"),
                "{scenario} on {stack}-byte thread: error must be GNU-exact, got {message}"
            );
        }
    }
}

#[test]
fn recursion_within_budget_succeeds_with_correct_values() {
    if child_spec().is_some() {
        return;
    }
    // Depths chosen inside the default budget for every scenario in both
    // profiles: deep enough to be real recursion, shallow enough that the
    // conservative default never fires. Debug frames cost roughly five
    // times release frames per level, so the depths are modest — capacity
    // scaling beyond them is the budget-configuration contract below.
    for stack in contract_thread_sizes() {
        for (scenario, depth, want) in [
            ("closure", 20, "[1] 0"),
            ("flatarith", 10, "[1] 11"),
            ("promise", 10, "[1] 0"),
        ] {
            let outcome = run_scenario_subprocess(
                "deep_recursion_never_crashes_embedder_threads",
                stack,
                scenario,
                depth,
            );
            match outcome {
                Ok(line) if line.starts_with("CHILD-ERR:") => {
                    panic!("{scenario} depth {depth} on {stack}-byte thread must succeed: {line}")
                }
                Ok(line) => assert!(
                    line.contains(want),
                    "{scenario} depth {depth} on {stack}-byte thread must answer {want}: {line}"
                ),
                Err(e) => panic!("{scenario} depth {depth} on {stack}-byte thread: {e}"),
            }
        }
    }
}

#[test]
fn depth_errors_are_catchable_gnu_exact_conditions() {
    // Infinite recursion at the default expressions ceiling — GNU's exact
    // text, catchable exactly as GNU, and the session lives on.
    let mut session = PureSession::try_new().expect("initialize session");
    let caught = session
        .eval_output("f <- function() f(); tryCatch(f(), error = function(e) conditionMessage(e))");
    let text = caught.unwrap_or_else(|e| panic!("tryCatch must return the message: {e}"));
    assert!(
        text.contains("evaluation nested too deeply: infinite recursion / options(expressions=)?")
            || text.contains("node stack overflow"),
        "caught text must be GNU-exact: {text}"
    );
    let after = session.eval("1 + 1");
    assert_eq!(after.value, 2.0, "session evaluates after the condition");
}

/// A budget that fires the measured ceiling a dozen recursion levels
/// deep in this profile — deep enough that the error rises inside the
/// tryCatch dynamic scope rather than before it, shallow enough that the
/// expressions ceiling never competes. Debug frames weigh several times
/// release frames, so the debug budget is correspondingly larger.
fn mid_recursion_budget() -> usize {
    if cfg!(debug_assertions) {
        // Debug frames weigh ten times release frames on the tryCatch
        // descent alone — the primitive machinery's fixed cost measures
        // in the hundreds of KiB — so the budget must reach well past it
        // for the firing to land inside the recursion, exactly the
        // capacity calibration embedders perform for their threads.
        1536 * 1024
    } else {
        64 * 1024
    }
}

#[test]
fn node_stack_overflow_is_catchable_and_exact() {
    // A small configured budget makes the measured-stack ceiling fire
    // long before the expressions ceiling — the error must be GNU's
    // exact node-stack text, catchable exactly as GNU.
    let mut session = PureSession::try_new().expect("initialize session");
    session.set_eval_stack_budget(Some(mid_recursion_budget()));
    let caught = session.eval_output(
        "h <- function(n) if (n == 0) 0 else h(n - 1); tryCatch(h(10000), error = function(e) conditionMessage(e))",
    );
    let text = caught.unwrap_or_else(|e| panic!("tryCatch must return the message: {e}"));
    assert!(
        text.contains("node stack overflow"),
        "small-budget recursion must hit the measured ceiling: {text}"
    );
    let after = session.eval("2 + 2");
    assert_eq!(
        after.value, 4.0,
        "session evaluates after the node-stack condition"
    );
}

#[test]
fn configured_budget_scales_capacity_in_both_directions() {
    // Lowering the budget must make the same recursion fail shallower;
    // raising it must make deeper recursion legal. Both directions ride
    // the high-water instrumentation the heap keeps per statement.
    let mut tight = PureSession::try_new().expect("initialize session");
    tight.set_eval_stack_budget(Some(mid_recursion_budget()));
    let tight_result = tight.eval_output(
        "h <- function(n) if (n == 0) 0 else h(n - 1); tryCatch(h(500), error = function(e) 'ceiling')",
    );
    assert!(
        matches!(tight_result, Ok(ref text) if text.contains("ceiling")),
        "tight budget must ceiling depth-500 recursion: {tight_result:?}"
    );

    let mut generous = PureSession::try_new().expect("initialize session");
    generous.set_eval_stack_budget(Some(8 << 20));
    let deep = generous.eval_output("h <- function(n) if (n == 0) 0 else h(n - 1); h(100)");
    match deep {
        Ok(text) => assert!(
            text.contains("[1] 0"),
            "8 MiB budget must admit depth-100 closure recursion to completion: {text}"
        ),
        Err(message) => panic!("depth-100 closure recursion errored on an 8 MiB budget: {message}"),
    }
}

#[test]
fn high_water_instrumentation_reports_measured_consumption() {
    let mut session = PureSession::try_new().expect("initialize session");
    let shallow = session.eval("1 + 1");
    assert_eq!(shallow.value, 2.0);
    let shallow_water = session.inner().heap.limits.eval_stack_high_water;
    let _ = session.eval_output("h <- function(n) if (n == 0) 0 else h(n - 1); h(15)");
    let deep_water = session.inner().heap.limits.eval_stack_high_water;
    assert!(
        deep_water > shallow_water,
        "depth-15 recursion must measure above a shallow statement: shallow={shallow_water} deep={deep_water}"
    );
}
