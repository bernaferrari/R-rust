use r_base::session::Session;
use r_core::primitive_ids::SUBSET_ASSIGN;

#[test]
fn integer_replacements_preserve_aliases_fallback_and_visibility() {
    let mut session = Session::try_new().expect("initialize session");
    let result = session
        .eval_script(
            r#"
local({
    old <- compiler::enableJIT(3L)
    on.exit(compiler::enableJIT(old))
    x <- integer(6)
    keep <- list(x)
    fixed <- -7L
    outcome <- withVisible(for (i in c(4L, 3L, 1L, 3L)) x[i] <- i)
    stopifnot(identical(x, c(1L,0L,3L,4L,0L,0L)), identical(keep[[1]], integer(6)), identical(i,3L),
              is.null(outcome$value), !outcome$visible)
    alias <- x
    for (j in c(2L, 1L, 5L)) { x[[j]] <- fixed }
    stopifnot(identical(x, c(-7L,-7L,3L,4L,-7L,0L)), identical(alias,c(1L,0L,3L,4L,0L,0L)))
    for (j in 3:6) x[1L] <- j
    stopifnot(identical(x[1L], 6L))
    # Fall back at the first extending, zero, negative or missing subscript.
    x <- integer(3)
    for (i in c(2L,1L,5L,0L,NA_integer_)) x[i] <- 4L
    stopifnot(identical(x,c(4L,4L,0L,NA_integer_,4L)), is.na(i))
    for (i in c(3L, 1L, -2L)) x[i] <- i
    stopifnot(identical(x, c(-2L,4L,-2L,-2L,-2L)))
    x <- c(2L,1L,3L)
    oldx <- x
    for (i in x) x[i] <- 0L
    stopifnot(identical(x, integer(3L)), identical(oldx, c(2L,1L,3L)), i == 3L)
    x <- structure(integer(2), names=c("a","b"))
    for (i in 1:2) x[i] <- i
    stopifnot(identical(x, c(a=1L,b=2L)))
    x <- integer(3)
    visits <- 0L
    for (i in 1:3) x[i] <- { visits <- visits + 1L; i }
    stopifnot(identical(x, 1:3), visits == 3L)
    delayedAssign("amount", { visits <- visits + 1L; 6L })
    for (i in 1:3) x[i] <- amount
    stopifnot(identical(x, rep(6L,3)), visits == 4L)
    assign("[<-", function(x, i, value) { visits <<- visits + 1L; x }, envir=environment())
    for (i in 1:3) x[i] <- i
    stopifnot(identical(x, rep(6L,3)), visits == 7L)
    cat("ok\n")
})
"#,
        )
        .unwrap();
    assert_eq!(result, "ok\n");
}

#[test]
fn custom_dispatchers_observe_each_replacement() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let mut session = Session::try_new().expect("initialize session");
    session.heap.eval.primitive_dispatcher = Some(|heap, interner, id, args, env| {
        if id == SUBSET_ASSIGN {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        r_base::call_primitive(heap, interner, id, args, env)
    });
    session
        .eval_script("x <- integer(4); for (i in 1:4) x[i] <- i")
        .unwrap();
    assert_eq!(CALLS.load(Ordering::Relaxed), 4);
}
