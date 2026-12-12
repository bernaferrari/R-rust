use r_base::session::Session;

#[test]
fn torture_requests_real_collections_at_rooted_boundaries() {
    let mut s = Session::new();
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
    let mut s = Session::new();
    s.eval_script(
        r#"
        stopifnot(identical(gctorture2(wait=100000L,step=9L), 0L),
                  identical(gctorture2(-1L), 9L))
    "#,
    )
    .unwrap();
    let mut other = Session::new();
    other.eval_script("stopifnot(!gctorture(FALSE))").unwrap();
    s.eval_script(
        r#"
        stopifnot(gctorture(FALSE), !gctorture(10L),
                  identical(gctorture2(0L),10L))
    "#,
    )
    .unwrap();
}
