#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn compiler_calls_preserve_source_and_optimization_levels() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
local({
    f <- function(x) x + 1L
    expr <- body(f)
    expected <- list(c(12L,23L,1L,29L,2L,34L,3L,38L,0L,1L),
                     c(12L,123L,0L,10L,20L,1L,16L,2L,44L,0L,1L),
                     c(12L,20L,1L,16L,2L,44L,0L,1L))
    for (level in 0:3) {
        opts <- list(optimize=level)
        code <- compiler::compile(expr, options=opts)
        g <- compiler::cmpfun(f, options=opts)
        raw <- .Internal(disassemble(code))
        stopifnot(identical(raw[[2L]], expected[[min(level,2L)+1L]]),
                  identical(raw, .Internal(disassemble(.Internal(bodyCode(g))))),
                  identical(raw[[3L]][[1L]], expr), identical(body(g), expr),
                  identical(eval(code,list(x=4L)),5L), identical(g(41L),42L))
        invisible(gc())
        restored <- unserialize(serialize(g,NULL))
        stopifnot(identical(body(restored),expr), identical(restored(5L),6L))
    }
    invisible(capture.output(view <- compiler::disassemble(g)))
    stopifnot(identical(view[[2L]][[6L]],quote(ADD.OP)),
              identical(view[[3L]][[1L]],expr),
              identical(as.integer(view[[3L]][[4L]]),c(NA_integer_,1L,1L,2L,2L,0L,0L,0L)))
    view[[3L]][[1L]][[2L]] <- quote(y)
    stopifnot(identical(body(g),expr))
    delayed <- compiler::cmpfun(function(x) identity(x))
    invisible(capture.output(view <- compiler::disassemble(delayed)))
    stopifnot(identical(view[[3L]][[3L]][[3L]][[1L]],quote(x)),
              identical(view[[3L]][[3L]][[3L]][[2L]],body(delayed)),
              identical(delayed(17L),17L))
    masked <- compiler::cmpfun(function(`+`,x) x + 1L)
    stopifnot(identical(masked(function(a,b) a-b,8L),7L))
})
"##,
        )
        .unwrap();
}

#[test]
fn compiler_folds_unmasked_finite_scalars_without_discarding_the_source() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
local({
    for (e in list(quote(1L + 2L),quote(7 / 2),quote(1L - 3),quote(-3L),quote(4L * 5L))) {
        bc <- compiler::compile(e)
        d <- .Internal(disassemble(bc))
        stopifnot(identical(d[[2L]],c(12L,16L,1L,1L)),
                  identical(d[[3L]][[1L]],e),
                  identical(eval(bc),eval(e)))
    }
    f <- compiler::cmpfun(function() 1L < 3L)
    stopifnot(identical(.Internal(disassemble(.Internal(bodyCode(f))))[[2L]],c(12L,18L,1L)),
              isTRUE(f()))
    masked <- new.env()
    masked[["+"]] <- function(x,y) 91L
    z <- compiler::compile(quote(2+3),env=masked)
    stopifnot(identical(eval(z,masked),91L))
    raw <- .Internal(disassemble(compiler::compile(quote(2+2),options=list(optimize=0L))))
    stopifnot(identical(raw[[2]],c(12L,23L,1L,34L,2L,34L,2L,38L,0L,1L)))
})
"##,
        )
        .unwrap();
}

#[test]
fn compiler_nested_calls_and_closures_retain_their_source() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
local({
    expr <- quote(x <- y + 2L)
    e <- new.env()
    e$y <- 10L
    for (level in 0:3) {
        bc <- compiler::compile(expr, options=list(optimize=level))
        d <- .Internal(disassemble(bc))
        stopifnot(identical(d[[3L]][[1L]], expr))
        if (level >= 2L)
            stopifnot(identical(d[[2L]],c(12L,20L,1L,16L,2L,44L,3L,22L,4L,15L,1L)))
        eval(unserialize(serialize(bc,NULL)),e)
        stopifnot(identical(e$x,12L))
    }
    bc <- compiler::compile(quote(f <- function(q) q * 2L))
    d <- .Internal(disassemble(bc))
    stopifnot(identical(d[[2L]],c(12L,41L,1L,22L,3L,15L,1L)),
              identical(d[[3L]][[2L]][[1L]],formals(function(q) NULL)),
              identical(.Internal(disassemble(d[[3L]][[2L]][[2L]]))[[3L]][[1L]],quote(q * 2L)))
    invisible(gc())
    eval(unserialize(serialize(bc,NULL)),e)
    stopifnot(identical(e$f(5L),10L),identical(body(e$f),quote(q * 2L)))
    delayed <- compiler::cmpfun(function(x) identity(x + 1L))
    stopifnot(identical(delayed(41L),42L))
    stopifnot(identical(eval(compiler::compile(quote(x * 2L + 1L)),e),25L))
})
"##,
        )
        .unwrap();
}
