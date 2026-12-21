#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn date_printing_and_local_s4_dispatch_fit_the_browser_arena() {
    let mut session = Session::try_new().expect("initialize session");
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
fn first_stats4_attach_collects_during_metadata_caching() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.limits.node_cap = Some(500_000);
    session.heap.limits.memory_cap_bytes = Some(64 * 1024 * 1024);
    session.heap.reset_peak_live_count();
    let before = session.heap.mid_eval_collection_count();
    session
        .eval_script(
            r#"
            withCallingHandlers(library(stats4),
                packageStartupMessage = function(m) stop("unexpected generic conflict"))
            stopifnot("package:stats4" %in% search(), isClass("mle"), is.function(mle))
            "#,
        )
        .unwrap();
    assert!(session.heap.mid_eval_collection_count() > before);
    assert!(session.heap.peak_live_count() <= 500_000);
}

#[test]
fn return_collects_inside_a_promise_and_preserves_the_result_during_cleanup() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.limits.memory_cap_bytes = Some(64 * 1024 * 1024);
    session.heap.reset_peak_payload_bytes();
    let before = session.heap.mid_eval_collection_count();
    // Allocate 72 MiB cumulatively under return(), then force another
    // collection while the returned list is still in flight.
    session
        .eval_script(
            r#"
            relay <- function(x) {
                on.exit({ gc(); cleaned <<- TRUE })
                return(x)
            }
            cleaned <- FALSE
            out <- relay({
                for (i in 1:12) scratch <- raw(6291456L)
                list(label="retained", value=42L)
            })
            stopifnot(cleaned, identical(out, list(label="retained", value=42L)))
            "#,
        )
        .unwrap();
    assert!(session.heap.mid_eval_collection_count() >= before + 2);
    assert!(session.heap.peak_payload_bytes() <= 64 * 1024 * 1024);
}

#[test]
fn collector_statistics_use_session_caps_and_pause_timing() {
    let mut session = Session::try_new().expect("initialize session");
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
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
        x <- 1:3
        .Internal(inspect(pairlist(a = 1L, b = 2L)))
        .Internal(inspect(quote(x)))
        info <- withVisible(.Internal(inspect(x)))
        stopifnot(!info$visible, identical(info$value, x))
        stopifnot(identical(withVisible(retracemem(x)), list(value=NULL,visible=FALSE)))
        for (f in list(tracemem, untracemem)) {
            msg <- tryCatch(f(x), error=conditionMessage)
            stopifnot(identical(msg, "R was not compiled with support for memory profiling"))
        }
    "#,
        )
        .unwrap();
    assert_eq!(
        output,
        "rport <pairlist> (len=2)\nrport <symbol> (len=1)\nrport <integer> (len=3)\n"
    );
}

#[test]
fn crowded_arena_collects_between_statements_before_an_opaque_operand() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script("invisible(lapply(1:2, abs))").unwrap();
    let live = session.heap.live_count();
    session.heap.limits.node_cap = Some(live + 30_000);
    session.heap.reset_peak_live_count();
    let before = session.heap.mid_eval_collection_count();
    // Under the ordinary half-free-space trigger this block would not
    // sweep. The discarded list and call temporaries can be reclaimed
    // before the second expression enters a primitive.
    let output = session
        .eval_script("{ lapply(1:1500, abs); identical(1L, 1L) }")
        .unwrap();
    assert_eq!(output, "[1] TRUE\n");
    assert!(session.heap.mid_eval_collection_count() > before);
    assert!(session.heap.peak_live_count() < live + 15_000);
}

#[test]
fn completed_statements_release_syntax_without_losing_live_values() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.limits.node_cap = Some(500_000);
    session.eval_script("invisible(1L + 2L)").unwrap();
    let live = session.heap.live_count();
    let many = "invisible(1L + 2L)\n".repeat(160);
    session.eval_script(&many).unwrap();
    // A retained syntax tree per statement would leave hundreds of nodes.
    assert!(session.heap.live_count() < live + 64);
    session.eval_value(&many).unwrap();
    assert!(session.heap.live_count() < live + 64);
    let output = session.eval_full(&many);
    assert!(output.error.is_none());
    assert!(session.heap.live_count() < live + 64);

    // Both parses can be active when the script changes keep.source.
    // Surviving functions, their default expressions and quoted syntax
    // must remain reachable after the script releases their parent calls.
    let output = session
        .eval_script(
            r#"
            f <- function(x = 40L) x + 2L
            options(keep.source = TRUE)
            q <- quote(f())
            options(keep.source = FALSE)
            invisible(gc())
            options(keep.source = TRUE)
            print(eval(q))
            "#,
        )
        .unwrap();
    assert_eq!(output, "[1] 42\n");
}

#[test]
fn comparisons_and_matching_allow_collection_while_forcing_a_later_operand() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("burn <- function(x) { for (i in 1:1500) invisible(list(i, i + 1L)); x }")
        .unwrap();
    let live = session.heap.live_count();
    session.heap.limits.node_cap = Some(live + 30_000);
    for (expr, expected) in [
        ("print(1:4 > burn(2L))", "[1] FALSE FALSE  TRUE  TRUE\n"),
        ("match(c(3L,4L,2L), burn(1:3))", "[1]  3 NA  2\n"),
        (r#"c("a", "b") %in% burn(c("b","c"))"#, "[1] FALSE  TRUE\n"),
    ] {
        let before = session.heap.mid_eval_collection_count();
        assert_eq!(session.eval_script(expr).unwrap(), expected);
        assert!(session.heap.mid_eval_collection_count() > before, "{expr}");
    }
}
