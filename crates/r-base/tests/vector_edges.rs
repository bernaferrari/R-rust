#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn repetition_respects_zero_each_and_uses_the_same_schedule_for_names() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(a=1L, b=2L)
stopifnot(identical(rep(x,each=0),structure(integer(), names=character())),
          identical(rep(x,each=NA_integer_),x),
          identical(rep(x,each=2,times=c(2,1,0,2)),c(a=1L,a=1L,a=1L,b=2L,b=2L)),
          identical(rep(x,times=0,length.out=3),c(a=1L,b=2L,a=1L)),
          identical(rep(x,2,5,2),c(a=1L,a=1L,b=2L,b=2L,a=1L)),
          identical(rep(as.raw(1:2),each=2),as.raw(c(1,1,2,2))),
          identical(rep(list(a=1),each=0),structure(list(),names=character())),
          identical(tryCatch(rep(x,each=0,length.out=2),error=conditionMessage),
                    "invalid 'each' argument"))
"#,
        )
        .unwrap();
}

#[test]
fn oversized_repetition_is_rejected_before_allocating_the_result() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
    for code in [
        "rep(1L, 1000000)",
        "rep(1L, each=1000000)",
        "rep(1:2, times=c(1000000,0))",
        "rep(1L,length.out=1000000)",
    ] {
        let err = session.eval_script(code).unwrap_err();
        assert!(
            err.to_string().contains("memory limit exceeded"),
            "{code}: {err}"
        );
    }
    session
        .eval_script("stopifnot(identical(rep(1:2, each=1000000, length.out=2),c(1L,1L)))")
        .unwrap();
}
