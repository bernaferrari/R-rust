#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn compiler_retains_reference_tables_through_nested_functions_and_promises() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
local({
    p <- parse(text=c("x <- 4L", "y <- x", "x <- 7L", "z <- x + y",
                      "f <- function(q) q * 2L"), keep.source=TRUE)
    refs <- attr(p, "srcref")
    check <- function(code, ref) {
        d <- .Internal(disassemble(code))
        pool <- d[[3L]]
        n <- length(pool)
        ix <- pool[[n]]
        stopifnot(identical(class(ix),"srcrefsIndex"),
                  identical(class(pool[[n-1L]]),"expressionsIndex"),
                  length(ix)==length(d[[2L]]), is.na(ix[1L]),
                  all(ix[-1L]==ix[2L]),
                  identical(as.integer(pool[[1L + ix[2L]]]),as.integer(ref)))
        pool
    }
    for (i in seq_along(p)) {
        b <- compiler::compile(p[[i]], srcref=refs[[i]])
        a <- check(b, refs[[i]])
        stopifnot(identical(a[[1L]],p[[i]]))
    }
    invisible(gc())
    check(a[[2L]][[2L]],refs[[5L]])
    stopifnot(identical(as.integer(a[[2L]][[3L]]),as.integer(p[[5L]][[3L]][[4L]])))
    for (expr in list(quote(x),NULL,1L,quote(x+1L),quote(identity(x)))) {
        code <- compiler::compile(expr, srcref=42L)
        check(unserialize(serialize(code,NULL)),42L)
    }
    f <- function(x) x + 1L
    attr(f, "srcref") <- refs[[1L]]
    check(.Internal(bodyCode(compiler::cmpfun(f))),refs[[1L]])
    unseen <- .Internal(disassemble(compiler::compile(quote(x))))
    stopifnot(length(unseen[[3L]])==2L)
})
"##,
        )
        .unwrap();
}
