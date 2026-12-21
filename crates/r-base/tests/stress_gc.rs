use r_base::session::Session;

#[test]
fn torture_requests_real_collections_at_rooted_boundaries() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script("gc(); gctorture(TRUE)").unwrap();
    let before = s.heap.mid_eval_collection_count();
    s.eval_script(
        r#"
        local({
            x <- list(1L, 2L, 3L)
            for (i in 1:4) x <- c(x, list(i))
            stopifnot(identical(unlist(x), c(1:3, 1:4)))
        })
        stopifnot(gctorture(FALSE))
    "#,
    )
    .unwrap();
    assert!(s.heap.mid_eval_collection_count() >= before + 4);
}

#[test]
fn torture_schedules_share_state_and_leave_other_sessions_alone() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(
        r#"
        stopifnot(identical(gctorture2(wait=100000L,step=9L), 0L),
                  identical(gctorture2(-1L), 9L))
    "#,
    )
    .unwrap();
    let mut other = Session::try_new().expect("initialize session");
    other.eval_script("stopifnot(!gctorture(FALSE))").unwrap();
    s.eval_script(
        r#"
        stopifnot(gctorture(FALSE), !gctorture(10L),
                  identical(gctorture2(0L),10L))
    "#,
    )
    .unwrap();
}

#[test]
fn full_startup_keeps_a_protected_integer_at_the_node_limit() {
    use r_core::gc::{RootSet, collect};
    use r_core::object::RObject;
    use r_core::roots::{RootStack, RootTable};

    // Exercise ordinary startup, then keep the installed namespaces live.
    // Only one additional node is available to the protected scalar.
    let mut session = Session::try_new().expect("initialize session");
    let stack = RootStack::new();
    let table = RootTable::new();
    let roots = RootSet {
        stack: &stack,
        table: &table,
        extra: &[session.global_env],
    };
    let heap = &mut session.heap;
    let baseline = heap.live_count();
    heap.limits.node_cap = Some(baseline + 1);
    heap.arena.gctorture_gap = 1;
    heap.arena.gctorture_wait = 1;
    let frame = stack.frame();
    let integer = frame.protect(heap.alloc(RObject::Integer(vec![99])));
    assert!(heap.arena.gc_requested);
    assert_eq!(collect(heap, &roots).collected, 0);
    assert_eq!(heap.live_count(), baseline + 1);
    assert!(!heap.limits.node_cap_tripped);
    assert!(matches!(heap.object(integer), Some(RObject::Integer(values)) if values == &[99]));
    drop(frame);
    assert_eq!(collect(heap, &roots).collected, 1);
    assert!(!heap.is_live(integer));
}
