#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn do_call_allows_gc_in_assembled_calls_and_respects_enclosing_guards() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script("target <- new.env(); target$total <- 0L; gctorture(TRUE)")
        .unwrap();
    let source = r#"
do.call("for",list(quote(i),list(1L,2L,3L,4L),quote({
    tmp <- raw(32L)
    total <- total + i
})),envir=target)
"#;
    let before = s.heap.mid_eval_collection_count();
    s.eval_script(source).unwrap();
    let after = s.heap.mid_eval_collection_count();
    assert!(after >= before + 4);
    let outer = s.heap.enter_opaque_primitive();
    s.eval_script(source).unwrap();
    assert_eq!(s.heap.mid_eval_collection_count(), after);
    drop(outer);
    assert!(!s.heap.opaque_primitive_active());
    assert_eq!(s.heap.eval.eval_roots.frame_depth(), 0);
    s.eval_script("gctorture(FALSE); stopifnot(target$total==20L, target$i==4L)")
        .unwrap();
}
