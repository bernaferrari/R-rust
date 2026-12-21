#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn rep_int_admission() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
fail <- function(expr, message) {
    call <- substitute(expr)
    e <- tryCatch(expr, error=identity)
    stopifnot(identical(conditionMessage(e), message), identical(conditionCall(e), call))
}
n <- 0L
tick <- function(value) { n <<- n + 1L; invisible(gc()); value }
stopifnot(identical(.Internal(rep.int(tick(1:2),tick(c(2L,1L)))), c(1L,1L,2L)), n == 2L)
stopifnot(identical(rep.int(tick(1:2), tick(2L)), c(1L,2L,1L,2L)), n == 4L)
stopifnot(identical(rep.int(c(a=1L,b=2L), 2L), c(1L,2L,1L,2L)),
          identical(rep.int(1:2, c("2","1")), c(1L,1L,2L)),
          identical(rep.int(1:2, list(1L,2L)), c(1L,2L,2L)),
          identical(rep.int(expression(a,b),2L),expression(a,b,a,b)),
          identical(rep.int(integer(),integer()),integer()),
          identical(rep.int(1:2,-0.5),integer()),
          identical(rep.int(1L, as.raw(2)),c(1L,1L)))
f <- ordered(c("a","b"),levels=c("a","b","c"))
stopifnot(identical(rep.int(f,c(2,1)), f[c(1,1,2)]))
rep.example <- function(x, times, ...) {invisible(gc()); list(.Generic,unclass(x),times)}
stopifnot(identical(rep.int(tick(structure(1L,class="example")),tick(3L)),list("rep",1L,3L)), n==6L)
fail(rep.int(1:2,NA), "invalid 'times' value")
fail(rep.int(1:2,NaN), "invalid 'times' value")
fail(rep.int(1:2,Inf), "invalid 'times' value")
fail(rep.int(1:2,1:3), "invalid 'times' value")
fail(rep.int(1:2,integer()), "invalid 'times' value")
fail(rep.int(1:2,NULL), "invalid type (NULL) for 'times' (must be a vector)")
fail(rep.int(pairlist(a=1),1), "attempt to replicate an object of type 'pairlist'")
fail(rep.int(emptyenv(),2), "attempt to replicate an object of type 'environment'")
"##,
        )
        .unwrap();
}

#[test]
fn output_budget_is_checked_before_scalar_or_scheduled_expansion() {
    for times in ["500000", "c(500000,1)"] {
        let mut session = Session::try_new().expect("initialize session");
        session.eval_script("x <- c(1L, 2L)").unwrap();
        session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 120_000);
        let error = session
            .eval_script(&format!("rep.int(x, {times})"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("memory limit exceeded"), "{error}");
        assert!(!session.heap.limits.memory_cap_tripped);
        assert_eq!(session.eval_script("length(x)").unwrap(), "[1] 2\n");
    }
}
