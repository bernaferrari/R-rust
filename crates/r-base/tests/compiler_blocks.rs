#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn compiler_blocks_loops_and_references() {
    Session::new()
        .eval_script(
            r##"
library(compiler)
words <- function(e, level=2L) {
    bc <- compile(e, options=list(optimize=level))
    stopifnot(typeof(bc) == "bytecode")
    .Internal(disassemble(bc))[[2L]]
}
block <- quote({x <- 4L; x})
stopifnot(identical(words(block, 0L), as.integer(c(12,23,1,29,2,29,3,38,0,1))),
          identical(words(block, 1L), as.integer(c(12,123,0,14,123,1,11,16,2,22,3,4,20,3,1))),
          identical(words(block), as.integer(c(12,16,1,22,2,4,20,2,1))),
          identical(words(block), words(block, 3L)),
          identical(words(quote(for (i in x) y <- i)),
                    as.integer(c(12,20,1,11,0,2,12,20,2,22,3,4,12,7,13,15,1))),
          identical(words(quote(while (x) x <- FALSE)),
                    as.integer(c(12,20,1,3,0,12,19,22,1,4,2,1,17,15,1))))
expr <- parse(text=c("{","  y <- x+1L","  y*2L","}"), keep.source=TRUE)[[1L]]
pool <- .Internal(disassemble(compile(expr, srcref=structure(21:28,class="srcref"))))[[3L]]
index <- pool[[length(pool)]]
stopifnot(identical(class(index), "srcrefsIndex"),
          identical(as.integer(index), c(NA_integer_,rep(2L,9L),rep(7L,7L))))
for (lv in 0:1) {
    code <- compile(expr, options=list(optimize=lv), srcref=structure(21:28,class="srcref"))
    pool <- .Internal(disassemble(code))[[3L]]
    refs <- pool[[length(pool)]]
    stopifnot(identical(as.integer(pool[[1L+refs[[length(refs)]]]])[[1L]],1L))
}
f <- cmpfun(function(x) {s <- 0L; for(i in x) s <- s+i; s})
g <- unserialize(serialize(f, NULL, version=2))
stopifnot(identical(f(1:4), 10L), identical(g(integer()), 0L), identical(g(1:3), 6L))
"##,
        )
        .unwrap();
}
