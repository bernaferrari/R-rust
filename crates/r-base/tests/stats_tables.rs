#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn tables_and_seed_match_the_registered_gnu_sampler() {
    Session::try_new().expect("initialize session").eval_script(
        r#"r <- c(0L,4L,9L); cc <- c(5L,0L,4L,4L)
set.seed(97)
z <- .Call(stats:::C_r2dtable, 4L,r,cc)
after <- .Random.seed
stopifnot(identical(as.vector(z[[1]]), c(0L,2L,3L,0L,0L,0L,0L,0L,4L,0L,2L,2L)))
for (tab in z) stopifnot(typeof(tab)=="integer",identical(dim(tab),c(3L,4L)),
                         all(rowSums(tab)==r), all(colSums(tab)==cc))
set.seed(97)
stopifnot(identical(r2dtable(4,r,cc),z), identical(after,.Random.seed))
set.seed(97)
stopifnot(identical(.Call(stats:::C_r2dtable,c(4L,1L),r,cc),z))
before <- .Random.seed
stopifnot(identical(.Call(stats:::C_r2dtable,0L,r,cc),list()),
          identical(tryCatch(.Call(stats:::C_r2dtable,2,r,cc),error=conditionMessage),"invalid arguments"),
          identical(tryCatch(.Call(stats:::C_r2dtable,2L,r,c(1)),error=conditionMessage),"invalid arguments"),
          identical(.Random.seed,before))
"#,
    ).unwrap();
}

#[test]
fn invalid_margins_and_failed_admission_never_advance_the_seed() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
set.seed(7)
before <- .Random.seed
for (r in list(c(1L,1L), c(-1L,4L), c(NA_integer_,1L), c(2147483647L,1L))) {
    msg <- tryCatch(.Call(stats:::C_r2dtable,1L,r,1:2),error=conditionMessage)
    stopifnot(is.character(msg), identical(.Random.seed,before))
}
"#,
        )
        .unwrap();
    for expr in [
        ".Call(stats:::C_r2dtable,1000000L,1:2,1:2)",
        ".Call(stats:::C_r2dtable,1L,c(1L,1000000L),c(1L,1000000L))",
    ] {
        session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
        let err = session.eval_script(expr).unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded"), "{err}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session.heap.limits.memory_cap_bytes = None;
        session
            .eval_script("invisible(gc()); stopifnot(identical(.Random.seed,before))")
            .unwrap();
    }
}
